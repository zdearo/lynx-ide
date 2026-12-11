//! The GitHub App device flow: begin a sign-in and poll it to authorization.

use std::time::{Duration, Instant};

use serde::Deserialize;

use super::catalog_github::*;
use super::catalog_github_tokens::{credentials, oauth_error, validated_client_id};

#[derive(Deserialize)]
#[serde(untagged)]
enum DeviceResponse {
    Refused { error: String },
    Issued(DeviceCode),
}

#[derive(Deserialize)]
struct DeviceCode {
    device_code: String,
    user_code: String,
    verification_uri: String,
    expires_in: u32,
    interval: u32,
}

impl GitHubClient {
    /// Check the local Client ID format without starting a device authorization.
    pub fn is_device_flow_client_id(client_id: &str) -> bool {
        validated_client_id(client_id).is_ok()
    }

    pub async fn begin_device(
        &self,
        client_id: &str,
    ) -> Result<(GitHubDeviceFlow, GitHubDevicePrompt), String> {
        let client_id = validated_client_id(client_id)
            .map_err(|error| error.to_string())?
            .to_owned();
        self.blocking(move |this| this.begin_device_sync(client_id))
            .await
    }

    pub async fn poll_device(
        &self,
        flow: &mut GitHubDeviceFlow,
    ) -> Result<GitHubDevicePoll, String> {
        if flow.ended || Instant::now() >= flow.expires_at {
            flow.ended = true;
            return Err("This GitHub sign-in has expired or ended. Start a new sign-in.".into());
        }
        let remaining = seconds_until(flow.next_poll);
        if remaining > 0 {
            return Ok(GitHubDevicePoll::Pending {
                retry_after_secs: remaining,
            });
        }

        // Advance the clock before awaiting I/O, even if the caller cancels its future.
        flow.next_poll = Instant::now() + Duration::from_secs(u64::from(flow.interval_secs));
        let device_code = flow.device_code.clone();
        let client_id = flow.client_id.clone();
        let result = self
            .blocking_result(move |this| {
                this.token_request(&[
                    ("client_id", &client_id),
                    ("device_code", &device_code),
                    ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ])
            })
            .await;
        if Instant::now() >= flow.expires_at {
            flow.ended = true;
            return Err("This GitHub sign-in has expired. Start a new sign-in.".into());
        }
        match result {
            Err(GitHubFailure::RateLimited(seconds)) => Ok(flow.reschedule(seconds)),
            Err(error) => Err(error.to_string()),
            Ok(response) => match response.error.as_deref() {
                Some("authorization_pending") => Ok(flow.reschedule(flow.interval_secs)),
                Some("slow_down") => {
                    flow.interval_secs = flow
                        .interval_secs
                        .saturating_add(5)
                        .max(response.interval.unwrap_or_default());
                    Ok(flow.reschedule(flow.interval_secs))
                }
                Some(code) => {
                    flow.ended = true;
                    Err(oauth_error(code).to_string())
                }
                None => {
                    flow.ended = true;
                    credentials(response)
                        .map(GitHubDevicePoll::Authorized)
                        .map_err(|error| error.to_string())
                }
            },
        }
    }

    fn begin_device_sync(
        &self,
        client_id: String,
    ) -> ProviderResult<(GitHubDeviceFlow, GitHubDevicePrompt)> {
        let reply: DeviceResponse = self.post_form(
            "/login/device/code",
            &[("client_id", &client_id), ("scope", "offline_access")],
        )?;
        let response = match reply {
            DeviceResponse::Refused { error } => return Err(oauth_error(&error)),
            DeviceResponse::Issued(code) => code,
        };
        if !(1..=1800).contains(&response.expires_in)
            || !(1..=120).contains(&response.interval)
            || response.verification_uri != VERIFICATION_URI
            || !secret_shape(&response.device_code, 20)
            || !valid_user_code(&response.user_code)
        {
            return Err(invalid_reply());
        }
        let now = Instant::now();
        let interval_secs = response.interval.max(MIN_POLL_SECS);
        Ok((
            GitHubDeviceFlow {
                client_id,
                device_code: response.device_code,
                expires_at: now + Duration::from_secs(u64::from(response.expires_in)),
                next_poll: now + Duration::from_secs(u64::from(interval_secs)),
                interval_secs,
                ended: false,
            },
            GitHubDevicePrompt {
                user_code: response.user_code,
                verification_uri: VERIFICATION_URI.to_owned(),
                expires_in_secs: response.expires_in,
                interval_secs,
            },
        ))
    }
}

impl GitHubDeviceFlow {
    fn reschedule(&mut self, seconds: u32) -> GitHubDevicePoll {
        let now = Instant::now();
        self.next_poll = (now + Duration::from_secs(u64::from(self.interval_secs.max(seconds))))
            .min(self.expires_at);
        GitHubDevicePoll::Pending {
            retry_after_secs: seconds_until(self.next_poll).max(1),
        }
    }
}

fn valid_user_code(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 9
        && bytes.iter().enumerate().all(|(index, byte)| {
            if index == 4 {
                *byte == b'-'
            } else {
                byte.is_ascii_uppercase() || byte.is_ascii_digit()
            }
        })
}
