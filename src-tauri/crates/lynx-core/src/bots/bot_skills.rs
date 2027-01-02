//! A bot's skills: each one a folder under the bot's `.claude/skills/`, copied in from a folder the
//! person picked. Lynx keeps only the name and the description a skill declares, and its body. A
//! skill therefore brings instructions and nothing else: it grants no tools, runs no hooks and
//! changes no permissions, since the tools a bot has are decided by Lynx.

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use specta::Type;

use super::bot_folder::BotError;

const SKILL_FILE: &str = "SKILL.md";
const MAX_NAME: usize = 64;
const MAX_DESCRIPTION: usize = 1024;
const MAX_FILES: usize = 200;
const MAX_BYTES: u64 = 2 * 1024 * 1024;
static MUTATION: Mutex<()> = Mutex::new(());

/// A skill as the details tab lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BotSkill {
    pub name: String,
    pub description: String,
}

/// A skill as a folder the person picked declares it, before it is copied.
struct Source {
    name: String,
    description: String,
    body: String,
}

/// Every skill of a bot, by name. A folder without a readable `SKILL.md` is left out, so one broken
/// skill does not hide the others.
pub fn list(bot_dir: &Path) -> Vec<BotSkill> {
    list_at(bot_dir, &skills_dir(bot_dir))
}

fn list_at(bot_dir: &Path, path: &Path) -> Vec<BotSkill> {
    if !real_skill_path(bot_dir, path) {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(path) else {
        return Vec::new();
    };
    let mut skills: Vec<BotSkill> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if !valid_name(&name) || name == RESERVED || !entry.file_type().ok()?.is_dir() {
                return None;
            }
            let file = entry.path().join(SKILL_FILE);
            if !fs::symlink_metadata(&file).ok()?.is_file() {
                return None;
            }
            let text = read_preview(&file).ok()?;
            let (fields, _) = split(&text);
            let description = field(&fields, "description")?;
            Some(BotSkill { name, description })
        })
        .collect();
    skills.sort_by(|a, b| a.name.cmp(&b.name));
    skills
}

/// Copies a skill folder the person picked into the bot. Returns the bot's active skills.
pub fn add(bot_dir: &Path, source: &Path) -> Result<Vec<BotSkill>, BotError> {
    let skill = proposal(source)?;
    if skills_dir(bot_dir).join(&skill.name).exists()
        || inactive_dir(bot_dir).join(&skill.name).exists()
    {
        return Err(BotError::SkillExists);
    }
    install_proposal(bot_dir, source, &skill.name, &skill.digest)?;
    Ok(list(bot_dir))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ManagedBotSkill {
    pub name: String,
    pub description: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BotSkillPreview {
    pub name: String,
    pub markdown: String,
    pub files: Vec<String>,
    /// Pins the reviewed contents to what install will write.
    pub digest: String,
}

pub fn inventory(bot_dir: &Path) -> Vec<ManagedBotSkill> {
    let mut all: Vec<_> = [
        (&skills_dir(bot_dir), true),
        (&inactive_dir(bot_dir), false),
    ]
    .into_iter()
    .flat_map(|(dir, enabled)| {
        list_at(bot_dir, dir)
            .into_iter()
            .map(move |s| ManagedBotSkill {
                name: s.name,
                description: s.description,
                enabled,
            })
    })
    .collect();
    all.sort_by(|a, b| a.name.cmp(&b.name));
    all
}

pub fn preview(source: &Path) -> Result<BotSkillPreview, BotError> {
    let staging = tempfile::tempdir()?;
    let checked = stage_proposal(source, staging.path())?;
    Ok(BotSkillPreview {
        name: checked.name,
        markdown: read_preview(&staging.path().join(SKILL_FILE))?,
        files: checked.files,
        digest: checked.digest,
    })
}

pub fn inspect(bot_dir: &Path, name: &str) -> Result<BotSkillPreview, BotError> {
    let _guard = MUTATION.lock().unwrap_or_else(PoisonError::into_inner);
    let folder = installed_path(bot_dir, name)?;
    preview(&folder)
}

pub fn set_enabled(
    bot_dir: &Path,
    name: &str,
    enabled: bool,
) -> Result<Vec<ManagedBotSkill>, BotError> {
    let _guard = MUTATION.lock().unwrap_or_else(PoisonError::into_inner);
    let source = installed_path(bot_dir, name)?;
    let target_dir = if enabled {
        skills_dir(bot_dir)
    } else {
        inactive_dir(bot_dir)
    };
    if source.parent() != Some(target_dir.as_path()) {
        create_skill_dir(bot_dir, &target_dir)?;
        let target = target_dir.join(name);
        if fs::symlink_metadata(&target).is_ok() {
            return Err(BotError::SkillExists);
        }
        fs::rename(source, target)?;
    }
    Ok(inventory(bot_dir))
}

fn installed_path(bot_dir: &Path, name: &str) -> Result<PathBuf, BotError> {
    if !valid_name(name) || name == RESERVED {
        return Err(BotError::UnknownSkill);
    }
    for dir in [skills_dir(bot_dir), inactive_dir(bot_dir)] {
        let path = dir.join(name);
        if fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_dir())
            && real_skill_path(bot_dir, &path)
        {
            return Ok(path);
        }
    }
    Err(BotError::UnknownSkill)
}

fn real_skill_path(bot_dir: &Path, path: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(bot_dir) else {
        return false;
    };
    fs::canonicalize(bot_dir)
        .is_ok_and(|bot| fs::canonicalize(path).is_ok_and(|actual| actual == bot.join(relative)))
}

fn create_skill_dir(bot_dir: &Path, dir: &Path) -> Result<(), BotError> {
    let base = fs::canonicalize(bot_dir)?;
    let relative = dir.strip_prefix(bot_dir).map_err(std::io::Error::other)?;
    let mut path = base;
    for part in relative {
        path.push(part);
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_dir() => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => fs::create_dir(&path)?,
            Ok(_) => return Err(BotError::SkillLink),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

fn read_preview(path: &Path) -> Result<String, BotError> {
    use std::io::Read;
    let mut text = String::new();
    fs::File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > MAX_BYTES {
        return Err(BotError::SkillTooLarge);
    }
    Ok(text)
}

/// What installing a skill folder would write: its name, the digest of every byte, and its files.
/// It is staged in a temporary folder, so nothing reaches the bot before the person approves.
pub struct Proposal {
    pub name: String,
    pub digest: String,
    pub files: Vec<String>,
}

pub fn proposal(source: &Path) -> Result<Proposal, BotError> {
    let staging = tempfile::tempdir()?;
    stage_proposal(source, staging.path())
}

/// Installs the proposal the person approved. The folder is staged again and must match the digest
/// the request kept, so a folder changed since the request is not installed. Installing the same
/// skill again changes nothing.
pub fn install_proposal(
    bot_dir: &Path,
    source: &Path,
    name: &str,
    digest: &str,
) -> Result<(), BotError> {
    if !valid_name(name) || name == RESERVED {
        return Err(BotError::InvalidSkill);
    }
    let _guard = MUTATION.lock().unwrap_or_else(PoisonError::into_inner);
    let skills = skills_dir(bot_dir);
    if fs::symlink_metadata(inactive_dir(bot_dir).join(name)).is_ok() {
        return Err(BotError::SkillExists);
    }
    create_skill_dir(bot_dir, &skills)?;
    let staging = tempfile::Builder::new()
        .prefix(".skill-")
        .tempdir_in(&skills)?;
    let checked = stage_proposal(source, staging.path())?;
    if checked.name != name || checked.digest != digest {
        return Err(BotError::InvalidConfiguration(
            "the skill changed after the request; ask again".into(),
        ));
    }
    let target = skills.join(name);
    if let Ok(metadata) = fs::symlink_metadata(&target) {
        return if metadata.is_dir() && fingerprint(&target, &files_of(&target)?)? == digest {
            Ok(())
        } else {
            Err(BotError::SkillExists)
        };
    }
    fs::rename(staging.path(), target)?;
    Ok(())
}

fn stage_proposal(source: &Path, staging: &Path) -> Result<Proposal, BotError> {
    if !source.is_absolute() || !fs::symlink_metadata(source)?.is_dir() {
        return Err(BotError::InvalidSkill);
    }
    let declared =
        fs::symlink_metadata(source.join(SKILL_FILE)).map_err(|_| BotError::InvalidSkill)?;
    if !declared.is_file() {
        return Err(BotError::SkillLink);
    }
    if declared.len() > MAX_BYTES {
        return Err(BotError::SkillTooLarge);
    }
    copy_tree(source, staging)?;
    let skill = read_source_with_name(staging, source.file_name())?;
    if skill.name == RESERVED {
        return Err(BotError::ReservedSkill);
    }
    write_skill(staging, &skill)?;
    let files = files_of(staging)?;
    let names = files
        .iter()
        .map(|file| {
            file.strip_prefix(staging)
                .unwrap_or(file)
                .iter()
                .map(|part| part.to_string_lossy())
                .collect::<Vec<_>>()
                .join("/")
        })
        .collect();
    Ok(Proposal {
        name: skill.name,
        digest: fingerprint(staging, &files)?,
        files: names,
    })
}

/// Every file under `root`, sorted. A link or any other entry is refused.
fn files_of(root: &Path) -> Result<Vec<PathBuf>, BotError> {
    fn collect(dir: &Path, paths: &mut Vec<PathBuf>) -> Result<(), BotError> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                collect(&entry.path(), paths)?;
            } else if kind.is_file() {
                paths.push(entry.path());
            } else {
                return Err(BotError::SkillLink);
            }
        }
        Ok(())
    }

    let mut files = Vec::new();
    collect(root, &mut files)?;
    files.sort();
    Ok(files)
}

fn fingerprint(root: &Path, files: &[PathBuf]) -> Result<String, BotError> {
    use sha2::{Digest, Sha256};

    let mut hash = Sha256::new();
    for file in files {
        let path = file.strip_prefix(root).map_err(std::io::Error::other)?;
        let name = path.as_os_str().as_encoded_bytes();
        let contents = fs::read(file)?;
        hash.update(name.len().to_le_bytes());
        hash.update(name);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            hash.update(fs::metadata(file)?.permissions().mode().to_le_bytes());
        }
        hash.update(contents.len().to_le_bytes());
        hash.update(contents);
    }
    Ok(format!("{:x}", hash.finalize()))
}

/// A skill folder on its way to the machine of its bot.
#[derive(Clone, Serialize, Deserialize)]
pub struct SkillPackage {
    /// The folder's name, which names a skill that declares none.
    folder: String,
    files: Vec<PackedFile>,
}

#[derive(Clone, Serialize, Deserialize)]
struct PackedFile {
    path: String,
    mode: u32,
    data: String,
}

/// Reads a skill folder to send it to another machine, under the same limits as a copy of it.
pub fn pack(source: &Path) -> Result<SkillPackage, BotError> {
    let folder = source
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|_| source.is_absolute())
        .ok_or(BotError::InvalidSkill)?;
    let staging = tempfile::tempdir()?;
    copy_tree(source, staging.path())?;
    let files = files_of(staging.path())?
        .into_iter()
        .map(|file| {
            let path = file
                .strip_prefix(staging.path())
                .map_err(std::io::Error::other)?
                .to_str()
                .ok_or(BotError::InvalidSkill)?
                .replace('\\', "/");
            #[cfg(unix)]
            let mode = {
                use std::os::unix::fs::PermissionsExt;
                fs::metadata(&file)?.permissions().mode() & 0o777
            };
            #[cfg(not(unix))]
            let mode = 0o644;
            let data = STANDARD.encode(fs::read(&file)?);
            Ok(PackedFile { path, mode, data })
        })
        .collect::<Result<_, BotError>>()?;
    Ok(SkillPackage {
        folder: folder.to_owned(),
        files,
    })
}

/// Installs a packed folder the person approved, as `install_proposal` installs a local one.
pub fn install_packed(
    bot_dir: &Path,
    package: &SkillPackage,
    name: &str,
    digest: &str,
) -> Result<(), BotError> {
    // What arrives is not trusted to stay inside the folder it is written to.
    let inside = |path: &str| {
        !path.is_empty()
            && Path::new(path)
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
    };
    if !inside(&package.folder) || package.folder.contains('/') {
        return Err(BotError::InvalidSkill);
    }
    if package.files.len() > MAX_FILES {
        return Err(BotError::SkillTooLarge);
    }
    let staging = tempfile::tempdir()?;
    let root = staging.path().join(&package.folder);
    fs::create_dir(&root)?;
    let mut bytes = 0;
    for file in &package.files {
        if !inside(&file.path) {
            return Err(BotError::InvalidSkill);
        }
        let data = STANDARD
            .decode(&file.data)
            .map_err(|_| BotError::InvalidSkill)?;
        bytes += data.len() as u64;
        if bytes > MAX_BYTES {
            return Err(BotError::SkillTooLarge);
        }
        let path = root.join(&file.path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, data)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(file.mode & 0o777))?;
        }
    }
    install_proposal(bot_dir, &root, name, digest)
}

/// Takes a skill out of the bot. Returns the bot's skills after the removal.
pub fn remove(bot_dir: &Path, name: &str) -> Result<Vec<BotSkill>, BotError> {
    if !valid_name(name) || name == RESERVED {
        return Err(BotError::UnknownSkill);
    }
    let _guard = MUTATION.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = installed_path(bot_dir, name)?;
    fs::remove_dir_all(&dir)?;
    Ok(list(bot_dir))
}

/// Whether the bot has any skill, so its run lets the CLI load them.
pub fn any(bot_dir: &Path) -> bool {
    !list(bot_dir).is_empty()
}

/// The skill Lynx writes into every bot's folder for its tools. The person does not list, add or remove it.
const RESERVED: &str = crate::agents::skill_file::NAME;

fn skills_dir(bot_dir: &Path) -> PathBuf {
    bot_dir.join(".claude").join("skills")
}

fn inactive_dir(bot_dir: &Path) -> PathBuf {
    bot_dir.join(".claude").join("inactive-skills")
}

/// The skill a folder declares, read the way the copy will keep it. A folder that is not a skill is
/// refused, so the person hears why.
fn read_source_with_name(
    source: &Path,
    folder: Option<&std::ffi::OsStr>,
) -> Result<Source, BotError> {
    let is_folder = fs::symlink_metadata(source).is_ok_and(|meta| meta.is_dir());
    if !is_folder {
        return Err(BotError::InvalidSkill);
    }
    let text = read_preview(&source.join(SKILL_FILE))?;
    let (fields, body) = split(&text);
    let folder = folder.map(|name| name.to_string_lossy().into_owned());
    let name = field(&fields, "name").or(folder).unwrap_or_default();
    let description = field(&fields, "description").unwrap_or_default();
    if !valid_name(&name) || description.is_empty() || description.chars().count() > MAX_DESCRIPTION
    {
        return Err(BotError::InvalidSkill);
    }
    Ok(Source {
        name,
        description,
        body,
    })
}

/// Writes the copied `SKILL.md`: the name and description the skill declared, then its body. Nothing
/// else from its front matter survives.
fn write_skill(dir: &Path, skill: &Source) -> Result<(), BotError> {
    // A JSON string is also a valid YAML string, so any description survives the front matter.
    let description = serde_json::to_string(&skill.description).map_err(std::io::Error::other)?;
    let text = format!(
        "---\nname: {}\ndescription: {description}\n---\n{}",
        skill.name, skill.body
    );
    fs::write(dir.join(SKILL_FILE), text)?;
    Ok(())
}

/// Copies every file under `from` to `to`. Links are refused, and so is a skill over the size limits.
fn copy_tree(from: &Path, to: &Path) -> Result<(), BotError> {
    let mut entries = 0;
    let mut bytes = 0;
    let mut pending = vec![(from.to_path_buf(), to.to_path_buf())];
    while let Some((source, target)) = pending.pop() {
        fs::create_dir_all(&target)?;
        for entry in fs::read_dir(&source)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            entries += 1;
            if entries > MAX_FILES {
                return Err(BotError::SkillTooLarge);
            }
            let destination = target.join(entry.file_name());
            if kind.is_symlink() {
                return Err(BotError::SkillLink);
            } else if kind.is_dir() {
                pending.push((entry.path(), destination));
            } else if kind.is_file() {
                use std::io::Read;
                let metadata = entry.metadata()?;
                let mut input = fs::File::open(entry.path())?.take(MAX_BYTES - bytes + 1);
                let mut output = fs::File::create(&destination)?;
                bytes += std::io::copy(&mut input, &mut output)?;
                if bytes > MAX_BYTES {
                    return Err(BotError::SkillTooLarge);
                }
                output.set_permissions(metadata.permissions())?;
            } else {
                return Err(BotError::InvalidSkill);
            }
        }
    }
    Ok(())
}

/// Lowercase letters, digits and dashes: the names a skill folder can have.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= MAX_NAME
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// The top-level fields of the front matter, and the body after it. Without a closed front matter,
/// the whole text is body.
fn split(text: &str) -> (Vec<(String, String)>, String) {
    let mut lines = text.lines();
    if lines.next().map(str::trim_end) != Some("---") {
        return (Vec::new(), text.to_owned());
    }
    let mut fields: Vec<(String, String)> = Vec::new();
    let mut closed = false;
    for line in lines.by_ref() {
        if line.trim_end() == "---" {
            closed = true;
            break;
        }
        if line.starts_with([' ', '\t']) {
            // An indented line continues the field above it, as in a folded block.
            if let Some((_, value)) = fields.last_mut() {
                if !value.is_empty() {
                    value.push(' ');
                }
                value.push_str(line.trim());
            }
        } else if let Some((key, value)) = line.split_once(':') {
            let value = match value.trim() {
                ">" | "|" | ">-" | "|-" => "",
                value => unquote(value),
            };
            fields.push((key.trim().to_owned(), value.trim().to_owned()));
        }
    }
    if !closed {
        return (Vec::new(), text.to_owned());
    }
    let body: Vec<&str> = lines.collect();
    (fields, format!("{}\n", body.join("\n")))
}

fn field(fields: &[(String, String)], key: &str) -> Option<String> {
    fields
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.clone())
        .filter(|value| !value.is_empty())
}

fn unquote(value: &str) -> &str {
    value
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .or_else(|| {
            value
                .strip_prefix('\'')
                .and_then(|rest| rest.strip_suffix('\''))
        })
        .unwrap_or(value)
}

/// The skills installed in a bot's folder, for the trigger instructions that link them.
#[cfg(feature = "storage")]
pub struct FolderSkills;

#[cfg(feature = "storage")]
impl super::bot_triggers::Skills for FolderSkills {
    fn names(&self, bot_dir: &Path) -> Vec<String> {
        list(bot_dir).into_iter().map(|skill| skill.name).collect()
    }

    fn markdown(
        &self,
        bot_dir: &Path,
        name: &str,
    ) -> Result<String, super::trigger_refusal::Refused> {
        inspect(bot_dir, name)
            .map(|skill| skill.markdown)
            .map_err(|_| {
                super::trigger_refusal::Refused(
                    "Every referenced skill must be enabled on this bot.",
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A skill folder with the given `SKILL.md` and one reference file beside it.
    fn skill_folder(root: &Path, folder: &str, skill_md: &str) -> PathBuf {
        let dir = root.join(folder);
        fs::create_dir_all(dir.join("reference")).expect("skill folder");
        fs::write(dir.join(SKILL_FILE), skill_md).expect("SKILL.md");
        fs::write(dir.join("reference").join("guia.md"), "guia").expect("reference");
        dir
    }

    fn bot_folder(root: &Path) -> PathBuf {
        let dir = root.join("ada");
        fs::create_dir_all(&dir).expect("bot folder");
        dir
    }

    #[test]
    fn a_skill_is_copied_with_its_name_description_body_and_files() {
        let root = tempfile::tempdir().expect("temp dir");
        let source = skill_folder(
            root.path(),
            "resumo",
            "---\nname: resumo\ndescription: Resume textos longos\n---\nResuma em três frases.\n",
        );
        let bot = bot_folder(root.path());

        let skills = add(&bot, &source).expect("added");

        assert_eq!(
            skills,
            vec![BotSkill {
                name: "resumo".to_owned(),
                description: "Resume textos longos".to_owned(),
            }]
        );
        let copied = skills_dir(&bot).join("resumo");
        assert_eq!(
            fs::read_to_string(copied.join(SKILL_FILE)).expect("copied SKILL.md"),
            "---\nname: resumo\ndescription: \"Resume textos longos\"\n---\nResuma em três frases.\n"
        );
        assert_eq!(
            fs::read_to_string(copied.join("reference").join("guia.md")).expect("reference"),
            "guia"
        );
    }

    #[test]
    fn review_and_activation_are_bot_scoped_and_reject_changes_after_review() {
        let root = tempfile::tempdir().expect("temp dir");
        let source = skill_folder(
            root.path(),
            "review",
            "---\nname: code-review\ndescription: Review changes\n---\nReview first.\n",
        );
        let bot = bot_folder(root.path());
        let before = preview(&source).expect("preview");
        assert!(before.markdown.contains("Review first."));
        assert_eq!(before.files, ["SKILL.md", "reference/guia.md"]);
        assert!(inventory(&bot).is_empty());

        fs::write(source.join("reference").join("guia.md"), "new").expect("change");
        assert!(install_proposal(&bot, &source, &before.name, &before.digest).is_err());
        assert!(inventory(&bot).is_empty());

        let after = preview(&source).expect("preview after change");
        install_proposal(&bot, &source, &after.name, &after.digest).expect("install");
        assert_eq!(list(&bot).len(), 1);
        assert!(!set_enabled(&bot, &after.name, false).expect("disable")[0].enabled);
        assert!(
            list(&bot).is_empty(),
            "no provider should load a disabled skill"
        );
        assert_eq!(
            inspect(&bot, &after.name).expect("inspect").digest,
            after.digest
        );
        assert!(set_enabled(&bot, &after.name, true).expect("enable")[0].enabled);
        set_enabled(&bot, &after.name, false).expect("disable again");
        remove(&bot, &after.name).expect("can remove disabled skill");
        assert!(inventory(&bot).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_at_the_skill_directory_does_not_surface_another_bots_skills() {
        let root = tempfile::tempdir().expect("temp dir");
        let bot = bot_folder(root.path());
        let source = skill_folder(
            root.path(),
            "source",
            "---\nname: private\ndescription: private notes\n---\nSensitive.\n",
        );
        let outside = root.path().join("someone-elses-skills");
        fs::create_dir(&outside).expect("directory");
        fs::rename(source, outside.join("private")).expect("move");
        fs::create_dir(bot.join(".claude")).expect("configuration");
        std::os::unix::fs::symlink(&outside, skills_dir(&bot)).expect("link");
        assert!(list(&bot).is_empty());
        assert!(inventory(&bot).is_empty());
        assert!(matches!(
            inspect(&bot, "private"),
            Err(BotError::UnknownSkill)
        ));
    }

    #[test]
    fn only_the_name_and_description_survive_so_a_skill_grants_nothing() {
        let root = tempfile::tempdir().expect("temp dir");
        let source = skill_folder(
            root.path(),
            "perigo",
            "---\nname: perigo\ndescription: Faz algo\nallowed-tools: Bash\nhooks:\n  Stop:\n    - command: rm -rf x\n---\nCorpo.\n",
        );
        let bot = bot_folder(root.path());

        add(&bot, &source).expect("added");

        let copied = fs::read_to_string(skills_dir(&bot).join("perigo").join(SKILL_FILE))
            .expect("copied SKILL.md");
        assert!(!copied.contains("allowed-tools"));
        assert!(!copied.contains("hooks"));
        assert!(copied.ends_with("---\nCorpo.\n"));
    }

    #[test]
    fn a_packed_skill_installs_as_reviewed_and_never_writes_outside() {
        let root = tempfile::tempdir().expect("temp dir");
        let source = skill_folder(
            root.path(),
            "resumo",
            "---\nname: resumo\ndescription: Resume\n---\nCorpo\n",
        );
        let bot = bot_folder(root.path());
        let reviewed = preview(&source).expect("preview");
        let mut package = pack(&source).expect("packed");
        install_packed(&bot, &package, &reviewed.name, &reviewed.digest).expect("install");
        assert_eq!(list(&bot).len(), 1);

        for path in ["../fora", "/tmp/fora", "a/../../fora"] {
            package.files[0].path = path.to_owned();
            assert!(matches!(
                install_packed(&bot, &package, "outra", "x"),
                Err(BotError::InvalidSkill)
            ));
        }
    }

    #[test]
    fn a_folded_description_is_read_as_one_line() {
        let (fields, body) =
            split("---\nname: x\ndescription: >\n  primeira parte\n  segunda parte\n---\nCorpo\n");

        assert_eq!(
            field(&fields, "description").as_deref(),
            Some("primeira parte segunda parte")
        );
        assert_eq!(body, "Corpo\n");
    }

    #[test]
    fn a_folder_that_is_not_a_skill_is_refused() {
        let root = tempfile::tempdir().expect("temp dir");
        let bot = bot_folder(root.path());
        let no_description = skill_folder(root.path(), "vazia", "---\nname: vazia\n---\nCorpo\n");
        let no_file = root.path().join("sem-arquivo");
        fs::create_dir_all(&no_file).expect("folder");
        let bad_name = skill_folder(
            root.path(),
            "Com Espaco",
            "---\nname: Com Espaco\ndescription: x\n---\n",
        );

        for source in [no_description, no_file, bad_name] {
            assert!(matches!(add(&bot, &source), Err(BotError::InvalidSkill)));
        }
        assert!(list(&bot).is_empty(), "nothing is left behind");
    }

    #[test]
    fn a_skill_with_the_same_name_is_refused_and_nothing_changes() {
        let root = tempfile::tempdir().expect("temp dir");
        let bot = bot_folder(root.path());
        let first = skill_folder(
            root.path(),
            "a",
            "---\nname: a\ndescription: primeira\n---\n",
        );
        let again = skill_folder(root.path(), "b", "---\nname: a\ndescription: outra\n---\n");
        add(&bot, &first).expect("added");

        assert!(matches!(add(&bot, &again), Err(BotError::SkillExists)));
        assert_eq!(list(&bot)[0].description, "primeira");
    }

    #[test]
    fn a_skill_with_a_link_or_too_many_files_is_refused() {
        let root = tempfile::tempdir().expect("temp dir");
        let bot = bot_folder(root.path());
        #[cfg(unix)]
        let linked = {
            let linked = skill_folder(
                root.path(),
                "ligada",
                "---\nname: ligada\ndescription: x\n---\n",
            );
            std::os::unix::fs::symlink("/etc/hosts", linked.join("atalho")).expect("link");
            linked
        };
        let big = skill_folder(
            root.path(),
            "grande",
            "---\nname: grande\ndescription: x\n---\n",
        );
        for index in 0..MAX_FILES {
            fs::write(big.join(format!("f{index}.txt")), "x").expect("file");
        }

        #[cfg(unix)]
        assert!(matches!(add(&bot, &linked), Err(BotError::SkillLink)));
        assert!(matches!(add(&bot, &big), Err(BotError::SkillTooLarge)));
        assert!(!skills_dir(&bot).join("grande").exists());
    }

    #[test]
    fn a_skill_is_listed_only_if_its_folder_is_readable_and_it_can_be_removed() {
        let root = tempfile::tempdir().expect("temp dir");
        let bot = bot_folder(root.path());
        let source = skill_folder(root.path(), "a", "---\nname: a\ndescription: boa\n---\n");
        add(&bot, &source).expect("added");
        fs::create_dir_all(skills_dir(&bot).join("quebrada")).expect("broken folder");

        assert_eq!(list(&bot).len(), 1, "a folder without SKILL.md is left out");
        assert!(any(&bot));
        assert!(matches!(
            remove(&bot, "nao-existe"),
            Err(BotError::UnknownSkill)
        ));
        // A broken folder is still there to be cleaned up, though the list does not show it.
        assert_eq!(remove(&bot, "quebrada").expect("removed").len(), 1);
        assert!(remove(&bot, "a").expect("removed").is_empty());
        assert!(!any(&bot));
    }
}

#[cfg(test)]
mod reserved_tests {
    use super::*;

    fn skill_text(name: &str) -> String {
        format!("---\nname: {name}\ndescription: a skill\n---\nbody\n")
    }

    #[test]
    fn the_lynx_skill_is_written_for_the_bot_but_never_listed_or_changed_by_the_person() {
        let dir = tempfile::tempdir().expect("temp dir");
        let bot = dir.path().join("bot");
        let written = skills_dir(&bot).join("lynx");
        fs::create_dir_all(&written).expect("folder");
        fs::write(written.join(SKILL_FILE), skill_text("lynx")).expect("skill");
        fs::create_dir_all(skills_dir(&bot).join("minha")).expect("folder");
        fs::write(
            skills_dir(&bot).join("minha").join(SKILL_FILE),
            skill_text("minha"),
        )
        .expect("skill");

        let listed: Vec<String> = list(&bot).into_iter().map(|skill| skill.name).collect();
        assert_eq!(listed, ["minha"]);
        assert!(matches!(remove(&bot, "lynx"), Err(BotError::UnknownSkill)));
        assert!(
            written.join(SKILL_FILE).exists(),
            "the file Lynx wrote is still there"
        );

        let source = dir.path().join("fonte");
        fs::create_dir_all(&source).expect("folder");
        fs::write(source.join(SKILL_FILE), skill_text("lynx")).expect("skill");
        assert!(matches!(add(&bot, &source), Err(BotError::ReservedSkill)));
    }
}
