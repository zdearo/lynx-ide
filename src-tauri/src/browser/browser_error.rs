use std::path::PathBuf;

use lynx_browser_protocol::link::LinkError;

#[derive(Debug, thiserror::Error)]
pub enum BrowserError {
    #[error(
        "the browser engine is not installed (expected {0}); install it in Lynx's settings, under Browser"
    )]
    EngineMissing(PathBuf),
    #[error(
        "the browser engine at {0} is out of date for this Lynx; update it in Lynx's settings, under Browser"
    )]
    EngineOutdated(PathBuf),
    #[error("enter an http or https address")]
    InvalidAddress,
    #[error("the browser is not running")]
    NotRunning,
    #[error("only the tab an agent uses can be taken over")]
    NotAgentTab,
    #[error("the person is using the agent's tab; they must give it back first")]
    HeldByPerson,
    #[error("the person must hold the tab to record what they do on it")]
    NotHeldByPerson,
    #[error("the tab is linked to another thread of its bot")]
    TabBoundToOtherThread,
    #[error("the browser instance {0} was not found")]
    InstanceNotFound(String),
    #[error("the browser tab {0} was not found")]
    TabNotFound(String),
    #[error("that browser tab is not in this instance")]
    TabNotInInstance(String),
    #[error("a browser title must be one line of at most 200 characters")]
    InvalidTitle,
    #[error("a browser profile id is lowercase letters, digits, dots, dashes and underscores, up to 64 characters")]
    InvalidProfileId,
    #[error("a page search must contain 1 to 4096 bytes")]
    InvalidFindText,
    #[error("browser zoom must be between 25 and 500 percent")]
    InvalidZoom,
    #[error("browser tabs can only move between instances of the same owner")]
    OwnerMismatch,
    #[error("browser tabs cannot move or split between different profiles")]
    ProfileMismatch,
    #[error("a browser owner needs a non-empty worktree path or bot id")]
    InvalidOwner,
    #[error("personal browser pages are private and cannot be assigned to an agent")]
    PersonalPagePrivate,
    #[error("could not save the browser registry: {0}")]
    RegistryStorage(String),
    #[error("could not save browser history: {0}")]
    HistoryStorage(String),
    #[error("the browser engine failed: {0}")]
    EngineFailed(String),
    #[error("could not open the browser window: {0}")]
    Window(String),
    #[error("the page did not answer in time")]
    PageTimeout,
    #[error("the page refused the call: {0}")]
    Page(String),
    #[error("the browser is only available on Linux and Windows for now")]
    Unsupported,
    #[error(transparent)]
    Link(#[from] LinkError),
    #[error(transparent)]
    EngineInstall(#[from] super::engine_install_error::EngineInstallError),
}
