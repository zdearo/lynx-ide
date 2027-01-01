//! Reads the models of the engine a bot answers with.

use super::claude_models::{self, ClaudeModelsError};
use crate::chat::chat_models;
use crate::chat::chat_sessions::ChatAgent;

pub use lynx_core::bots::model_catalog::{BotModelCatalog, ModelCatalogState, ModelOption};

pub fn read(provider: &str) -> BotModelCatalog {
    let listed = match provider {
        "claude" => claude_models::list().map_err(|error| {
            let state = match &error {
                ClaudeModelsError::SignedOut => ModelCatalogState::SignedOut,
                _ => ModelCatalogState::Unavailable,
            };
            (state, error.to_string())
        }),
        "chatgpt" | "opencode" => {
            let agent = if provider == "chatgpt" {
                ChatAgent::Codex
            } else {
                ChatAgent::Opencode
            };
            chat_models::list(agent).map_err(|error| (ModelCatalogState::Unavailable, error))
        }
        _ => Err((
            ModelCatalogState::Unsupported,
            "This bot provider is not available in Lynx.".to_owned(),
        )),
    };
    match listed {
        Ok(models) => BotModelCatalog::ready(models),
        Err((state, detail)) => BotModelCatalog::unavailable(state, detail),
    }
}
