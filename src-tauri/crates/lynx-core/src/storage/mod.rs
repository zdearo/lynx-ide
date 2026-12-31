//! The SQLite state shared by whatever runs conversations.

mod chat_tables;
mod database;
mod schema_migrations;

pub use chat_tables::{
    ChatActivity, ChatPage, ChatPart, ChatRecord, ImportedChat, ImportedMessage, NewChatMessage,
    PRIVATE_NOTE, PackedChat, PackedMessage,
};
pub use database::{Database, DatabaseError, now_seconds};
pub use schema_migrations::MigrationError;
