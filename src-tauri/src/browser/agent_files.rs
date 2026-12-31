//! File transfer tools: upload a regular file from the authenticated worktree into a file input,
//! and download a link or button's file under an explicit, per-call authorization into a confined
//! folder. Both are off unless the person enables them in Settings > Browser and the browser is at
//! least in full access mode.

use std::time::{Duration, Instant};

use lynx_browser_protocol::message::PageCommand;
use lynx_browser_protocol::remote::{ClientMessage, DaemonMessage};
use serde_json::Value;

#[path = "agent_files/download_folder.rs"]
mod download_folder;
#[path = "agent_files/remote_transfer.rs"]
mod remote_transfer;
use lynx_browser_protocol::upload_guard;

use super::*;
use download_folder::{PreparedDownload, WaitInterrupt, WaitOutcome, WaitResult};

const FILE_INPUT_ORIGIN: &str = "function() { if (!(this instanceof HTMLInputElement) || this.type !== 'file') return null; const doc = this.ownerDocument; if (!doc) return null; let url = ''; let origin = ''; try { if (doc.location) { url = doc.location.href || ''; origin = doc.location.origin || ''; } } catch (error) { url = ''; origin = ''; } return { url: url, origin: origin }; }";

/// A checked file, on whichever machine the page is.
struct Upload {
    path: String,
    name: String,
    relative: String,
    bytes: u64,
    digest: String,
    local: Option<upload_guard::UploadFile>,
}

impl PageCall {
    /// Runs one of the file transfer tools. The router only sends it `browser_upload` and
    /// `browser_download`.
    pub(super) fn run_file(
        &self,
        tool: Tool,
        arguments: &Value,
        caller: &Caller,
    ) -> Result<ToolOutput, ToolFailure> {
        match tool {
            Tool::Upload => self.upload(arguments, caller),
            Tool::Download => self.download(arguments, caller),
            other => Err(ToolFailure::UnknownTool(other.name().to_owned())),
        }
    }

    fn upload(&self, arguments: &Value, caller: &Caller) -> Result<ToolOutput, ToolFailure> {
        self.require_full_access()?;
        if !self.policy.upload_allowed() {
            return Err(Refusal::UploadNotAllowed.into());
        }
        self.require_allowed_page()?;
        if self.service.hides_values(self.page) {
            return Err(Refusal::TypedByPerson.into());
        }
        let reference = text_argument(arguments, "ref")?;
        let path = text_argument(arguments, "path")?;
        let owner = self
            .service
            .owner_of(self.page)
            .ok_or(BrowserError::NotRunning)?;
        let worktree = match &owner {
            PageOwner::Workspace { worktree_path } if !worktree_path.trim().is_empty() => {
                worktree_path.clone()
            }
            PageOwner::Workspace { .. } => {
                return Err(ToolFailure::Failed(
                    "the page's worktree is not available".to_owned(),
                ));
            }
            PageOwner::Bot { .. } => {
                return Err(ToolFailure::Failed(
                    "uploads need an authenticated worktree root; this bot page has none"
                        .to_owned(),
                ));
            }
            PageOwner::Personal => {
                return Err(ToolFailure::Failed(
                    "personal pages are private; agents cannot upload files to them".to_owned(),
                ));
            }
        };
        let file = self.upload_file(&owner, &worktree, &path)?;
        let node = self.node_of(&reference)?;
        self.require_file_input_frame(&reference, node)?;
        if let Ok((x, y)) = self.centre_of(node) {
            self.glide_to(x, y);
            self.service.agent_cursor(self.page, CursorShape::Arrow);
        }
        self.revalidate_transfer(caller, &owner, true, true)?;
        self.require_file_input_frame(&reference, node)?;
        self.revalidate_upload(&owner, &worktree, &path, &file)?;
        self.require_file_input_frame(&reference, node)?;
        self.revalidate_transfer(caller, &owner, true, true)?;
        self.cdp(
            "DOM.setFileInputFiles",
            json!({ "files": [file.path], "backendNodeId": node }),
        )
        .map_err(|error| {
            ToolFailure::Failed(format!("the page did not accept the file: {error}"))
        })?;
        Ok(ToolOutput::text(format!(
            "Attached \"{}\" ({}, {} bytes) to {reference}.",
            file.name, file.relative, file.bytes
        )))
    }

    /// Checks the file where the page is: on this computer, or on its host.
    fn upload_file(
        &self,
        owner: &PageOwner,
        worktree: &str,
        path: &str,
    ) -> Result<Upload, ToolFailure> {
        if let Some((host, root)) = self.service.host_of(owner)? {
            let answer = host
                .request(
                    |request| ClientMessage::CheckUpload {
                        request,
                        worktree: root,
                        path: path.to_owned(),
                    },
                    Duration::ZERO,
                )
                .map_err(ToolFailure::Failed)?;
            let DaemonMessage::Upload { file, .. } = answer else {
                return Err(ToolFailure::Failed(
                    "the host answered something else".into(),
                ));
            };
            let file = file.map_err(ToolFailure::Failed)?;
            return Ok(Upload {
                path: file.path,
                name: file.name,
                relative: file.relative,
                bytes: file.bytes,
                digest: file.digest,
                local: None,
            });
        }
        self.service
            .workspace_root_of(owner)
            .map_err(|error| ToolFailure::Failed(error.to_string()))?;
        let file = upload_guard::resolve(worktree, path).map_err(ToolFailure::Failed)?;
        let Some(text) = file.path.to_str() else {
            return Err(ToolFailure::Failed(
                "the file path is not valid text".to_owned(),
            ));
        };
        Ok(Upload {
            path: text.to_owned(),
            name: file.name.clone(),
            relative: file.relative.clone(),
            bytes: file.bytes,
            digest: file.digest(),
            local: Some(file),
        })
    }

    /// The file is still the one that was checked.
    fn revalidate_upload(
        &self,
        owner: &PageOwner,
        worktree: &str,
        path: &str,
        file: &Upload,
    ) -> Result<(), ToolFailure> {
        match &file.local {
            Some(local) => local.revalidate().map_err(ToolFailure::Failed),
            None => {
                let again = self.upload_file(owner, worktree, path)?;
                if again.path != file.path || again.digest != file.digest {
                    return Err(ToolFailure::Failed(
                        "the file changed before it could be attached".to_owned(),
                    ));
                }
                Ok(())
            }
        }
    }

    fn download(&self, arguments: &Value, caller: &Caller) -> Result<ToolOutput, ToolFailure> {
        self.require_full_access()?;
        if !self.policy.download_allowed() {
            return Err(Refusal::DownloadNotAllowed.into());
        }
        self.require_allowed_page()?;
        if self.service.hides_values(self.page) {
            return Err(Refusal::TypedByPerson.into());
        }
        let reference = text_argument(arguments, "ref")?;
        let file_name = text_argument(arguments, "fileName")?;
        let node = self.node_of(&reference)?;
        let (x, y) = self.centre_of(node)?;
        let owner = self
            .service
            .owner_of(self.page)
            .ok_or(BrowserError::NotRunning)?;
        let remote = self.service.remote_page(self.page);
        let prepared = match &remote {
            Some(host) => remote_transfer::prepare(host, &owner, &file_name),
            None => download_folder::prepare(self.service.lynx_home(), &owner, &file_name, caller),
        }
        .map_err(ToolFailure::Failed)?;
        let Some(directory_text) = prepared.directory.to_str() else {
            download_folder::cleanup(&prepared);
            return Err(ToolFailure::Failed(
                "the downloads folder path is not valid text".to_owned(),
            ));
        };
        let directory = directory_text.to_owned();
        self.glide_to(x, y);
        self.service.agent_cursor(self.page, CursorShape::Arrow);
        if let Err(error) = self
            .service
            .send(self.page, PageCommand::Focus { focused: true })
        {
            download_folder::cleanup(&prepared);
            return Err(error.into());
        }
        self.revalidate_transfer(caller, &owner, false, true)?;
        let send_arm = self.service.send(
            self.page,
            PageCommand::ArmDownload {
                token: prepared.token.clone(),
                file_name: file_name.clone(),
                directory,
                allowed_sites: self.policy.allowed_sites(),
                max_bytes: download_folder::MAX_DOWNLOAD_BYTES,
                timeout_ms: download_folder::HOST_TIMEOUT_MS,
            },
        );
        if let Err(error) = send_arm {
            download_folder::cleanup(&prepared);
            return Err(error.into());
        }
        if let Err(block) = self.transfer_block(caller, &owner, false, true) {
            self.abort_download(&prepared);
            return Err(self.block_failure(block, false));
        }
        let clicked = self.trigger_download_click(x, y);
        if let Err(failure) = clicked {
            self.abort_download(&prepared);
            return Err(failure);
        }
        if let Err(failure) = self.leave_forbidden_site() {
            self.abort_download(&prepared);
            return Err(failure);
        }
        let mut last_access_check: Option<Instant> = None;
        let mut arrived = remote
            .as_ref()
            .map(|host| remote_transfer::watch(host, &prepared));
        let outcome = download_folder::wait_until(&prepared, arrived.as_mut(), || {
            let check_access =
                last_access_check.is_none_or(|at| at.elapsed() >= Duration::from_millis(150));
            if check_access {
                last_access_check = Some(Instant::now());
            }
            self.transfer_block(caller, &owner, false, check_access)
        });
        match outcome {
            WaitResult::Outcome(WaitOutcome::Done(result)) => {
                download_folder::cleanup(&prepared);
                match result {
                    Ok(downloaded) => {
                        if let Err(block) = self.transfer_block(caller, &owner, false, true) {
                            // A host keeps its file in the account's private folder.
                            if remote.is_none() {
                                let _ = std::fs::remove_file(&downloaded.path);
                            }
                            return Err(self.block_failure(block, false));
                        }
                        Ok(ToolOutput::text(format!(
                            "Downloaded \"{file_name}\" to {} ({} bytes).",
                            downloaded.path.display(),
                            downloaded.bytes
                        )))
                    }
                    Err(message) => Err(ToolFailure::Failed(message)),
                }
            }
            WaitResult::Outcome(WaitOutcome::TimedOut) => {
                self.abort_download(&prepared);
                Err(ToolFailure::Failed(
                    "the download did not finish in time and was cancelled".to_owned(),
                ))
            }
            WaitResult::Interrupted(block) => {
                self.abort_download(&prepared);
                if matches!(block, WaitInterrupt::SiteNotAllowed) {
                    let _ = self.leave_forbidden_site();
                }
                Err(self.block_failure(block, false))
            }
        }
    }

    fn trigger_download_click(&self, x: i32, y: i32) -> Result<(), ToolFailure> {
        self.service.agent_clicks(self.page);
        self.pointer_click(x, y, 1)?;
        Ok(())
    }

    fn require_file_input_frame(&self, reference: &str, node: i64) -> Result<(), ToolFailure> {
        let value = self.call_on_node(node, FILE_INPUT_ORIGIN, &[])?;
        let Some(url) = value.get("url").and_then(Value::as_str) else {
            return Err(ToolFailure::Failed(format!(
                "{reference} is not a file input; take a new snapshot and use the file field"
            )));
        };
        let allowed = self.policy.allowed_sites();
        let origin = value
            .get("origin")
            .and_then(Value::as_str)
            .filter(|origin| !origin.is_empty() && *origin != "null");
        let address = origin.unwrap_or(url);
        if !allowed.is_empty() && address.is_empty() {
            return Err(Refusal::SiteNotAllowed("the file input's frame".to_owned()).into());
        }
        if !site_allowed(&allowed, address) {
            let host = host_of(address);
            let host = if host.is_empty() {
                "the file input's frame".to_owned()
            } else {
                host
            };
            return Err(Refusal::SiteNotAllowed(host).into());
        }
        Ok(())
    }

    fn require_full_access(&self) -> Result<(), ToolFailure> {
        match self.policy.access() {
            AgentBrowserAccess::Full => Ok(()),
            AgentBrowserAccess::Off => Err(Refusal::Off.into()),
            AgentBrowserAccess::ReadOnly => Err(Refusal::ReadOnly.into()),
        }
    }

    fn revalidate_transfer(
        &self,
        caller: &Caller,
        owner: &PageOwner,
        upload: bool,
        check_tab_access: bool,
    ) -> Result<(), ToolFailure> {
        self.transfer_block(caller, owner, upload, check_tab_access)
            .map_err(|block| self.block_failure(block, upload))
    }

    fn transfer_block(
        &self,
        caller: &Caller,
        owner: &PageOwner,
        upload: bool,
        check_tab_access: bool,
    ) -> Result<(), WaitInterrupt> {
        if owner.is_personal() {
            return Err(WaitInterrupt::AccessRevoked);
        }
        if self.policy.access() != AgentBrowserAccess::Full {
            return Err(WaitInterrupt::PermissionRevoked);
        }
        let permitted = if upload {
            self.policy.upload_allowed()
        } else {
            self.policy.download_allowed()
        };
        if !permitted {
            return Err(WaitInterrupt::PermissionRevoked);
        }
        match self.service.owner_of(self.page) {
            None => return Err(WaitInterrupt::PageClosed),
            Some(current) if &current != owner => return Err(WaitInterrupt::AccessRevoked),
            Some(_) => {}
        }
        if self.service.holder_of(self.page) == Holder::Person {
            return Err(WaitInterrupt::PersonInControl);
        }
        if self.service.hides_values(self.page) {
            return Err(WaitInterrupt::PrivacyChanged);
        }
        if check_tab_access && !self.has_tab_access(caller, owner) {
            return Err(WaitInterrupt::AccessRevoked);
        }
        let state = self.service.state_of(self.page);
        if !site_allowed(&self.policy.allowed_sites(), &state.url) {
            return Err(WaitInterrupt::SiteNotAllowed);
        }
        Ok(())
    }

    fn has_tab_access(&self, caller: &Caller, owner: &PageOwner) -> bool {
        if owner.is_personal() {
            return false;
        }
        if matches!(owner, PageOwner::Bot { .. }) {
            return true;
        }
        let Some(tab_id) = self.service.tab_id_of_page(self.page) else {
            return self.service.agent_page_of(owner) == Some(self.page);
        };
        let Ok(tab) = self.service.tab_get(&tab_id) else {
            return false;
        };
        let Ok(instance) = self.service.instance_get(&tab.instance_id) else {
            return false;
        };
        if &instance.owner != owner {
            return false;
        }
        if instance.agent_tab_id.as_deref() == Some(tab.id.as_str()) {
            return true;
        }
        if self.service.tab_owned_by(&tab.id, &caller.session) {
            return true;
        }
        if let Some(member) = self.service.team_member_for_session(&caller.session)
            && let PageOwner::Workspace { worktree_path } = owner
            && self.service.same_worktree(&member.worktree, worktree_path)
            && self
                .service
                .tab_granted_to_session(&tab.id, &member.id, &caller.session)
        {
            return true;
        }
        false
    }

    fn block_failure(&self, block: WaitInterrupt, upload: bool) -> ToolFailure {
        match block {
            WaitInterrupt::PermissionRevoked => match self.policy.access() {
                AgentBrowserAccess::Off => Refusal::Off.into(),
                AgentBrowserAccess::ReadOnly => Refusal::ReadOnly.into(),
                AgentBrowserAccess::Full => {
                    if upload {
                        Refusal::UploadNotAllowed.into()
                    } else {
                        Refusal::DownloadNotAllowed.into()
                    }
                }
            },
            WaitInterrupt::PersonInControl => Refusal::PersonInControl.into(),
            WaitInterrupt::PrivacyChanged => Refusal::TypedByPerson.into(),
            WaitInterrupt::PageClosed => ToolFailure::Failed("the page was closed".to_owned()),
            WaitInterrupt::AccessRevoked => {
                ToolFailure::Failed("this session no longer has access to that tab".to_owned())
            }
            WaitInterrupt::SiteNotAllowed => {
                let url = self.service.state_of(self.page).url;
                Refusal::SiteNotAllowed(host_of(&url)).into()
            }
        }
    }

    fn abort_download(&self, prepared: &PreparedDownload) {
        let _ = self.service.send(
            self.page,
            PageCommand::CancelDownload {
                token: prepared.token.clone(),
            },
        );
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(500) {
            if prepared.result_path.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        download_folder::cleanup(prepared);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upload_accepts_only_regular_non_sensitive_files_inside_the_worktree() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().to_str().unwrap();
        for name in ["fixture.txt", ".env.local", "client.pem", "auth.json"] {
            std::fs::write(root.path().join(name), "test").unwrap();
        }
        std::fs::write(root.path().join("data.txt"), "-----BEGIN PRIVATE KEY-----").unwrap();
        assert_eq!(upload_guard::resolve(path, "fixture.txt").unwrap().bytes, 4);
        for name in [
            "",
            ".",
            "../fixture.txt",
            ".env.local",
            "client.pem",
            "auth.json",
            "data.txt",
        ] {
            assert!(upload_guard::resolve(path, name).is_err(), "{name}");
        }
        #[cfg(unix)]
        {
            let link = root.path().join("link.txt");
            std::os::unix::fs::symlink(root.path().join("fixture.txt"), &link).unwrap();
            assert!(upload_guard::resolve(path, "link.txt").is_err());
            assert!(upload_guard::resolve(path, link.to_str().unwrap()).is_err());
        }
    }

    #[test]
    fn transfer_rechecks_selection_ownership_and_global_permission() {
        use super::super::tests::{call_on, service_without_engine};
        struct Policy(AgentBrowserAccess);
        impl AgentBrowserPolicy for Policy {
            fn access(&self) -> AgentBrowserAccess {
                self.0
            }
            fn allowed_sites(&self) -> Vec<String> {
                Vec::new()
            }
            fn download_allowed(&self) -> bool {
                true
            }
            fn upload_allowed(&self) -> bool {
                true
            }
        }
        let service = service_without_engine();
        let owner = PageOwner::Workspace {
            worktree_path: "/example".into(),
        };
        let page = service.put_test_page(owner.clone(), "https://example.test/");
        let tab = service.tab_id_of_page(page).unwrap();
        let instance = service.tab_get(&tab).unwrap().instance_id;
        let caller = Caller {
            session: "s1".into(),
            harness: "test".into(),
            name: "test".into(),
        };
        let mut call = call_on(&service, page, vec![]);
        call.policy = Arc::new(Policy(AgentBrowserAccess::Full));
        service.bind_session_tab("s1", &tab);
        assert_eq!(
            call.transfer_block(&caller, &owner, true, true),
            Err(WaitInterrupt::AccessRevoked)
        );
        service.unbind_session_tab("s1", &tab);
        service.bind_session_instance("s1", &instance);
        assert_eq!(
            call.transfer_block(&caller, &owner, false, true),
            Err(WaitInterrupt::AccessRevoked)
        );
        service.bind_tab_owner(&tab, "s1");
        assert!(call.transfer_block(&caller, &owner, false, true).is_ok());
        for mode in [AgentBrowserAccess::ReadOnly, AgentBrowserAccess::Off] {
            call.policy = Arc::new(Policy(mode));
            for upload in [true, false] {
                assert!(call.transfer_block(&caller, &owner, upload, true).is_err());
            }
        }
    }

    #[test]
    fn an_upload_changed_after_selection_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("report.csv");
        std::fs::write(&path, "before").unwrap();
        let guard = upload_guard::resolve(dir.path().to_str().unwrap(), "report.csv").unwrap();
        guard.revalidate().unwrap();
        std::fs::write(&path, "edit!!").unwrap();
        assert!(guard.revalidate().is_err());
    }

    #[test]
    fn waiting_for_a_download_stops_when_permission_is_revoked() {
        let dir = tempfile::tempdir().unwrap();
        let owner = PageOwner::Bot { id: "bot".into() };
        let caller = Caller {
            session: "s1".into(),
            harness: "test".into(),
            name: "test".into(),
        };
        let prepared = download_folder::prepare(dir.path(), &owner, "report.csv", &caller).unwrap();
        std::fs::write(&prepared.temp_path, "partial").unwrap();
        let result =
            download_folder::wait_until(&prepared, None, || Err(WaitInterrupt::PermissionRevoked));
        assert!(matches!(
            result,
            WaitResult::Interrupted(WaitInterrupt::PermissionRevoked)
        ));
        download_folder::cleanup(&prepared);
        assert!(!prepared.temp_path.exists() && !prepared.final_path.exists());
    }

    #[test]
    fn downloads_reject_reserved_paths_and_preserve_existing_files() {
        let home = tempfile::tempdir().unwrap();
        let owner = PageOwner::Bot { id: "test".into() };
        let caller = Caller {
            session: "s1".into(),
            harness: "test".into(),
            name: "test".into(),
        };
        let prepare = |name| download_folder::prepare(home.path(), &owner, name, &caller);
        for name in [
            "../x",
            "CON.txt",
            ".hidden",
            "file.",
            "/absolute",
            "a:b",
            "a\\b",
        ] {
            assert!(prepare(name).is_err(), "{name}");
        }
        let target = prepare("report.txt").unwrap();
        std::fs::write(&target.final_path, "original").unwrap();
        assert!(prepare("report.txt").is_err());
        assert_eq!(
            std::fs::read_to_string(target.final_path).unwrap(),
            "original"
        );
        assert!(
            download_folder::prepare(home.path(), &PageOwner::Personal, "report.txt", &caller)
                .is_err()
        );
    }
}
