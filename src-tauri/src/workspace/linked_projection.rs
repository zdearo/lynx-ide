//! What a linked folder shows: the folders and repos its directory holds, read from disk on each
//! load. Nothing here is stored, so every id is derived from the path, and the same directory always
//! gets the same ids: bots and worktree metadata that name a project keep working.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use uuid::Uuid;

use super::linked_folder_scan::ScanTree;
use super::workspace_models::{Folder, Repo};

/// Fixed forever: a different namespace would give every linked project a new id.
const PATH_IDS: Uuid = Uuid::from_u128(0x8ab6_e03b_8843_45f2_8a63_0169_35a9_c793);

/// The folders and repos one linked folder shows, parents before children.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Projection {
    pub folders: Vec<Folder>,
    pub repos: Vec<Repo>,
}

pub struct ProjectInput<'a> {
    pub root: &'a Folder,
    pub scan: &'a ScanTree,
    /// `canonical_key` of every stored repo: a repo added by hand is shown once, as stored.
    pub taken: &'a HashSet<String>,
    /// Repos of this linked folder that the user removed.
    pub excluded: &'a HashSet<String>,
}

pub fn project(input: &ProjectInput<'_>) -> Projection {
    let root = input.root;
    let Some(root_path) = root.source_path.as_deref() else {
        return Projection::default();
    };
    let mut ids: HashMap<String, String> = HashMap::from([(root_path.to_owned(), root.id.clone())]);
    let mut projection = Projection::default();

    for directory in &input.scan.directories {
        let path = path_string(&directory.path);
        let Some(parent_id) = ids.get(&path_string(&directory.parent)).cloned() else {
            continue;
        };
        let id = path_id(&path);
        ids.insert(path.clone(), id.clone());
        projection.folders.push(Folder {
            id,
            name: directory_name(&directory.path),
            parent_id: Some(parent_id),
            collapsed: false,
            source_path: Some(path),
            linked_root_id: Some(root.id.clone()),
            missing: false,
        });
    }

    for repo in &input.scan.repos {
        // The root is canonical and the scan never follows links, so the path is already its canonical spelling.
        let path = path_string(&repo.path);
        if input.taken.contains(&path) || input.excluded.contains(&path) {
            continue;
        }
        let Some(folder_id) = ids.get(&path_string(&repo.parent)).cloned() else {
            continue;
        };
        projection.repos.push(Repo {
            id: path_id(&path),
            name: directory_name(&repo.path),
            path,
            folder_id: Some(folder_id),
            linked_root_id: Some(root.id.clone()),
            missing: false,
        });
    }
    projection
}

/// The id a path always gets, for a folder or a repo alike (a path is only one of the two).
pub fn path_id(path: &str) -> String {
    Uuid::new_v5(&PATH_IDS, path.as_bytes()).to_string()
}

/// A path as one comparable string: symlinks resolved and, on Windows, no `\\?\` prefix. Git
/// reports a repo's path in its own spelling, so two spellings of one repo must compare equal.
pub fn canonical_key(path: &Path) -> String {
    let resolved = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    path_string(&without_verbatim_prefix(resolved))
}

pub use lynx_core::files::native_path::without_verbatim_prefix;

pub fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn directory_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path_string(path),
        |name| name.to_string_lossy().into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::super::linked_folder_scan::{ScannedDirectory, ScannedRepo};
    use super::*;
    use std::path::PathBuf;

    const ROOT: &str = "/code";

    fn root() -> Folder {
        Folder {
            id: "root".to_owned(),
            name: "Code".to_owned(),
            parent_id: None,
            collapsed: false,
            source_path: Some(ROOT.to_owned()),
            linked_root_id: Some("root".to_owned()),
            missing: false,
        }
    }

    fn scan_of(directories: &[(&str, &str)], repos: &[(&str, &str)]) -> ScanTree {
        ScanTree {
            directories: directories
                .iter()
                .map(|(path, parent)| ScannedDirectory {
                    path: PathBuf::from(path),
                    parent: PathBuf::from(parent),
                })
                .collect(),
            repos: repos
                .iter()
                .map(|(path, parent)| ScannedRepo {
                    path: PathBuf::from(path),
                    parent: PathBuf::from(parent),
                })
                .collect(),
            truncated: false,
            read_errors: false,
        }
    }

    fn run(scan: &ScanTree, taken: &[&str], excluded: &[&str]) -> Projection {
        project(&ProjectInput {
            root: &root(),
            scan,
            taken: &taken.iter().map(|path| (*path).to_owned()).collect(),
            excluded: &excluded.iter().map(|path| (*path).to_owned()).collect(),
        })
    }

    #[test]
    fn projects_folders_and_repos_under_the_right_parents() {
        let scan = scan_of(
            &[
                ("/code/clients", "/code"),
                ("/code/clients/beta", "/code/clients"),
            ],
            &[
                ("/code/lynx", "/code"),
                ("/code/clients/acme", "/code/clients"),
                ("/code/clients/beta/api", "/code/clients/beta"),
            ],
        );

        let projection = run(&scan, &[], &[]);

        let clients = &projection.folders[0];
        let beta = &projection.folders[1];
        assert_eq!(clients.parent_id.as_deref(), Some("root"));
        assert_eq!(beta.parent_id.as_deref(), Some(clients.id.as_str()));
        assert_eq!(beta.name, "beta");
        let parent_of = |name: &str| {
            projection
                .repos
                .iter()
                .find(|repo| repo.name == name)
                .and_then(|repo| repo.folder_id.clone())
        };
        assert_eq!(parent_of("lynx").as_deref(), Some("root"));
        assert_eq!(parent_of("acme").as_deref(), Some(clients.id.as_str()));
        assert_eq!(parent_of("api").as_deref(), Some(beta.id.as_str()));
        assert!(
            projection
                .repos
                .iter()
                .all(|repo| repo.linked_root_id.as_deref() == Some("root"))
        );
    }

    #[test]
    fn the_same_directory_always_gets_the_same_ids() {
        let scan = scan_of(
            &[("/code/clients", "/code")],
            &[("/code/clients/acme", "/code/clients")],
        );

        assert_eq!(run(&scan, &[], &[]), run(&scan, &[], &[]));
        assert_eq!(path_id("/code/clients/acme"), path_id("/code/clients/acme"));
        assert_ne!(path_id("/code/clients/acme"), path_id("/code/clients"));
    }

    #[test]
    fn a_repo_stored_by_hand_or_removed_by_the_user_is_not_shown() {
        let scan = scan_of(
            &[],
            &[
                ("/code/mine", "/code"),
                ("/code/gone", "/code"),
                ("/code/new", "/code"),
            ],
        );

        let projection = run(&scan, &["/code/mine"], &["/code/gone"]);

        assert_eq!(projection.repos.len(), 1);
        assert_eq!(projection.repos[0].name, "new");
    }

    #[test]
    fn canonical_key_treats_spellings_of_one_directory_alike() {
        let dir = tempfile::tempdir().expect("dir");
        let direct = dir.path().to_owned();
        let roundabout = dir.path().join("sub").join("..");
        fs::create_dir(dir.path().join("sub")).expect("sub");

        assert_eq!(canonical_key(&direct), canonical_key(&roundabout));
    }

    #[test]
    fn strips_the_verbatim_prefix_but_not_unc_paths() {
        assert_eq!(
            without_verbatim_prefix(PathBuf::from(r"\\?\C:\work\app")),
            PathBuf::from(r"C:\work\app")
        );
        assert_eq!(
            without_verbatim_prefix(PathBuf::from(r"\\?\UNC\server\share")),
            PathBuf::from(r"\\?\UNC\server\share")
        );
        assert_eq!(
            without_verbatim_prefix(PathBuf::from("/home/user")),
            PathBuf::from("/home/user")
        );
    }
}

#[cfg(test)]
mod path_id_tests {
    use super::*;

    #[test]
    fn the_id_a_scan_derives_is_fixed_for_a_path() {
        let id = path_id("/code/clients/acme");
        assert_eq!(id, path_id("/code/clients/acme"));
        assert_eq!(Uuid::parse_str(&id).expect("uuid").get_version_num(), 5);
    }
}
