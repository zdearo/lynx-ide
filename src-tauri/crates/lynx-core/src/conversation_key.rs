//! The keys a bot's conversations go by. Their text is fixed: the screen and the hub read it, and the team
//! stores a session's text. This module is the only place that writes or reads that text; the rest of the
//! code passes these types.

use std::fmt;
use std::str::FromStr;

use thiserror::Error;

/// The label a channel's turns carry, so a session's label can be told from a thread's id.
const CHANNEL_LABEL: &str = "ch-";

/// Lowercase letters, digits and dashes. A folder name must not reach outside `bots/`.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

#[derive(Debug, Error, PartialEq, Eq)]
#[error("not a conversation key")]
pub struct KeyError;

/// The bot a session belongs to, or None when the session is not a bot's.
pub fn bot_of_session(session: &str) -> Option<String> {
    session
        .parse::<SessionKey>()
        .ok()
        .map(|key| key.bot().to_owned())
}

/// A conversation as the screen names it: `bot:<bot>:<thread>` for a thread, `channel:<id>` for a channel.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ConversationKey {
    Thread { bot: String, thread: String },
    Channel { id: String },
}

impl fmt::Display for ConversationKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Thread { bot, thread } => write!(f, "bot:{bot}:{thread}"),
            Self::Channel { id } => write!(f, "channel:{id}"),
        }
    }
}

impl FromStr for ConversationKey {
    type Err = KeyError;

    fn from_str(text: &str) -> Result<Self, KeyError> {
        if let Some(rest) = text.strip_prefix("bot:") {
            let (bot, thread) = pair(rest).ok_or(KeyError)?;
            return Ok(Self::Thread { bot, thread });
        }
        match text.strip_prefix("channel:") {
            Some(id) if is_part(id) => Ok(Self::Channel { id: id.to_owned() }),
            _ => Err(KeyError),
        }
    }
}

/// A turn's session on the hub: `bot:<bot>:<label>`. The label is the thread's id, or `ch-<channel>` for a
/// turn in a channel. A bot has one session per turn, so two threads answer at once without a clash.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SessionKey {
    Thread { bot: String, thread: String },
    Channel { bot: String, id: String },
}

impl SessionKey {
    /// The session of a turn that answers in a thread.
    pub fn thread(bot: &str, thread: &str) -> Self {
        Self::Thread {
            bot: bot.to_owned(),
            thread: thread.to_owned(),
        }
    }

    /// The session of a bot's turn, from the label its turns carry.
    pub fn of(bot: &str, label: &str) -> Self {
        match label.strip_prefix(CHANNEL_LABEL) {
            Some(id) => Self::Channel {
                bot: bot.to_owned(),
                id: id.to_owned(),
            },
            None => Self::Thread {
                bot: bot.to_owned(),
                thread: label.to_owned(),
            },
        }
    }

    /// Automated threads use a reserved prefix and are always routed through trigger permissions.
    pub fn is_trigger_thread(&self) -> bool {
        matches!(self, Self::Thread { thread, .. } if trigger_thread_id(thread))
    }

    pub fn bot(&self) -> &str {
        match self {
            Self::Thread { bot, .. } | Self::Channel { bot, .. } => bot,
        }
    }

    /// The label the turn carries: the thread's id, or `ch-<channel>`.
    pub fn label(&self) -> String {
        match self {
            Self::Thread { thread, .. } => thread.clone(),
            Self::Channel { id, .. } => channel_label(id),
        }
    }

    /// The conversation the screen shows the turn in.
    pub fn conversation(&self) -> ConversationKey {
        match self {
            Self::Thread { bot, thread } => ConversationKey::Thread {
                bot: bot.clone(),
                thread: thread.clone(),
            },
            Self::Channel { id, .. } => ConversationKey::Channel { id: id.clone() },
        }
    }
}

pub fn trigger_thread_id(thread: &str) -> bool {
    thread.strip_prefix("auto-").is_some_and(|id| {
        id.len() == 32
            && id
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

impl fmt::Display for SessionKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "bot:{}:{}", self.bot(), self.label())
    }
}

impl FromStr for SessionKey {
    type Err = KeyError;

    fn from_str(text: &str) -> Result<Self, KeyError> {
        let rest = text.strip_prefix("bot:").ok_or(KeyError)?;
        let (bot, label) = pair(rest).ok_or(KeyError)?;
        if label
            .strip_prefix(CHANNEL_LABEL)
            .is_some_and(|id| !is_part(id))
        {
            return Err(KeyError);
        }
        Ok(Self::of(&bot, &label))
    }
}

/// The label a channel's turns carry, as a session names them.
pub fn channel_label(id: &str) -> String {
    format!("{CHANNEL_LABEL}{id}")
}

/// `<first>:<second>`, both parts non-empty and with no further `:`.
fn pair(text: &str) -> Option<(String, String)> {
    let (first, second) = text.split_once(':')?;
    (is_part(first) && is_part(second)).then(|| (first.to_owned(), second.to_owned()))
}

fn is_part(text: &str) -> bool {
    !text.is_empty() && !text.contains(':')
}

#[cfg(test)]
mod tests {
    use super::*;

    const THREAD: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn a_screen_key_round_trips_through_its_text() {
        for text in [format!("bot:ada:{THREAD}"), "channel:dev".to_owned()] {
            let key: ConversationKey = text.parse().expect("a valid key");
            assert_eq!(key.to_string(), text);
        }
    }

    #[test]
    fn a_session_round_trips_for_a_thread_and_for_a_channel() {
        for text in [format!("bot:ada:{THREAD}"), "bot:ada:ch-dev".to_owned()] {
            let key: SessionKey = text.parse().expect("a valid session");
            assert_eq!(key.to_string(), text);
        }
        let channel: SessionKey = "bot:ada:ch-dev".parse().expect("a channel turn");
        assert_eq!(channel.bot(), "ada");
        assert_eq!(channel.label(), "ch-dev");
        assert_eq!(
            channel.conversation(),
            ConversationKey::Channel {
                id: "dev".to_owned()
            }
        );
    }

    #[test]
    fn a_malformed_key_is_refused() {
        for text in [
            "",
            "agent-1",
            "ada:t1",
            "bot:ada",
            "bot::t1",
            "bot:ada:",
            "bot:ada:t:1",
            "bot:ada:ch-",
            "bot:ada:ch-a:b",
        ] {
            assert!(text.parse::<SessionKey>().is_err(), "session {text:?}");
        }
        for text in [
            "",
            "channel:",
            "channel:a:b",
            "bot:ada",
            "bot:ada:t1:x",
            "dev",
        ] {
            assert!(text.parse::<ConversationKey>().is_err(), "key {text:?}");
        }
    }

    #[test]
    fn a_label_names_a_thread_or_a_channel_by_its_prefix() {
        assert_eq!(
            SessionKey::of("ada", THREAD),
            SessionKey::Thread {
                bot: "ada".to_owned(),
                thread: THREAD.to_owned()
            }
        );
        assert_eq!(
            SessionKey::of("ada", &channel_label("dev")).label(),
            "ch-dev"
        );
    }
}
