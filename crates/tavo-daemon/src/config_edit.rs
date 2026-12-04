//! Turns one client [`Edit`] into a change to the config store. Each edit is one undo step.

use tavo_core::config::{Edit, Profile, ProfileId, default_profile};

use crate::config::{Change, Config, ConfigStore, EditMeta, FileKey, Pace, StoreError};

/// Applies `edit` through the store. A refused edit (a profile that's missing or already exists,
/// an app that's already linked or isn't) changes nothing and fails with [`StoreError::Edit`].
pub async fn apply_edit(store: &ConfigStore, edit: Edit) -> Result<(), StoreError> {
    let (files, meta, change): (Vec<FileKey>, EditMeta, Change) = match edit {
        Edit::Pin { profile } => {
            let label = match &profile {
                Some(id) => format!("Pinned {id}"),
                None => "Unpinned".to_owned(),
            };
            let change: Change = Box::new(move |config| {
                if let Some(id) = &profile {
                    known(config, id)?;
                }
                config.settings.pinned = profile;
                Ok(())
            });
            (
                vec![FileKey::Settings],
                meta(label, "pinned".into()),
                change,
            )
        }
        Edit::LinkApp { profile, app } => {
            let label = format!("Linked {app} to {profile}");
            let target = format!("apps of {profile}");
            let key = profile.clone();
            let change: Change = Box::new(move |config| {
                let linked = profile_mut(config, &key)?;
                if linked.apps.iter().any(|a| a.eq_ignore_ascii_case(&app)) {
                    return Err(format!("{app} is already linked to {key}"));
                }
                linked.apps.push(app);
                Ok(())
            });
            (vec![FileKey::Profile(profile)], meta(label, target), change)
        }
        Edit::UnlinkApp { profile, app } => {
            let label = format!("Unlinked {app} from {profile}");
            let target = format!("apps of {profile}");
            let key = profile.clone();
            let change: Change = Box::new(move |config| {
                let linked = profile_mut(config, &key)?;
                let Some(at) = linked
                    .apps
                    .iter()
                    .position(|a| a.eq_ignore_ascii_case(&app))
                else {
                    return Err(format!("{app} isn't linked to {key}"));
                };
                linked.apps.remove(at);
                Ok(())
            });
            (vec![FileKey::Profile(profile)], meta(label, target), change)
        }
        Edit::CreateProfile { id, name, parent } => {
            let name = name.map_or_else(|| id.to_string(), |n| n.trim().to_owned());
            let label = format!("Created profile {name}");
            let target = format!("profile {id}");
            let key = id.clone();
            let change: Change = Box::new(move |config| {
                if config.profiles.contains_key(&key) {
                    return Err(format!("there's already a profile {key}"));
                }
                if name.is_empty() {
                    return Err("the profile needs a name".to_owned());
                }
                let parent = parent.unwrap_or_else(ProfileId::default_id);
                known(config, &parent)?;
                let profile = Profile {
                    name,
                    parent: Some(parent),
                    ..default_profile()
                };
                config.profiles.insert(key, profile);
                Ok(())
            });
            (vec![FileKey::Profile(id)], meta(label, target), change)
        }
    };
    store.edit(files, meta, change).await
}

fn meta(label: String, target: String) -> EditMeta {
    EditMeta {
        label,
        target,
        pace: Pace::Discrete,
    }
}

fn known(config: &Config, id: &ProfileId) -> Result<(), String> {
    if config.profiles.contains_key(id) {
        Ok(())
    } else {
        Err(format!("there's no profile {id}"))
    }
}

fn profile_mut<'a>(config: &'a mut Config, id: &ProfileId) -> Result<&'a mut Profile, String> {
    config
        .profiles
        .get_mut(id)
        .ok_or_else(|| format!("there's no profile {id}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{EditError, StorePaths};

    fn id(s: &str) -> ProfileId {
        ProfileId::new(s).unwrap()
    }

    async fn store_in(dir: &std::path::Path) -> ConfigStore {
        ConfigStore::start(StorePaths::under(dir)).await
    }

    fn is_invalid(result: &Result<(), StoreError>) -> bool {
        matches!(result, Err(StoreError::Edit(EditError::Invalid(_))))
    }

    #[tokio::test]
    async fn pin_is_saved_to_settings_and_unpin_clears_it() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = StorePaths::under(tmp.path());
        let store = store_in(tmp.path()).await;
        let pin = |profile: Option<&str>| Edit::Pin {
            profile: profile.map(id),
        };
        apply_edit(&store, pin(Some("default"))).await.unwrap();
        store.published().await;
        assert_eq!(store.config().borrow().settings.pinned, Some(id("default")));
        let file = paths.config.path.join("settings.toml");
        assert!(std::fs::read_to_string(file).unwrap().contains("pinned"));
        assert!(is_invalid(&apply_edit(&store, pin(Some("nope"))).await));
        apply_edit(&store, pin(None)).await.unwrap();
        store.published().await;
        assert_eq!(store.config().borrow().settings.pinned, None);
        store.shutdown().await;
    }

    /// Linking and unlinking an app are each one undo step, and a repeat is refused.
    #[tokio::test]
    async fn link_and_unlink_are_undo_steps_and_repeats_are_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let store = store_in(tmp.path()).await;
        let default = id("default");
        let apps = |store: &ConfigStore| store.config().borrow().profiles[&default].apps.clone();
        let link = || Edit::LinkApp {
            profile: default.clone(),
            app: "game.exe".into(),
        };
        let unlink = || Edit::UnlinkApp {
            profile: default.clone(),
            app: "game.exe".into(),
        };

        apply_edit(&store, link()).await.unwrap();
        store.published().await;
        assert_eq!(apps(&store), vec!["game.exe"]);
        assert!(is_invalid(&apply_edit(&store, link()).await));
        apply_edit(&store, unlink()).await.unwrap();
        store.published().await;
        assert!(apps(&store).is_empty());
        assert!(is_invalid(&apply_edit(&store, unlink()).await));

        // Undo brings the unlink back, then the link.
        let undone = store.undo().await.unwrap();
        store.published().await;
        assert_eq!(undone.as_deref(), Some("Unlinked game.exe from default"));
        assert_eq!(apps(&store), vec!["game.exe"]);
        let undone = store.undo().await.unwrap();
        store.published().await;
        assert_eq!(undone.as_deref(), Some("Linked game.exe to default"));
        assert!(apps(&store).is_empty());
        store.shutdown().await;
    }

    /// Links match apps ignoring case, so linking and unlinking do too.
    #[tokio::test]
    async fn link_and_unlink_ignore_case() {
        let tmp = tempfile::tempdir().unwrap();
        let store = store_in(tmp.path()).await;
        let edit = |link: bool, app: &str| {
            let (profile, app) = (id("default"), app.to_owned());
            if link {
                Edit::LinkApp { profile, app }
            } else {
                Edit::UnlinkApp { profile, app }
            }
        };
        apply_edit(&store, edit(true, r"C:\Games\cs2.exe"))
            .await
            .unwrap();
        store.published().await;
        assert!(is_invalid(
            &apply_edit(&store, edit(true, r"c:\games\CS2.EXE")).await
        ));
        apply_edit(&store, edit(false, r"C:\GAMES\cs2.exe"))
            .await
            .unwrap();
        store.published().await;
        assert!(
            store.config().borrow().profiles[&id("default")]
                .apps
                .is_empty()
        );
        store.shutdown().await;
    }

    #[tokio::test]
    async fn create_profile_writes_its_file_and_defaults_to_the_default_parent() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = StorePaths::under(tmp.path());
        let store = store_in(tmp.path()).await;
        let create = |name: &str, parent: Option<&str>| Edit::CreateProfile {
            id: id(name),
            name: None,
            parent: parent.map(id),
        };

        apply_edit(&store, create("gaming", None)).await.unwrap();
        store.published().await;
        let profile = store.config().borrow().profiles[&id("gaming")].clone();
        assert_eq!(profile.name, "gaming");
        assert_eq!(profile.parent, Some(id("default")));
        let file = paths.config.path.join("profiles").join("gaming.toml");
        assert!(file.is_file());
        assert!(is_invalid(
            &apply_edit(&store, create("gaming", None)).await
        ));
        assert!(is_invalid(
            &apply_edit(&store, create("other", Some("nope"))).await
        ));

        let undone = store.undo().await.unwrap();
        store.published().await;
        assert_eq!(undone.as_deref(), Some("Created profile gaming"));
        store.shutdown().await;
    }
}
