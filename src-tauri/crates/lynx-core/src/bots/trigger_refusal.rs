//! Why something about a trigger or its webhook was refused, in words the person reads.

use super::bot_folder::BotError;

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Refused(pub &'static str);

impl From<BotError> for Refused {
    fn from(_: BotError) -> Self {
        Self("This bot is not available.")
    }
}
