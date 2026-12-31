//! Reads the models of the provider a bot uses.

use super::chatgpt_bot::ChatGptBot;
use super::claude_models::{self, ClaudeModelsError};

pub use lynx_core::bots::model_catalog::{BotModelCatalog, ModelCatalogState, ModelOption};

pub fn read(provider: &str, chatgpt: &ChatGptBot) -> BotModelCatalog {
    match provider {
        "claude" => match claude_models::list() {
            Ok(models) => BotModelCatalog::ready(models),
            Err(error) => {
                let state = match &error {
                    ClaudeModelsError::SignedOut => ModelCatalogState::SignedOut,
                    _ => ModelCatalogState::Unavailable,
                };
                BotModelCatalog::unavailable(state, error.to_string())
            }
        },
        "chatgpt" => chatgpt.models(),
        _ => BotModelCatalog::unavailable(
            ModelCatalogState::Unsupported,
            "This bot provider is not available in Lynx.",
        ),
    }
}
