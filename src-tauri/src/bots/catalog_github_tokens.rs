//! GitHub App user tokens: validation, refresh (single-use rotation) and revocation.

use std::fmt;

use serde::{Deserialize, de::DeserializeOwned};

use super::catalog_github::*;

#[derive(Deserialize)]
pub(super) struct TokenResponse {
    pub(super) error: Option<String>,
    pub(super) interval: Option<u32>,
    pub(super) access_token: Option<String>,
    pub(super) refresh_token: Option<String>,
    pub(super) expires_in: Option<u64>,
    pub(super) refresh_token_expires_in: Option<u64>,
    pub(super) token_type: Option<String>,
    pub(super) scope: Option<String>,
}

/// Why a refresh failed: the stored refresh token is dead (`Reconnect`, sign in again),
/// or the attempt was transient (`Transient`: network or rate limit; the stored token may
/// still be valid, so the caller must not discard it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum RefreshError {
    Reconnect,
    Transient(String),
}

impl fmt::Display for RefreshError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Reconnect => {
                f.write_str("GitHub authorization could not be refreshed. Reconnect GitHub.")
            }
            Self::Transient(message) => f.write_str(message),
        }
    }
}

impl GitHubClient {
    pub async fn refresh(
        &self,
        client_id: &str,
        refresh_token: &str,
    ) -> Result<GitHubCredentials, RefreshError> {
        let client_id = validated_client_id(client_id)
            .map_err(|_| RefreshError::Transient("Enter the public Client ID from the GitHub App settings, not its App ID or a secret.".into()))?
            .to_owned();
        validate_refresh_token(refresh_token).map_err(|_| RefreshError::Reconnect)?;
        let refresh_token = refresh_token.to_owned();
        let refreshed = self
            .blocking(move |this| {
                let response = this.token_request(&[
                    ("client_id", &client_id),
                    ("grant_type", "refresh_token"),
                    ("refresh_token", &refresh_token),
                ])?;
                if let Some(code) = response.error.as_deref() {
                    return Err(oauth_error(code));
                }
                credentials(response)
            })
            .await;
        refreshed.map_err(classify_refresh)
    }

    /// Revokes one user token at GitHub (`DELETE /oauth/application/token`). The token
    /// itself is only sent to GitHub; failures carry no token material back.
    pub async fn revoke(&self, client_id: &str, access_token: &str) -> Result<(), String> {
        let client_id = validated_client_id(client_id)
            .map_err(|error| error.to_string())?
            .to_owned();
        let access_token = access_token.to_owned();
        self.blocking(move |this| this.revoke_sync(&client_id, &access_token))
            .await
    }

    fn revoke_sync(&self, client_id: &str, access_token: &str) -> ProviderResult<()> {
        self.check_rate_limit()?;
        use base64::Engine;
        // GitHub authenticates this call with the app's public client id (no secret here).
        let credentials = base64::engine::general_purpose::STANDARD.encode(format!("{client_id}:"));
        let body = serde_json::json!({ "access_token": access_token }).to_string();
        let response = self
            .agent
            .delete(format!("{}/oauth/application/token", self.web))
            .header("user-agent", "Lynx-IDE GitHub connector")
            .header("accept", "application/json")
            .header("content-type", "application/json")
            .header("authorization", format!("Basic {credentials}"))
            .force_send_body()
            .send(body)
            .map_err(|_| network_error())?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(GitHubFailure::Message(
                "GitHub did not revoke this token. Check the connection and try again.",
            ))
        }
    }

    pub(super) fn token_request(&self, form: &[(&str, &str)]) -> ProviderResult<TokenResponse> {
        self.post_form("/login/oauth/access_token", form)
    }

    pub(super) fn post_form<T: DeserializeOwned>(
        &self,
        path: &str,
        form: &[(&str, &str)],
    ) -> ProviderResult<T> {
        self.check_rate_limit()?;
        // The device/refresh credentials go in the request body, never the URL.
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(form)
            .finish();
        let response = self
            .agent
            .post(format!("{}{path}", self.web))
            .header("user-agent", "Lynx-IDE GitHub connector")
            .header("accept", "application/json")
            .header("content-type", "application/x-www-form-urlencoded")
            .send(body)
            .map_err(|_| network_error())?;
        self.decode(response, true)
    }
}
pub(super) fn validated_client_id(value: &str) -> ProviderResult<&str> {
    let value = value.trim();
    // GitHub has issued both `Iv1.` followed by an identifier and `Iv`-prefixed
    // alphanumeric IDs. Do not send a mistakenly pasted client secret or PAT.
    let identifier = value
        .strip_prefix("Iv1.")
        .or_else(|| value.strip_prefix("Iv"));
    if !identifier.is_some_and(|suffix| {
        (10..=124).contains(&suffix.len())
            && suffix.bytes().all(|byte| byte.is_ascii_alphanumeric())
    }) {
        return Err(GitHubFailure::Message(
            "Enter the public Client ID from the GitHub App settings, not its App ID or a secret.",
        ));
    }
    Ok(value)
}

pub(super) fn validate_access_token(token: &str) -> ProviderResult<()> {
    if !token.starts_with("ghu_") || !secret_shape(token, 24) {
        return Err(GitHubFailure::Message(
            "A GitHub App user token is required. Reconnect GitHub.",
        ));
    }
    Ok(())
}

pub(super) fn validate_installation_token(token: &str) -> ProviderResult<()> {
    // GitHub also issues stateless installation tokens (`ghs_APPID_JWT`).
    // Syntax is not verification: the separate publisher proves one-repo
    // installation scope through GitHub's installation-only API before writing.
    if !token.starts_with("ghs_")
        || !(24..=8192).contains(&token.len())
        || !token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
    {
        return Err(GitHubFailure::Message(
            "A scoped GitHub App installation credential is required to publish a review.",
        ));
    }
    Ok(())
}

fn validate_refresh_token(token: &str) -> ProviderResult<()> {
    if !token.starts_with("ghr_") || !secret_shape(token, 24) {
        return Err(GitHubFailure::Message(
            "The GitHub credential cannot be refreshed. Reconnect GitHub.",
        ));
    }
    Ok(())
}

pub(super) fn credentials(response: TokenResponse) -> ProviderResult<GitHubCredentials> {
    let token = response.access_token.ok_or_else(invalid_reply)?;
    validate_access_token(&token)?;
    if !response
        .token_type
        .as_deref()
        .is_some_and(|kind| kind.eq_ignore_ascii_case("bearer"))
        || response
            .scope
            .as_deref()
            .is_some_and(|scope| !scope.is_empty())
    {
        return Err(invalid_reply());
    }
    // This client always requests offline_access. Never accept a non-expiring
    // credential or accidentally substitute a different class of GitHub token.
    validate_refresh_token(
        response
            .refresh_token
            .as_deref()
            .ok_or_else(invalid_reply)?,
    )?;
    if !response
        .expires_in
        .is_some_and(|value| (1..=28_800).contains(&value))
        || !response
            .refresh_token_expires_in
            .is_some_and(|value| (1..=15_897_600).contains(&value))
    {
        return Err(invalid_reply());
    }
    Ok(GitHubCredentials {
        access_token: token,
        refresh_token: response.refresh_token,
        expires_in_secs: response.expires_in,
        refresh_expires_in_secs: response.refresh_token_expires_in,
    })
}

pub(super) fn oauth_error(code: &str) -> GitHubFailure {
    GitHubFailure::Message(match code {
        "expired_token" | "token_expired" => {
            "This GitHub sign-in has expired. Start a new sign-in."
        }
        "access_denied" => "GitHub authorization was canceled. Nothing was connected.",
        "incorrect_client_credentials" | "unauthorized_client" => {
            "GitHub did not accept the GitHub App Client ID. Check the app configuration."
        }
        "device_flow_disabled" => {
            "Turn on Device Flow for this GitHub App, then start sign-in again."
        }
        "incorrect_device_code" => "GitHub did not accept the device code. Start a new sign-in.",
        "bad_refresh_token" | "incorrect_refresh_token" | "invalid_grant" => {
            "GitHub authorization could not be refreshed. Reconnect GitHub."
        }
        _ => "GitHub did not authorize the connection. Check the GitHub App configuration.",
    })
}

/// A bad refresh token is a reconnect; anything else (network, rate limit, server reply)
/// may succeed on a retry with the same stored token.
fn classify_refresh(error: String) -> RefreshError {
    if error == "GitHub authorization could not be refreshed. Reconnect GitHub." {
        RefreshError::Reconnect
    } else {
        RefreshError::Transient(error)
    }
}
