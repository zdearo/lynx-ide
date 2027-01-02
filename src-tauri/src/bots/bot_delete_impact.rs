//! The tests of `lynx-core`'s delete impact, over this app's database.

pub use lynx_core::bots::bot_delete_impact::{DeleteImpact, delete_impact};

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use crate::agents::harness::HarnessId;
    use crate::orchestration::service::{LaunchSetup, Orchestration, WorkerHost, WorkerWorktree};
    use crate::orchestration::service_tests::FakeHost;
    use crate::persistence::AppDatabase;
    use crate::team::team_model::{NewTeamMember, TeamMember};
    use crate::team::team_service::TeamService;

    use super::delete_impact;

    /// A bot `docs` in the team of `/repo/app`, with a member under it that its bot started a worker for, which still runs.
    struct Fixture {
        _dir: tempfile::TempDir,
        orchestration: Orchestration,
        team: Arc<TeamService>,
        bot: TeamMember,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().expect("temp dir");
        let database = Arc::new(AppDatabase::open(&dir.path().join("app.db")).expect("database"));
        let team = Arc::new(TeamService::new(database.shared(), Box::new(|_| true)));
        let orchestration = Orchestration::new(
            Arc::clone(&team),
            Arc::new(FakeHost::new()) as Arc<dyn WorkerHost>,
        );
        let bot = team
            .add_member(NewTeamMember::Bot {
                bot_id: "docs".to_owned(),
                role: "Docs".to_owned(),
                worktree: std::env::temp_dir()
                    .join("app")
                    .to_string_lossy()
                    .into_owned(),
            })
            .expect("the bot joins the team");
        let writer = orchestration
            .add_member("bot:docs:t1", None, "Writer", "Audite", "", Vec::new())
            .expect("the bot adds a member");
        orchestration
            .start_worker(
                "bot:docs:t1",
                &writer.id,
                HarnessId::Claude,
                WorkerWorktree::Current,
                LaunchSetup::default(),
            )
            .expect("the bot starts a worker that keeps running");
        Fixture {
            _dir: dir,
            orchestration,
            team,
            bot,
        }
    }

    #[test]
    fn the_impact_names_the_members_and_counts_the_running_workers() {
        let fixture = fixture();

        let impact = delete_impact(&fixture.team, &fixture.orchestration, "docs").expect("impact");

        assert_eq!(impact.running_workers, 1);
        assert_eq!(impact.members.len(), 2, "the bot and the member under it");
        let bot = impact
            .members
            .iter()
            .find(|member| member.role == fixture.bot.role)
            .expect("the bot is listed");
        assert_eq!(bot.under, 1);
    }

    #[test]
    fn reading_the_impact_changes_nothing() {
        let fixture = fixture();

        delete_impact(&fixture.team, &fixture.orchestration, "docs").expect("impact");

        assert_eq!(fixture.team.bot_members("docs").expect("members").len(), 2);
    }
}
