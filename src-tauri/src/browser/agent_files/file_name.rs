//! Both sides of a file transfer keep the same simple-name rule, so a name that the app accepts
//! is never refused or reinterpreted by the host that actually writes the file.

use std::path::{Component, Path};

pub(super) fn valid_file_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > 128 {
        return Err("fileName must be a simple name of 1 to 128 characters".to_owned());
    }
    if name == "." || name == ".." || name.starts_with('.') {
        return Err("fileName must be a simple name, not a hidden or relative path".to_owned());
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return Err("fileName must not end with a dot or a space".to_owned());
    }
    if name.chars().any(|character| {
        character.is_control()
            || matches!(
                character,
                '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
            )
    }) {
        return Err("fileName must be a simple file name without path separators".to_owned());
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit()
            && stem.as_bytes()[3] != b'0');
    if reserved {
        return Err("fileName is reserved by the operating system".to_owned());
    }
    let path = Path::new(name);
    let components: Vec<_> = path.components().collect();
    if components.len() != 1 || !matches!(components[0], Component::Normal(_)) {
        return Err("fileName must be a simple file name".to_owned());
    }
    Ok(())
}
