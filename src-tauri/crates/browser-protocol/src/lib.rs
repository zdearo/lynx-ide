//! The contract between Lynx and `lynx-browser-host`, the process that runs the browser engine.
//!
//! Lynx owns the window and the user; the host owns the engine. They talk over a local socket
//! (JSON lines, see [`message`]) and share frames through a memory-mapped file
//! (see [`frame_buffer`]). [`link`] is the Lynx side: it starts the host and speaks the protocol.
//!
//! An engine can also run on an SSH host: [`remote`] is what the desktop and the host's browser
//! process say to each other, with [`frame_codec`] for the pictures.

pub mod engine;
pub mod file_name;
pub mod frame_buffer;
pub mod frame_codec;
pub mod message;
pub mod remote;
pub mod transport;
pub mod upload_guard;

pub mod link;
