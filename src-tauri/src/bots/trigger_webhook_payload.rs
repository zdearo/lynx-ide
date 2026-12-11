use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use specta::Type;

use crate::error::AppError;

const MAX_FILTERS: usize = 8;
const MAX_CONTEXT: usize = 12;
const MAX_PATH: usize = 160;
const MAX_DEPTH: usize = 10;
const MAX_STRING: usize = 512;
const MAX_SAFE_NUMBER: f64 = 9_007_199_254_740_991.0;
const INVALID: AppError =
    AppError::ChangeRefused("Check the webhook field paths, filter values and field limits.");

pub(super) type WebhookContext = BTreeMap<String, Value>;

#[derive(Clone, Debug, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WebhookPayloadConfig {
    pub filters: Vec<WebhookFilter>,
    pub context_paths: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WebhookFilter {
    pub path: String,
    pub op: WebhookFilterOp,
    #[serde(default)]
    pub value: Option<WebhookScalar>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum WebhookFilterOp {
    Equals,
    NotEquals,
    Exists,
}

#[derive(Clone, Debug, Deserialize, Serialize, Type)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "camelCase",
    deny_unknown_fields
)]
pub enum WebhookScalar {
    String(String),
    Number(f64),
    Boolean(bool),
    Null,
}

impl WebhookPayloadConfig {
    pub(super) fn validate(&self) -> Result<(), AppError> {
        let mut paths = BTreeSet::new();
        if self.filters.len() > MAX_FILTERS
            || self.context_paths.len() > MAX_CONTEXT
            || (self.filters.is_empty() && self.context_paths.is_empty())
            || self
                .context_paths
                .iter()
                .any(|path| !valid_path(path) || !paths.insert(path))
            || self.filters.iter().any(|filter| {
                !valid_path(&filter.path)
                    || !match (filter.op, &filter.value) {
                        (WebhookFilterOp::Exists, None) => true,
                        (WebhookFilterOp::Equals | WebhookFilterOp::NotEquals, Some(value)) => {
                            value.valid()
                        }
                        _ => false,
                    }
            })
        {
            return Err(INVALID);
        }
        Ok(())
    }

    pub(super) fn project(&self, payload: &Value) -> Option<WebhookContext> {
        for filter in &self.filters {
            let value = payload.pointer(&filter.path);
            let matches = match filter.op {
                WebhookFilterOp::Exists => value.is_some(),
                WebhookFilterOp::Equals | WebhookFilterOp::NotEquals => {
                    let value = value.filter(|v| valid_scalar(v))?;
                    let equal = match filter.value.as_ref()? {
                        WebhookScalar::String(s) => value.as_str() == Some(s),
                        WebhookScalar::Number(n) => value.as_f64() == Some(*n),
                        WebhookScalar::Boolean(b) => value.as_bool() == Some(*b),
                        WebhookScalar::Null => value.is_null(),
                    };
                    equal == matches!(filter.op, WebhookFilterOp::Equals)
                }
            };
            if !matches {
                return None;
            }
        }
        Some(
            self.context_paths
                .iter()
                .filter_map(|path| {
                    payload
                        .pointer(path)
                        .filter(|value| valid_scalar(value))
                        .map(|value| (path.clone(), value.clone()))
                })
                .collect(),
        )
    }

    pub(super) fn permits(&self, context: &WebhookContext) -> bool {
        context.len() <= MAX_CONTEXT
            && context.iter().all(|(path, value)| {
                self.context_paths.contains(path) && valid_path(path) && valid_scalar(value)
            })
    }
}

impl WebhookScalar {
    fn valid(&self) -> bool {
        match self {
            Self::String(value) => valid_string(value),
            Self::Number(value) => valid_number(*value),
            Self::Boolean(_) | Self::Null => true,
        }
    }
}

pub(super) fn valid_scalar(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(_) => true,
        Value::String(value) => valid_string(value),
        Value::Number(value) => value.as_f64().is_some_and(valid_number),
        _ => false,
    }
}

fn valid_number(value: f64) -> bool {
    value.is_finite() && value.abs() <= MAX_SAFE_NUMBER
}

fn valid_string(value: &str) -> bool {
    value.len() <= MAX_STRING
}

fn valid_path(value: &str) -> bool {
    value.len() <= MAX_PATH
        && value.starts_with('/')
        && value.matches('/').count() <= MAX_DEPTH
        && !value.chars().any(char::is_control)
        && {
            let mut bytes = value.bytes();
            let mut valid = true;
            while let Some(byte) = bytes.next() {
                if byte == b'~' && !matches!(bytes.next(), Some(b'0' | b'1')) {
                    valid = false;
                    break;
                }
            }
            valid
        }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{from_value, json};

    #[test]
    fn scoped_payload_wire_validates_scalar_types_and_paths() {
        let shape = json!({
            "filters": [
                {"path":"/deploy/status","op":"equals","value":{"kind":"string","value":"failed"}},
                {"path":"/deploy/note","op":"notEquals","value":{"kind":"null"}},
                {"path":"/deploy/items/0","op":"exists","value":null}
            ],
            "contextPaths": ["/deploy/job~1name", "/deploy/error"]
        });
        let config: WebhookPayloadConfig = from_value(shape).unwrap();
        assert!(config.validate().is_ok());
        assert!(config.permits(&BTreeMap::from([(
            "/deploy/job~1name".into(),
            json!("api")
        )])));
        for context in [
            BTreeMap::from([("/deploy/status".into(), json!("failed"))]),
            BTreeMap::from([("/deploy/error".into(), json!({"token":"private"}))]),
            BTreeMap::from([("/deploy/error".into(), json!("x".repeat(513)))]),
        ] {
            assert!(!config.permits(&context));
        }
        for path in [
            "plain",
            "/bad~2",
            "/bad~",
            "/bad\nevent",
            "/1/2/3/4/5/6/7/8/9/10/11",
        ] {
            assert!(!valid_path(path));
        }
    }
}
