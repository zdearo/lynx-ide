//! Bot turns and model discovery using only the account connected to Lynx.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use super::chatgpt_engine::{self, ResponseTools};
use super::chatgpt_login::ChatGptLogin;
use super::chatgpt_protocol::ChatGptError;
use super::claude_cli::ClaudeAnswer;
use super::model_catalog::{BotModelCatalog, ModelCatalogState};

pub struct ChatGptBot {
    login: Arc<ChatGptLogin>,
    enabled: Arc<dyn Fn() -> bool + Send + Sync>,
}

pub(super) struct ChatGptTurn<'a> {
    pub model: Option<&'a str>,
    pub instructions: &'a str,
    pub message: &'a str,
    pub image: Option<&'a str>,
    pub cancel: &'a AtomicBool,
}

impl ChatGptBot {
    pub fn new(login: Arc<ChatGptLogin>, enabled: Arc<dyn Fn() -> bool + Send + Sync>) -> Self {
        Self { login, enabled }
    }

    pub(super) fn enabled(&self) -> bool {
        (self.enabled)()
    }

    fn authorize(&self) -> Result<String, (ModelCatalogState, String)> {
        if !self.enabled() {
            return Err((
                ModelCatalogState::Disabled,
                "Turn on ChatGPT plan usage in Settings → Bots & accounts.".to_owned(),
            ));
        }
        self.login.access_token().map_err(|error| {
            let state = match &error {
                ChatGptError::SignInRequired
                | ChatGptError::ReconnectRequired
                | ChatGptError::PlanNotEnabled => ModelCatalogState::SignedOut,
                _ => ModelCatalogState::Unavailable,
            };
            (state, error.to_string())
        })
    }

    /// Enables discovery of configured tools only after the account has given plan access.
    pub(super) fn ensure_plan_access(&self) -> Result<(), String> {
        self.authorize().map(|_| ()).map_err(|(_, message)| message)
    }

    pub(super) fn models(&self) -> BotModelCatalog {
        match self.authorize() {
            Ok(token) => match chatgpt_engine::list_models(&token) {
                Ok(models) => BotModelCatalog::ready(models),
                Err(error) => BotModelCatalog::unavailable(ModelCatalogState::Unavailable, error),
            },
            Err((state, error)) => BotModelCatalog::unavailable(state, error),
        }
    }

    pub(super) fn answer(
        &self,
        turn: ChatGptTurn<'_>,
        on_text: &mut dyn FnMut(&str),
        tools: Option<&mut ResponseTools<'_>>,
    ) -> ClaudeAnswer {
        match self.run(turn, on_text, tools) {
            Ok(answer) => answer,
            Err(text) => ClaudeAnswer {
                ok: false,
                text,
                stopped: false,
            },
        }
    }

    fn run(
        &self,
        turn: ChatGptTurn<'_>,
        on_text: &mut dyn FnMut(&str),
        tools: Option<&mut ResponseTools<'_>>,
    ) -> Result<ClaudeAnswer, String> {
        if turn.cancel.load(Ordering::SeqCst) {
            return Ok(stopped());
        }
        let token = self.authorize().map_err(|(_, reason)| reason)?;
        let default;
        let model = match turn.model {
            Some(id) => id,
            None => {
                default = chatgpt_engine::list_models(&token)?
                    .into_iter()
                    .next()
                    .ok_or("ChatGPT did not return any models for this account.")?
                    .id;
                &default
            }
        };
        if turn.cancel.load(Ordering::SeqCst) {
            return Ok(stopped());
        }
        if !self.enabled() {
            return Err("ChatGPT plan usage was turned off.".to_owned());
        }
        Ok(chatgpt_engine::answer(
            &token,
            model,
            turn.instructions,
            (turn.message, turn.image),
            turn.cancel,
            on_text,
            tools,
        ))
    }
}

fn stopped() -> ClaudeAnswer {
    ClaudeAnswer {
        ok: true,
        text: String::new(),
        stopped: true,
    }
}
