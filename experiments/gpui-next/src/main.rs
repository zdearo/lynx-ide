mod desktop;
mod editor;
mod fixture;
mod ui;

use anyhow::{Context, Result, bail};
use std::{env, path::PathBuf};

fn main() {
    if let Err(error) = run() {
        eprintln!("Lynx GPUI: {error:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let mut repos = Vec::new();
    let mut profile = None;
    let mut terminal = false;
    let mut inspect = false;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--benchmark-fixture")
                if repos.is_empty() && profile.is_none() && !terminal && !inspect =>
            {
                if args.next().is_some() {
                    bail!("--benchmark-fixture is a standalone option");
                }
                require_display()?;
                fixture::run();
                return Ok(());
            }
            Some("--repo") => repos.push(PathBuf::from(
                args.next().context("--repo needs a directory")?,
            )),
            Some("--profile-db") => {
                if profile.is_some() {
                    bail!("Choose one explicitly selected legacy profile");
                }
                profile = Some(PathBuf::from(
                    args.next().context("--profile-db needs app.db")?,
                ));
            }
            Some("--terminal") => terminal = true,
            Some("--inspect-profile") => inspect = true,
            Some("-h" | "--help") => {
                println!(
                    "Lynx GPUI native workbench\n\nlynx-gpui-next [--repo DIRECTORY] [--profile-db APP.DB] [--terminal]\nlynx-gpui-next --inspect-profile --profile-db APP.DB\nlynx-gpui-next --benchmark-fixture\n\n--repo may be repeated. --profile-db imports a Lynx profile read-only.\n--terminal opens one local shell in the initial worktree. A normal start launches no shell."
                );
                return Ok(());
            }
            _ => bail!("unknown argument {:?}; use --help", arg),
        }
    }
    if inspect {
        if !repos.is_empty() || terminal {
            bail!("--inspect-profile only accepts --profile-db APP.DB");
        }
        let path = profile.context("--inspect-profile requires --profile-db APP.DB")?;
        let snapshot = lynx_gpui_next::legacy::LegacySnapshot::read(&path)?;
        let worktrees = snapshot
            .projects
            .iter()
            .map(|p| p.worktrees.len())
            .sum::<usize>();
        println!(
            "Read-only profile: {} projects, {} worktrees, {} groups, {} saved Team members, {} notes, {} warnings (schema {}).",
            snapshot.projects.len(),
            worktrees,
            snapshot.folders.len(),
            snapshot.members.len(),
            snapshot.notes.len(),
            snapshot.warnings.len(),
            snapshot.schema_version,
        );
        return Ok(());
    }
    if repos.is_empty()
        && profile.is_none()
        && let Ok(cwd) = env::current_dir()
    {
        repos.push(cwd);
    }
    require_display()?;
    desktop::run(repos, profile, terminal);
    Ok(())
}

/// This pinned GPUI build enables the Linux X11 backend only (XWayland also works).
fn require_display() -> Result<()> {
    #[cfg(target_os = "linux")]
    if env::var_os("DISPLAY").is_none_or(|value| value.is_empty()) {
        bail!(
            "No X11 display available. Run from an X11/XWayland desktop session with DISPLAY set."
        );
    }
    Ok(())
}
