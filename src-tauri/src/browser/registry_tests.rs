use super::*;

fn persistent(home: &std::path::Path) -> Arc<BrowserService> {
    let database = Arc::new(AppDatabase::open(&home.join("browser-test.db")).unwrap());
    Arc::new(
        BrowserService::new(
            home.to_path_buf(),
            Arc::new(Recorder::default()),
            Arc::new(Nowhere),
        )
        .with_registry_database(database)
        .unwrap(),
    )
}

#[test]
fn persistent_tab_order_and_selection_survive_reopening_without_starting_the_engine() {
    let dir = tempfile::tempdir().unwrap();
    let service = persistent(dir.path());
    let browser = service
        .create_instance(
            PageOwner::Personal,
            None,
            None,
            Some("https://example.org/first".into()),
        )
        .unwrap();
    let first = &browser.tabs[0].id;
    let second = service
        .create_tab(&browser.id, Some("https://example.org/next".into()), false)
        .unwrap();
    service.move_tab(&second.id, &browser.id, Some(0)).unwrap();
    drop(service);
    let reopened = persistent(dir.path());
    let restored = reopened.instance_get(&browser.id).unwrap();
    assert_eq!(
        restored.selected_tab_id.as_deref(),
        Some(second.id.as_str())
    );
    assert_eq!(restored.tabs[0].id, second.id);
    assert_eq!(&restored.tabs[1].id, first);
    assert!(
        restored
            .tabs
            .iter()
            .all(|tab| tab.page.is_none() && !tab.agent_page)
    );
    assert!(reopened.pages().is_empty());
}

#[test]
fn moving_or_splitting_cannot_silently_change_identity() {
    let dir = tempfile::tempdir().unwrap();
    let (service, _) = service(dir.path());
    let create = |owner, profile: &str| {
        service
            .create_instance(owner, None, Some(profile.into()), None)
            .unwrap()
    };
    let source = create(PageOwner::Personal, "personal");
    let page = &source.tabs[0].id;
    let different_owner = create(workspace("work"), "personal");
    let other = create(PageOwner::Personal, "another");
    assert!(service.move_tab(page, &different_owner.id, None).is_err());
    assert!(service.move_tab(page, &other.id, None).is_err());
    assert!(
        service
            .split_tab(page, None, Some("another".into()))
            .is_err()
    );
    assert_eq!(service.tab_get(page).unwrap().instance_id, source.id);
}

#[test]
fn personal_pages_are_never_agent_targets() {
    let dir = tempfile::tempdir().unwrap();
    let (service, _) = service(dir.path());
    let page = made_page(&service, PageOwner::Personal, "https://example.org/");
    assert!(service.assign_agent_page(page).is_err());
    assert_eq!(service.agent_page_of(&PageOwner::Personal), None);
    assert!(service.page_for(&PageOwner::Personal).is_err());
}

#[test]
fn persisted_tab_omits_login_material_while_the_live_address_remains_usable() {
    let dir = tempfile::tempdir().unwrap();
    let service = persistent(dir.path());
    let browser = service
        .create_instance(
            PageOwner::Personal,
            None,
            None,
            Some("https://user:pass@example.org/path?code=synthetic#access_token=synthetic".into()),
        )
        .unwrap();
    let (_, tabs) = service
        .database
        .as_ref()
        .unwrap()
        .load_browser_registry()
        .unwrap();
    assert_eq!(tabs[0].url, "https://example.org/path");
    assert!(browser.tabs[0].url.contains("?code=synthetic"));
    // Inspect SQLite directly so the read-side sanitizer cannot mask a write leak.
    let db = service.database.as_ref().unwrap();
    let raw_url = || {
        db.lock()
            .query_row(
                "SELECT url FROM browser_tabs WHERE id = ?1",
                [&tabs[0].id],
                |row| row.get::<_, String>(0),
            )
            .unwrap()
    };
    assert_eq!(raw_url(), "https://example.org/path");
    let mut update = tabs[0].clone();
    update.url = "https://example.org/next?token=synthetic#secret".into();
    db.update_browser_tab_page(&update).unwrap();
    assert_eq!(raw_url(), "https://example.org/next");
}

#[test]
fn profile_identity_is_stable_opaque_and_scoped_by_owner_and_profile() {
    let owner = workspace("synthetic-worktree");
    let key = profile_key_for(&owner, "default");
    assert_eq!(key, profile_key_for(&owner, "default"));
    assert_eq!(key.len(), 64);
    assert!(key.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
    for other in [
        PageOwner::Personal,
        workspace("other-worktree"),
        PageOwner::Bot {
            id: "synthetic-worktree".into(),
        },
    ] {
        assert_ne!(key, profile_key_for(&other, "default"));
    }
    assert_ne!(key, profile_key_for(&owner, "temporary"));
}
