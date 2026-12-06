//! Saving a profile to its on-board slot, and what a slot would hold.

use std::collections::BTreeMap;

use jsonrpsee::core::RpcResult;
use tavo_core::Presence;
use tavo_core::config::{
    ProfileId, ProfileProblem, ResolvedMouse, model_key, onboard_slot, resolve, slot_problems,
};
use tavo_hidpp::HidppError;
use tavo_ipc::{ErrorCode, SaveReply};

use super::{Compiled, compile, macro_sectors, record_save};
use crate::config::Config;
use crate::devices::DeviceManager;
use crate::profiles::{ProfileEngine, problem_message};

/// Each on-board profile's slot: `default` is slot 1, the others their `onboard` setting unless
/// another profile has that slot first.
pub fn onboard_slots(config: &Config) -> BTreeMap<ProfileId, u8> {
    let mut slots: BTreeMap<ProfileId, u8> = (config.profiles.keys())
        .filter_map(|id| Some((id.clone(), onboard_slot(&config.profiles, id)?)))
        .collect();
    slots.insert(ProfileId::default_id(), 1);
    slots
}

/// What saving `id` to `slot` writes over `base` (slot 1's sector) on a mouse of model `key` with
/// `sector_count` sectors. Its problems are the resolver's, then the compiler's, each once.
pub fn image(
    config: &Config,
    id: &ProfileId,
    key: &str,
    slot: u8,
    base: &[u8],
    sector_count: u8,
) -> Result<Compiled, String> {
    let resolved = resolve(
        &config.profiles,
        id,
        config.settings.app.lighting_lock.as_ref(),
    );
    let name = (config.profiles.get(id)).map_or(id.as_str(), |p| p.name.as_str());
    let sectors = macro_sectors(slot, sector_count);
    let mut compiled = compile(&resolved, key, slot, name, base, &sectors)?;
    let mut problems = resolved.problems;
    for p in compiled.problems {
        if !problems.contains(&p) {
            problems.push(p);
        }
    }
    compiled.problems = problems;
    Ok(compiled)
}

/// Writes `id` to its slot on the first connected mouse with on-board profiles, then has the engine
/// read that mouse's flash again and send it everything again. Refused for a host-mode profile,
/// with no such mouse, and, before anything is written, when the profile has an error.
pub async fn save(
    devices: &DeviceManager,
    engine: &ProfileEngine,
    id: &ProfileId,
) -> RpcResult<SaveReply> {
    let refused = |why: String| ErrorCode::Refused.error(why);
    let config = engine.config();
    if !config.profiles.contains_key(id) {
        return Err(refused(format!("no profile {id}")));
    }
    let default = ProfileId::default_id();
    let slot_problem = (slot_problems(&config.profiles).into_iter()).find(|p| match p {
        ProfileProblem::DuplicateSlot { profile, .. } => profile == id,
        ProfileProblem::OnboardOnDefault => *id == default,
        _ => false,
    });
    if let Some(p) = slot_problem {
        let why = problem_message(&p, &config);
        return Err(refused(format!("{id} can't be saved: {why}")));
    }
    let slots = onboard_slots(&config);
    let Some(&slot) = slots.get(id) else {
        return Err(refused(format!(
            "{id} is a host-mode profile: give it an onboard slot (2 to 5) to save it"
        )));
    };
    // shortcut: the first connected mouse with on-board profiles; key by device if anyone has two
    // only a mouse has capabilities listed
    let mouse = (devices.list().devices.into_iter())
        .filter(|d| !matches!(d.presence, Presence::Offline { .. }))
        .map(|d| d.info)
        .find(|d| d.capabilities.onboard_profiles)
        .ok_or_else(|| refused("no connected mouse has on-board profiles".to_owned()))?;
    let key = model_key(&mouse.name);
    let used: Vec<u8> = slots.into_values().collect();
    let lock = config.settings.app.lighting_lock.as_ref();
    let disabled = (resolve(&config.profiles, id, lock).mice.get(&key))
        .is_some_and(ResolvedMouse::lighting_disabled);
    let kept = disabled.then(|| {
        "disabling lighting isn't saved to the mouse: the slot keeps slot 1's lighting".to_owned()
    });
    let saved = (devices.call(&mouse.id, |d| async move {
        let mut flash = d.flash.lock().await;
        let directory = d.device.profile_directory().await?;
        let first = (directory.first())
            .ok_or_else(|| HidppError::Refused("the mouse has no profile directory".into()))?;
        let base = d.device.read_sector(first.sector).await?;
        let count = d.device.sector_count().await?;
        // a refusal here is the profile's, not the mouse's: it goes back as the inner error
        let compiled = match image(&config, id, &key, slot, &base, count) {
            Ok(c) => c,
            Err(why) => return Ok(Err(format!("{id} can't be saved: {why}"))),
        };
        if let Some(e) = compiled.problems.iter().find(|p| !p.is_warning()) {
            let why = problem_message(e, &config);
            return Ok(Err(format!("{id} can't be saved: {why}")));
        }
        let image = &compiled.image;
        let backups =
            (flash.save_slot(&d.device, slot, &image.profile, &image.macros, &used)).await?;
        let mut sectors: Vec<u16> = image.macros.iter().map(|(s, _)| *s).collect();
        sectors.extend(directory.get(usize::from(slot) - 1).map(|s| s.sector));
        // one backup per sector written: one more than these is the directory
        if backups.len() > sectors.len() {
            sectors.push(0);
        }
        Ok(Ok(SaveReply {
            sectors,
            backups: backups.iter().map(|b| b.display().to_string()).collect(),
            warnings: (compiled.problems.iter())
                .map(|p| problem_message(p, &config))
                .chain(kept)
                .collect(),
        }))
    }))
    .await;
    if let Err(e) = &saved
        && e.code() == ErrorCode::Internal.code()
    {
        // the writes may have started: what the mouse holds is unknown
        engine.saved(&mouse.id);
    }
    let reply = saved?.map_err(refused)?;
    record_save(devices.backup_dir(), &reply.sectors);
    engine.saved(&mouse.id);
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use tavo_core::config::{
        ButtonAction, MacroDef, MouseSettings, Profile, Settings, Step, default_profile,
        parse_combo,
    };
    use tavo_hidpp::decode::sector_with_crc;
    use tavo_hidpp::fake::FakeControl;
    use tavo_hidpp::fixtures::{
        Exchange, SECTOR_SIZE, SECTOR1, directory, hex, profiles_descr16, sector_reads,
        sector_write_acks,
    };
    use tokio::sync::{broadcast, mpsc, watch};

    use super::*;
    use crate::buttons::ButtonEngine;
    use crate::devices::testing::{added, g502_opener, next, start};
    use crate::input::NoTyper;
    use crate::profiles::DeviceDpi;

    const G502: &str = "g502-lightspeed";

    fn game() -> ProfileId {
        ProfileId::new("game").unwrap()
    }

    /// `default`, and `game` in slot 2 with G4 on `macro`, which is `def`.
    fn config(def: MacroDef) -> Arc<Config> {
        let g502 = MouseSettings {
            buttons: BTreeMap::from([("g4".to_owned(), ButtonAction::Macro("hi".into()))]),
            ..MouseSettings::default()
        };
        let profile = Profile {
            name: "Game".into(),
            parent: Some(ProfileId::default_id()),
            onboard: Some(2),
            mice: BTreeMap::from([(G502.to_owned(), g502)]),
            macros: BTreeMap::from([("hi".to_owned(), def)]),
            ..default_profile()
        };
        Arc::new(Config {
            profiles: BTreeMap::from([
                (ProfileId::default_id(), default_profile()),
                (game(), profile),
            ]),
            settings: Settings::default(),
        })
    }

    fn once() -> MacroDef {
        let a = parse_combo("a").unwrap();
        MacroDef::Once {
            steps: vec![Step::Tap(a)],
        }
    }

    /// What `save` reads before it writes: the directory and slot 1 for the base, then
    /// `save_slot`'s directory and slot 1 again.
    fn reads() -> Vec<Exchange> {
        let mut s = vec![profiles_descr16()];
        s.extend(sector_reads(0, &directory()));
        s.extend(sector_reads(1, &hex(SECTOR1)));
        s.extend(sector_reads(0, &directory()));
        // slot 1, checked for macros in the sectors the save writes
        s.extend(sector_reads(1, &hex(SECTOR1)));
        s
    }

    /// The fixture mouse, connected, with `script` after its enumeration, and a stopped engine on
    /// `config` (it reads and writes nothing).
    async fn rig(
        config: Arc<Config>,
        script: Vec<Exchange>,
    ) -> (DeviceManager, ProfileEngine, FakeControl, tempfile::TempDir) {
        let (opener, ctl) = g502_opener(script);
        let (devices, mut rx, dir) = start(opener);
        next(&mut rx, added).await;
        let events = broadcast::channel(16).0;
        let buttons = Arc::new(ButtonEngine::start(
            Arc::new(NoTyper),
            Arc::new(DeviceDpi::new(devices.clone())),
            mpsc::unbounded_channel().0,
            events.clone(),
        ));
        let (_, focus) = watch::channel(None);
        let config = watch::channel(config).1;
        let engine = ProfileEngine::start(config, focus, devices.clone(), events, buttons);
        engine.stop().await;
        (devices, engine, ctl, dir)
    }

    /// The sectors of each memoryAddrWrite, in order.
    fn written(ctl: &FakeControl) -> Vec<u16> {
        (ctl.writes().iter())
            .filter(|w| w[2] == 0x09 && w[3] >> 4 == 6)
            .map(|w| u16::from_be_bytes([w[4], w[5]]))
            .collect()
    }

    /// Slot 2's macro sector, its profile sector, then the directory with slot 2 enabled.
    fn writes(config: &Config) -> Vec<(u16, Vec<u8>)> {
        let c = image(config, &game(), G502, 2, &hex(SECTOR1), 16).unwrap();
        let dir = sector_with_crc(
            &hex("000101ff000201ff000300ff000400ff000500ff"),
            SECTOR_SIZE,
        );
        let mut w = c.image.macros.clone();
        w.push((2, c.image.profile));
        w.push((0, dir));
        w
    }

    #[tokio::test(start_paused = true)]
    async fn save_writes_through_save_slot() {
        let config = config(once());
        let writes = writes(&config);
        let mut script = reads();
        for (sector, _) in &writes[..2] {
            script.extend(sector_reads(*sector, &[0xFF; SECTOR_SIZE]));
        }
        for (sector, data) in &writes {
            script.extend(sector_write_acks());
            script.extend(sector_reads(*sector, data));
        }
        let (devices, engine, ctl, _dir) = rig(config, script).await;

        let reply = save(&devices, &engine, &game()).await.unwrap();
        assert_eq!(written(&ctl), [7, 2, 0], "macro, profile, then directory");
        assert_eq!(reply.sectors, [7, 2, 0]);
        assert_eq!(reply.backups.len(), 3, "{reply:?}");
        assert!(
            reply
                .warnings
                .iter()
                .any(|w| w.starts_with("g9 runs a macro")),
            "slot 1's G9 macro is left out: {reply:?}"
        );
    }

    /// Once writing has started, a failure names the backups: they're the way back.
    #[tokio::test(start_paused = true)]
    async fn failed_save_names_the_backups() {
        let config = config(once());
        let writes = writes(&config);
        let mut script = reads();
        for (sector, _) in &writes[..2] {
            script.extend(sector_reads(*sector, &[0xFF; SECTOR_SIZE]));
        }
        script.extend(sector_write_acks());
        // the macro sector reads back unchanged
        script.extend(sector_reads(7, &[0xFF; SECTOR_SIZE]));
        let (devices, engine, _ctl, _dir) = rig(config, script).await;

        let e = save(&devices, &engine, &game()).await.unwrap_err();
        assert_eq!(e.code(), ErrorCode::Internal.code(), "{e:?}");
        assert!(e.message().contains("old sectors saved in"), "{e:?}");
        assert!(e.message().contains("backup-sector7-"), "{e:?}");
    }

    /// A profile that loses its slot to another isn't saved: nothing is read or written.
    #[tokio::test(start_paused = true)]
    async fn save_refuses_a_duplicate_slot_loser() {
        let mut config = Arc::unwrap_or_clone(config(once()));
        let mut aim = config.profiles[&game()].clone();
        aim.name = "Aim".into();
        config.profiles.insert(ProfileId::new("aim").unwrap(), aim);
        let (devices, engine, ctl, _dir) = rig(Arc::new(config), vec![]).await;
        let before = ctl.writes().len();

        let e = save(&devices, &engine, &game()).await.unwrap_err();
        assert_eq!(e.code(), ErrorCode::Refused.code(), "{e:?}");
        assert!(e.message().contains("slot 2"), "{e:?}");
        assert_eq!(ctl.writes().len(), before);
    }

    /// A toggle macro no button stops is an error: nothing is written.
    #[tokio::test(start_paused = true)]
    async fn save_refuses_a_profile_with_an_error() {
        let a = parse_combo("a").unwrap();
        let toggle = MacroDef::Toggle {
            steps: vec![Step::Tap(a)],
        };
        let (devices, engine, ctl, _dir) = rig(config(toggle), reads()).await;

        let e = save(&devices, &engine, &game()).await.unwrap_err();
        assert_eq!(e.code(), ErrorCode::Refused.code(), "{e:?}");
        assert!(e.message().contains("toggle macro hi"), "{e:?}");
        assert_eq!(written(&ctl), [] as [u16; 0]);
    }
}
