//! Bounded, project-relative PNG reads for the bot's direct-chat attachment tool.
//! The size, path and regular-file checks are independent of PNG decoding.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use crate::files::files_error::FilesError;
use crate::files::path_inside_worktree::resolve_inside;

const DENIED: &str = "O caminho precisa apontar para um PNG comum dentro do worktree, sem links ou pastas protegidas.";

/// Return the basename, never the worktree path. Multiple copies are ambiguous, not a reason
/// to select the first worktree. A bot can then supply the exact worktree folder name.
pub(super) fn read<'a>(
    roots: &[PathBuf],
    relative: &'a str,
    worktree: Option<&str>,
    max_bytes: usize,
) -> Result<(&'a str, Vec<u8>), String> {
    let name = relative
        .rsplit('/')
        .next()
        .filter(|name| name.to_ascii_lowercase().ends_with(".png"))
        .filter(|_| relative.len() <= 1024 && relative.split('/').all(safe_segment))
        .ok_or(DENIED)?;
    if worktree.is_some_and(|name| !safe_segment(name) || name.contains('/')) {
        return Err("Informe apenas o nome da pasta do worktree.".into());
    }

    let mut chosen = None;
    for root in roots {
        if worktree
            .is_some_and(|name| root.file_name().and_then(|part| part.to_str()) != Some(name))
        {
            continue;
        }
        // Reuse the Files boundary; the actual file open below also refuses links so a check
        // followed by a rename cannot turn a previously approved path into a link read.
        match resolve_inside(root, relative) {
            Ok(_) => {}
            Err(FilesError::NotFound(_)) => continue,
            Err(_) => return Err(DENIED.into()),
        }
        if chosen.is_some() {
            return Err("Esse PNG existe em mais de um worktree. Informe worktree.".into());
        }
        let file = open_file(root, Path::new(relative)).map_err(|_| DENIED)?;
        let metadata = file.metadata().map_err(|_| DENIED)?;
        if !metadata.is_file() || has_links(&file, &metadata) {
            return Err(DENIED.into());
        }
        if metadata.len() > max_bytes as u64 {
            return Err("O PNG é maior que 4 MiB.".into());
        }
        chosen = Some(file);
    }
    let file = chosen.ok_or("PNG não encontrado no worktree registrado.")?;
    let mut bytes = Vec::new();
    file.take(max_bytes as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Não foi possível ler o PNG.")?;
    if bytes.len() > max_bytes {
        return Err("O PNG é maior que 4 MiB.".into());
    }
    Ok((name, bytes))
}

fn safe_segment(part: &str) -> bool {
    let lower = part.to_ascii_lowercase();
    let stem = lower.split('.').next().unwrap_or("");
    let device = matches!(stem, "aux" | "con" | "conin$" | "conout$" | "nul" | "prn")
        || ["com", "lpt"].into_iter().any(|prefix| {
            stem.strip_prefix(prefix).is_some_and(|suffix| {
                matches!(
                    suffix,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        });
    !part.is_empty()
        && !part.starts_with('.')
        && !part.ends_with(['.', ' '])
        && !part
            .chars()
            .any(|c| c.is_control() || matches!(c, '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*'))
        && !device
        && !matches!(stem, "secret" | "secrets" | "token" | "tokens" | "keys")
        && !["credentials", "id_rsa", "id_ed25519"]
            .into_iter()
            .any(|prefix| lower.starts_with(prefix))
        && !lower
            .split('.')
            .skip(1)
            .any(|suffix| matches!(suffix, "pem" | "key" | "p12" | "pfx"))
}

#[cfg(unix)]
fn has_links(_: &File, metadata: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    metadata.nlink() != 1
}

#[cfg(windows)]
fn has_links(file: &File, _: &std::fs::Metadata) -> bool {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;

    // BY_HANDLE_FILE_INFORMATION is 13 DWORDs, with the link count in the 11th.
    // Stable std MetadataExt doesn't expose it. Inspect the open file, not its pathname.
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandle(handle: *mut c_void, info: *mut u32) -> i32;
    }
    let mut info = [0u32; 13];
    // SAFETY: the open File owns its handle for this call, and info has the size and
    // alignment of the BY_HANDLE_FILE_INFORMATION output.
    let read = unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) };
    read == 0 || info[10] != 1
}

#[cfg(not(any(unix, windows)))]
fn has_links(_: &File, _: &std::fs::Metadata) -> bool {
    true
}

#[cfg(unix)]
fn open_file(root: &Path, relative: &Path) -> io::Result<File> {
    use rustix::fs::{AtFlags, FileType, Mode, OFlags, open, openat, statat};

    let base = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW;
    let mut parent = open(root, base | OFlags::DIRECTORY, Mode::empty())?;
    let mut parts = relative.iter().peekable();
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            let meta = statat(&parent, part, AtFlags::SYMLINK_NOFOLLOW)?;
            if FileType::from_raw_mode(meta.st_mode) != FileType::RegularFile {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            return Ok(openat(&parent, part, base | OFlags::NONBLOCK, Mode::empty())?.into());
        }
        parent = openat(&parent, part, base | OFlags::DIRECTORY, Mode::empty())?;
    }
    Err(io::ErrorKind::InvalidInput.into())
}

#[cfg(windows)]
fn open_file(root: &Path, relative: &Path) -> io::Result<File> {
    use std::fs::OpenOptions;
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};

    // No FILE_SHARE_DELETE: keep each opened parent pinned while opening its child. No reparse
    // points (symlinks, junctions or other redirects) are followed by these handles.
    const SHARE_READ_WRITE: u32 = 0x0000_0003;
    const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const REPARSE_POINT: u32 = 0x0000_0400;
    let open = |path: &Path, directory| {
        let file = OpenOptions::new()
            .read(true)
            .share_mode(SHARE_READ_WRITE)
            .custom_flags(OPEN_REPARSE_POINT | if directory { BACKUP_SEMANTICS } else { 0 })
            .open(path)?;
        let meta = file.metadata()?;
        if meta.file_attributes() & REPARSE_POINT != 0
            || if directory {
                !meta.is_dir()
            } else {
                !meta.is_file()
            }
        {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        }
        Ok(file)
    };
    let mut path = root.to_path_buf();
    let mut pinned = vec![open(&path, true)?];
    let mut parts = relative.iter().peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        if parts.peek().is_none() {
            return open(&path, false);
        }
        pinned.push(open(&path, true)?);
    }
    Err(io::ErrorKind::InvalidInput.into())
}

#[cfg(not(any(unix, windows)))]
fn open_file(_: &Path, _: &Path) -> io::Result<File> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_unique_png_is_read_without_returning_its_project_path() {
        let temp = tempfile::tempdir().expect("temp");
        let root = temp.path().join("project");
        fs::create_dir_all(root.join("screenshots")).expect("mkdir");
        fs::write(root.join("screenshots/Frame.PNG"), [1, 2, 3]).expect("fixture");
        assert_eq!(
            read(&[root], "screenshots/Frame.PNG", None, 4).expect("read"),
            ("Frame.PNG", vec![1, 2, 3])
        );
    }

    #[test]
    fn a_duplicate_filename_requires_an_exact_worktree_name() {
        let temp = tempfile::tempdir().expect("temp");
        let roots = [temp.path().join("first"), temp.path().join("second")];
        for (i, root) in roots.iter().enumerate() {
            fs::create_dir(root).expect("mkdir");
            fs::write(root.join("sample.png"), [i as u8]).expect("fixture");
        }
        assert!(
            read(&roots, "sample.png", None, 4)
                .unwrap_err()
                .contains("mais de um")
        );
        assert!(read(&roots, "sample.png", Some("../second"), 4).is_err());
        assert_eq!(
            read(&roots, "sample.png", Some("second"), 4)
                .expect("specific")
                .1,
            vec![1]
        );
    }

    #[test]
    fn oversized_files_and_paths_that_could_escape_are_refused() {
        let temp = tempfile::tempdir().expect("temp");
        let roots = [temp.path().to_path_buf()];
        fs::write(temp.path().join("large.png"), [0; 9]).expect("fixture");
        assert!(
            read(&roots, "large.png", None, 8)
                .unwrap_err()
                .contains("4 MiB")
        );
        for path in [
            "../other.png",
            "c:/other.png",
            "/tmp/other.png",
            "https://example.com/other.png",
            "a\\other.png",
            ".git/other.png",
            ".env.png",
            "credentials.png",
            "id_rsa.png",
            "staff/private.pem.png",
            "other.png:child.png",
            "con.png",
            "a//b.png",
            "a/./b.png",
            "a/../b.png",
            "other.jpg",
        ] {
            assert_eq!(read(&roots, path, None, 8).unwrap_err(), DENIED, "{path}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_and_hardlinks_never_read_another_file() {
        let temp = tempfile::tempdir().expect("temp");
        let root = temp.path().join("project");
        fs::create_dir(&root).expect("mkdir");
        let outside = temp.path().join("private.png");
        fs::write(&outside, [1, 2, 3]).expect("fixture");
        fs::write(root.join(".private.png"), [1, 2, 3]).expect("hidden");
        std::os::unix::fs::symlink(outside, root.join("outside.png")).expect("link");
        std::os::unix::fs::symlink(root.join(".private.png"), root.join("inside.png"))
            .expect("link");
        fs::hard_link(root.join(".private.png"), root.join("hard.png")).expect("hardlink");
        let roots = [root];
        for path in ["outside.png", "inside.png", "hard.png"] {
            assert_eq!(read(&roots, path, None, 8).unwrap_err(), DENIED, "{path}");
        }
    }
}
