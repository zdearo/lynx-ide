//! Open only regular, single-link files beneath a pinned directory. The home inspector uses
//! typed file roles; these handles also prevent pathname redirects while reading and saving.

use std::ffi::{OsStr, OsString};
use std::fs::{File, Metadata};
use std::io::{self, Read, Write};
use std::path::{Component, Path};

fn invalid() -> io::Error {
    io::ErrorKind::InvalidInput.into()
}

fn segment(name: &OsStr) -> io::Result<()> {
    let mut parts = Path::new(name).components();
    match (parts.next(), parts.next()) {
        (Some(Component::Normal(part)), None) if part == name => Ok(()),
        _ => Err(invalid()),
    }
}

pub(super) struct Directory {
    #[cfg(unix)]
    file: File,
    #[cfg(windows)]
    path: std::path::PathBuf,
    #[cfg(windows)]
    pins: Vec<std::sync::Arc<File>>,
}

impl Directory {
    #[cfg(unix)]
    pub(super) fn open(path: &Path) -> io::Result<Self> {
        use rustix::fs::{Mode, OFlags, open};
        Ok(Self {
            file: open(path, flags() | OFlags::DIRECTORY, Mode::empty())?.into(),
        })
    }

    #[cfg(windows)]
    pub(super) fn open(path: &Path) -> io::Result<Self> {
        let file = open_windows(path, true)?;
        Ok(Self {
            path: path.to_path_buf(),
            pins: vec![std::sync::Arc::new(file)],
        })
    }

    #[cfg(unix)]
    pub(super) fn child(&self, name: impl AsRef<OsStr>) -> io::Result<Self> {
        use rustix::fs::{Mode, OFlags, openat};
        let name = name.as_ref();
        segment(name)?;
        Ok(Self {
            file: openat(&self.file, name, flags() | OFlags::DIRECTORY, Mode::empty())?.into(),
        })
    }

    #[cfg(windows)]
    pub(super) fn child(&self, name: impl AsRef<OsStr>) -> io::Result<Self> {
        let name = name.as_ref();
        segment(name)?;
        let path = self.path.join(name);
        let mut pins = self.pins.clone();
        pins.push(std::sync::Arc::new(open_windows(&path, true)?));
        Ok(Self { path, pins })
    }

    #[cfg(unix)]
    pub(super) fn ensure_child(&self, name: &str) -> io::Result<Self> {
        use rustix::fs::{Mode, mkdirat};
        segment(name.as_ref())?;
        match mkdirat(&self.file, name, Mode::RWXU) {
            Ok(()) | Err(rustix::io::Errno::EXIST) => self.child(name),
            Err(error) => Err(error.into()),
        }
    }

    #[cfg(windows)]
    pub(super) fn ensure_child(&self, name: &str) -> io::Result<Self> {
        segment(name.as_ref())?;
        match std::fs::create_dir(self.path.join(name)) {
            Ok(()) => self.child(name),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => self.child(name),
            Err(error) => Err(error),
        }
    }

    #[cfg(unix)]
    pub(super) fn entries(&self, cap: usize) -> io::Result<Vec<OsString>> {
        use std::os::unix::ffi::OsStringExt;

        rustix::fs::Dir::read_from(&self.file)?
            .map(|entry| Ok(OsString::from_vec(entry?.file_name().to_bytes().to_vec())))
            .filter(|entry| match entry {
                Ok(name) => name != "." && name != "..",
                Err(_) => true,
            })
            .take(cap)
            .collect()
    }

    #[cfg(windows)]
    pub(super) fn entries(&self, cap: usize) -> io::Result<Vec<OsString>> {
        std::fs::read_dir(&self.path)?
            .take(cap)
            .map(|entry| Ok(entry?.file_name()))
            .collect()
    }

    #[cfg(unix)]
    fn open_text(&self, name: &str) -> io::Result<File> {
        use rustix::fs::{AtFlags, FileType, Mode, OFlags, openat, statat};
        let mode = statat(&self.file, name, AtFlags::SYMLINK_NOFOLLOW)?.st_mode;
        if FileType::from_raw_mode(mode) != FileType::RegularFile {
            return Err(invalid());
        }
        Ok(openat(&self.file, name, flags() | OFlags::NONBLOCK, Mode::empty())?.into())
    }

    #[cfg(windows)]
    fn open_text(&self, name: &str) -> io::Result<File> {
        open_windows(&self.path.join(name), false)
    }

    pub(super) fn regular_file(&self, name: &str) -> io::Result<(File, Metadata)> {
        segment(name.as_ref())?;
        let file = self.open_text(name)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() || has_links(&file, &metadata) {
            return Err(invalid());
        }
        Ok((file, metadata))
    }

    pub(super) fn read_text(&self, name: &str, cap: usize) -> io::Result<String> {
        let (file, metadata) = self.regular_file(name)?;
        if metadata.len() > cap as u64 {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        let mut text = String::new();
        file.take(cap as u64 + 1).read_to_string(&mut text)?;
        if text.len() > cap {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        Ok(text)
    }

    /// A random, exclusively-created private temp file is renamed from the very same open directory.
    pub(super) fn write_text(&self, name: &str, text: &str) -> io::Result<()> {
        self.write_atomic(name, text, false)
    }

    /// Publish a new version without replacing any version already on disk.
    pub(super) fn write_new(&self, name: &str, text: &str) -> io::Result<()> {
        self.write_atomic(name, text, true)
    }

    fn write_atomic(&self, name: &str, text: &str, exclusive: bool) -> io::Result<()> {
        segment(name.as_ref())?;
        let tmp = format!(".home-{}.tmp", uuid::Uuid::new_v4());
        let mut handle = self.create_temp(&tmp)?;
        let result = (|| {
            handle.write_all(text.as_bytes())?;
            handle.sync_all()?;
            drop(handle);
            if exclusive {
                self.publish_new(&tmp, name)
            } else {
                self.replace(&tmp, name)
            }
        })();
        if exclusive || result.is_err() {
            self.remove_temp(&tmp);
        }
        result
    }

    #[cfg(unix)]
    fn create_temp(&self, name: &str) -> io::Result<File> {
        use rustix::fs::{Mode, OFlags, openat};
        Ok(openat(
            &self.file,
            name,
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC | OFlags::NOFOLLOW,
            Mode::RUSR | Mode::WUSR,
        )?
        .into())
    }

    #[cfg(windows)]
    fn create_temp(&self, name: &str) -> io::Result<File> {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(self.path.join(name))
    }

    #[cfg(unix)]
    fn replace(&self, from: &str, to: &str) -> io::Result<()> {
        Ok(rustix::fs::renameat(&self.file, from, &self.file, to)?)
    }

    #[cfg(windows)]
    fn replace(&self, from: &str, to: &str) -> io::Result<()> {
        std::fs::rename(self.path.join(from), self.path.join(to))
    }

    // Linux: renameat2 with NOREPLACE is atomic and never shows the file with two links,
    // unlike link-then-unlink, which a concurrent regular_file (nlink == 1) would refuse.
    #[cfg(target_os = "linux")]
    fn publish_new(&self, from: &str, to: &str) -> io::Result<()> {
        use rustix::fs::{RenameFlags, renameat_with};
        match renameat_with(&self.file, from, &self.file, to, RenameFlags::NOREPLACE) {
            Ok(()) => Ok(()),
            // Old kernel or filesystem without renameat2 flags: fall back below.
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::Unsupported | io::ErrorKind::InvalidInput
                ) =>
            {
                self.link_or_rename_new(from, to)
            }
            Err(error) => Err(io::Error::from(error)),
        }
    }

    #[cfg(target_os = "linux")]
    fn link_or_rename_new(&self, from: &str, to: &str) -> io::Result<()> {
        match self.link(from, to) {
            Ok(()) => Ok(()),
            // No hard links on this filesystem (EPERM, EXDEV, ENOSYS, EOPNOTSUPP):
            // rename only when the destination is still absent (best effort, fallback only).
            Err(error) if matches!(error.raw_os_error(), Some(1 | 18 | 38 | 95)) => {
                use rustix::fs::{AtFlags, statat};
                if statat(&self.file, to, AtFlags::SYMLINK_NOFOLLOW).is_ok() {
                    return Err(io::ErrorKind::AlreadyExists.into());
                }
                self.replace(from, to)
            }
            Err(error) => Err(error),
        }
    }

    #[cfg(all(unix, not(target_os = "linux")))]
    fn publish_new(&self, from: &str, to: &str) -> io::Result<()> {
        self.link(from, to)
    }

    #[cfg(windows)]
    fn publish_new(&self, from: &str, to: &str) -> io::Result<()> {
        self.link(from, to)
    }

    #[cfg(unix)]
    fn link(&self, from: &str, to: &str) -> io::Result<()> {
        Ok(rustix::fs::linkat(
            &self.file,
            from,
            &self.file,
            to,
            rustix::fs::AtFlags::empty(),
        )?)
    }

    #[cfg(windows)]
    fn link(&self, from: &str, to: &str) -> io::Result<()> {
        std::fs::hard_link(self.path.join(from), self.path.join(to))
    }

    #[cfg(unix)]
    fn remove_temp(&self, name: &str) {
        let _ = rustix::fs::unlinkat(&self.file, name, rustix::fs::AtFlags::empty());
    }

    #[cfg(windows)]
    fn remove_temp(&self, name: &str) {
        let _ = std::fs::remove_file(self.path.join(name));
    }
}

#[cfg(unix)]
fn flags() -> rustix::fs::OFlags {
    use rustix::fs::OFlags;
    OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC
}

#[cfg(windows)]
fn open_windows(path: &Path, directory: bool) -> io::Result<File> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    // Pin each directory without delete sharing, and refuse junctions and other reparse points.
    const SHARE_READ_WRITE: u32 = 0x0000_0003;
    const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const REPARSE_POINT: u32 = 0x0000_0400;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(SHARE_READ_WRITE)
        .custom_flags(OPEN_REPARSE_POINT | if directory { BACKUP_SEMANTICS } else { 0 })
        .open(path)?;
    let metadata = file.metadata()?;
    let matches_kind = if directory {
        metadata.is_dir()
    } else {
        metadata.is_file()
    };
    if metadata.file_attributes() & REPARSE_POINT != 0 || !matches_kind {
        return Err(invalid());
    }
    Ok(file)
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
