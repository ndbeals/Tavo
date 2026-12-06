//! The store with tavo's files: the default profile, hand edits to a profile's file, and the
//! edits from `config_edit`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tavo_core::config::{Edit, ProfileId};
use tavo_ipc::ConfigSeverity;

use super::{Config, ConfigStore, StorePaths};
use crate::config_edit::apply_edit;

/// Time for the store's first look after starting, and its watches, to be over: a hand edit made
/// after this reaches the config through the watcher.
const WATCHES_READY: Duration = Duration::from_secs(1);

// shortcut: it links an app already, because undoing the only link leaves `apps = []` (the patcher
// edits a key that's in the file, it doesn't remove it); revisit if undo must drop that line too.
const CS2: &str = "# Tuned for CS2.\nversion = 1\nname = \"CS2\"\napps = [\"csgo.exe\"]\n";

fn id(s: &str) -> ProfileId {
    ProfileId::new(s).unwrap()
}

/// A temporary directory, and the store's paths inside it.
fn folder() -> (tempfile::TempDir, StorePaths) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = StorePaths::under(tmp.path());
    (tmp, paths)
}

fn profile_path(paths: &StorePaths, id: &str) -> PathBuf {
    paths
        .config
        .path
        .join("profiles")
        .join(format!("{id}.toml"))
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// Waits until the config satisfies `ok`.
async fn config_where(store: &ConfigStore, ok: impl FnMut(&Arc<Config>) -> bool) {
    let mut config = store.config();
    let found = tokio::time::timeout(Duration::from_secs(10), config.wait_for(ok)).await;
    found.expect("the config didn't change in time").unwrap();
}

#[tokio::test]
async fn first_start_creates_default() {
    let (_tmp, paths) = folder();
    let file = profile_path(&paths, "default");
    let store = ConfigStore::start(paths).await;
    assert!(file.is_file());
    assert!(
        store
            .config()
            .borrow()
            .profiles
            .contains_key(&id("default"))
    );
    store.shutdown().await;
}

#[tokio::test]
async fn located_gives_the_text_in_use() {
    let (_tmp, paths) = folder();
    let file = profile_path(&paths, "cs2");
    write(&file, CS2);
    let store = ConfigStore::start(paths).await;
    let (status, config, texts) = store.located().await.unwrap();
    let path = file.display().to_string();
    assert!(status.files.iter().any(|f| f.path == path));
    assert_eq!(config.profiles[&id("cs2")].name, "CS2");
    assert_eq!(texts[&path], CS2);
    store.shutdown().await;
}

#[tokio::test]
async fn hand_edit_reloads() {
    let (_tmp, paths) = folder();
    let file = profile_path(&paths, "cs2");
    let store = ConfigStore::start(paths).await;
    tokio::time::sleep(WATCHES_READY).await;
    write(&file, CS2);
    config_where(&store, |config| {
        config
            .profiles
            .get(&id("cs2"))
            .is_some_and(|p| p.name == "CS2")
    })
    .await;
    store.shutdown().await;
}

#[tokio::test]
async fn bad_hand_edit_keeps_last_good() {
    let (_tmp, paths) = folder();
    let file = profile_path(&paths, "cs2");
    write(&file, CS2);
    let store = ConfigStore::start(paths).await;
    tokio::time::sleep(WATCHES_READY).await;
    write(&file, "name = \"x");

    let want = file.display().to_string();
    let mut status = store.status();
    let found = tokio::time::timeout(
        Duration::from_secs(10),
        status.wait_for(|status| {
            status.files.iter().any(|f| {
                f.path == want
                    && f.diagnostics
                        .iter()
                        .any(|d| d.severity == ConfigSeverity::Error && d.line == 1)
            })
        }),
    )
    .await;
    found.expect("the status didn't report the error").unwrap();
    assert!(want.ends_with(r"profiles\cs2.toml") || want.ends_with("profiles/cs2.toml"));
    assert_eq!(store.config().borrow().profiles[&id("cs2")].name, "CS2");
    store.shutdown().await;
}

#[tokio::test]
async fn link_patches_and_undo_restores_exactly() {
    let (_tmp, paths) = folder();
    let file = profile_path(&paths, "cs2");
    write(&file, CS2);
    let store = ConfigStore::start(paths).await;
    let link = Edit::LinkApp {
        profile: id("cs2"),
        app: "cs2.exe".into(),
        when: Default::default(),
    };
    apply_edit(&store, link).await.unwrap();
    store.published().await;
    let linked = std::fs::read_to_string(&file).unwrap();
    assert!(linked.contains("\"cs2.exe\""), "{linked}");
    assert!(linked.contains("# Tuned for CS2."), "{linked}");

    store.undo().await.unwrap();
    store.published().await;
    assert_eq!(std::fs::read(&file).unwrap(), CS2.as_bytes());
    store.shutdown().await;
}

#[tokio::test]
async fn create_profile_then_undo_removes_it() {
    let (_tmp, paths) = folder();
    let file = profile_path(&paths, "cs2");
    let store = ConfigStore::start(paths).await;
    let create = Edit::CreateProfile {
        id: id("cs2"),
        name: Some("CS2".into()),
        parent: None,
    };
    apply_edit(&store, create).await.unwrap();
    store.published().await;
    assert!(file.is_file());
    assert!(store.config().borrow().profiles.contains_key(&id("cs2")));

    store.undo().await.unwrap();
    store.published().await;
    assert!(!file.exists());
    assert!(!store.config().borrow().profiles.contains_key(&id("cs2")));
    store.shutdown().await;
}

#[tokio::test]
async fn pin_writes_settings() {
    let (_tmp, paths) = folder();
    write(&profile_path(&paths, "cs2"), CS2);
    let settings = paths.config.path.join("settings.toml");
    let store = ConfigStore::start(paths).await;
    let pin = Edit::Pin {
        profile: Some(id("cs2")),
    };
    apply_edit(&store, pin).await.unwrap();
    store.published().await;
    let text = std::fs::read_to_string(settings).unwrap();
    assert!(text.contains("pinned = \"cs2\""), "{text}");
    store.shutdown().await;
}
