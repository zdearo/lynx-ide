//! Confines an agent upload to a regular, non-sensitive file inside the session's authenticated
//! worktree. Paths are resolved against that root only, symlinks are refused in every component
//! below it before canonicalizing, and common secret files, credential directories and
//! private-key material are refused before the page sees anything.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use sha2::{Digest, Sha256};

const MAX_UPLOAD_BYTES: u64 = 100 * 1024 * 1024;
const SECRET_SCAN_BYTES: u64 = 8192;
const READ_CHUNK_BYTES: usize = 64 * 1024;

const PRIVATE_DIRS: &[&str] = &[
    ".git",
    ".ssh",
    ".gnupg",
    ".aws",
    ".azure",
    ".kube",
    ".docker",
    ".password-store",
    ".1password",
    ".secrets",
    "keyrings",
];

const SECRET_FILES: &[&str] = &[
    ".netrc",
    ".npmrc",
    ".pypirc",
    ".git-credentials",
    ".htpasswd",
    ".pgpass",
    ".my.cnf",
    ".pg_service.conf",
    "id_rsa",
    "id_dsa",
    "id_ecdsa",
    "id_ed25519",
    "authorized_keys",
    "known_hosts",
    "auth.json",
    "token.json",
    "cookies.sqlite",
    "logins.json",
    "key4.db",
    "key3.db",
    "cert9.db",
];

const SECRET_EXTENSIONS: &[&str] = &[
    "pem", "key", "p12", "pfx", "jks", "keystore", "ppk", "kdbx", "gpg", "asc", "age",
];

#[cfg(unix)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileIdentity {
    device: u64,
    inode: u64,
}

#[cfg(unix)]
fn file_identity(metadata: &fs::Metadata) -> Option<FileIdentity> {
    use std::os::unix::fs::MetadataExt;
    Some(FileIdentity {
        device: metadata.dev(),
        inode: metadata.ino(),
    })
}

#[cfg(not(unix))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileIdentity;

#[cfg(not(unix))]
fn file_identity(_metadata: &fs::Metadata) -> Option<FileIdentity> {
    None
}

/// A file that passed the checks, and what it was at that moment.
pub struct UploadFile {
    pub path: PathBuf,
    pub name: String,
    pub relative: String,
    pub bytes: u64,
    root: PathBuf,
    relative_path: PathBuf,
    identity: Option<FileIdentity>,
    modified: Option<SystemTime>,
    digest: Vec<u8>,
}

struct ScannedFile {
    bytes: u64,
    digest: Vec<u8>,
    private_key: bool,
}

impl UploadFile {
    /// The content's hash, as hex.
    pub fn digest(&self) -> String {
        self.digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    /// Checks again, immediately before the page receives the file, that every component below
    /// the worktree root is still a plain directory or file, that the path still resolves to the
    /// same file, and that its identity, size and bytes did not change.
    pub fn revalidate(&self) -> Result<(), String> {
        let root_meta = fs::symlink_metadata(&self.root)
            .map_err(|error| format!("the worktree root is not accessible: {error}"))?;
        if root_meta.file_type().is_symlink() || !root_meta.is_dir() {
            return Err("the worktree root is not a plain directory".to_owned());
        }
        reject_symlinks(&self.root, &self.relative_path)?;
        let canonical = fs::canonicalize(self.root.join(&self.relative_path))
            .map_err(|error| format!("no such file inside the worktree: {error}"))?;
        if canonical != self.path {
            return Err("the file was replaced before it could be attached".to_owned());
        }
        let metadata = fs::symlink_metadata(&self.path)
            .map_err(|error| format!("the file is not accessible: {error}"))?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err("only a regular file can be uploaded".to_owned());
        }
        if metadata.len() > MAX_UPLOAD_BYTES {
            return Err("the file is larger than the 100 MiB upload limit".to_owned());
        }
        if file_identity(&metadata) != self.identity {
            return Err("the file was replaced before it could be attached".to_owned());
        }
        if metadata.modified().ok() != self.modified {
            return Err("the file changed before it could be attached".to_owned());
        }
        let scan = scan_file(&self.path)?;
        if scan.private_key {
            return Err("secret, credential and private-key files cannot be uploaded".to_owned());
        }
        if scan.bytes != self.bytes || scan.bytes != metadata.len() || scan.digest != self.digest {
            return Err("the file changed before it could be attached".to_owned());
        }
        Ok(())
    }
}

pub fn resolve(worktree_path: &str, input: &str) -> Result<UploadFile, String> {
    if input.is_empty() || input.len() > 4096 {
        return Err("path must be a file path of 1 to 4096 characters".to_owned());
    }
    if input.chars().any(|character| character.is_control()) {
        return Err("path must not contain control characters".to_owned());
    }
    let raw_root = Path::new(worktree_path);
    if !raw_root.is_absolute() {
        return Err("the worktree root is not absolute".to_owned());
    }
    let root = fs::canonicalize(raw_root)
        .map_err(|error| format!("the worktree root is not accessible: {error}"))?;
    let root_meta = fs::symlink_metadata(&root)
        .map_err(|error| format!("the worktree root is not accessible: {error}"))?;
    if !root_meta.is_dir() || root_meta.file_type().is_symlink() {
        return Err("the worktree root is not a plain directory".to_owned());
    }

    let given = Path::new(input);
    if given
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err("path must stay inside the worktree".to_owned());
    }
    let relative_input = if given.is_absolute() {
        if let Ok(relative) = given.strip_prefix(&root) {
            relative.to_path_buf()
        } else if let Ok(relative) = given.strip_prefix(raw_root) {
            relative.to_path_buf()
        } else {
            return Err("path must stay inside this session's worktree".to_owned());
        }
    } else {
        given.to_path_buf()
    };
    reject_symlinks(&root, &relative_input)?;

    let candidate = root.join(&relative_input);
    let canonical = fs::canonicalize(&candidate)
        .map_err(|error| format!("no such file inside the worktree: {error}"))?;
    if canonical == root || !canonical.starts_with(&root) {
        return Err("path must stay inside this session's worktree".to_owned());
    }
    let relative = canonical
        .strip_prefix(&root)
        .map_err(|_| "path must stay inside this session's worktree".to_owned())?
        .to_path_buf();
    let parts = relative_parts(&relative)?;
    let metadata = fs::symlink_metadata(&canonical)
        .map_err(|error| format!("the file is not accessible: {error}"))?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err("only a regular file can be uploaded".to_owned());
    }
    if metadata.len() > MAX_UPLOAD_BYTES {
        return Err("the file is larger than the 100 MiB upload limit".to_owned());
    }
    if looks_sensitive(&parts) {
        return Err("secret, credential and private-key files cannot be uploaded".to_owned());
    }
    let scan = scan_file(&canonical)?;
    if scan.private_key {
        return Err("secret, credential and private-key files cannot be uploaded".to_owned());
    }
    if scan.bytes != metadata.len() {
        return Err("the file changed while it was being checked".to_owned());
    }
    let name = parts
        .last()
        .cloned()
        .ok_or_else(|| "path must name a file inside the worktree".to_owned())?;
    let relative_text = parts.join("/");
    Ok(UploadFile {
        path: canonical,
        name,
        relative: relative_text,
        bytes: scan.bytes,
        root,
        relative_path: relative,
        identity: file_identity(&metadata),
        modified: metadata.modified().ok(),
        digest: scan.digest,
    })
}

fn relative_parts(relative: &Path) -> Result<Vec<String>, String> {
    let mut parts = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(name) => {
                let name = name
                    .to_str()
                    .ok_or_else(|| "the path is not plain UTF-8 text".to_owned())?;
                parts.push(name.to_owned());
            }
            Component::CurDir => {}
            _ => return Err("path must stay inside the worktree".to_owned()),
        }
    }
    if parts.is_empty() {
        return Err("path must name a file inside the worktree".to_owned());
    }
    Ok(parts)
}

fn reject_symlinks(root: &Path, relative: &Path) -> Result<(), String> {
    let mut components = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(name) => components.push(name),
            Component::CurDir => {}
            _ => return Err("path must stay inside the worktree".to_owned()),
        }
    }
    if components.is_empty() {
        return Err("path must name a file inside the worktree".to_owned());
    }
    let mut current = root.to_path_buf();
    for (index, component) in components.iter().enumerate() {
        current.push(component);
        let metadata = fs::symlink_metadata(&current)
            .map_err(|error| format!("no such file inside the worktree: {error}"))?;
        if metadata.file_type().is_symlink() {
            return Err("symbolic links cannot be uploaded".to_owned());
        }
        if index + 1 < components.len() && !metadata.is_dir() {
            return Err("the path has a parent that is not a directory".to_owned());
        }
        if index + 1 == components.len() && !metadata.is_file() {
            return Err("only a regular file can be uploaded".to_owned());
        }
    }
    Ok(())
}

fn looks_sensitive(parts: &[String]) -> bool {
    for name in parts {
        let lower = name.to_ascii_lowercase();
        if PRIVATE_DIRS.contains(&lower.as_str()) {
            return true;
        }
        if lower.starts_with(".env") {
            return true;
        }
        if SECRET_FILES.contains(&lower.as_str()) {
            return true;
        }
        if let Some((_, extension)) = lower.rsplit_once('.')
            && SECRET_EXTENSIONS.contains(&extension)
        {
            return true;
        }
        for marker in [
            "secret",
            "credential",
            "private_key",
            "private-key",
            "client_secret",
            "service-account",
            "apikey",
            "api-key",
            "access_key",
            "access-key",
        ] {
            if lower.contains(marker) {
                return true;
            }
        }
        if lower.contains("password") || lower.contains("passwd") {
            return true;
        }
    }
    false
}

fn scan_file(path: &Path) -> Result<ScannedFile, String> {
    let mut file =
        File::open(path).map_err(|error| format!("the file is not readable: {error}"))?;
    let mut hasher = Sha256::new();
    let mut sample = Vec::new();
    let mut buffer = [0_u8; READ_CHUNK_BYTES];
    let mut total = 0_u64;
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| format!("the file is not readable: {error}"))?;
        if read == 0 {
            break;
        }
        total = total
            .checked_add(read as u64)
            .ok_or_else(|| "the file is larger than the 100 MiB upload limit".to_owned())?;
        if total > MAX_UPLOAD_BYTES {
            return Err("the file is larger than the 100 MiB upload limit".to_owned());
        }
        hasher.update(&buffer[..read]);
        let remaining = (SECRET_SCAN_BYTES as usize).saturating_sub(sample.len());
        if remaining > 0 {
            sample.extend_from_slice(&buffer[..read.min(remaining)]);
        }
    }
    let private_key = sample
        .windows(b"PRIVATE KEY".len())
        .any(|window| window == b"PRIVATE KEY".as_slice());
    Ok(ScannedFile {
        bytes: total,
        digest: hasher.finalize().to_vec(),
        private_key,
    })
}
