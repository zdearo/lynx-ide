use std::path::PathBuf;

/// `fs::canonicalize` on Windows returns `\\?\C:\...`, which git and the dialogs never print.
pub fn without_verbatim_prefix(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC\\") => PathBuf::from(rest),
        _ => path,
    }
}
