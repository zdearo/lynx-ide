//! `<app> config …`: Lynx settings an outside agent may edit, from any terminal and with Lynx
//! closed. Each area validates what it is given; none of them reads or writes a secret.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::bots::bot_folder::BotError;
use lynx_core::bots::avatar_library::{self, AvatarKind};
use lynx_core::bots::avatar_shape::MAX_SHAPE;

const USAGE: &str = "Usage: lynx-ide config list\n       lynx-ide config <area> list|save|delete\n\
                     `config list` describes every area and the format it accepts.";

/// One editable area of the settings.
struct Area {
    name: &'static str,
    describe: fn() -> Value,
    kind: AvatarKind,
}

const AREAS: &[Area] = &[
    Area {
        name: "avatar-shapes",
        describe: describe_shapes,
        kind: AvatarKind::Shape,
    },
    Area {
        name: "avatar-moods",
        describe: describe_moods,
        kind: AvatarKind::Mood,
    },
    Area {
        name: "avatar-colors",
        describe: describe_colors,
        kind: AvatarKind::Color,
    },
];

enum Failure {
    /// The command line is wrong: the usage is shown.
    Usage(String),
    Refused(String),
}

impl From<BotError> for Failure {
    fn from(error: BotError) -> Self {
        Self::Refused(error.to_string())
    }
}

pub fn run_if_requested(
    arguments: &[String],
    home: impl FnOnce() -> Option<PathBuf>,
) -> Option<i32> {
    (arguments.get(1).map(String::as_str) == Some("config")).then(|| {
        run(
            &arguments[2..],
            home,
            &mut io::stdin().lock(),
            &mut io::stdout().lock(),
            &mut io::stderr().lock(),
        )
    })
}

fn run(
    args: &[String],
    home: impl FnOnce() -> Option<PathBuf>,
    input: &mut dyn Read,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    if args.is_empty()
        || matches!(args, [flag] if matches!(flag.as_str(), "help" | "--help" | "-h"))
    {
        let _ = writeln!(out, "{USAGE}");
        return 0;
    }
    let result = match args {
        [verb] if verb == "list" => Ok(json!(
            AREAS
                .iter()
                .map(|area| (area.describe)())
                .collect::<Vec<_>>()
        )),
        [name, rest @ ..] => match AREAS.iter().find(|area| area.name == name) {
            Some(area) => home()
                .ok_or_else(|| {
                    Failure::Refused(
                        "Could not find the Lynx home folder. Set LYNX_HOME and try again."
                            .to_owned(),
                    )
                })
                .and_then(|home| run_area(area, &home, rest, input)),
            None => Err(Failure::Usage(format!("Unknown area: {name}"))),
        },
        [] => unreachable!("handled above"),
    };
    match result {
        Ok(value) => i32::from(writeln!(out, "{value}").is_err()),
        Err(Failure::Usage(reason)) => {
            let _ = writeln!(err, "{reason}\n{USAGE}");
            2
        }
        Err(Failure::Refused(reason)) => {
            let _ = writeln!(err, "{reason}");
            1
        }
    }
}

fn describe_shapes() -> Value {
    json!({
        "area": "avatar-shapes",
        "about": "Avatar shapes any Lynx bot can wear. The person picks one in the bot's Appearance.",
        "commands": {
            "list": "config avatar-shapes list",
            "save": "config avatar-shapes save FILE|- [--replace] (--replace writes over the shape with the same id; otherwise the id is numbered until free)",
            "delete": "config avatar-shapes delete ID"
        },
        "format": {
            "version": "1",
            "id": "lowercase slug, 1-40 of a-z 0-9 -",
            "name": "1-40 printable characters without < or >",
            "body": { "path": "one SVG path in a 0 0 100 100 box, commands M L H V C S Q T A Z only, nonzero fill (holes wind the other way); keep within 8..92, at least 40x14 and 600 units² of fill; at most 6000 characters" },
            "eyes": { "x": "center of the pair", "y": "center of the pair", "spacing": "center to center, 7 × scale to 40", "scale": "0.6 to 1.8; at 1 each eye is 4 × 11 and must sit inside the body with 1.2 to spare" },
            "rules": format!("no other fields, at most {MAX_SHAPE} bytes; geometry only, no colors, markup or animation")
        },
        "example": { "version": 1, "id": "mug", "name": "Mug", "body": { "path": "M22 20H62C67 20 70 23 70 28V72C70 80 64 86 56 86H28C20 86 14 80 14 72V28C14 23 17 20 22 20ZM68 36C80 34 87 42 87 53C87 64 80 72 68 70ZM69 45L69 61C75.5 62 79 58.5 79 53C79 47.5 76 44 69 45Z" }, "eyes": { "x": 42, "y": 49, "spacing": 16, "scale": 1.15 } }
    })
}

fn commands(area: &str) -> Value {
    json!({
        "list": format!("config {area} list"),
        "save": format!("config {area} save FILE|- [--replace] (--replace writes over the entry with the same id; otherwise the id is numbered until free)"),
        "delete": format!("config {area} delete ID")
    })
}

fn describe_moods() -> Value {
    json!({
        "area": "avatar-moods",
        "about": "Moods of a Lynx bot's avatar: eyes and posture held under whatever it is doing.",
        "commands": commands("avatar-moods"),
        "format": {
            "version": "1", "id": "lowercase slug, 1-40 of a-z 0-9 -", "name": "1-40 printable characters without < or >",
            "arc": "0..1, happy arcs", "slit": "0..1, flat slits", "openLeft": "0..1", "openRight": "0..1",
            "gazeX": "-1..1", "gazeY": "-1..1", "tilt": "-20..20 degrees", "turn": "-0.6..0.6 radians",
            "lift": "-6..6, negative is higher", "flat": "-0.2..0.3, squashed when positive",
            "rules": "every field is required, no others"
        },
        "example": { "version": 1, "id": "sleepy", "name": "Sleepy", "arc": 0, "slit": 0, "openLeft": 0.3, "openRight": 0.3, "gazeX": 0, "gazeY": 0.4, "tilt": 6, "turn": 0, "lift": 0, "flat": 0.05 }
    })
}

fn describe_colors() -> Value {
    json!({
        "area": "avatar-colors",
        "about": "Named body colors any Lynx bot can wear.",
        "commands": commands("avatar-colors"),
        "format": { "version": "1", "id": "lowercase slug, 1-40 of a-z 0-9 -", "name": "1-40 printable characters without < or >", "hex": "#rrggbb" },
        "example": { "version": 1, "id": "lime", "name": "Lime", "hex": "#8fbf2f" }
    })
}

fn run_area(
    area: &Area,
    home: &Path,
    args: &[String],
    input: &mut dyn Read,
) -> Result<Value, Failure> {
    let definition = |json: &str| serde_json::from_str::<Value>(json).ok();
    match args {
        [verb] if verb == "list" => Ok(json!(
            avatar_library::list(home, area.kind)?
                .iter()
                .filter_map(|saved| definition(&saved.definition))
                .collect::<Vec<_>>()
        )),
        [verb, source, flags @ ..] if verb == "save" => {
            let replace = match flags {
                [] => false,
                [flag] if flag == "--replace" => true,
                _ => return Err(Failure::Usage("Unknown option.".to_owned())),
            };
            let json = match source.as_str() {
                "-" => read_shape(input)?,
                path => read_shape(&mut File::open(path).map_err(|error| {
                    Failure::Refused(format!("Could not open the definition: {error}"))
                })?)?,
            };
            let saved = avatar_library::save(home, area.kind, &json, replace)?;
            Ok(json!(definition(&saved.definition)))
        }
        [verb, id] if verb == "delete" => {
            avatar_library::delete(home, area.kind, id)?;
            Ok(json!({ "deleted": id }))
        }
        _ => Err(Failure::Usage(format!("Unknown {} command.", area.name))),
    }
}

fn read_shape(input: &mut dyn Read) -> Result<String, Failure> {
    let mut json = String::new();
    input
        .take(MAX_SHAPE as u64 + 1)
        .read_to_string(&mut json)
        .map_err(|error| Failure::Refused(format!("Could not read the definition: {error}")))?;
    Ok(json)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(home: &Path, args: &[&str], input: &str) -> (i32, String) {
        let args = args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run(
            &args,
            || Some(home.to_path_buf()),
            &mut input.as_bytes(),
            &mut out,
            &mut err,
        );
        (
            code,
            String::from_utf8_lossy(&[out, err].concat()).into_owned(),
        )
    }

    #[test]
    fn a_shape_is_saved_listed_and_deleted_and_the_documented_example_is_valid() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let areas = call(home, &["list"], "");
        assert!(areas.1.contains("avatar-shapes"));
        let example = describe_shapes()["example"].to_string();
        assert_eq!(call(home, &["avatar-shapes", "save", "-"], &example).0, 0);
        assert!(call(home, &["avatar-shapes", "list"], "").1.contains("Mug"));
        let refused = call(home, &["avatar-shapes", "save", "-"], "<svg/>");
        assert_eq!(refused.0, 1);
        assert_eq!(call(home, &["avatar-shapes", "delete", "mug"], "").0, 0);
        assert_eq!(call(home, &["avatar-shapes", "list"], "").1.trim(), "[]");
        for (area, describe) in [
            ("avatar-moods", describe_moods()),
            ("avatar-colors", describe_colors()),
        ] {
            let example = describe["example"].to_string();
            assert_eq!(call(home, &[area, "save", "-"], &example).0, 0, "{area}");
            assert_eq!(call(home, &[area, "save", "-"], "{}").0, 1, "{area}");
        }
        assert_eq!(call(home, &["secrets", "list"], "").0, 2);
    }
}
