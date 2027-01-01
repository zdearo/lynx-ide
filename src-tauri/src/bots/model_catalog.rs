//! Reads the models of the engine a bot answers with.

use super::claude_models::{self, ClaudeModelsError};
use crate::chat::chat_models;
use crate::chat::chat_sessions::ChatAgent;
use lynx_core::bots::bot_profile::agent_of;

pub use lynx_core::bots::model_catalog::{BotModelCatalog, ModelCatalogState, ModelOption};

fn local(agent: ChatAgent) -> Result<Vec<ModelOption>, (ModelCatalogState, String)> {
    chat_models::list(agent).map_err(|error| (ModelCatalogState::Unavailable, error))
}

pub fn read(provider: &str, host: Option<&str>) -> BotModelCatalog {
    let on_host = host.zip(agent_of(provider)).map(|(alias, agent)| {
        chat_models::list_on(agent, alias).map_err(|error| (ModelCatalogState::Unavailable, error))
    });
    let listed = on_host.unwrap_or_else(|| match provider {
        "claude" => claude_models::list().map_err(|error| {
            let state = match &error {
                ClaudeModelsError::SignedOut => ModelCatalogState::SignedOut,
                _ => ModelCatalogState::Unavailable,
            };
            (state, error.to_string())
        }),
        "chatgpt" => local(ChatAgent::Codex),
        "opencode" => local(ChatAgent::Opencode),
        _ => Err((
            ModelCatalogState::Unsupported,
            "This bot provider is not available in Lynx.".to_owned(),
        )),
    });
    match listed {
        Ok(models) => BotModelCatalog::ready(models),
        Err((state, detail)) => BotModelCatalog::unavailable(state, detail),
    }
}
