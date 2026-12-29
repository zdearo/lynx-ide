//! The model choices returned by the provider this bot actually uses.

use serde::Serialize;
use specta::Type;

use super::chatgpt_bot::ChatGptBot;
use super::claude_models::{self, ClaudeModelsError};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct ModelOption {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    /// Reasoning effort levels the model takes; empty when it takes none.
    pub efforts: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ModelCatalogState {
    Ready,
    Disabled,
    SignedOut,
    Unavailable,
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct BotModelCatalog {
    pub models: Vec<ModelOption>,
    pub state: ModelCatalogState,
    pub detail: Option<String>,
}

impl BotModelCatalog {
    pub(super) fn ready(models: Vec<ModelOption>) -> Self {
        Self {
            models,
            state: ModelCatalogState::Ready,
            detail: None,
        }
    }

    pub(super) fn unavailable(state: ModelCatalogState, detail: impl Into<String>) -> Self {
        Self {
            models: Vec::new(),
            state,
            detail: Some(detail.into()),
        }
    }
}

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
