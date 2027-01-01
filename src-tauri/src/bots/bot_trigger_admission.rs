//! Which registered project a triggered run may change. The rest of the admission is in the core.

pub use lynx_core::bots::bot_trigger_admission::*;

use super::bot_access::RegisteredRepos;

/// `owner/name` of a github.com remote, lowercased.
fn github_repository(url: &str) -> Option<String> {
    let path = [
        "https://github.com/",
        "git@github.com:",
        "ssh://git@github.com/",
    ]
    .iter()
    .find_map(|prefix| url.trim().strip_prefix(prefix))?;
    let path = path.trim_end_matches('/');
    Some(
        path.strip_suffix(".git")
            .unwrap_or(path)
            .to_ascii_lowercase(),
    )
}

/// The one registered project whose origin is `repository`.
pub fn project_of(repos: &dyn RegisteredRepos, repository: &str) -> Option<String> {
    let mut found = repos.repos().into_iter().filter(|repo| {
        repos.folders_of(&repo.id).first().is_some_and(|folder| {
            crate::git::git_command::git(folder)
                .args(["remote", "get-url", "origin"])
                .run()
                .ok()
                .and_then(|url| github_repository(&url))
                .is_some_and(|origin| origin.eq_ignore_ascii_case(repository))
        })
    });
    let first = found.next()?;
    found.next().is_none().then_some(first.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_remote_names_its_repository() {
        for url in [
            "https://github.com/Acme/App.git",
            "git@github.com:acme/app",
            "ssh://git@github.com/acme/app.git/",
        ] {
            assert_eq!(github_repository(url).as_deref(), Some("acme/app"), "{url}");
        }
        assert_eq!(github_repository("https://evil.example/acme/app"), None);
    }
}
