//! The custom looks of this computer's avatars (shapes, moods and colours), one JSON file each in
//! `LYNX_HOME/avatar-<kind>s`. Any bot can wear one; a bot whose entry is gone wears its default.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use specta::Type;

use crate::bots::avatar_look;
use crate::bots::avatar_shape::{self, MAX_SHAPE};
use crate::bots::bot_folder::{self, BotError, BotFace, KeptLooks};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AvatarKind {
    Shape,
    Mood,
    Color,
}

impl AvatarKind {
    pub const ALL: [Self; 3] = [Self::Shape, Self::Mood, Self::Color];

    fn folder(self) -> &'static str {
        match self {
            Self::Shape => "avatar-shapes",
            Self::Mood => "avatar-moods",
            Self::Color => "avatar-colors",
        }
    }

    /// The definition with only the contract's fields, or why not.
    pub fn parse(self, json: &str) -> Result<Value, String> {
        if json.len() > MAX_SHAPE {
            return Err(format!("a definition is at most {MAX_SHAPE} bytes"));
        }
        let value = match self {
            Self::Shape => serde_json::to_value(avatar_shape::parse(json)?),
            Self::Mood => serde_json::to_value(avatar_look::parse_mood(json)?),
            Self::Color => serde_json::to_value(avatar_look::parse_color(json)?),
        };
        value.map_err(|error| error.to_string())
    }

    /// The face's choice for this kind and the definition it carries.
    fn slot(self, face: &mut BotFace) -> (&mut Option<String>, &mut Option<String>) {
        let kept = face.kept.get_or_insert_default();
        match self {
            Self::Shape => (&mut face.shape, &mut kept.shape),
            Self::Mood => (&mut face.mood, &mut kept.mood),
            Self::Color => (&mut face.color, &mut kept.color),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SavedLook {
    pub id: String,
    /// The definition as JSON, checked.
    pub definition: String,
}

fn id_of(value: &Value) -> String {
    value["id"].as_str().unwrap_or_default().to_owned()
}

fn file_of(home: &Path, kind: AvatarKind, id: &str) -> Result<PathBuf, BotError> {
    if !avatar_shape::is_shape_id(id) {
        return Err(BotError::InvalidLook("that is not an id".to_owned()));
    }
    Ok(home.join(kind.folder()).join(format!("{id}.json")))
}

/// A definition file, whose name is its id.
fn read(kind: AvatarKind, path: &Path) -> Result<Value, String> {
    let mut json = String::new();
    fs::File::open(path)
        .and_then(|file| file.take(MAX_SHAPE as u64 + 1).read_to_string(&mut json))
        .map_err(|error| error.to_string())?;
    let mut value = kind.parse(&json)?;
    let stem = path.file_stem().and_then(|stem| stem.to_str());
    value["id"] = stem
        .filter(|stem| avatar_shape::is_shape_id(stem))
        .ok_or("the file name is not an id")?
        .into();
    Ok(value)
}

fn saved(value: &Value) -> SavedLook {
    SavedLook {
        id: id_of(value),
        definition: value.to_string(),
    }
}

/// Every valid entry, by id. A file that is not one is left alone and logged.
pub fn list(home: &Path, kind: AvatarKind) -> Result<Vec<SavedLook>, BotError> {
    let entries = match fs::read_dir(home.join(kind.folder())) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut found = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path.extension().is_none_or(|extension| extension != "json") {
            continue;
        }
        match read(kind, &path) {
            Ok(value) => found.push(saved(&value)),
            Err(reason) => log::warn!("ignored {}: {reason}", path.display()),
        }
    }
    found.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(found)
}

/// Writes the whole file or nothing; without `replace`, never over another entry.
fn write(path: &Path, value: &Value, replace: bool) -> io::Result<()> {
    let folder = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(folder)?;
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    file.write_all(value.to_string().as_bytes())?;
    if replace {
        file.persist(path)?;
    } else {
        file.persist_noclobber(path)?;
    }
    Ok(())
}

/// Saves a definition. Its id is kept when `replace`, else numbered until it is free. The bots of
/// this computer that wear the replaced one carry the new one.
pub fn save(
    home: &Path,
    kind: AvatarKind,
    json: &str,
    replace: bool,
) -> Result<SavedLook, BotError> {
    let mut value = kind.parse(json).map_err(BotError::InvalidLook)?;
    let base = id_of(&value);
    for number in 1..1000 {
        if number > 1 {
            let suffix = format!("-{number}");
            let stem = base[..base.len().min(40 - suffix.len())].trim_end_matches('-');
            value["id"] = format!("{stem}{suffix}").into();
        }
        match write(&file_of(home, kind, &id_of(&value))?, &value, replace) {
            Ok(()) => {
                if replace {
                    let named = format!("custom:{}", id_of(&value));
                    bot_folder::edit_faces(&home.join("bots"), |face| {
                        let (choice, kept) = kind.slot(face);
                        let wears = choice.as_deref() == Some(named.as_str());
                        if wears {
                            *kept = Some(value.to_string());
                        }
                        wears
                    })?;
                }
                return Ok(saved(&value));
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
    }
    Err(BotError::InvalidLook(
        "too many entries with that id".to_owned(),
    ))
}

/// Removes an entry; the bots of this computer that wore it go back to their default.
pub fn delete(home: &Path, kind: AvatarKind, id: &str) -> Result<(), BotError> {
    fs::remove_file(file_of(home, kind, id)?)?;
    let named = format!("custom:{id}");
    bot_folder::edit_faces(&home.join("bots"), |face| {
        let (choice, kept) = kind.slot(face);
        let wears = choice.as_deref() == Some(named.as_str());
        if wears {
            (*choice, *kept) = (None, None);
        }
        if face.kept == Some(KeptLooks::default()) {
            face.kept = None;
        }
        wears
    })
}

/// Only what parses is carried.
pub(crate) fn checked(kept: KeptLooks) -> Option<KeptLooks> {
    let check = |kind: AvatarKind, json: Option<String>| {
        json.and_then(|json| kind.parse(&json).ok())
            .map(|value| value.to_string())
    };
    let checked = KeptLooks {
        shape: check(AvatarKind::Shape, kept.shape),
        color: check(AvatarKind::Color, kept.color),
        mood: check(AvatarKind::Mood, kept.mood),
    };
    (checked != KeptLooks::default()).then_some(checked)
}

/// Puts into a face the definitions it names, for a bot that goes to a host or another computer.
/// What this computer does not have keeps what the face already carried.
// shortcut: an entry here with the id a moved bot carries wins over the carried one.
pub fn carry(home: &Path, face: &mut BotFace) {
    for kind in AvatarKind::ALL {
        let (choice, kept) = kind.slot(face);
        let id = choice
            .as_deref()
            .and_then(|choice| choice.strip_prefix("custom:"));
        *kept = id.and_then(|id| {
            file_of(home, kind, id)
                .ok()
                .and_then(|path| read(kind, &path).ok())
                .map(|value| value.to_string())
                .or_else(|| {
                    kept.take()
                        .filter(|json| kind.parse(json).is_ok_and(|value| id_of(&value) == id))
                })
        });
    }
    if face.kept == Some(KeptLooks::default()) {
        face.kept = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots::avatar_shape::BOX;

    const SHAPE: AvatarKind = AvatarKind::Shape;

    #[test]
    fn entries_are_saved_apart_replaced_and_deleted_and_broken_files_are_ignored() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        assert!(list(home, SHAPE).unwrap().is_empty());
        assert_eq!(save(home, SHAPE, BOX, false).unwrap().id, "box");
        assert_eq!(save(home, SHAPE, BOX, false).unwrap().id, "box-2");
        assert_eq!(save(home, SHAPE, BOX, true).unwrap().id, "box");
        fs::write(home.join("avatar-shapes/broken.json"), "<svg/>").unwrap();
        assert!(delete(home, SHAPE, "../box").is_err());
        delete(home, SHAPE, "box-2").unwrap();
        let left = list(home, SHAPE).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].id, "box");
    }

    #[test]
    fn a_face_carries_what_it_names_and_loses_it_when_the_entry_is_deleted() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        save(home, SHAPE, BOX, false).unwrap();
        let mut face = BotFace {
            shape: Some("custom:box".to_owned()),
            mood: Some("happy".to_owned()),
            ..BotFace::default()
        };
        carry(home, &mut face);
        assert!(
            face.kept
                .as_ref()
                .unwrap()
                .shape
                .as_ref()
                .unwrap()
                .contains("Box")
        );
        // Elsewhere, without the library, it keeps what it brought.
        let other = tempfile::tempdir().unwrap();
        let brought = face.clone();
        carry(other.path(), &mut face);
        assert_eq!(face, brought);

        let bots = home.join("bots");
        let bot = bot_folder::create(
            &bots,
            bot_folder::NewBot {
                name: "Ada".to_owned(),
                color: "sky".to_owned(),
                face: Some(face),
                provider: "claude".to_owned(),
                model: None,
                team: None,
                instructions: "x".to_owned(),
            },
        )
        .unwrap();
        save(home, SHAPE, &BOX.replace("Box", "Crate"), true).unwrap();
        let worn = bot_folder::list(&bots).unwrap()[0].face.clone().unwrap();
        assert!(
            worn.kept.unwrap().shape.unwrap().contains("Crate"),
            "{}",
            bot.id
        );
        delete(home, SHAPE, "box").unwrap();
        let left = bot_folder::list(&bots).unwrap()[0].face.clone().unwrap();
        assert_eq!(
            (left.shape, left.kept, left.mood.as_deref()),
            (None, None, Some("happy"))
        );
    }
}
