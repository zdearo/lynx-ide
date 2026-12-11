//! GitHub-bound requests executed only inside the trusted broker.
use serde::Deserialize;
use url::Url;

use crate::catalog_github::*;
use crate::catalog_github_pr::{
    GitHubAppSigner, GitHubPrRevision, GitHubPublishedReview, GitHubReviewDraft,
    GitHubReviewPublishError,
};
use crate::catalog_github_tokens::{TokenResponse, credentials, oauth_error, validated_client_id};

#[derive(Debug)]
pub enum BrokerPublishFailure {
    Access,
    Review(GitHubReviewPublishError),
}

pub struct OfficialGitHubProvider {
    github: GitHubClient,
    signer: GitHubAppSigner,
    client_id: String,
    client_secret: String,
    callback: Url,
}

impl OfficialGitHubProvider {
    pub fn new(
        app_id: u64,
        pem: &str,
        client_id: &str,
        client_secret: &str,
        callback: Url,
    ) -> Result<Self, String> {
        let client_id = validated_client_id(client_id).map_err(|error| error.to_string())?;
        if !secret_shape(client_secret, 20) {
            return Err("Set the official GitHub App client secret on the broker.".into());
        }
        let mut github = GitHubClient::new()?;
        github.official = true;
        Ok(Self {
            github,
            signer: GitHubAppSigner::from_trusted_pem(app_id, pem)?,
            client_id: client_id.to_owned(),
            client_secret: client_secret.to_owned(),
            callback,
        })
    }

    #[cfg(test)]
    pub(crate) fn use_fixture(&mut self, mut client: GitHubClient) {
        client.official = true;
        self.github = client;
    }

    pub fn authorization_url(&self, state: &str, challenge: &str) -> String {
        let mut url =
            Url::parse("https://github.com/login/oauth/authorize").expect("static GitHub URL");
        url.query_pairs_mut().extend_pairs([
            ("client_id", self.client_id.as_str()),
            ("redirect_uri", self.callback.as_str()),
            ("state", state),
            ("code_challenge", challenge),
            ("code_challenge_method", "S256"),
        ]);
        url.into()
    }

    async fn oauth(&self, extra: Vec<(&'static str, String)>) -> Result<GitHubCredentials, String> {
        let client_id = self.client_id.clone();
        let secret = self.client_secret.clone();
        self.github
            .blocking(move |this| {
                let mut form = vec![
                    ("client_id", client_id.as_str()),
                    ("client_secret", secret.as_str()),
                ];
                form.extend(extra.iter().map(|(k, v)| (*k, v.as_str())));
                let response: TokenResponse = this.token_request(&form)?;
                if let Some(error) = response.error.as_deref() {
                    return Err(oauth_error(error));
                }
                let value = credentials(response)?;
                if value.refresh_token.is_none()
                    || value.expires_in_secs.is_none()
                    || value.refresh_expires_in_secs.is_none()
                {
                    return Err(GitHubFailure::Message(
                        "The official GitHub App must issue expiring user tokens.",
                    ));
                }
                Ok(value)
            })
            .await
    }

    pub async fn exchange(
        &self,
        code: String,
        verifier: String,
    ) -> Result<(GitHubIdentity, GitHubCredentials), String> {
        if !secret_shape(&code, 8) {
            return Err("GitHub did not return a valid authorization code.".into());
        }
        let credentials = self
            .oauth(vec![
                ("code", code),
                ("code_verifier", verifier),
                ("redirect_uri", self.callback.to_string()),
            ])
            .await?;
        let identity = self.github.identity(&credentials.access_token).await?;
        Ok((identity, credentials))
    }

    pub async fn refresh(&self, token: String) -> Result<GitHubCredentials, String> {
        self.oauth(vec![
            ("grant_type", "refresh_token".to_owned()),
            ("refresh_token", token),
        ])
        .await
    }

    pub fn github(&self) -> &GitHubClient {
        &self.github
    }

    pub async fn publish(
        &self,
        access: &str,
        installation: u64,
        repository: u64,
        number: u64,
        revision: &GitHubPrRevision,
        draft: GitHubReviewDraft,
    ) -> Result<GitHubPublishedReview, BrokerPublishFailure> {
        // User/installation intersection is checked on every write, not just at sign-in.
        // Listing a repo grants reads; acting as the app also requires collaborator write.
        self.assert_can_publish(access, installation, repository)
            .await
            .map_err(|_| BrokerPublishFailure::Access)?;
        let publisher = self
            .signer
            .mint_review_publisher(&self.github, installation, repository)
            .await
            .map_err(|_| BrokerPublishFailure::Access)?;
        publisher
            .publish_comment_review(number, revision, draft)
            .await
            .map_err(BrokerPublishFailure::Review)
    }

    /// Called before a review token is even minted. Exact stable repo identity is verified
    /// both from the installation intersection and from the user's repository role.
    async fn assert_can_publish(
        &self,
        token: &str,
        installation: u64,
        repository: u64,
    ) -> Result<(), String> {
        #[derive(Deserialize)]
        struct Role {
            id: u64,
            permissions: Permissions,
        }
        #[derive(Deserialize)]
        struct Permissions {
            #[serde(default)]
            push: bool,
        }
        let token = token.to_owned();
        self.github.blocking(move |this| {
            let budget = &mut Budget::new();
            let row = this.repository_sync(budget, &token, installation, repository)?;
            let role: Role = this.get(budget, &token, &format!("/repos/{}", row.full_name))?;
            if role.id != repository || !role.permissions.push {
                return Err(GitHubFailure::Message(
                    "Posting as Lynx requires write access to the selected repository on GitHub.",
                ));
            }
            Ok(())
        }).await
    }
}
