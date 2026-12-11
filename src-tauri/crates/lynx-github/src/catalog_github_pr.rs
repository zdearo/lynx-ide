//! Scoped PR data and a separate installation-only COMMENT review publisher.
//! This module is not a trigger implementation and does not grant, persist or
//! expose credentials. Descriptions and patch contents are untrusted data.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    sync::Arc,
};

use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use ring::{
    rand::SystemRandom,
    signature::{RSA_PKCS1_SHA256, RsaKeyPair},
};

use serde::{Deserialize, Serialize};
use specta::Type;

use super::catalog_github::{
    Budget, GITHUB_WEB, GitHubClient, GitHubFailure, GitHubRepository, ProviderResult,
    ReviewPostFailure, display_name, display_timestamp, invalid_reply, valid_full_name, valid_id,
    valid_owner,
};

const PAGE_SIZE: u32 = 10;
const MAX_PAGES: u32 = 10;
const MAX_PATCH_BYTES: usize = 12 * 1024;
const PAGE_PATCH_BYTES: usize = 24 * 1024;
const MAX_METADATA_BODY_BYTES: usize = 8 * 1024;
const MAX_COMMENT_BODY_BYTES: usize = 4 * 1024;
const MAX_REVIEW_BODY_BYTES: usize = 12 * 1024;
const MAX_COMMENTS: usize = 12;
const REVISION_CHANGED: &str =
    "The pull request changed. Read its latest head and base before continuing.";
const UNSCOPED: &str =
    "The publication credential must be scoped to the selected GitHub repository only.";
const ANCHOR_MISSING: &str =
    "An inline comment is not anchored in the visible patch for this revision.";

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GitHubPrRevision {
    pub head_sha: String,
    pub base_sha: String,
}

#[derive(Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitHubPullRequestDetails {
    pub repository: GitHubRepository,
    #[specta(type = f64)]
    pub id: u64,
    #[specta(type = f64)]
    pub number: u64,
    pub revision: GitHubPrRevision,
    pub title: String,
    pub body: String,
    pub body_truncated: bool,
    pub state: String,
    pub draft: bool,
    pub merged: bool,
    pub changed_files: u32,
    pub author: Option<String>,
    pub head_ref: String,
    pub base_ref: String,
    pub updated_at: String,
    pub url: String,
}

#[derive(Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitHubPullFilesPage {
    pub revision: GitHubPrRevision,
    pub page: u32,
    pub next_page: Option<u32>,
    pub max_pages: u32,
    pub total_changed_files: u32,
    /// True if additional rows exist beyond the connector's pagination cap.
    pub files_limited: bool,
    pub files: Vec<GitHubPullFile>,
}

#[derive(Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitHubPullFile {
    pub path: String,
    pub previous_path: Option<String>,
    pub status: String,
    pub additions: u32,
    pub deletions: u32,
    pub patch: Option<String>,
    pub patch_status: GitHubPatchStatus,
}

#[derive(Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum GitHubPatchStatus {
    Available,
    Unavailable,
    OmittedByLimit,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GitHubReviewDraft {
    pub body: String,
    #[serde(default)]
    pub comments: Vec<GitHubInlineComment>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GitHubInlineComment {
    pub path: String,
    pub line: u32,
    pub side: GitHubReviewSide,
    pub body: String,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize, Type)]
#[serde(rename_all = "UPPERCASE")]
pub enum GitHubReviewSide {
    Left,
    Right,
}

#[derive(Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitHubPublishedReview {
    #[specta(type = f64)]
    pub id: u64,
    pub commit_sha: String,
    pub url: String,
}

#[derive(Debug, Eq, PartialEq)]
pub enum GitHubReviewPublishError {
    /// There is no reason to believe GitHub has created a review.
    Refused(String),
    /// Do not send again automatically: the first request might have succeeded.
    Unconfirmed,
}

impl fmt::Display for GitHubReviewPublishError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(reason) => f.write_str(reason),
            Self::Unconfirmed => f.write_str(
                "GitHub did not confirm the review. Check the pull request before trying again.",
            ),
        }
    }
}

/// Construct only within a trusted server policy boundary, using a newly minted
/// installation token for the reviewed stable repo ID. Never use device-flow
/// credentials, model input, or the desktop renderer as a credential source.
/// Not Debug, Serialize, Deserialize or Type.
pub struct GitHubInstallationPublisher {
    client: GitHubClient,
    repository_id: u64,
    token: String,
}

/// Trusted publisher configuration only. Construct with the private PEM supplied
/// by the service's private store, outside bot folders and not from IPC or tools.
/// The signer never serializes, logs, stores or returns the key or App JWT.
pub struct GitHubAppSigner {
    app_id: u64,
    key: Arc<RsaKeyPair>,
}

#[derive(Deserialize)]
struct MintedInstallationToken {
    token: String,
    expires_at: String,
    permissions: BTreeMap<String, String>,
}

impl GitHubAppSigner {
    pub fn from_trusted_pem(app_id: u64, private_key_pem: &str) -> Result<Self, String> {
        const REFUSAL: &str = "Load the numeric GitHub App ID and its RSA private key from trusted publisher configuration.";
        if !valid_id(app_id) || private_key_pem.len() > 32 * 1024 {
            return Err(REFUSAL.into());
        }
        let mut rows = private_key_pem.trim().lines().map(str::trim);
        let (suffix, pkcs8) = match rows.next() {
            Some("-----BEGIN RSA PRIVATE KEY-----") => ("-----END RSA PRIVATE KEY-----", false),
            Some("-----BEGIN PRIVATE KEY-----") => ("-----END PRIVATE KEY-----", true),
            _ => return Err(REFUSAL.into()),
        };
        let mut contents = String::new();
        let mut ended = false;
        for line in rows {
            if line == suffix && !ended {
                ended = true;
            } else if ended || line.is_empty() || line.starts_with("-----") {
                return Err(REFUSAL.into());
            } else {
                contents.push_str(line);
            }
        }
        if !ended {
            return Err(REFUSAL.into());
        }
        let bytes = STANDARD.decode(contents).map_err(|_| REFUSAL)?;
        let key = if pkcs8 {
            RsaKeyPair::from_pkcs8(&bytes)
        } else {
            RsaKeyPair::from_der(&bytes)
        }
        .map_err(|_| REFUSAL)?;
        Ok(Self {
            app_id,
            key: Arc::new(key),
        })
    }

    /// The caller owns the exact installation+repository authorization and passes
    /// both stable IDs from trusted state, never from a bot. No generic mint API.
    pub async fn mint_review_publisher(
        &self,
        client: &GitHubClient,
        installation_id: u64,
        repository_id: u64,
    ) -> Result<GitHubInstallationPublisher, String> {
        let signer = Self {
            app_id: self.app_id,
            key: Arc::clone(&self.key),
        };
        client
            .blocking(move |client| {
                if !valid_id(installation_id) || !valid_id(repository_id) {
                    return Err(GitHubFailure::NotFound);
                }
                let mut budget = Budget::new();
                let now = chrono::Utc::now().timestamp();
                let jwt = signer.signed_claim(now)?;
                let scoped: MintedInstallationToken = client.mint_installation_review_token(
                    &mut budget,
                    &jwt,
                    installation_id,
                    repository_id,
                )?;
                let expires = chrono::DateTime::parse_from_rfc3339(&scoped.expires_at)
                    .map_err(|_| invalid_reply())?
                    .timestamp();
                if expires <= now
                    || expires > now.saturating_add(3720)
                    || !review_permissions(&scoped.permissions, !client.official)
                {
                    return Err(GitHubFailure::Message(UNSCOPED));
                }
                let publisher = GitHubInstallationPublisher {
                    client,
                    repository_id,
                    token: scoped.token,
                };
                publisher.sole_repository(&mut budget)?;
                Ok(publisher)
            })
            .await
    }

    fn signed_claim(&self, now: i64) -> ProviderResult<String> {
        let claims = serde_json::json!({"iat":now.saturating_sub(60), "exp":now.saturating_add(420), "iss":self.app_id.to_string()});
        let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
        let mut signed = format!("{header}.{}", URL_SAFE_NO_PAD.encode(claims.to_string()));
        let mut signature = vec![0_u8; self.key.public().modulus_len()];
        self.key
            .sign(
                &RSA_PKCS1_SHA256,
                &SystemRandom::new(),
                signed.as_bytes(),
                &mut signature,
            )
            .map_err(|_| GitHubFailure::Message("Could not sign a GitHub App authorization."))?;
        signed.push('.');
        URL_SAFE_NO_PAD.encode_string(signature, &mut signed);
        Ok(signed)
    }
}

fn review_permissions(permissions: &BTreeMap<String, String>, contents: bool) -> bool {
    (!contents
        || permissions
            .get("contents")
            .is_some_and(|value| value == "read"))
        && permissions
            .get("pull_requests")
            .is_some_and(|value| value == "write")
        && permissions.iter().all(|(name, value)| {
            matches!(
                (name.as_str(), value.as_str()),
                ("metadata", "read") | ("pull_requests", "write")
            ) || (contents && name == "contents" && value == "read")
        })
}

#[derive(Deserialize)]
struct InstallationRepoList {
    total_count: u32,
    repositories: Vec<InstallationRepo>,
}

#[derive(Deserialize)]
struct InstallationRepo {
    id: u64,
    full_name: String,
}

#[derive(Deserialize)]
struct PullRevision {
    sha: String,
    #[serde(rename = "ref")]
    ref_name: String,
}

#[derive(Deserialize)]
struct PullBase {
    #[serde(flatten)]
    revision: PullRevision,
    repo: InstallationRepo,
}

#[derive(Deserialize)]
struct User {
    login: String,
}

#[derive(Deserialize)]
struct Pull {
    id: u64,
    number: u64,
    title: String,
    body: Option<String>,
    state: String,
    draft: bool,
    merged: bool,
    changed_files: u32,
    user: Option<User>,
    updated_at: String,
    head: PullRevision,
    base: PullBase,
}

#[derive(Deserialize)]
struct FileResponse {
    filename: String,
    previous_filename: Option<String>,
    status: String,
    additions: u32,
    deletions: u32,
    patch: Option<String>,
}

#[derive(Serialize)]
struct ReviewSubmission {
    // These fields are constructed by the publisher and never deserialized from a draft.
    event: &'static str,
    commit_id: String,
    body: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    comments: Vec<GitHubInlineComment>,
}

#[derive(Deserialize)]
struct ReviewResponse {
    id: u64,
    state: String,
    commit_id: String,
    pull_request_url: String,
}

#[derive(Clone, Copy)]
enum ReadCredential<'a> {
    User(&'a str),
    Installation(&'a str),
}

impl ReadCredential<'_> {
    fn get<T: serde::de::DeserializeOwned>(
        self,
        client: &GitHubClient,
        budget: &mut Budget,
        path: &str,
    ) -> ProviderResult<T> {
        match self {
            Self::User(token) => client.get(budget, token, path),
            Self::Installation(token) => client.get_installation(budget, token, path),
        }
    }
}

impl GitHubClient {
    pub async fn pull_request(
        &self,
        token: &str,
        installation_id: u64,
        repository_id: u64,
        number: u64,
    ) -> Result<GitHubPullRequestDetails, String> {
        let token = token.to_owned();
        self.blocking(move |client| {
            let mut budget = Budget::new();
            let repo =
                client.repository_sync(&mut budget, &token, installation_id, repository_id)?;
            let library = PullReader::new(
                &client,
                ReadCredential::User(&token),
                repo.id,
                &repo.full_name,
                number,
            )?;
            library.read(&mut budget).map(|row| row.public(repo))
        })
        .await
    }

    pub async fn pull_request_files(
        &self,
        token: &str,
        installation_id: u64,
        repository_id: u64,
        number: u64,
        revision: &GitHubPrRevision,
        page: u32,
    ) -> Result<GitHubPullFilesPage, String> {
        let token = token.to_owned();
        let revision = revision.clone();
        self.blocking(move |client| {
            validate_file_page(page)?;
            validate_revision(&revision)?;
            let mut budget = Budget::new();
            let repo =
                client.repository_sync(&mut budget, &token, installation_id, repository_id)?;
            let library = PullReader::new(
                &client,
                ReadCredential::User(&token),
                repo.id,
                &repo.full_name,
                number,
            )?;
            let before = library.read(&mut budget)?;
            before.matches_revision(&revision)?;
            let files = library.file_page(&mut budget, &before, page)?;
            let current_repo =
                client.repository_sync(&mut budget, &token, installation_id, repository_id)?;
            if current_repo.full_name != repo.full_name || current_repo.private != repo.private {
                return Err(GitHubFailure::NotFound);
            }
            let after = library.read(&mut budget)?;
            if before.id != after.id || before.changed_files != after.changed_files {
                return Err(GitHubFailure::Message(REVISION_CHANGED));
            }
            after.matches_revision(&revision)?;
            Ok(public_files(revision, page, before.changed_files, files))
        })
        .await
    }
}

struct PullReader<'a> {
    client: &'a GitHubClient,
    credential: ReadCredential<'a>,
    repository_id: u64,
    full_name: &'a str,
    number: u64,
}

impl<'a> PullReader<'a> {
    fn new(
        client: &'a GitHubClient,
        credential: ReadCredential<'a>,
        repository_id: u64,
        full_name: &'a str,
        number: u64,
    ) -> ProviderResult<Self> {
        if !valid_id(repository_id) || !valid_full_name(full_name) || !valid_id(number) {
            return Err(GitHubFailure::NotFound);
        }
        Ok(Self {
            client,
            credential,
            repository_id,
            full_name,
            number,
        })
    }

    fn api_path(&self) -> String {
        format!("/repos/{}/pulls/{}", self.full_name, self.number)
    }

    fn read(&self, budget: &mut Budget) -> ProviderResult<Pull> {
        let row: Pull = self.credential.get(self.client, budget, &self.api_path())?;
        if !valid_id(row.id)
            || row.number != self.number
            || row.base.repo.id != self.repository_id
            || row.base.repo.full_name != self.full_name
            || !is_sha(&row.head.sha)
            || !is_sha(&row.base.revision.sha)
            || !matches!(row.state.as_str(), "open" | "closed")
        {
            return Err(GitHubFailure::NotFound);
        }
        Ok(row)
    }

    fn file_page(
        &self,
        budget: &mut Budget,
        pr: &Pull,
        page: u32,
    ) -> ProviderResult<Vec<FileResponse>> {
        validate_file_page(page)?;
        let count = pr
            .changed_files
            .saturating_sub((page - 1) * PAGE_SIZE)
            .min(PAGE_SIZE);
        if count == 0 {
            return Ok(Vec::new());
        }
        let path = format!("{}/files?per_page={PAGE_SIZE}&page={page}", self.api_path());
        let files: Vec<FileResponse> = self.credential.get(self.client, budget, &path)?;
        let mut seen = BTreeSet::new();
        if files.len() != count as usize
            || files.iter().any(|file| {
                !valid_path(&file.filename)
                    || file
                        .previous_filename
                        .as_deref()
                        .is_some_and(|path| !valid_path(path))
                    || !seen.insert(file.filename.as_str())
            })
        {
            return Err(invalid_reply());
        }
        Ok(files)
    }
}

impl Pull {
    fn matches_revision(&self, revision: &GitHubPrRevision) -> ProviderResult<()> {
        if self.head.sha != revision.head_sha || self.base.revision.sha != revision.base_sha {
            return Err(GitHubFailure::Message(REVISION_CHANGED));
        }
        Ok(())
    }

    fn public(self, repository: GitHubRepository) -> GitHubPullRequestDetails {
        let url = format!("{GITHUB_WEB}/{}/pull/{}", repository.full_name, self.number);
        let raw = self.body.as_deref().unwrap_or_default();
        let end = raw.floor_char_boundary(MAX_METADATA_BODY_BYTES.min(raw.len()));
        GitHubPullRequestDetails {
            id: self.id,
            number: self.number,
            repository,
            revision: GitHubPrRevision {
                head_sha: self.head.sha,
                base_sha: self.base.revision.sha,
            },
            title: display_name(&self.title, "Pull request"),
            body: raw[..end].to_owned(),
            body_truncated: end < raw.len(),
            author: self
                .user
                .map(|user| user.login)
                .filter(|login| valid_owner(login)),
            state: self.state,
            draft: self.draft,
            merged: self.merged,
            changed_files: self.changed_files,
            head_ref: display_name(&self.head.ref_name, "Unknown branch"),
            base_ref: display_name(&self.base.revision.ref_name, "Unknown branch"),
            updated_at: display_timestamp(&self.updated_at),
            url,
        }
    }
}

fn public_files(
    revision: GitHubPrRevision,
    page: u32,
    total: u32,
    files: Vec<FileResponse>,
) -> GitHubPullFilesPage {
    let mut remaining = PAGE_PATCH_BYTES;
    let files = files
        .into_iter()
        .map(|file| {
            let (patch, patch_status) = match file.patch {
                Some(patch)
                    if !patch.is_empty()
                        && patch.len() <= remaining
                        && patch.len() <= MAX_PATCH_BYTES =>
                {
                    remaining -= patch.len();
                    (Some(patch), GitHubPatchStatus::Available)
                }
                Some(patch) if !patch.is_empty() => (None, GitHubPatchStatus::OmittedByLimit),
                _ => (None, GitHubPatchStatus::Unavailable),
            };
            GitHubPullFile {
                path: file.filename,
                previous_path: file.previous_filename,
                status: display_name(&file.status, "unknown"),
                additions: file.additions,
                deletions: file.deletions,
                patch,
                patch_status,
            }
        })
        .collect();
    GitHubPullFilesPage {
        revision,
        page,
        next_page: (page < MAX_PAGES && page * PAGE_SIZE < total).then_some(page + 1),
        max_pages: MAX_PAGES,
        total_changed_files: total,
        files_limited: total > MAX_PAGES * PAGE_SIZE,
        files,
    }
}

impl GitHubInstallationPublisher {
    #[cfg(test)]
    pub fn from_trusted_installation_token(
        client: GitHubClient,
        repository_id: u64,
        token: String,
    ) -> Result<Self, String> {
        super::catalog_github::validate_installation_token(&token)
            .map_err(|error| error.to_string())?;
        if !valid_id(repository_id) {
            return Err(UNSCOPED.into());
        }
        Ok(Self {
            client,
            repository_id,
            token,
        })
    }

    fn sole_repository(&self, budget: &mut Budget) -> ProviderResult<InstallationRepo> {
        let granted: InstallationRepoList = self.client.get_installation(
            budget,
            &self.token,
            "/installation/repositories?per_page=2&page=1",
        )?;
        let [repo] = granted.repositories.as_slice() else {
            return Err(GitHubFailure::Message(UNSCOPED));
        };
        if granted.total_count != 1
            || repo.id != self.repository_id
            || !valid_full_name(&repo.full_name)
        {
            return Err(GitHubFailure::Message(UNSCOPED));
        }
        granted
            .repositories
            .into_iter()
            .next()
            .ok_or(GitHubFailure::Message(UNSCOPED))
    }

    pub async fn publish_comment_review(
        &self,
        number: u64,
        revision: &GitHubPrRevision,
        draft: GitHubReviewDraft,
    ) -> Result<GitHubPublishedReview, GitHubReviewPublishError> {
        validate_draft(revision, &draft).map_err(refusal)?;
        let publisher = Self {
            client: self.client.clone(),
            repository_id: self.repository_id,
            token: self.token.clone(),
        };
        let revision = revision.clone();
        // If the call is abandoned after posting, GitHub may still have received it.
        // The owner of the delivery/job must record an in-flight state before this call.
        tokio::task::spawn_blocking(move || publisher.publish_sync(number, revision, draft))
            .await
            .map_err(|_| GitHubReviewPublishError::Unconfirmed)?
    }

    fn publish_sync(
        &self,
        number: u64,
        revision: GitHubPrRevision,
        draft: GitHubReviewDraft,
    ) -> Result<GitHubPublishedReview, GitHubReviewPublishError> {
        if !valid_id(number) {
            return Err(refusal(GitHubFailure::NotFound));
        }
        let mut budget = Budget::new();
        let repo = self.sole_repository(&mut budget).map_err(refusal)?;
        let client = &self.client;
        let token = &self.token;
        let repository_id = self.repository_id;
        let library = PullReader::new(
            client,
            ReadCredential::Installation(token),
            repository_id,
            &repo.full_name,
            number,
        )
        .map_err(refusal)?;
        let before = library.read(&mut budget).map_err(refusal)?;
        before.matches_revision(&revision).map_err(refusal)?;
        if before.state != "open" {
            return Err(refusal(GitHubFailure::Message(
                "The pull request is no longer open.",
            )));
        }
        if !draft.comments.is_empty() {
            validate_anchors(&library, &mut budget, &before, &draft.comments).map_err(refusal)?;
            let latest = library.read(&mut budget).map_err(refusal)?;
            latest.matches_revision(&revision).map_err(refusal)?;
            if latest.id != before.id
                || latest.state != "open"
                || latest.changed_files != before.changed_files
            {
                return Err(refusal(GitHubFailure::Message(REVISION_CHANGED)));
            }
        }
        let body = ReviewSubmission {
            event: "COMMENT",
            commit_id: revision.head_sha,
            body: draft.body,
            comments: draft.comments,
        };
        let posted: ReviewResponse = client
            .post_installation_review(&mut budget, token, &repo.full_name, number, &body)
            .map_err(|error| match error {
                ReviewPostFailure::Refused(error) => refusal(error),
                ReviewPostFailure::Unconfirmed => GitHubReviewPublishError::Unconfirmed,
            })?;
        if !valid_id(posted.id)
            || posted.commit_id != body.commit_id
            || posted.state != "COMMENTED"
            || posted.pull_request_url
                != format!(
                    "https://api.github.com/repos/{}/pulls/{number}",
                    repo.full_name
                )
        {
            return Err(GitHubReviewPublishError::Unconfirmed);
        }
        Ok(GitHubPublishedReview {
            id: posted.id,
            commit_sha: posted.commit_id,
            url: format!(
                "{GITHUB_WEB}/{}/pull/{number}#pullrequestreview-{}",
                repo.full_name, posted.id
            ),
        })
    }
}

fn refusal(error: GitHubFailure) -> GitHubReviewPublishError {
    GitHubReviewPublishError::Refused(error.to_string())
}

pub fn check_review_draft(
    revision: &GitHubPrRevision,
    draft: &GitHubReviewDraft,
) -> Result<(), String> {
    validate_draft(revision, draft).map_err(|error| error.to_string())
}

fn validate_draft(revision: &GitHubPrRevision, draft: &GitHubReviewDraft) -> ProviderResult<()> {
    validate_revision(revision)?;
    let mut seen = BTreeSet::new();
    if draft.comments.len() > MAX_COMMENTS
        || !valid_body(&draft.body, MAX_REVIEW_BODY_BYTES)
        || draft.comments.iter().any(|comment| {
            !valid_path(&comment.path)
                || comment.line == 0
                || !valid_body(&comment.body, MAX_COMMENT_BODY_BYTES)
                || !seen.insert((comment.path.as_str(), comment.line, comment.side))
        })
    {
        return Err(GitHubFailure::Message(
            "A comment-only review needs a bounded, non-empty body and unique inline comments.",
        ));
    }
    Ok(())
}

fn validate_anchors(
    library: &PullReader<'_>,
    budget: &mut Budget,
    pr: &Pull,
    comments: &[GitHubInlineComment],
) -> ProviderResult<()> {
    let mut pending: BTreeSet<_> = comments
        .iter()
        .map(|comment| comment.path.as_str())
        .collect();
    for page in 1..=pr.changed_files.div_ceil(PAGE_SIZE).min(MAX_PAGES) {
        for file in library.file_page(budget, pr, page)? {
            if !pending.remove(file.filename.as_str()) {
                continue;
            }
            let anchors = file
                .patch
                .as_deref()
                .filter(|patch| patch.len() <= MAX_PATCH_BYTES)
                .and_then(patch_anchors)
                .ok_or(GitHubFailure::Message(ANCHOR_MISSING))?;
            if comments
                .iter()
                .filter(|comment| comment.path == file.filename)
                .any(|comment| !anchors.contains(&(comment.side, comment.line)))
            {
                return Err(GitHubFailure::Message(ANCHOR_MISSING));
            }
        }
        if pending.is_empty() {
            return Ok(());
        }
    }
    Err(GitHubFailure::Message(ANCHOR_MISSING))
}

fn patch_anchors(patch: &str) -> Option<BTreeSet<(GitHubReviewSide, u32)>> {
    struct Hunk {
        left: u32,
        right: u32,
        left_remaining: u32,
        right_remaining: u32,
    }
    impl Hunk {
        fn complete(&self) -> bool {
            self.left_remaining == 0 && self.right_remaining == 0
        }
    }
    let mut anchors = BTreeSet::new();
    let mut hunk: Option<Hunk> = None;
    for line in patch.lines() {
        if let Some(header) = line.strip_prefix("@@ ") {
            if hunk.as_ref().is_some_and(|hunk| !hunk.complete()) {
                return None;
            }
            let (range, _) = header.split_once(" @@")?;
            let (left, right) = range.split_once(' ')?;
            let (left, left_remaining) = hunk_range(left.strip_prefix('-')?)?;
            let (right, right_remaining) = hunk_range(right.strip_prefix('+')?)?;
            hunk = Some(Hunk {
                left,
                right,
                left_remaining,
                right_remaining,
            });
            continue;
        }
        let current = hunk.as_mut()?;
        match line.as_bytes().first().copied()? {
            b' ' => {
                // In GitHub's API context lines use RIGHT.
                anchors.insert((GitHubReviewSide::Right, current.right));
                advance(&mut current.left, &mut current.left_remaining)?;
                advance(&mut current.right, &mut current.right_remaining)?;
            }
            b'-' => {
                anchors.insert((GitHubReviewSide::Left, current.left));
                advance(&mut current.left, &mut current.left_remaining)?;
            }
            b'+' => {
                anchors.insert((GitHubReviewSide::Right, current.right));
                advance(&mut current.right, &mut current.right_remaining)?;
            }
            b'\\' if line == "\\ No newline at end of file" => {}
            _ => return None,
        }
    }
    hunk.filter(Hunk::complete).map(|_| anchors)
}

fn hunk_range(value: &str) -> Option<(u32, u32)> {
    let (start, count) = value.split_once(',').unwrap_or((value, "1"));
    let start: u32 = start.parse().ok()?;
    let count: u32 = count.parse().ok()?;
    if (count > 0 && start == 0) || start.checked_add(count).is_none() {
        return None;
    }
    Some((start, count))
}

fn advance(position: &mut u32, count: &mut u32) -> Option<()> {
    *count = count.checked_sub(1)?;
    *position = position.checked_add(1)?;
    Some(())
}

fn validate_file_page(page: u32) -> ProviderResult<()> {
    if !(1..=MAX_PAGES).contains(&page) {
        return Err(GitHubFailure::Message(
            "GitHub pull request files are available in pages 1 through 10.",
        ));
    }
    Ok(())
}

fn validate_revision(revision: &GitHubPrRevision) -> ProviderResult<()> {
    if !is_sha(&revision.head_sha) || !is_sha(&revision.base_sha) {
        return Err(GitHubFailure::Message(
            "A complete GitHub head and base SHA are required.",
        ));
    }
    Ok(())
}

fn is_sha(sha: &str) -> bool {
    sha.len() == 40
        && sha
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        && sha.bytes().any(|byte| byte != b'0')
}

fn valid_path(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 1024
        && !value.chars().any(char::is_control)
        && value
            .split('/')
            .all(|part| !matches!(part, "" | "." | ".."))
}

fn valid_body(value: &str, max: usize) -> bool {
    !value.trim().is_empty()
        && value.len() <= max
        && !value
            .chars()
            .any(|ch| ch.is_control() && !matches!(ch, '\r' | '\n' | '\t'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog_github::tests::{
        ACCESS, Fixture, Request, Response, good_permissions, runtime,
    };
    use serde_json::{Value, json};
    use std::sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    };

    const INSTALL: &str = "ghs_007_fixturenotasecret.fake-signature.fake-content";
    const HEAD: &str = "1234512345123451234512345123451234512345";
    const BASE: &str = "6789067890678906789067890678906789067890";
    const SHIFTED: &str = "3333333333333333333333333333333333333333";
    const PATCH: &str = "@@ -3,2 +7,2 @@\n scope\n-removed\n+inserted";
    const ROOT: &str = "/repos/acme/demo/pulls/7";

    fn fixture_pr(changed_files: u32, baseline: &str) -> Response {
        Response::json(json!({
            "id": 222, "number": 7, "title": "Fixture", "body": "Fixture description", "state": "open", "merged": false,
            "draft": false, "changed_files": changed_files, "updated_at": "2026-12-11T08:00:00Z",
            "user": {"login": "fixture-user"}, "head": {"sha": HEAD, "ref": "topic"},
            "base": {"sha": baseline, "ref": "main", "repo":{"id": 11, "full_name": "acme/demo"}},
            "html_url": "https://unrequested.invalid/redirect"
        }))
    }

    fn file(path: &str, patch: Option<&str>) -> Value {
        json!({"filename":path, "status":"modified", "additions":1, "deletions":1, "patch":patch})
    }

    fn revision() -> GitHubPrRevision {
        GitHubPrRevision {
            head_sha: HEAD.into(),
            base_sha: BASE.into(),
        }
    }

    fn draft() -> GitHubReviewDraft {
        GitHubReviewDraft {
            body: "Verified manually in the isolated fixture.".into(),
            comments: vec![GitHubInlineComment {
                path: "src/main.rs".into(),
                line: 8,
                side: GitHubReviewSide::Right,
                body: "This is a scoped inline fixture comment.".into(),
            }],
        }
    }

    fn user_route(request: &Request, changed_files: u32) -> Response {
        assert_eq!(request.method, "GET");
        assert!(
            request
                .authorization
                .as_ref()
                .is_some_and(|value| value == &format!("Bearer {ACCESS}"))
        );
        match request.target.split('?').next().unwrap() {
            "/user/installations" => Response::json(
                json!({"total_count":1,"installations":[{"id":10,"permissions":good_permissions()}]}),
            ),
            "/user/installations/10/repositories" => Response::json(
                json!({"total_count":1,"repositories":[{"id":11,"full_name":"acme/demo","private":true}]}),
            ),
            ROOT => fixture_pr(changed_files, BASE),
            path if path == format!("{ROOT}/files") => {
                let page = request.target.ends_with("page=1");
                let big = "a".repeat(MAX_PATCH_BYTES + 1);
                Response::json(Value::Array(
                    (0..10)
                        .map(|i| {
                            let path = format!("file-{i}.rs");
                            file(
                                &path,
                                if !page || i == 3 {
                                    None
                                } else if i == 0 {
                                    Some(&big)
                                } else {
                                    Some(PATCH)
                                },
                            )
                        })
                        .collect(),
                ))
            }
            _ => panic!("unexpected fixture route"),
        }
    }

    #[test]
    fn scoped_pr_metadata_and_file_pages_use_the_reviewed_revision_and_disclose_limits() {
        let fixture = Fixture::start(|request| user_route(&request, 102));
        let client = fixture.client();
        runtime().block_on(async {
            let result = client.pull_request(ACCESS, 10, 11, 7).await.unwrap();
            assert_eq!(result.revision, revision());
            assert_eq!(result.url, "https://github.com/acme/demo/pull/7");
            assert_eq!(result.author.as_deref(), Some("fixture-user"));
            assert_eq!(result.body, "Fixture description");
            assert!(client.pull_request(ACCESS, 10, 99, 7).await.is_err());
            let files = client
                .pull_request_files(ACCESS, 10, 11, 7, &result.revision, 1)
                .await
                .unwrap();
            assert!(files.files_limited);
            assert_eq!((files.total_changed_files, files.next_page), (102, Some(2)));
            assert!(matches!(
                files.files[0].patch_status,
                GitHubPatchStatus::OmittedByLimit
            ));
            assert!(matches!(
                files.files[1].patch_status,
                GitHubPatchStatus::Available
            ));
            assert!(matches!(
                files.files[3].patch_status,
                GitHubPatchStatus::Unavailable
            ));
            let capped = client
                .pull_request_files(ACCESS, 10, 11, 7, &result.revision, 10)
                .await
                .unwrap();
            assert!(capped.files_limited);
            assert_eq!(capped.next_page, None);
            assert!(
                client
                    .pull_request_files(ACCESS, 10, 11, 7, &result.revision, 11)
                    .await
                    .is_err()
            );
        });
    }

    #[test]
    fn scoped_file_read_refuses_a_base_change_after_listing_files() {
        let mut reads = 0;
        let fixture = Fixture::start(move |request| {
            if request.target == ROOT {
                reads += 1;
                if reads > 1 {
                    return fixture_pr(10, SHIFTED);
                }
            }
            user_route(&request, 10)
        });
        let client = fixture.client();
        runtime().block_on(async {
            let Err(message) = client
                .pull_request_files(ACCESS, 10, 11, 7, &revision(), 1)
                .await
            else {
                panic!("a moved base was accepted")
            };
            assert_eq!(message, REVISION_CHANGED);
        });
    }

    #[test]
    fn publisher_accepts_only_a_single_repo_installation_and_valid_comment_anchor() {
        let posts = Arc::new(AtomicU32::new(0));
        let seen_posts = Arc::clone(&posts);
        let fixture = Fixture::start(move |request| {
            assert!(
                request
                    .authorization
                    .as_ref()
                    .is_some_and(|value| value == &format!("Bearer {INSTALL}"))
            );
            match request.target.split('?').next().unwrap() {
                "/installation/repositories" => Response::json(
                    json!({"total_count":1,"repositories":[{"id":11,"full_name":"acme/demo"}]}),
                ),
                ROOT => fixture_pr(1, BASE),
                path if path == format!("{ROOT}/files") => {
                    Response::json(json!([file("src/main.rs", Some(PATCH))]))
                }
                path if path == format!("{ROOT}/reviews") => {
                    assert_eq!(request.method, "POST");
                    assert_eq!(seen_posts.fetch_add(1, Ordering::Relaxed), 0);
                    let body: Value = serde_json::from_str(&request.body).unwrap();
                    assert_eq!(body["event"], "COMMENT");
                    assert_eq!(body["commit_id"], HEAD);
                    assert_eq!(body["comments"][0]["side"], "RIGHT");
                    assert_eq!(body["comments"][0]["line"], 8);
                    assert!(!request.body.contains(INSTALL));
                    Response::json(
                        json!({"id":38,"state":"COMMENTED","commit_id":HEAD,"pull_request_url":format!("https://api.github.com{ROOT}")}),
                    )
                }
                _ => panic!("unexpected write fixture route"),
            }
        });
        let client = fixture.client();
        assert!(
            GitHubInstallationPublisher::from_trusted_installation_token(
                client.clone(),
                11,
                ACCESS.into()
            )
            .is_err()
        );
        let wrong_repo = GitHubInstallationPublisher::from_trusted_installation_token(
            client.clone(),
            99,
            INSTALL.into(),
        )
        .unwrap();
        let publisher = GitHubInstallationPublisher::from_trusted_installation_token(
            client,
            11,
            INSTALL.into(),
        )
        .unwrap();
        runtime().block_on(async {
            assert!(
                wrong_repo
                    .publish_comment_review(7, &revision(), draft())
                    .await
                    .is_err()
            );
            let mut outdated = revision();
            outdated.base_sha = SHIFTED.into();
            assert!(
                publisher
                    .publish_comment_review(7, &outdated, draft())
                    .await
                    .is_err()
            );
            let mut mismatched = draft();
            mismatched.comments[0].line = 99;
            assert!(
                publisher
                    .publish_comment_review(7, &revision(), mismatched)
                    .await
                    .is_err()
            );
            assert_eq!(posts.load(Ordering::Relaxed), 0);
            let result = publisher
                .publish_comment_review(7, &revision(), draft())
                .await
                .unwrap();
            assert_eq!(
                result.url,
                "https://github.com/acme/demo/pull/7#pullrequestreview-38"
            );
            assert_eq!(posts.load(Ordering::Relaxed), 1);
        });
    }

    #[test]
    fn uncertain_submit_is_not_retried_and_broad_tokens_are_refused() {
        let posts = Arc::new(AtomicU32::new(0));
        let seen_posts = Arc::clone(&posts);
        let mut scopes = 0;
        let fixture = Fixture::start(move |request| {
            match request.target.split('?').next().unwrap() {
                "/installation/repositories" => {
                    scopes += 1;
                    let count = if scopes == 1 { 2 } else { 1 };
                    Response::json(
                        json!({"total_count":count,"repositories":[{"id":11,"full_name":"acme/demo"}]}),
                    )
                }
                ROOT => fixture_pr(1, BASE),
                path if path == format!("{ROOT}/reviews") => {
                    assert_eq!(seen_posts.fetch_add(1, Ordering::Relaxed), 0);
                    Response(502, vec![], Vec::new())
                }
                _ => panic!("unexpected route"),
            }
        });
        let publisher = GitHubInstallationPublisher::from_trusted_installation_token(
            fixture.client(),
            11,
            INSTALL.into(),
        )
        .unwrap();
        runtime().block_on(async {
            let body_only = || GitHubReviewDraft {
                body: "Fixture".into(),
                comments: Vec::new(),
            };
            let Err(error) = publisher
                .publish_comment_review(7, &revision(), body_only())
                .await
            else {
                panic!("broad token was accepted")
            };
            assert!(matches!(error, GitHubReviewPublishError::Refused(_)));
            let Err(error) = publisher
                .publish_comment_review(7, &revision(), body_only())
                .await
            else {
                panic!("uncertain write was accepted")
            };
            assert_eq!(error, GitHubReviewPublishError::Unconfirmed);
            assert_eq!(posts.load(Ordering::Relaxed), 1);
        });
    }

    // Locally generated fixture key. Never registered with GitHub, only used
    // to check the RS256 wire claim against localhost in this test.
    const FIXTURE_KEY_DER_B64: &str = concat!(
        "MIIEpAIBAAKCAQEAj6UpjDOvN6MuvztLIOrcscv3vuik23KyVuBajEQUJsiU5h3I",
        "D5zTiCqPcX8w6w3GwfgitEZMIKWm/n9BV95J5KhGnGjAOur4qsSZQFXNTebJCmxN",
        "2/2upNiTxsWy3d17U1Gal0w5+fQZgAbTykZ/3z2626TzshLdwKGgZZ5QjdSosjRC",
        "RaVQyQ2z7Z+QXPZ6gjfW4sBrbSZdwVSneW2XeNjSWuzaClOfUpBLhHVUZG8OGZNF",
        "A/+CUHPc7tBxyJIYulHcHBjQ8E9XLCGle2GbgyVrI7Qc/MKcrQNUSrY7pbfoJpbx",
        "5qSTIoZh8iFj1BaXZqj86AJZNVwK9E9apvDx9wIDAQABAoIBAAyM46pqQZ7c1RLE",
        "PXYszweByK2Xaf/6b3aDt6WVtSUGVWwdogMrMpgtD8dc04tV8s2zvmR919zqXELU",
        "H4Nr2ozt3u1/gXwkV4GkF7e1R3DM/ze36r2T1pR0j8TINS6JUWMgOB+L+2zJVQkI",
        "j6yWqEl6/T5/lQMz/sf71yXJxUP+9Q/l9h4I/NfqEpAankUrL0zzUJKGqwgnFp26",
        "+y4Tmu94YKqxSoDHWEJ3b2EYlLbN40xGb3BUqUDu0ymqozQxuqbCqw3FUxZAaJl3",
        "AiuwMZEtmNoDH/juM/XGcJ2qx0GKbgxOB7ve/nLTbRpzioKw6YDZZQXSXneiUY6r",
        "rd1fQqECgYEAxbPT6FQaJ1DX+ybD7z/BndP8pU/h5qI8rzc7AR3M9guCzV1JurOv",
        "WFiFTI5nc4uV0S12OVu4su5yQaglNUGy5y6RgEwtnGGuXoUpLRfcl+XA3SaHjmu4",
        "+lQWIwy0SONIvbxRzFy8oQJrpGto3qwyb7g97bc2TgWtazahi3kVuKkCgYEAugCn",
        "y2nZXMEiB129kZCq9ePajjduDWJ3/7F2J8k3nDFePV1nhHcyOXu197HUv+E6ElpJ",
        "aLSzeE8ixp8FgiUv5iVPbwRjs150rAccbpx2NEkcNxfpIyy0SnOk7RoW1JygAW3u",
        "xLRvk565XmRyBEvF7GiiDmu/9aL+mUI6hvkM2Z8CgYA3woRd3nqR5CdGWqSgceb1",
        "0LhNF76rAc8DzBwEMJeCPbTinxEQa2VlEXJnKTLcT94tZRkXDFuHe+EVy4rS/niq",
        "42N+P/4NQS+g0QXQBg7deJtwxFEvRgqh791efVLLy+7UNK0Naop5Dum1MeYeB4si",
        "H2C4Dxht4QQMXRgq8jfCIQKBgQCkcmvnhd/tB7vkM1ak2fisiRTz48HjB4n8gJNs",
        "PZRy/ZrKOkiJbzDybZPGOG1Wb/R9wWFht1FtLtoaLQIbvHEK0zXVe1YCgaI5bdgP",
        "WzmOpIzTkMpIlP+ZS4EnN4ez1f4JBX6yXqy/IPfWoovDjJKinyeYBF+k9sSOD2Xb",
        "a1mXFQKBgQCVScw5xXwKZEjLcVzJdu0H3avvPfJOE4+370azX39JVjXnz4QH4R1i",
        "C6xxVkQJyeGDTCIJWcuzxH5wMxWiU5oBcUJZmo9rA/b87a3rbDHDj3ZDkk4jKzs0",
        "bk8PodjBll48FfYiXiOS3uwsJNhl1E158yK6NuVxSzUhofbSUYLtoA==",
    );
    const FIXTURE_PUBLIC_DER_B64: &str = concat!(
        "MIIBCgKCAQEAj6UpjDOvN6MuvztLIOrcscv3vuik23KyVuBajEQUJsiU5h3ID5zT",
        "iCqPcX8w6w3GwfgitEZMIKWm/n9BV95J5KhGnGjAOur4qsSZQFXNTebJCmxN2/2u",
        "pNiTxsWy3d17U1Gal0w5+fQZgAbTykZ/3z2626TzshLdwKGgZZ5QjdSosjRCRaVQ",
        "yQ2z7Z+QXPZ6gjfW4sBrbSZdwVSneW2XeNjSWuzaClOfUpBLhHVUZG8OGZNFA/+C",
        "UHPc7tBxyJIYulHcHBjQ8E9XLCGle2GbgyVrI7Qc/MKcrQNUSrY7pbfoJpbx5qST",
        "IoZh8iFj1BaXZqj86AJZNVwK9E9apvDx9wIDAQAB",
    );

    #[test]
    fn trusted_signer_mints_exact_repo_and_refuses_unrequested_permissions() {
        let pem = format!(
            "-----BEGIN RSA PRIVATE KEY-----\n{FIXTURE_KEY_DER_B64}\n-----END RSA PRIVATE KEY-----"
        );
        let signer = GitHubAppSigner::from_trusted_pem(489, &pem).unwrap();
        assert!(GitHubAppSigner::from_trusted_pem(0, &pem).is_err());
        assert!(GitHubAppSigner::from_trusted_pem(489, "not a key").is_err());
        let mut minted = 0;
        let fixture = Fixture::start(move |request| {
            let authorization = request.authorization.unwrap();
            let token = authorization.strip_prefix("Bearer ").unwrap();
            match request.target.as_str() {
                "/app/installations/10/access_tokens" => {
                    assert_eq!(request.method, "POST");
                    assert_eq!(
                        serde_json::from_str::<Value>(&request.body).unwrap(),
                        json!({
                            "repository_ids":[11],"permissions":{"contents":"read","pull_requests":"write"}
                        })
                    );
                    let (signed, signature) = token.rsplit_once('.').unwrap();
                    let (header, claims) = signed.split_once('.').unwrap();
                    assert_eq!(
                        serde_json::from_slice::<Value>(&URL_SAFE_NO_PAD.decode(header).unwrap())
                            .unwrap()["alg"],
                        "RS256"
                    );
                    let claims: Value =
                        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(claims).unwrap()).unwrap();
                    assert_eq!(claims["iss"], "489");
                    let now = chrono::Utc::now().timestamp();
                    assert!(claims["iat"].as_i64().unwrap() < now);
                    assert!(
                        claims["exp"]
                            .as_i64()
                            .is_some_and(|expiration| expiration > now && expiration <= now + 600)
                    );
                    let public_key = STANDARD.decode(FIXTURE_PUBLIC_DER_B64).unwrap();
                    let signature = URL_SAFE_NO_PAD.decode(signature).unwrap();
                    ring::signature::UnparsedPublicKey::new(
                        &ring::signature::RSA_PKCS1_2048_8192_SHA256,
                        public_key,
                    )
                    .verify(signed.as_bytes(), &signature)
                    .unwrap();
                    minted += 1;
                    let permissions = if minted == 1 {
                        json!({"contents":"read","pull_requests":"write","metadata":"read"})
                    } else {
                        json!({"contents":"write","pull_requests":"write","metadata":"read"})
                    };
                    Response::json(
                        json!({"token":INSTALL,"expires_at":(chrono::Utc::now() + chrono::Duration::hours(1)).to_rfc3339(),"permissions":permissions}),
                    )
                }
                "/installation/repositories?per_page=2&page=1" => {
                    assert_eq!(request.method, "GET");
                    assert_eq!(token, INSTALL);
                    assert_eq!(minted, 1);
                    Response::json(
                        json!({"total_count":1,"repositories":[{"id":11,"full_name":"acme/demo"}]}),
                    )
                }
                _ => panic!("minting never posts a review or uses another installation"),
            }
        });
        let client = fixture.client();
        runtime().block_on(async {
            let publisher = signer.mint_review_publisher(&client, 10, 11).await.unwrap();
            assert_eq!(publisher.repository_id, 11);
            assert!(signer.mint_review_publisher(&client, 10, 11).await.is_err());
        });
    }

    #[test]
    fn official_single_app_rechecks_membership_and_posts_only_comment_on_exact_head() {
        use crate::broker_provider::{BrokerPublishFailure, OfficialGitHubProvider};
        let pem = format!(
            "-----BEGIN RSA PRIVATE KEY-----\n{FIXTURE_KEY_DER_B64}\n-----END RSA PRIVATE KEY-----"
        );
        let mut provider = OfficialGitHubProvider::new(
            489,
            &pem,
            "Iv1.0123456789012345",
            "fixture_secret_not_real_123456789",
            "https://github-broker.invalid/v1/oauth/callback"
                .parse()
                .unwrap(),
        )
        .unwrap();
        let scenario = Arc::new(AtomicU32::new(0));
        let fixture_scenario = scenario.clone();
        let called = Arc::new(AtomicU32::new(0));
        let writes = called.clone();
        let fixture = Fixture::start(move |request| {
            let phase = fixture_scenario.load(Ordering::SeqCst);
            let auth = request
                .authorization
                .as_deref()
                .unwrap()
                .strip_prefix("Bearer ")
                .unwrap();
            match request.target.split('?').next().unwrap() {
                "/user/installations" => {
                    assert_eq!(auth, ACCESS);
                    let rows = if phase == 0 {
                        vec![]
                    } else {
                        vec![json!({"id": 10, "permissions": {
                            "checks":"read", "actions":"read", "metadata":"read", "pull_requests":"write"
                        }})]
                    };
                    Response::json(json!({"total_count":rows.len(),"installations":rows}))
                }
                "/user/installations/10/repositories" => {
                    assert_eq!(auth, ACCESS);
                    let rows = if phase == 1 {
                        vec![]
                    } else {
                        vec![json!({"id":11,"full_name":"acme/demo","private":true})]
                    };
                    Response::json(json!({"total_count":rows.len(),"repositories":rows}))
                }
                "/repos/acme/demo" => {
                    assert_eq!(auth, ACCESS);
                    Response::json(json!({"id":11,"permissions":{"push":phase != 2}}))
                }
                "/app/installations/10/access_tokens" => {
                    assert!(matches!(phase, 3 | 4));
                    assert_eq!(request.method, "POST");
                    assert_eq!(
                        serde_json::from_str::<Value>(&request.body).unwrap(),
                        json!({"repository_ids":[11],"permissions":{"pull_requests":"write"}})
                    );
                    Response::json(json!({
                        "token":INSTALL,"expires_at":(chrono::Utc::now()+chrono::Duration::hours(1)).to_rfc3339(),
                        "permissions":{"pull_requests":"write","metadata":"read"}
                    }))
                }
                "/installation/repositories" => {
                    assert_eq!(auth, INSTALL);
                    Response::json(
                        json!({"total_count":1,"repositories":[{"id":11,"full_name":"acme/demo"}]}),
                    )
                }
                ROOT => {
                    assert_eq!(auth, INSTALL);
                    fixture_pr(1, BASE)
                }
                "/repos/acme/demo/pulls/7/files" => {
                    assert_eq!(auth, INSTALL);
                    Response::json(json!([file("src/main.rs", Some(PATCH))]))
                }
                "/repos/acme/demo/pulls/7/reviews" => {
                    assert_eq!(phase, 4);
                    assert_eq!(auth, INSTALL);
                    assert_eq!(request.method, "POST");
                    let body: Value = serde_json::from_str(&request.body).unwrap();
                    assert_eq!(body["event"], "COMMENT");
                    assert_eq!(body["commit_id"], HEAD);
                    writes.fetch_add(1, Ordering::SeqCst);
                    Response(
                        200,
                        vec![],
                        json!({
                            "id":302, "commit_id": HEAD, "state":"COMMENTED",
                            "pull_request_url":"https://api.github.com/repos/acme/demo/pulls/7"
                        })
                        .to_string()
                        .into_bytes(),
                    )
                }
                _ => panic!("unexpected route for official GitHub App"),
            }
        });
        provider.use_fixture(fixture.client());
        runtime().block_on(async {
            for phase in 0..=3 {
                scenario.store(phase, Ordering::SeqCst);
                let mut rev = revision();
                if phase == 3 {
                    rev.head_sha = SHIFTED.to_owned();
                }
                assert!(matches!(
                    provider.publish(ACCESS, 10, 11, 7, &rev, draft()).await,
                    Err(BrokerPublishFailure::Access
                        | BrokerPublishFailure::Review(GitHubReviewPublishError::Refused(_)))
                ));
            }
            assert_eq!(called.load(Ordering::SeqCst), 0);
            scenario.store(4, Ordering::SeqCst);
            let published = provider
                .publish(ACCESS, 10, 11, 7, &revision(), draft())
                .await
                .unwrap();
            assert_eq!(published.commit_sha, HEAD);
            let wire = serde_json::to_string(&published).unwrap();
            assert!(!wire.contains(ACCESS));
            assert!(!wire.contains(INSTALL));
            assert_eq!(called.load(Ordering::SeqCst), 1);
        });
    }

    #[test]
    fn hunk_validation_uses_file_line_numbers_with_side_and_refuses_incomplete_hunks() {
        let rows = patch_anchors(PATCH).unwrap();
        assert_eq!(
            rows,
            BTreeSet::from([
                (GitHubReviewSide::Left, 4),
                (GitHubReviewSide::Right, 7),
                (GitHubReviewSide::Right, 8)
            ])
        );
        assert!(patch_anchors("@@ -1 +2,2 @@\n-removed\n+one").is_none());
        assert!(patch_anchors("@@ -0,0 +1 @@\n+new").is_some());
        assert!(patch_anchors("@@ -1 +0,0 @@\n-removed\n\\ No newline at end of file").is_some());
    }
}
