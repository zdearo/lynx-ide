//! Changed files from the pull request on GitHub, independent of local edits.
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::error::WorktreeError;

use super::github_remote::run_gh;
use super::pull_request_lookup::{PullRequest, lookup};

const PAGE_SIZE: u32 = 30;
// GitHub returns at most 3,000 files from this endpoint.
const MAX_PAGE: u32 = 3_000 / PAGE_SIZE;
const MAX_PATCH_BYTES: usize = 64 * 1024;
const TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Deserialize, Serialize, Type)]
pub struct PullRequestFile {
    pub filename: String,
    pub status: String,
    pub additions: u32,
    pub deletions: u32,
    pub patch: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PullRequestFilePage {
    pub files: Vec<PullRequestFile>,
    pub next_page: Option<u32>,
}

fn endpoint(number: u32, page: u32) -> Result<String, WorktreeError> {
    if number == 0 || !(1..=MAX_PAGE).contains(&page) {
        return Err(WorktreeError::ChangeRefused(
            "invalid pull request number or file page",
        ));
    }
    Ok(format!(
        "repos/{{owner}}/{{repo}}/pulls/{number}/files?per_page={PAGE_SIZE}&page={page}"
    ))
}

fn matches(pr: Option<&PullRequest>, number: u32, head: &str) -> bool {
    !head.is_empty() && pr.is_some_and(|pr| pr.number == number && pr.head_sha == head)
}

pub fn parse_page(json: &str, page: u32) -> Result<PullRequestFilePage, WorktreeError> {
    let mut files: Vec<PullRequestFile> = serde_json::from_str(json).map_err(|_| {
        WorktreeError::ChangeRefused("GitHub returned an invalid pull request file list")
    })?;
    for file in &mut files {
        if file
            .patch
            .as_ref()
            .is_some_and(|patch| patch.len() > MAX_PATCH_BYTES)
        {
            file.patch = None;
        }
    }
    let next_page = (files.len() == PAGE_SIZE as usize && page < MAX_PAGE).then_some(page + 1);
    Ok(PullRequestFilePage { files, next_page })
}

pub fn read(
    root: &Path,
    number: u32,
    head: &str,
    page: u32,
) -> Result<PullRequestFilePage, WorktreeError> {
    read_for_branch(root, number, head, page, lookup)
}

pub fn read_for_branch(
    root: &Path,
    number: u32,
    head: &str,
    page: u32,
    lookup: impl Fn(&Path) -> Result<Option<PullRequest>, super::pull_request_lookup::PullRequestError>,
) -> Result<PullRequestFilePage, WorktreeError> {
    let endpoint = endpoint(number, page)?;
    let verify_head = || {
        let current = lookup(root).map_err(WorktreeError::from)?;
        if matches(current.as_ref(), number, head) {
            Ok(())
        } else {
            Err(WorktreeError::ChangeRefused(
                "the pull request changed; reload it to see its files",
            ))
        }
    };
    verify_head()?;
    let json = run_gh(&["api", &endpoint], Some(root), TIMEOUT)?;
    verify_head()?;
    parse_page(&json, page)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_page_bounds_and_pr_number() {
        assert!(endpoint(0, 1).is_err());
        assert!(endpoint(42, 0).is_err());
        assert!(endpoint(42, MAX_PAGE + 1).is_err());
        assert_eq!(
            endpoint(42, 2).unwrap(),
            "repos/{owner}/{repo}/pulls/42/files?per_page=30&page=2"
        );
    }

    #[test]
    fn keeps_patchless_files_and_rejects_malformed_pages() {
        let json = r#"[{"filename":"src/logo.png","status":"added","additions":0,"deletions":0}]"#;
        let page = parse_page(json, 1).unwrap();
        assert_eq!(page.files[0].filename, "src/logo.png");
        assert!(page.files[0].patch.is_none());
        assert!(page.next_page.is_none());
        assert!(parse_page("{}", 1).is_err());
    }
}
