use super::resolve_apk_path;
use std::fs;

#[test]
fn installation_requires_a_regular_apk_inside_the_callers_worktree() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("app");
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("folder.apk")).unwrap();
    fs::write(root.join("debug.apk"), b"sample").unwrap();
    fs::write(root.join("readme.txt"), b"sample").unwrap();
    fs::write(temp.path().join("outside.apk"), b"sample").unwrap();
    assert!(resolve_apk_path(&root, "debug.apk").is_ok());
    for path in ["../outside.apk", "folder.apk", "readme.txt", "missing.apk"] {
        assert!(resolve_apk_path(&root, path).is_err(), "{path}");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("../outside.apk", root.join("link.apk")).unwrap();
        assert!(resolve_apk_path(&root, "link.apk").is_err());
    }
}
