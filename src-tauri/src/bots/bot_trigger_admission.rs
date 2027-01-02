//! Which registered project a triggered run may change. The rest of the admission is in the core.

pub use lynx_core::bots::bot_trigger_admission::*;

use super::bot_access::RegisteredRepos;

/// The one registered project whose origin is `repository`.
pub fn project_of(repos: &dyn RegisteredRepos, repository: &str) -> Option<String> {
    let mut found = repos.repos().into_iter().filter(|repo| {
        repos
            .folders_of(&repo.id)
            .first()
            .is_some_and(|folder| origin_is(folder, repository))
    });
    let first = found.next()?;
    found.next().is_none().then_some(first.id)
}
