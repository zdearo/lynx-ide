//! API-backed bots discover the same installed skills that Claude loads. Skills are opt-in
//! instructions, not local execution or arbitrary filesystem access.

use std::io::Read;
use std::path::{Component, Path};

use serde_json::{Value, json};

use super::bot_skills;

const LIST: &str = "bot_skill_list";
const READ: &str = "bot_skill_read";
const MAX_TEXT: usize = 32 * 1024;

pub(super) fn definitions(dir: &Path) -> Vec<Value> {
    if bot_skills::list(dir).is_empty() {
        return Vec::new();
    }
    vec![
        json!({
            "name": LIST,
            "description": "Lists skills already installed in this bot. To use one, call bot_skill_read with its exact name.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
        }),
        json!({
            "name": READ,
            "description": "Reads an installed skill's SKILL.md, or a named Markdown/text reference relative to that skill. A skill does not grant execution or project access.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": {"type": "string", "description": "Exact installed skill name"},
                    "reference": {"type": "string", "description": "Optional relative Markdown/text reference"}
                },
                "required": ["name"],
                "additionalProperties": false
            }
        }),
    ]
}

pub(super) fn supports(name: &str) -> bool {
    matches!(name, LIST | READ)
}

pub(super) fn call(dir: &Path, name: &str, args: &Value) -> Result<String, String> {
    match name {
        LIST => Ok(
            json!({ "skills": bot_skills::list(dir).into_iter().take(64).collect::<Vec<_>>() })
                .to_string(),
        ),
        READ => {
            let skill = args["name"]
                .as_str()
                .ok_or("Select a skill by its exact name.")?;
            let reference = args["reference"].as_str().unwrap_or("SKILL.md");
            read(dir, skill, reference)
        }
        _ => Err("That skill function is not available.".to_owned()),
    }
}

fn read(dir: &Path, skill: &str, reference: &str) -> Result<String, String> {
    let denied = "That file is not an available reference in an installed skill.";
    if !bot_skills::valid_name(skill) || !bot_skills::list(dir).iter().any(|s| s.name == skill) {
        return Err(denied.to_owned());
    }
    let rel = Path::new(reference);
    if reference.is_empty()
        || reference.len() > 256
        || reference.contains(['\\', ':', '\0'])
        || rel.components().any(|part| match part {
            Component::Normal(part) => part.to_str().is_none_or(|s| {
                s.starts_with('.')
                    || s.to_ascii_lowercase().contains("credential")
                    || s.to_ascii_lowercase().contains("secret")
            }),
            _ => true,
        })
        || !matches!(
            rel.extension().and_then(|value| value.to_str()),
            Some("md" | "txt")
        )
    {
        return Err(denied.to_owned());
    }
    let mut current = dir.to_path_buf();
    for component in [".claude", "skills", skill] {
        current.push(component);
        if !current
            .symlink_metadata()
            .is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink())
        {
            return Err(denied.to_owned());
        }
    }
    for component in rel.components() {
        current.push(component.as_os_str());
        if !current
            .symlink_metadata()
            .is_ok_and(|meta| !meta.file_type().is_symlink())
        {
            return Err(denied.to_owned());
        }
    }
    if !current
        .symlink_metadata()
        .is_ok_and(|meta| meta.is_file() && meta.len() <= MAX_TEXT as u64)
    {
        return Err(denied.to_owned());
    }
    let mut text = String::new();
    std::fs::File::open(&current)
        .map_err(|_| denied.to_owned())?
        .take(MAX_TEXT as u64 + 1)
        .read_to_string(&mut text)
        .map_err(|_| denied.to_owned())?;
    if text.len() > MAX_TEXT {
        return Err(denied.to_owned());
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_installed_skills_and_relative_text_references_are_available() {
        let dir = tempfile::tempdir().unwrap();
        let source = tempfile::tempdir().unwrap();
        std::fs::write(
            source.path().join("SKILL.md"),
            "---\nname: sample\ndescription: Demo\n---\nThe body.",
        )
        .unwrap();
        std::fs::write(source.path().join("notes.md"), "Supporting detail").unwrap();
        bot_skills::add(dir.path(), source.path()).unwrap();
        assert!(
            call(dir.path(), LIST, &json!({}))
                .unwrap()
                .contains("sample")
        );
        assert!(
            call(dir.path(), READ, &json!({"name": "sample"}))
                .unwrap()
                .contains("The body.")
        );
        assert_eq!(
            read(dir.path(), "sample", "notes.md").unwrap(),
            "Supporting detail"
        );
        assert!(read(dir.path(), "sample", "../notes.md").is_err());
        assert!(read(dir.path(), "sample", "/etc/passwd").is_err());
        assert!(read(dir.path(), "sample", "tool.sh").is_err());
        assert!(read(dir.path(), "missing", "SKILL.md").is_err());
        #[cfg(unix)]
        {
            let link = dir.path().join(".claude/skills/sample/alias.md");
            std::os::unix::fs::symlink(source.path().join("notes.md"), link).unwrap();
            assert!(read(dir.path(), "sample", "alias.md").is_err());
        }
    }
}
