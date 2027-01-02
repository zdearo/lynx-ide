//! A thread's browser pause on disk, beside the thread's turns: one file, `browser-pause.json`, in the
//! thread's folder. The turns file is not read or written here. A file that does not read is never
//! overwritten: the caller hears of it first.

// The pause store is wired into the bots' browser route.
#![cfg_attr(not(test), allow(dead_code))]

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use super::bot_browser_pause::{Checkpoint, Origin, PauseError};
use super::bot_folder::folder_of;
use super::bot_thread;
use crate::private_file;

const PAUSE_FILE: &str = "browser-pause.json";

/// The pause of an origin's thread, if there is one on disk.
pub fn read(bots_dir: &Path, origin: &Origin) -> Result<Option<Checkpoint>, PauseError> {
    let path = file_of(bots_dir, origin)?;
    match fs::read_to_string(&path) {
        Ok(text) => {
            let checkpoint: Checkpoint =
                serde_json::from_str(&text).map_err(|_| PauseError::Corrupt)?;
            // A file that names another thread is not this thread's pause.
            if checkpoint.origin != *origin {
                return Err(PauseError::Corrupt);
            }
            Ok(Some(checkpoint))
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err(PauseError::Io),
    }
}

/// Writes the pause of its thread. Callers read the file first, so one that does not read is never replaced.
pub fn write(bots_dir: &Path, checkpoint: &Checkpoint) -> Result<(), PauseError> {
    let path = file_of(bots_dir, &checkpoint.origin)?;
    let text = serde_json::to_string_pretty(checkpoint).map_err(|_| PauseError::Io)?;
    private_file::write(&path, text.as_bytes()).map_err(|_| PauseError::Io)
}

/// Removes the pause of an origin's thread, if there is one.
pub fn remove(bots_dir: &Path, origin: &Origin) -> Result<(), PauseError> {
    match fs::remove_file(file_of(bots_dir, origin)?) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(_) => Err(PauseError::Io),
    }
}

/// The folder of an origin's thread. The bot and the thread must both exist as folders the bots keep, so an
/// id can never reach another folder.
pub fn thread_dir(bots_dir: &Path, origin: &Origin) -> Result<PathBuf, PauseError> {
    // A host's bot has no folder here: what this computer keeps of its browser work sits apart.
    if origin.bot.contains('@') {
        let dir = bots_dir
            .with_file_name("host-browser")
            .join(&origin.bot)
            .join(&origin.thread);
        std::fs::create_dir_all(&dir).map_err(|_| PauseError::Io)?;
        return Ok(dir);
    }
    let bot_dir = folder_of(bots_dir, &origin.bot).map_err(|_| PauseError::UnknownBot)?;
    bot_thread::dir(&bot_dir, &origin.thread).map_err(|_| PauseError::UnknownThread)
}

fn file_of(bots_dir: &Path, origin: &Origin) -> Result<PathBuf, PauseError> {
    Ok(thread_dir(bots_dir, origin)?.join(PAUSE_FILE))
}

#[cfg(test)]
mod tests {
    use super::super::bot_browser_pause::{Checkpoint, Origin, PauseError, pause};
    use super::super::bot_folder::BotFolder;
    use super::super::bot_thread;
    use super::*;
    use crate::unix_secs::UnixSecs;

    fn bots(dir: &tempfile::TempDir) -> PathBuf {
        let bots = dir.path().join("bots");
        BotFolder::open(&bots, "ada").expect("the bot exists");
        bots
    }

    fn thread_of(bots: &Path) -> String {
        let bot_dir = bots.join("ada");
        bot_thread::create(&bot_dir).expect("a thread").id
    }

    fn pause_in(thread: &str) -> Checkpoint {
        let origin = Origin::new("ada", thread).unwrap();
        pause(
            origin,
            "pause-1",
            7,
            "run-1",
            "example.com",
            UnixSecs::new(10),
        )
        .unwrap()
    }

    #[test]
    fn a_pause_is_kept_in_its_thread_and_reads_back_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let bots = bots(&dir);
        let thread = thread_of(&bots);
        let checkpoint = pause_in(&thread);

        assert_eq!(
            read(&bots, &checkpoint.origin),
            Ok(None),
            "nothing is paused yet"
        );
        write(&bots, &checkpoint).unwrap();
        assert_eq!(
            read(&bots, &checkpoint.origin),
            Ok(Some(checkpoint.clone()))
        );

        let file = bots.join("ada/threads").join(&thread).join(PAUSE_FILE);
        assert!(file.is_file(), "the pause sits beside the thread's turns");
        assert!(
            !bots
                .join("ada/threads")
                .join(&thread)
                .join("turns.json")
                .exists()
        );
    }

    #[test]
    fn a_pause_file_that_does_not_read_is_left_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let bots = bots(&dir);
        let thread = thread_of(&bots);
        let origin = Origin::new("ada", &thread).unwrap();
        let file = bots.join("ada/threads").join(&thread).join(PAUSE_FILE);
        fs::write(&file, "{ not a pause").unwrap();

        assert_eq!(read(&bots, &origin), Err(PauseError::Corrupt));
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "{ not a pause",
            "never overwritten"
        );
    }

    #[test]
    fn a_file_naming_another_thread_is_not_this_threads_pause() {
        let dir = tempfile::tempdir().unwrap();
        let bots = bots(&dir);
        let thread = thread_of(&bots);
        let other = thread_of(&bots);
        let elsewhere = pause_in(&other);
        let file = bots.join("ada/threads").join(&thread).join(PAUSE_FILE);
        fs::write(&file, serde_json::to_string(&elsewhere).unwrap()).unwrap();

        let origin = Origin::new("ada", &thread).unwrap();
        assert_eq!(read(&bots, &origin), Err(PauseError::Corrupt));
    }

    #[test]
    fn a_bot_or_thread_that_is_not_there_is_refused_before_any_file_is_touched() {
        let dir = tempfile::tempdir().unwrap();
        let bots = bots(&dir);
        let thread = thread_of(&bots);
        let unknown_bot = Origin::new("grace", &thread).unwrap();
        assert_eq!(read(&bots, &unknown_bot), Err(PauseError::UnknownBot));
        let unknown_thread = Origin::new("ada", "0123456789abcdef0123456789abcdef").unwrap();
        assert_eq!(read(&bots, &unknown_thread), Err(PauseError::UnknownThread));
    }

    #[test]
    fn removing_a_pause_that_is_not_there_is_not_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let bots = bots(&dir);
        let thread = thread_of(&bots);
        let origin = Origin::new("ada", &thread).unwrap();
        assert_eq!(remove(&bots, &origin), Ok(()));
        write(&bots, &pause_in(&thread)).unwrap();
        assert_eq!(remove(&bots, &origin), Ok(()));
        assert_eq!(read(&bots, &origin), Ok(None));
    }
}
