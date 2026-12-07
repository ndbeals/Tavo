//! Turns one client [`Edit`] into a change to the config store. Each edit is one undo step.

use tavo_core::Lighting;
use tavo_core::config::{
    ButtonAction, Edit, Effect, LinkWhen, MouseSetting, MouseSettings, Profile, ProfileId,
    Settings, ZoneLighting, chain, default_profile, resolve,
};
use serde_json::Value;

use crate::config::{Change, Config, ConfigStore, EditMeta, FileKey, Pace, StoreError};

/// Applies `edit` through the store. A refused edit (a profile that's missing or already exists,
/// an app that's already linked or isn't) changes nothing and fails with [`StoreError::Edit`].
pub async fn apply_edit(store: &ConfigStore, edit: Edit) -> Result<(), StoreError> {
    let one = |id: &ProfileId| vec![FileKey::Profile(id.clone())];
    // For a change that can span files. Listing one it leaves alone costs nothing.
    let all = |more: &[&ProfileId]| {
        let config = store.config().borrow().clone();
        let ids = config.profiles.keys().chain(more.iter().copied());
        let mut files: Vec<_> = ids.cloned().map(FileKey::Profile).collect();
        files.push(FileKey::Settings);
        files
    };
    let (files, label, change): (Vec<FileKey>, String, Change) = match edit {
        Edit::SetSettings { from, settings } => {
            let change: Change = Box::new(move |config| {
                config.settings = changed(&config.settings, &from, &settings)?;
                Ok(())
            });
            (
                vec![FileKey::Settings],
                "Changed the settings".to_owned(),
                change,
            )
        }
        Edit::Pin { profile } => {
            let label = match &profile {
                Some(id) => format!("Pinned {id}"),
                None => "Unpinned".to_owned(),
            };
            let change: Change = Box::new(move |config| {
                if let Some(id) = &profile {
                    known(config, id)?;
                }
                config.settings.app.pinned = profile;
                Ok(())
            });
            (vec![FileKey::Settings], label, change)
        }
        Edit::SetLightingLock { profile } => {
            let label = match &profile {
                Some(id) => format!("Locked the lighting to {id}"),
                None => "Unlocked the lighting".to_owned(),
            };
            let change: Change = Box::new(move |config| {
                if let Some(id) = &profile {
                    known(config, id)?;
                }
                config.settings.app.lighting_lock = profile;
                Ok(())
            });
            (vec![FileKey::Settings], label, change)
        }
        Edit::LinkApp { profile, app, when } => {
            let label = format!("Linked {app} to {profile}");
            let files = one(&profile);
            let change: Change = Box::new(move |config| {
                let linked = profile_mut(config, &profile)?;
                let mut links = linked.apps.iter().chain(&linked.running_apps);
                if links.any(|a| a.eq_ignore_ascii_case(&app)) {
                    return Err(format!("{app} is already linked to {profile}"));
                }
                links_mut(linked, when).push(app);
                Ok(())
            });
            (files, label, change)
        }
        Edit::UnlinkApp { profile, app } => {
            let label = format!("Unlinked {app} from {profile}");
            let files = one(&profile);
            let change: Change = Box::new(move |config| {
                let linked = profile_mut(config, &profile)?;
                let count = linked.apps.len() + linked.running_apps.len();
                for links in [&mut linked.apps, &mut linked.running_apps] {
                    links.retain(|a| !a.eq_ignore_ascii_case(&app));
                }
                if linked.apps.len() + linked.running_apps.len() == count {
                    return Err(format!("{app} isn't linked to {profile}"));
                }
                Ok(())
            });
            (files, label, change)
        }
        Edit::SetLinkWhen { profile, app, when } => {
            let label = format!("Changed a link of {profile}");
            let files = one(&profile);
            let change: Change = Box::new(move |config| {
                let linked = profile_mut(config, &profile)?;
                let (other, to) = match when {
                    LinkWhen::Focus => (LinkWhen::Running, LinkWhen::Focus),
                    LinkWhen::Running => (LinkWhen::Focus, LinkWhen::Running),
                };
                let same = |a: &String| a.eq_ignore_ascii_case(&app);
                let there = links_mut(linked, to).iter().any(same);
                let from = links_mut(linked, other);
                match from.iter().position(same) {
                    Some(at) => {
                        let app = from.remove(at);
                        if !there {
                            links_mut(linked, to).push(app);
                        }
                    }
                    None if there => {}
                    None => return Err(format!("{app} isn't linked to {profile}")),
                }
                Ok(())
            });
            (files, label, change)
        }
        Edit::CreateProfile { id, name, parent } => {
            let name = name.map_or_else(|| id.to_string(), |n| n.trim().to_owned());
            let label = format!("Created profile {name}");
            let files = one(&id);
            let change: Change = Box::new(move |config| {
                let parent = parent.unwrap_or_else(ProfileId::default_id);
                create(config, id, name, parent, Vec::new())
            });
            (files, label, change)
        }
        Edit::CreateProfiles { profiles } => {
            let label = format!("Created {} profiles", profiles.len());
            let files = all(&profiles.iter().map(|p| &p.id).collect::<Vec<_>>());
            let change: Change = Box::new(move |config| {
                // In order: one may be the parent of those after it.
                for new in profiles {
                    let name = new.name.trim().to_owned();
                    create(config, new.id, name, new.parent, new.apps)?;
                }
                Ok(())
            });
            (files, label, change)
        }
        Edit::DeleteProfile { profile } => {
            let label = format!("Deleted {profile}");
            let change: Change = Box::new(move |config| delete(config, &profile));
            (all(&[]), label, change)
        }
        Edit::RenameProfile { profile, name } => {
            let label = format!("Renamed {profile}");
            let files = one(&profile);
            let change: Change = Box::new(move |config| {
                let name = name.trim();
                if name.is_empty() {
                    return Err("the profile needs a name".to_owned());
                }
                profile_mut(config, &profile)?.name = name.to_owned();
                Ok(())
            });
            (files, label, change)
        }
        Edit::SetParent { profile, parent } => {
            let label = format!("Moved {profile} under {parent}");
            let files = one(&profile);
            let change: Change = Box::new(move |config| {
                known(config, &parent)?;
                if profile == ProfileId::default_id()
                    || chain(&config.profiles, &parent).0.contains(&profile)
                {
                    return Err(format!("{profile} can't inherit from {parent}"));
                }
                let p = profile_mut(config, &profile)?;
                (p.parent, p.standalone) = (Some(parent), false);
                Ok(())
            });
            (files, label, change)
        }
        Edit::MakeStandalone { profile } => {
            let label = format!("Made {profile} inherit from nothing");
            let files = one(&profile);
            let change: Change = Box::new(move |config| {
                if profile == ProfileId::default_id() {
                    return Err("default has no parent to leave".to_owned());
                }
                let p = profile_mut(config, &profile)?;
                (p.parent, p.standalone) = (None, true);
                Ok(())
            });
            (files, label, change)
        }
        Edit::SetAutoSwitch { profile, enabled } => {
            let label = format!("Changed automatic switching of {profile}");
            let files = one(&profile);
            let change: Change = Box::new(move |config| {
                profile_mut(config, &profile)?.auto_switch = enabled;
                Ok(())
            });
            (files, label, change)
        }
        Edit::SetOnboardSlot { profile, slot } => {
            let label = format!("Changed the slot of {profile}");
            let files = one(&profile);
            let change: Change = Box::new(move |config| {
                if profile == ProfileId::default_id() {
                    return Err("default keeps slot 1".to_owned());
                }
                profile_mut(config, &profile)?.onboard = slot;
                Ok(())
            });
            (files, label, change)
        }
        Edit::SetMouse {
            profile,
            mouse,
            settings,
        } => {
            let label = format!("Changed {profile}");
            let files = one(&profile);
            let change: Change =
                Box::new(move |config| set_mouse(profile_mut(config, &profile)?, mouse, settings));
            (files, label, change)
        }
        Edit::SetMacro { profile, name, def } => {
            let label = format!("Changed macro {name}");
            let files = one(&profile);
            let change: Change = Box::new(move |config| {
                let macros = &mut profile_mut(config, &profile)?.macros;
                match def {
                    Some(def) => macros.insert(name, def),
                    None => macros.remove(&name),
                };
                Ok(())
            });
            (files, label, change)
        }
        Edit::RenameMacro { profile, from, to } => {
            let label = format!("Renamed macro {from} to {to}");
            let change: Change = Box::new(move |config| rename_macro(config, &profile, &from, to));
            (all(&[]), label, change)
        }
        Edit::MoveMacro { name, from, to } => {
            let label = format!("Moved macro {name}");
            let files = vec![FileKey::Profile(from.clone()), FileKey::Profile(to.clone())];
            let change: Change = Box::new(move |config| {
                if from == to {
                    return Ok(());
                }
                if profile_mut(config, &to)?.macros.contains_key(&name) {
                    return Err(format!("{to} already has a macro {name}"));
                }
                let def = profile_mut(config, &from)?.macros.remove(&name);
                let def = def.ok_or_else(|| format!("{from} has no macro {name}"))?;
                profile_mut(config, &to)?.macros.insert(name, def);
                Ok(())
            });
            (files, label, change)
        }
    };
    // Only a continuous edit, of which there are none here, uses the target.
    let meta = EditMeta {
        target: label.clone(),
        label,
        pace: Pace::Discrete,
    };
    store.edit(files, meta, change).await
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

fn links_mut(profile: &mut Profile, when: LinkWhen) -> &mut Vec<String> {
    match when {
        LinkWhen::Focus => &mut profile.apps,
        LinkWhen::Running => &mut profile.running_apps,
    }
}

fn create(
    config: &mut Config,
    id: ProfileId,
    name: String,
    parent: ProfileId,
    apps: Vec<String>,
) -> Result<(), String> {
    if config.profiles.contains_key(&id) {
        return Err(format!("there's already a profile {id}"));
    }
    if name.is_empty() {
        return Err("the profile needs a name".to_owned());
    }
    known(config, &parent)?;
    let profile = Profile {
        name,
        parent: Some(parent),
        apps,
        ..default_profile()
    };
    config.profiles.insert(id, profile);
    Ok(())
}

fn delete(config: &mut Config, id: &ProfileId) -> Result<(), String> {
    if *id == ProfileId::default_id() {
        return Err("default can't be deleted".to_owned());
    }
    let gone = config.profiles.remove(id);
    let gone = gone.ok_or_else(|| format!("there's no profile {id}"))?;
    let up = gone.parent.unwrap_or_else(ProfileId::default_id);
    for (child, profile) in &mut config.profiles {
        if profile.parent.as_ref() == Some(id) && gone.standalone {
            // They take its place: inheriting from nothing too.
            (profile.parent, profile.standalone) = (None, true);
        } else if profile.parent.as_ref() == Some(id) {
            // A loop made by hand must not leave a profile its own parent.
            let up = if *child == up {
                ProfileId::default_id()
            } else {
                up.clone()
            };
            profile.parent = Some(up);
        }
    }
    for held in [
        &mut config.settings.app.pinned,
        &mut config.settings.app.lighting_lock,
    ] {
        if held.as_ref() == Some(id) {
            *held = None;
        }
    }
    Ok(())
}

fn rename_macro(config: &mut Config, id: &ProfileId, from: &str, to: String) -> Result<(), String> {
    let users: Vec<_> = (config.profiles.keys())
        .filter(|user| {
            let macros = resolve(&config.profiles, user, None).macros;
            macros.get(from).is_some_and(|m| m.from == *id)
        })
        .cloned()
        .collect();
    let macros = &mut profile_mut(config, id)?.macros;
    if from != to && macros.contains_key(&to) {
        return Err(format!("{id} already has a macro {to}"));
    }
    let def = macros.remove(from);
    let def = def.ok_or_else(|| format!("{id} has no macro {from}"))?;
    macros.insert(to.clone(), def);
    for user in users {
        for mouse in profile_mut(config, &user)?.mice.values_mut() {
            for action in mouse.buttons.values_mut().chain(mouse.gshift.values_mut()) {
                if let ButtonAction::Macro(name) | ButtonAction::Stop(name) = action
                    && name == from
                {
                    name.clone_from(&to);
                }
            }
        }
    }
    Ok(())
}

fn set_mouse(
    profile: &mut Profile,
    mouse: String,
    settings: Vec<MouseSetting>,
) -> Result<(), String> {
    let before = profile.mice.get(&mouse).cloned().unwrap_or_default();
    let mut own = before.clone();
    let stages = settings.iter().any(|s| {
        matches!(
            s,
            MouseSetting::DpiStage { .. } | MouseSetting::DefaultStage(_)
        )
    });
    for setting in settings {
        set(&mut own, setting)?;
    }
    if stages {
        own.dpi.sort_stages();
    }
    // A reset of what isn't set must not remove, or add, an entry.
    if own != before {
        if own == MouseSettings::default() {
            profile.mice.remove(&mouse);
        } else {
            profile.mice.insert(mouse, own);
        }
    }
    Ok(())
}

fn set(own: &mut MouseSettings, setting: MouseSetting) -> Result<(), String> {
    match setting {
        MouseSetting::LightingOff(off) => own.lighting_off = off,
        MouseSetting::Lighting { zone, lighting } => {
            match lighting.map(stored).transpose()? {
                Some(lighting) => own.lighting.insert(zone, lighting),
                None => own.lighting.remove(&zone),
            };
        }
        MouseSetting::DpiStage { stage, dpi } => {
            match dpi {
                Some(dpi) => own.dpi.stages.insert(stage, dpi),
                None => own.dpi.stages.remove(&stage),
            };
        }
        MouseSetting::DefaultStage(stage) => own.dpi.default_stage = stage,
        MouseSetting::Shift(dpi) => own.dpi.shift = dpi,
        MouseSetting::ReportRate(hz) => own.report_rate = hz,
        MouseSetting::Button {
            button,
            gshift,
            action,
        } => {
            let set = if gshift {
                &mut own.gshift
            } else {
                &mut own.buttons
            };
            let button = format!("g{button}");
            match action {
                Some(action) => set.insert(button, action),
                None => set.remove(&button),
            };
        }
    }
    Ok(())
}

/// `current` with what `to` changes from `from`, value by value; a list is one value.
fn changed(current: &Settings, from: &Settings, to: &Settings) -> Result<Settings, String> {
    fn merge(current: &mut Value, from: &Value, to: &Value) {
        match (current, to) {
            (Value::Object(current), Value::Object(to)) => {
                for (key, to) in to {
                    let current = current.entry(key.clone()).or_insert(Value::Null);
                    merge(current, &from[key.as_str()], to);
                }
            }
            (current, to) if from != to => *current = to.clone(),
            _ => {}
        }
    }
    let value = |s: &Settings| serde_json::to_value(s).map_err(|e| e.to_string());
    let mut merged = value(current)?;
    merge(&mut merged, &value(from)?, &value(to)?);
    serde_json::from_value(merged).map_err(|e| e.to_string())
}

/// The fields `lighting`'s effect has, checked.
fn stored(lighting: ZoneLighting) -> Result<Lighting, String> {
    let ZoneLighting {
        effect,
        rgb,
        period_ms,
        brightness,
    } = lighting;
    let stored = match effect {
        Effect::Off => Lighting::Off,
        Effect::Fixed => Lighting::Fixed { rgb, brightness },
        Effect::Cycle => Lighting::Cycle {
            period_ms,
            brightness,
        },
        Effect::Breathing => Lighting::Breathing {
            rgb,
            period_ms,
            brightness,
        },
    };
    stored.check()?;
    Ok(stored)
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
        assert_eq!(
            store.config().borrow().settings.app.pinned,
            Some(id("default"))
        );
        let file = paths.config.path.join("settings.toml");
        assert!(std::fs::read_to_string(file).unwrap().contains("pinned"));
        assert!(is_invalid(&apply_edit(&store, pin(Some("nope"))).await));
        apply_edit(&store, pin(None)).await.unwrap();
        store.published().await;
        assert_eq!(store.config().borrow().settings.app.pinned, None);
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
            when: LinkWhen::Focus,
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
                let when = LinkWhen::Focus;
                Edit::LinkApp { profile, app, when }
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

    use std::path::{Path, PathBuf};

    use tavo_core::config::{MacroDef, MouseButton, NewProfile, Step};

    const MOUSE: &str = "g502-lightspeed";
    const WORK: &str = r#"# mine
version = 1
name = "Work" # keep
parent = "default"

[mice.g502-lightspeed]
report_rate = 500 # office
buttons = { g4 = { dpi = "next" }, g5 = { dpi = "previous" } }

[mice.g502-lightspeed.dpi]
stages = { 1 = 800, 2 = 1600 }
"#;

    fn profile_path(dir: &Path, name: &str) -> PathBuf {
        let profiles = StorePaths::under(dir).config.path.join("profiles");
        profiles.join(format!("{name}.toml"))
    }

    /// A store over a folder that already holds these profiles' files.
    async fn store_with(files: &[(&str, &str)]) -> (tempfile::TempDir, ConfigStore) {
        let tmp = tempfile::tempdir().unwrap();
        for (name, text) in files {
            let path = profile_path(tmp.path(), name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let store = store_in(tmp.path()).await;
        (tmp, store)
    }

    async fn run(store: &ConfigStore, edit: Edit) -> Result<(), StoreError> {
        let result = apply_edit(store, edit).await;
        store.published().await;
        result
    }

    async fn undo(store: &ConfigStore) -> Option<String> {
        let undone = store.undo().await.unwrap();
        store.published().await;
        undone
    }

    fn profile(store: &ConfigStore, name: &str) -> Profile {
        store.config().borrow().profiles[&id(name)].clone()
    }

    fn mouse(profile_name: &str, settings: Vec<MouseSetting>) -> Edit {
        Edit::SetMouse {
            profile: id(profile_name),
            mouse: MOUSE.into(),
            settings,
        }
    }

    fn child(name: &str, parent: &str) -> NewProfile {
        NewProfile {
            id: id(name),
            name: name.into(),
            parent: id(parent),
            apps: vec![],
        }
    }

    #[tokio::test]
    async fn edit_keeps_comments_and_order() {
        let (tmp, store) = store_with(&[("work", WORK)]).await;
        let stage = MouseSetting::DpiStage {
            stage: 2,
            dpi: Some(3200),
        };
        run(&store, mouse("work", vec![stage])).await.unwrap();
        let text = std::fs::read_to_string(profile_path(tmp.path(), "work")).unwrap();
        assert_eq!(text, WORK.replace("1600", "3200"));
        store.shutdown().await;
    }

    #[tokio::test]
    async fn a_stage_edit_sorts_the_stages_and_the_default_follows() {
        let (_tmp, store) = store_with(&[("work", WORK)]).await;
        let stage = |stage, dpi| MouseSetting::DpiStage {
            stage,
            dpi: Some(dpi),
        };
        let default = MouseSetting::DefaultStage(Some(1));
        // Stage 1 (the default) goes above stage 2: they swap, and the default moves with it.
        run(&store, mouse("work", vec![default, stage(1, 3200)]))
            .await
            .unwrap();
        let dpi = profile(&store, "work").mice[MOUSE].dpi.clone();
        assert_eq!(
            dpi.stages,
            std::collections::BTreeMap::from([(1, 1600), (2, 3200)])
        );
        assert_eq!(dpi.default_stage, Some(2));
        // An edit that touches no stage leaves a stage order alone.
        run(
            &store,
            mouse("work", vec![MouseSetting::ReportRate(Some(250))]),
        )
        .await
        .unwrap();
        assert_eq!(profile(&store, "work").mice[MOUSE].dpi, dpi);
        store.shutdown().await;
    }

    #[tokio::test]
    async fn reset_removes_the_key() {
        let (tmp, store) = store_with(&[("work", WORK)]).await;
        let text = || std::fs::read_to_string(profile_path(tmp.path(), "work")).unwrap();
        // Of what isn't set: nothing changes.
        run(&store, mouse("work", vec![MouseSetting::Shift(None)]))
            .await
            .unwrap();
        assert_eq!(text(), WORK);
        run(&store, mouse("work", vec![MouseSetting::ReportRate(None)]))
            .await
            .unwrap();
        assert!(!text().contains("report_rate"), "{}", text());
        assert!(text().contains("# keep") && text().contains("g4"));
        assert_eq!(profile(&store, "work").mice[MOUSE].report_rate, None);
        store.shutdown().await;
    }

    #[tokio::test]
    async fn delete_profile_reparents_children_in_one_undo_step() {
        let (_tmp, store) = store_with(&[]).await;
        let profiles = vec![
            child("games", "default"),
            child("fps", "games"),
            child("cs", "fps"),
        ];
        run(&store, Edit::CreateProfiles { profiles })
            .await
            .unwrap();
        let pinned = Some(id("fps"));
        run(
            &store,
            Edit::Pin {
                profile: pinned.clone(),
            },
        )
        .await
        .unwrap();
        let gone = Edit::DeleteProfile { profile: id("fps") };
        run(&store, gone).await.unwrap();
        assert_eq!(profile(&store, "cs").parent, Some(id("games")));
        assert!(!store.config().borrow().profiles.contains_key(&id("fps")));
        assert_eq!(store.config().borrow().settings.app.pinned, None);
        assert_eq!(undo(&store).await.as_deref(), Some("Deleted fps"));
        assert_eq!(profile(&store, "cs").parent, Some(id("fps")));
        assert_eq!(profile(&store, "fps").parent, Some(id("games")));
        assert_eq!(store.config().borrow().settings.app.pinned, pinned);
        store.shutdown().await;
    }

    #[tokio::test]
    async fn create_profiles_is_one_undo_step() {
        let (_tmp, store) = store_with(&[]).await;
        let count = |store: &ConfigStore| store.config().borrow().profiles.len();
        // One bad profile refuses them all.
        let bad = vec![child("games", "default"), child("fps", "nope")];
        let refused = run(&store, Edit::CreateProfiles { profiles: bad }).await;
        assert!(is_invalid(&refused));
        assert_eq!(count(&store), 1);
        let profiles = vec![child("games", "default"), child("fps", "games")];
        run(&store, Edit::CreateProfiles { profiles })
            .await
            .unwrap();
        assert_eq!(count(&store), 3);
        assert_eq!(undo(&store).await.as_deref(), Some("Created 2 profiles"));
        assert_eq!(count(&store), 1);
        assert_eq!(undo(&store).await, None);
        store.shutdown().await;
    }

    #[tokio::test]
    async fn a_stale_settings_copy_undoes_nothing() {
        let (_tmp, store) = store_with(&[]).await;
        let stale = store.config().borrow().settings.clone();
        let pin = Edit::Pin {
            profile: Some(id("default")),
        };
        run(&store, pin).await.unwrap();
        let mut settings = stale.clone();
        settings.gui.notice_on_switch = false;
        let edit = Edit::SetSettings {
            from: Box::new(stale),
            settings: Box::new(settings),
        };
        run(&store, edit).await.unwrap();
        let now = store.config().borrow().settings.clone();
        assert_eq!(now.app.pinned, Some(id("default")));
        assert!(!now.gui.notice_on_switch);
        store.shutdown().await;
    }

    #[tokio::test]
    async fn set_parent_refuses_a_cycle() {
        let (_tmp, store) = store_with(&[]).await;
        let profiles = vec![child("games", "default"), child("fps", "games")];
        run(&store, Edit::CreateProfiles { profiles })
            .await
            .unwrap();
        let set = |profile: &str, parent: &str| Edit::SetParent {
            profile: id(profile),
            parent: id(parent),
        };
        assert!(is_invalid(&run(&store, set("games", "fps")).await));
        assert!(is_invalid(&run(&store, set("games", "games")).await));
        assert!(is_invalid(&run(&store, set("default", "games")).await));
        run(&store, set("fps", "default")).await.unwrap();
        assert_eq!(profile(&store, "fps").parent, Some(id("default")));
        store.shutdown().await;
    }

    #[tokio::test]
    async fn standalone_profiles_leave_default_and_come_back() {
        let (_tmp, store) = store_with(&[]).await;
        let profiles = vec![child("games", "default"), child("fps", "games")];
        run(&store, Edit::CreateProfiles { profiles })
            .await
            .unwrap();
        let solo = |profile: &str| Edit::MakeStandalone {
            profile: id(profile),
        };
        assert!(is_invalid(&run(&store, solo("default")).await));
        run(&store, solo("games")).await.unwrap();
        let games = profile(&store, "games");
        assert!(games.standalone && games.parent.is_none());
        let chain = chain(&store.config().borrow().profiles, &id("fps")).0;
        assert_eq!(chain, [id("fps"), id("games")]);
        // Deleting it leaves its child standalone too.
        run(
            &store,
            Edit::DeleteProfile {
                profile: id("games"),
            },
        )
        .await
        .unwrap();
        let fps = profile(&store, "fps");
        assert!(fps.standalone && fps.parent.is_none());
        // Moving it under a profile makes it inherit again.
        let under = Edit::SetParent {
            profile: id("fps"),
            parent: id("default"),
        };
        run(&store, under).await.unwrap();
        let fps = profile(&store, "fps");
        assert!(!fps.standalone && fps.parent == Some(id("default")));
        store.shutdown().await;
    }

    #[tokio::test]
    async fn edit_refused_on_a_broken_file() {
        let (tmp, store) = store_with(&[("work", WORK)]).await;
        let path = profile_path(tmp.path(), "work");
        let broken = format!("{WORK}not toml [");
        std::fs::write(&path, &broken).unwrap();
        let rename = Edit::RenameProfile {
            profile: id("work"),
            name: "Office".into(),
        };
        let refused = run(&store, rename).await;
        assert!(
            matches!(refused, Err(StoreError::Edit(EditError::Refused { .. }))),
            "{refused:?}"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);
        store.shutdown().await;
    }

    #[tokio::test]
    async fn running_link_roundtrips() {
        let (tmp, store) = store_with(&[("work", WORK)]).await;
        let link = |when| Edit::LinkApp {
            profile: id("work"),
            app: "chat.exe".into(),
            when,
        };
        run(&store, link(LinkWhen::Running)).await.unwrap();
        let text = std::fs::read_to_string(profile_path(tmp.path(), "work")).unwrap();
        assert!(text.contains(r#"running_apps = ["chat.exe"]"#), "{text}");
        assert!(text.starts_with("# mine"));
        // Already linked, whichever list it's in.
        assert!(is_invalid(&run(&store, link(LinkWhen::Focus)).await));
        let when = Edit::SetLinkWhen {
            profile: id("work"),
            app: "CHAT.exe".into(),
            when: LinkWhen::Focus,
        };
        run(&store, when).await.unwrap();
        assert_eq!(profile(&store, "work").apps, ["chat.exe"]);
        assert!(profile(&store, "work").running_apps.is_empty());
        undo(&store).await;
        assert_eq!(profile(&store, "work").running_apps, ["chat.exe"]);
        let unlink = Edit::UnlinkApp {
            profile: id("work"),
            app: "chat.exe".into(),
        };
        run(&store, unlink).await.unwrap();
        assert!(profile(&store, "work").running_apps.is_empty());
        store.shutdown().await;
    }

    /// The window can send a macro with no steps, a step that types nothing, and a name with spaces.
    #[tokio::test]
    async fn move_macro_is_one_undo_step() {
        let (_tmp, store) = store_with(&[("work", WORK)]).await;
        let set = |name: &str, steps: Vec<Step>| Edit::SetMacro {
            profile: id("default"),
            name: name.into(),
            def: Some(MacroDef::Once { steps }),
        };
        run(&store, set("New macro", vec![])).await.unwrap();
        let steps = vec![Step::Text(String::new()), Step::Click(MouseButton::Left)];
        run(&store, set("blank", steps.clone())).await.unwrap();
        for name in ["New macro", "blank"] {
            let moved = Edit::MoveMacro {
                name: name.into(),
                from: id("default"),
                to: id("work"),
            };
            run(&store, moved).await.unwrap();
        }
        let blank = MacroDef::Once { steps };
        assert_eq!(profile(&store, "work").macros["blank"], blank);
        assert!(profile(&store, "work").macros.contains_key("New macro"));
        assert!(profile(&store, "default").macros.is_empty());
        assert_eq!(undo(&store).await.as_deref(), Some("Moved macro blank"));
        assert_eq!(profile(&store, "default").macros["blank"], blank);
        assert!(!profile(&store, "work").macros.contains_key("blank"));
        store.shutdown().await;
    }

    #[tokio::test]
    async fn move_macro_refuses_a_name_clash() {
        let (_tmp, store) = store_with(&[("work", WORK)]).await;
        for profile in ["default", "work"] {
            let set = Edit::SetMacro {
                profile: id(profile),
                name: "spray".into(),
                def: Some(MacroDef::Once { steps: vec![] }),
            };
            run(&store, set).await.unwrap();
        }
        let moved = Edit::MoveMacro {
            name: "spray".into(),
            from: id("default"),
            to: id("work"),
        };
        assert!(is_invalid(&run(&store, moved).await));
        assert!(profile(&store, "default").macros.contains_key("spray"));
        store.shutdown().await;
    }
}
