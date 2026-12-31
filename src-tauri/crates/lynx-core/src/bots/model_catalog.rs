//! The model choices returned by the provider a bot actually uses.

use serde::Serialize;
use specta::Type;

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
    pub fn ready(models: Vec<ModelOption>) -> Self {
        Self {
            models,
            state: ModelCatalogState::Ready,
            detail: None,
        }
    }

    pub fn unavailable(state: ModelCatalogState, detail: impl Into<String>) -> Self {
        Self {
            models: Vec::new(),
            state,
            detail: Some(detail.into()),
        }
    }
}
