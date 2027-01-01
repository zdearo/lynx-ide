//! File transfers of a page on a host: the files are the host's, checked and written there.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, TryRecvError};
use std::time::Duration;

use lynx_browser_protocol::remote::{ClientMessage, DaemonMessage};

use super::super::super::page_owner::PageOwner;
use super::super::super::remote_link::{DOWNLOAD_ANSWER, RemoteLink};
use super::download_folder::{Arrival, Downloaded, PreparedDownload, owner_key};

/// Where the host lets this owner's download go.
pub(super) fn prepare(
    host: &Arc<RemoteLink>,
    owner: &PageOwner,
    file_name: &str,
) -> Result<PreparedDownload, String> {
    if owner.is_personal() {
        return Err("personal pages are private; agents cannot download from them".to_owned());
    }
    let answer = host.request(
        |request| ClientMessage::PrepareDownload {
            request,
            owner: owner_key(owner),
            file_name: file_name.to_owned(),
        },
        Duration::ZERO,
    )?;
    let DaemonMessage::DownloadPlace { place, .. } = answer else {
        return Err("the host answered something else".to_owned());
    };
    let place = place?;
    Ok(PreparedDownload {
        token: place.token,
        directory: PathBuf::from(place.directory),
        final_path: PathBuf::from(place.path),
        // The host's own files: nothing of them is on this computer.
        result_path: PathBuf::new(),
        temp_path: PathBuf::new(),
    })
}

/// Asks the host to say when the download is done.
pub(super) fn watch(host: &Arc<RemoteLink>, prepared: &PreparedDownload) -> Arrival {
    let (sender, answer) = mpsc::channel();
    let host = Arc::clone(host);
    let token = prepared.token.clone();
    let path = prepared.final_path.clone();
    std::thread::spawn(move || {
        let answer = host
            .request(
                |request| ClientMessage::AwaitDownload { request, token },
                DOWNLOAD_ANSWER,
            )
            .and_then(|message| match message {
                DaemonMessage::DownloadResult { bytes, .. } => bytes,
                _ => Err("the host answered something else".to_owned()),
            })
            .map(|bytes| Downloaded { path, bytes });
        let _ = sender.send(answer);
    });
    Box::new(move || match answer.try_recv() {
        Ok(result) => Some(result),
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => Some(Err("the host did not answer".to_owned())),
    })
}
