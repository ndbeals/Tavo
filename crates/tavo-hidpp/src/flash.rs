//! The only way to write flash (ONBOARD_PROFILES memoryAddrWrite/memoryWrite/memoryWriteEnd). Flash wears out,
//! so every write is checked against the sector rules and a rate limit.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tavo_core::Binding;
use tokio::time::Instant;

use crate::decode::{self, crc_ok, sector_with_crc};
use crate::device::refused;
use crate::feature_ids::ONBOARD_PROFILES;
use crate::{Device, HidppError};

const MIN_GAP: Duration = Duration::from_secs(2);
const WINDOW: Duration = Duration::from_secs(10 * 60);
const MAX_SECTORS_PER_WINDOW: usize = 16;

/// One per device, owned by whoever owns the `Device`.
pub struct FlashWriter {
    backup_dir: PathBuf,
    /// Start of each sector write within the last `WINDOW`.
    writes: VecDeque<Instant>,
}

impl FlashWriter {
    /// `set_binding` saves the old profile sector into `backup_dir` before writing.
    pub fn new(backup_dir: PathBuf) -> FlashWriter {
        FlashWriter {
            backup_dir,
            writes: VecDeque::new(),
        }
    }

    /// Writes `body` (ending in FF, the END opcode) as a whole macro sector. Never a profile sector.
    pub async fn write_macro(
        &mut self,
        dev: &Device,
        sector: u16,
        body: &[u8],
    ) -> Result<(), HidppError> {
        check_sector(sector)?;
        self.check_rate(1)?;
        if decode::profile_directory(&checked_directory(dev).await?)
            .iter()
            .any(|p| p.sector == sector)
        {
            return Err(refused(format!("sector {sector} holds a profile")));
        }
        let size = dev.sector_size().await? as usize;
        if body.len() > size - 2 || body.last() != Some(&0xFF) {
            return Err(refused(
                "a macro must end with FF (END) and fit in the sector",
            ));
        }
        let data = sector_with_crc(body, size);
        self.write_sector(dev, sector, &data).await?;
        verify(dev, sector, &data).await
    }

    /// Changes button G`button`'s 4-byte binding in the enabled profile. Returns the backup's path.
    pub async fn set_binding(
        &mut self,
        dev: &Device,
        button: u8,
        binding: [u8; 4],
    ) -> Result<PathBuf, HidppError> {
        if !(1..=16).contains(&button) {
            return Err(refused("button must be G1..G16"));
        }
        self.check_rate(1)?;
        let dir = decode::profile_directory(&checked_directory(dev).await?);
        let (pos, slot) = dir
            .iter()
            .enumerate()
            .find(|(_, s)| s.enabled)
            .ok_or_else(|| refused("no enabled profile"))?;
        check_sector(slot.sector)?;
        let mut s = dev.read_sector(slot.sector).await?;
        let n = s.len();
        if !crc_ok(&s) {
            return Err(refused(format!(
                "profile sector {} has a bad CRC",
                slot.sector
            )));
        }
        let backup = self.backup(slot.sector, &s)?;
        s[32 + 4 * (button as usize - 1)..][..4].copy_from_slice(&binding);
        let s = sector_with_crc(&s[..n - 2], n);
        let written = async {
            self.write_sector(dev, slot.sector, &s).await?;
            dev.call(ONBOARD_PROFILES, 3, &[0, pos as u8 + 1]).await?; // setCurrentProfile: reload it
            verify(dev, slot.sector, &s).await
        };
        // once the write has started, the backup is how the user gets the old profile back
        written.await.map_err(|e| {
            HidppError::Io(format!("{e}; old sector saved in {}", backup.display()))
        })?;
        Ok(backup)
    }

    /// Writes a whole on-board slot: each of `macros` (sector, whole sector), then `profile` (whole sector) to slot
    /// `slot`'s sector, then, if it changes, the directory with `slot` enabled and the slots not in `used` disabled.
    /// The only writer of sector 0. Everything is checked and backed up before the first write; returns the backups.
    pub async fn save_slot(
        &mut self,
        dev: &Device,
        slot: u8,
        profile: &[u8],
        macros: &[(u16, Vec<u8>)],
        used: &[u8],
    ) -> Result<Vec<PathBuf>, HidppError> {
        if !(1..=5).contains(&slot) {
            return Err(refused("slot must be 1..5"));
        }
        let old_dir = checked_directory(dev).await?;
        let slots = decode::profile_directory(&old_dir);
        let target = slots
            .get(slot as usize - 1)
            .ok_or_else(|| refused(format!("slot {slot} has no directory entry")))?
            .sector;
        check_sector(target)?;
        let size = dev.sector_size().await? as usize;
        let count = dev.sector_count().await?;
        for &(sector, _) in macros {
            check_sector(sector)?;
            if sector >= u16::from(count) {
                return Err(refused(format!(
                    "the mouse has only {count} sectors, not {sector}"
                )));
            }
            if slots.iter().any(|p| p.sector == sector) {
                return Err(refused(format!("sector {sector} holds a profile")));
            }
        }
        let mut new_dir = old_dir.clone();
        for (i, entry) in new_dir.chunks_mut(4).take(slots.len()).enumerate() {
            let s = i as u8 + 1;
            if s == slot {
                entry[2] = 1;
            } else if !used.contains(&s) {
                entry[2] = 0;
            }
        }
        let new_dir = sector_with_crc(&new_dir[..size - 2], size);
        let mut writes: Vec<(u16, &[u8])> =
            macros.iter().map(|(s, d)| (*s, d.as_slice())).collect();
        writes.push((target, profile));
        if let Some((sector, _)) = writes.iter().find(|(_, d)| d.len() != size || !crc_ok(d)) {
            return Err(refused(format!(
                "sector {sector}: not {size} bytes with a good CRC"
            )));
        }
        if new_dir != old_dir {
            writes.push((0, &new_dir));
        }
        self.check_rate(writes.len())?;
        // a macro sector another slot runs (G HUB's, say) must not be rewritten under it
        for (i, other) in slots.iter().enumerate().filter(|_| !macros.is_empty()) {
            let s = i as u8 + 1;
            if s == slot || !other.enabled {
                continue;
            }
            let p = dev.read_sector(other.sector).await?;
            // the normal and G-Shift button areas
            for at in (32..160).step_by(4) {
                if let Binding::Macro { sector, .. } | Binding::StopMacro { sector, .. } =
                    decode::binding(&p[at..at + 4])
                    && macros.iter().any(|(m, _)| *m == sector)
                {
                    return Err(refused(format!(
                        "slot {s} has a button on a macro in sector {sector}, which this save \
                         would rewrite; save slot {s}'s profile first"
                    )));
                }
            }
        }

        let mut backups = Vec::new();
        for &(sector, _) in &writes {
            let old = match sector {
                0 => old_dir.clone(),
                s => dev.read_sector(s).await?,
            };
            backups.push(self.backup(sector, &old)?);
        }
        let written = async {
            for &(sector, data) in &writes {
                self.write_sector(dev, sector, data).await?;
                verify(dev, sector, data).await?;
            }
            Ok::<_, HidppError>(())
        };
        // once the writes have started, the backups are how the user gets the old slot back
        written.await.map_err(|e| {
            let paths: Vec<_> = backups.iter().map(|b| b.display().to_string()).collect();
            HidppError::Io(format!("{e}; old sectors saved in {}", paths.join(", ")))
        })?;
        Ok(backups)
    }

    /// Room for `n` more sector writes: the last one at least 2 s ago and at most 16 in 10 minutes.
    fn check_rate(&mut self, n: usize) -> Result<(), HidppError> {
        let now = Instant::now();
        while self
            .writes
            .front()
            .is_some_and(|&t| now.duration_since(t) >= WINDOW)
        {
            self.writes.pop_front();
        }
        if self
            .writes
            .back()
            .is_some_and(|&t| now.duration_since(t) < MIN_GAP)
        {
            return Err(refused("the last flash write was under 2 s ago"));
        }
        if self.writes.len() + n > MAX_SECTORS_PER_WINDOW {
            return Err(refused(format!(
                "{} flash sectors written in the last 10 minutes; {n} more would pass 16",
                self.writes.len()
            )));
        }
        Ok(())
    }

    fn backup(&self, sector: u16, data: &[u8]) -> Result<PathBuf, HidppError> {
        let unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let path = self
            .backup_dir
            .join(format!("backup-sector{sector}-{unix}.hex"));
        let hex: String = data.iter().map(|b| format!("{b:02x}")).collect();
        std::fs::create_dir_all(&self.backup_dir)
            .and_then(|()| std::fs::write(&path, hex))
            .map_err(|e| HidppError::Io(format!("backup to {}: {e}", path.display())))?;
        Ok(path)
    }

    /// Framed as G HUB does (capture 003): memoryAddrWrite `[sector][offset 0][length]`, 16-byte memoryWrites
    /// padded with FF, memoryWriteEnd.
    async fn write_sector(
        &mut self,
        dev: &Device,
        sector: u16,
        data: &[u8],
    ) -> Result<(), HidppError> {
        // counted from the start, so a write that fails part-way still counts
        self.writes.push_back(Instant::now());
        let [s0, s1] = sector.to_be_bytes();
        let [n0, n1] = (data.len() as u16).to_be_bytes();
        dev.call_unchecked(ONBOARD_PROFILES, 6, &[s0, s1, 0, 0, n0, n1])
            .await?;
        let mut padded = data.to_vec();
        padded.resize(data.len().div_ceil(16) * 16, 0xFF);
        for chunk in padded.chunks(16) {
            dev.call_unchecked(ONBOARD_PROFILES, 7, chunk).await?;
        }
        dev.call_unchecked(ONBOARD_PROFILES, 8, &[]).await.map(drop)
    }
}

/// Sector 0 is the profile directory; 0x100 and up are ROM.
fn check_sector(sector: u16) -> Result<(), HidppError> {
    if sector == 0 || sector >= 0x100 {
        return Err(refused(format!(
            "sector {sector:#x} is the directory or ROM"
        )));
    }
    Ok(())
}

/// The profile directory sector, refused when its CRC doesn't match: a write must not trust a bad read.
async fn checked_directory(dev: &Device) -> Result<Vec<u8>, HidppError> {
    let dir = dev.read_sector(0).await?;
    if !crc_ok(&dir) {
        return Err(refused("the profile directory (sector 0) has a bad CRC"));
    }
    Ok(dir)
}

async fn verify(dev: &Device, sector: u16, data: &[u8]) -> Result<(), HidppError> {
    if dev.read_sector(sector).await? != data {
        return Err(HidppError::Io(format!(
            "sector {sector} read back different from what was written"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::fixtures::{
        Exchange, SECTOR_SIZE, SECTOR1, directory, hex, open_g502, profiles_descr, reply,
        sector_reads, sector_write_acks,
    };
    use crate::frame;

    use super::*;

    /// The repeat-while-pressed macro from docs/protocol.md.
    const MACRO: &str = "43000440003244000440003202ff";

    fn refused<T>(r: Result<T, HidppError>) -> bool {
        matches!(r, Err(HidppError::Refused(_)))
    }

    fn flash_writes(writes: &[Vec<u8>]) -> usize {
        writes
            .iter()
            .filter(|w| w[2] == 0x09 && (6..=8).contains(&(w[3] >> 4)))
            .count()
    }

    #[tokio::test(start_paused = true)]
    async fn flash_refuses_profile_sector_for_macro() {
        let mut more = vec![profiles_descr()];
        more.extend(sector_reads(0, &directory()));
        let (dev, ctl) = open_g502(more).await;
        let dir = tempfile::tempdir().unwrap();
        let mut flash = FlashWriter::new(dir.path().into());
        let body = hex(MACRO);
        assert!(refused(flash.write_macro(&dev, 0, &body).await));
        assert!(refused(flash.write_macro(&dev, 0x100, &body).await));
        assert!(refused(flash.write_macro(&dev, 1, &body).await));
        assert_eq!(flash_writes(&ctl.writes()), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn write_macro_refuses_bad_directory_crc() {
        let mut bad = directory();
        bad[0] ^= 1;
        let mut more = vec![profiles_descr()];
        more.extend(sector_reads(0, &bad));
        let (dev, ctl) = open_g502(more).await;
        let dir = tempfile::tempdir().unwrap();
        let mut flash = FlashWriter::new(dir.path().into());
        assert!(refused(flash.write_macro(&dev, 6, &hex(MACRO)).await));
        assert_eq!(flash_writes(&ctl.writes()), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn flash_rate_limited() {
        let body = hex(MACRO);
        let data = sector_with_crc(&body, SECTOR_SIZE);
        let mut more = vec![profiles_descr()];
        more.extend(sector_reads(0, &directory()));
        more.extend(sector_write_acks());
        more.extend(sector_reads(6, &data));
        let (dev, ctl) = open_g502(more).await;
        let dir = tempfile::tempdir().unwrap();
        let mut flash = FlashWriter::new(dir.path().into());
        flash.write_macro(&dev, 6, &body).await.unwrap();
        let writes = ctl.writes();
        assert!(writes.contains(&frame::request(1, 0x09, 6, &[0, 6, 0, 0, 0, 0xFF]).to_vec()));
        let mut last = data[240..].to_vec();
        last.push(0xFF);
        assert!(writes.contains(&frame::request(1, 0x09, 7, &last).to_vec()));
        assert_eq!(flash_writes(&writes), 18);

        tokio::time::advance(Duration::from_millis(1999)).await;
        assert!(refused(flash.write_macro(&dev, 6, &body).await));
        assert_eq!(ctl.writes().len(), writes.len());
    }

    #[tokio::test(start_paused = true)]
    async fn sixteen_sectors_per_ten_minutes() {
        let dir = tempfile::tempdir().unwrap();
        let mut flash = FlashWriter::new(dir.path().into());
        for _ in 0..16 {
            flash.writes.push_back(Instant::now());
            tokio::time::advance(Duration::from_secs(30)).await;
        }
        assert!(refused(flash.check_rate(1)));
        // the first write leaves the 10-minute window
        tokio::time::advance(Duration::from_secs(120)).await;
        assert!(flash.check_rate(1).is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn set_binding_backs_up_writes_reloads_and_verifies() {
        let old = hex(SECTOR1);
        let mut new = old.clone();
        new[32 + 4 * 7..][..4].copy_from_slice(&[0x10, 0x06, 0x00, 0x00]);
        let new = sector_with_crc(&new[..SECTOR_SIZE - 2], SECTOR_SIZE);
        let mut more = vec![profiles_descr()];
        more.extend(sector_reads(0, &directory()));
        more.extend(sector_reads(1, &old));
        more.extend(sector_write_acks());
        more.push(reply(0x09, 3, &[0, 1], &[]));
        more.extend(sector_reads(1, &new));
        let (dev, ctl) = open_g502(more).await;
        let dir = tempfile::tempdir().unwrap();
        let mut flash = FlashWriter::new(dir.path().into());

        let backup = flash
            .set_binding(&dev, 8, [0x10, 0x06, 0x00, 0x00])
            .await
            .unwrap();

        let name = backup.file_name().unwrap().to_str().unwrap();
        assert!(
            backup.starts_with(dir.path())
                && name.starts_with("backup-sector1-")
                && name.ends_with(".hex")
        );
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), SECTOR1);
        let writes = ctl.writes();
        assert!(writes.contains(&frame::request(1, 0x09, 6, &[0, 1, 0, 0, 0, 0xFF]).to_vec()));
        assert!(writes.contains(&frame::request(1, 0x09, 7, &new[32..48]).to_vec()));
        assert_eq!(
            writes[writes.len() - 17],
            frame::request(1, 0x09, 3, &[0, 1]).to_vec()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn set_binding_refuses_bad_crc() {
        let mut bad = hex(SECTOR1);
        bad[0] ^= 1;
        let mut more = vec![profiles_descr()];
        more.extend(sector_reads(0, &directory()));
        more.extend(sector_reads(1, &bad));
        let (dev, ctl) = open_g502(more).await;
        let dir = tempfile::tempdir().unwrap();
        let mut flash = FlashWriter::new(dir.path().into());
        assert!(refused(
            flash.set_binding(&dev, 8, [0x10, 0x06, 0x00, 0x00]).await
        ));
        assert_eq!(flash_writes(&ctl.writes()), 0);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    /// getProfilesDescr with 16 sectors (made up: the fixture's count is 0).
    fn descr16() -> Exchange {
        reply(0x09, 0, &[], &[0, 0, 0, 0, 0, 0, 16, 0x00, 0xFF])
    }

    fn macro_sector() -> Vec<u8> {
        sector_with_crc(&hex(MACRO), SECTOR_SIZE)
    }

    /// Sector 0 with profiles in sectors 1-5, each enabled or not.
    fn dir(enabled: [u8; 5]) -> Vec<u8> {
        let body: Vec<u8> = (0..5)
            .flat_map(|i| [0, i as u8 + 1, enabled[i], 0xFF])
            .collect();
        sector_with_crc(&body, SECTOR_SIZE)
    }

    /// A save that reads `dir`, backs up, then writes and reads back `sectors` in order. No slot but
    /// the saved one may be enabled when there are macros: those slots are read too.
    fn save_script(dir: &[u8], sectors: &[(u16, Vec<u8>)]) -> Vec<Exchange> {
        let mut s = vec![descr16()];
        s.extend(sector_reads(0, dir));
        for (n, _) in sectors.iter().filter(|(n, _)| *n != 0) {
            s.extend(sector_reads(*n, &[0xFF; SECTOR_SIZE]));
        }
        for (n, data) in sectors {
            s.extend(sector_write_acks());
            s.extend(sector_reads(*n, data));
        }
        s
    }

    /// The sector of each memoryAddrWrite, in order.
    fn addr_writes(writes: &[Vec<u8>]) -> Vec<u16> {
        writes
            .iter()
            .filter(|w| w[2] == 0x09 && w[3] >> 4 == 6)
            .map(|w| u16::from_be_bytes([w[4], w[5]]))
            .collect()
    }

    /// The bytes written to `sector`.
    fn written(writes: &[Vec<u8>], sector: u16) -> Vec<u8> {
        let [s0, s1] = sector.to_be_bytes();
        let i = writes
            .iter()
            .position(|w| w[2] == 0x09 && w[3] >> 4 == 6 && w[4..6] == [s0, s1])
            .unwrap();
        let mut data: Vec<u8> = writes[i + 1..][..16]
            .iter()
            .flat_map(|w| w[4..20].to_vec())
            .collect();
        data.truncate(SECTOR_SIZE);
        data
    }

    #[tokio::test(start_paused = true)]
    async fn save_writes_macros_profile_then_directory() {
        let profile = hex(SECTOR1);
        let new_dir = dir([0, 1, 0, 0, 0]);
        let sectors = [
            (6, macro_sector()),
            (7, macro_sector()),
            (2, profile.clone()),
            (0, new_dir.clone()),
        ];
        let (dev, ctl) = open_g502(save_script(&dir([0; 5]), &sectors)).await;
        let tmp = tempfile::tempdir().unwrap();
        let mut flash = FlashWriter::new(tmp.path().into());
        let macros = vec![(6, macro_sector()), (7, macro_sector())];

        let backups = flash
            .save_slot(&dev, 2, &profile, &macros, &[2])
            .await
            .unwrap();

        let writes = ctl.writes();
        assert_eq!(addr_writes(&writes), [6, 7, 2, 0]);
        assert_eq!(written(&writes, 0), new_dir);
        assert_eq!(backups.len(), 4);
        assert!(
            backups
                .iter()
                .all(|b| b.starts_with(tmp.path()) && b.exists())
        );
        // no setCurrentProfile: the daemon re-applies its slot
        assert!(!writes.iter().any(|w| w[2] == 0x09 && w[3] >> 4 == 3));
    }

    #[tokio::test(start_paused = true)]
    async fn directory_written_last() {
        let profile = hex(SECTOR1);
        let mut wrong = profile.clone();
        wrong[0] ^= 1;
        let sectors = [(6, macro_sector()), (2, wrong)];
        let (dev, ctl) = open_g502(save_script(&dir([0; 5]), &sectors)).await;
        let tmp = tempfile::tempdir().unwrap();
        let mut flash = FlashWriter::new(tmp.path().into());

        let r = flash
            .save_slot(&dev, 2, &profile, &[(6, macro_sector())], &[2])
            .await;

        assert!(matches!(r, Err(HidppError::Io(_))));
        assert_eq!(addr_writes(&ctl.writes()), [6, 2]);
    }

    #[tokio::test(start_paused = true)]
    async fn directory_untouched_when_unchanged() {
        let profile = hex(SECTOR1);
        let (dev, ctl) = open_g502(save_script(&directory(), &[(1, profile.clone())])).await;
        let tmp = tempfile::tempdir().unwrap();
        let mut flash = FlashWriter::new(tmp.path().into());

        let backups = flash.save_slot(&dev, 1, &profile, &[], &[1]).await.unwrap();

        assert_eq!(addr_writes(&ctl.writes()), [1]);
        assert_eq!(backups.len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn unused_slots_disabled() {
        let profile = hex(SECTOR1);
        let new_dir = dir([1, 0, 1, 0, 0]);
        let sectors = [(1, profile.clone()), (0, new_dir.clone())];
        let (dev, ctl) = open_g502(save_script(&dir([1, 1, 1, 0, 0]), &sectors)).await;
        let tmp = tempfile::tempdir().unwrap();
        let mut flash = FlashWriter::new(tmp.path().into());

        flash
            .save_slot(&dev, 1, &profile, &[], &[1, 3])
            .await
            .unwrap();

        let writes = ctl.writes();
        assert_eq!(addr_writes(&writes), [1, 0]);
        assert_eq!(written(&writes, 0), new_dir);
    }

    #[tokio::test(start_paused = true)]
    async fn save_refuses_bad_input() {
        let p = hex(SECTOR1);
        let m = macro_sector();
        let mut bad_p = p.clone();
        bad_p[0] ^= 1;
        let mut bad_m = m.clone();
        bad_m[0] ^= 1;
        let mut more = vec![descr16()];
        for _ in 0..10 {
            more.extend(sector_reads(0, &directory()));
        }
        let (dev, ctl) = open_g502(more).await;
        let tmp = tempfile::tempdir().unwrap();
        let mut flash = FlashWriter::new(tmp.path().into());

        type Case<'a> = (u8, &'a [u8], Vec<(u16, Vec<u8>)>);
        let cases: [Case; 9] = [
            (6, &p, vec![]),
            (0, &p, vec![]),
            (1, &p[..SECTOR_SIZE - 1], vec![]),
            (1, &bad_p, vec![]),
            (1, &p, vec![(6, m[..SECTOR_SIZE - 1].to_vec())]),
            (1, &p, vec![(6, bad_m)]),
            (1, &p, vec![(3, m.clone())]),
            (1, &p, vec![(16, m.clone())]),
            (1, &p, vec![(0, m.clone())]),
        ];
        for (slot, profile, macros) in &cases {
            let r = flash.save_slot(&dev, *slot, profile, macros, &[1]).await;
            assert!(
                refused(r),
                "slot {slot}, macros at {:?}",
                macros.iter().map(|m| m.0).collect::<Vec<_>>()
            );
        }
        assert_eq!(flash_writes(&ctl.writes()), 0);
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn save_refuses_bad_directory() {
        let mut bad = directory();
        bad[0] ^= 1;
        let short = sector_with_crc(&hex("000101ff000200ff"), SECTOR_SIZE);
        let mut more = vec![descr16()];
        more.extend(sector_reads(0, &bad));
        more.extend(sector_reads(0, &short));
        let (dev, ctl) = open_g502(more).await;
        let tmp = tempfile::tempdir().unwrap();
        let mut flash = FlashWriter::new(tmp.path().into());
        let p = hex(SECTOR1);

        assert!(refused(flash.save_slot(&dev, 1, &p, &[], &[1]).await));
        // slot 3 has no entry in a 2-profile directory
        assert!(refused(flash.save_slot(&dev, 3, &p, &[], &[3]).await));
        assert_eq!(flash_writes(&ctl.writes()), 0);
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
    }

    /// Slot 1 (G HUB's, say) runs a macro in sector 6: a save to slot 2 must not rewrite it.
    #[tokio::test(start_paused = true)]
    async fn save_refuses_sectors_another_slot_uses() {
        let mut more = vec![descr16()];
        more.extend(sector_reads(0, &directory()));
        more.extend(sector_reads(1, &hex(SECTOR1)));
        let (dev, ctl) = open_g502(more).await;
        let tmp = tempfile::tempdir().unwrap();
        let mut flash = FlashWriter::new(tmp.path().into());

        let r = flash
            .save_slot(&dev, 2, &hex(SECTOR1), &[(6, macro_sector())], &[1, 2])
            .await;

        let Err(HidppError::Refused(why)) = r else {
            panic!("expected a refusal, got {r:?}");
        };
        assert!(why.contains("slot 1") && why.contains("sector 6"), "{why}");
        assert_eq!(flash_writes(&ctl.writes()), 0);
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn save_budget_checked_once() {
        let mut more = vec![descr16()];
        more.extend(sector_reads(0, &directory()));
        let (dev, ctl) = open_g502(more).await;
        let tmp = tempfile::tempdir().unwrap();
        let mut flash = FlashWriter::new(tmp.path().into());
        for _ in 0..13 {
            flash.writes.push_back(Instant::now());
        }
        tokio::time::advance(Duration::from_secs(3)).await;
        let macros = vec![(6, macro_sector()), (7, macro_sector())];

        // macros, profile and directory: 4 sectors, 13 + 4 > 16
        let r = flash.save_slot(&dev, 2, &hex(SECTOR1), &macros, &[2]).await;

        assert!(refused(r));
        assert_eq!(flash_writes(&ctl.writes()), 0);
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn failed_save_names_backups() {
        let profile = hex(SECTOR1);
        let mut wrong = macro_sector();
        wrong[0] ^= 1;
        let sectors = [(6, wrong), (1, profile.clone())];
        let (dev, _) = open_g502(save_script(&directory(), &sectors)).await;
        let tmp = tempfile::tempdir().unwrap();
        let mut flash = FlashWriter::new(tmp.path().into());

        let r = flash
            .save_slot(&dev, 1, &profile, &[(6, macro_sector())], &[1])
            .await;

        let Err(HidppError::Io(msg)) = r else {
            panic!("expected an I/O error, got {r:?}");
        };
        let backups: Vec<_> = std::fs::read_dir(tmp.path())
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(backups.len(), 2);
        assert!(
            backups
                .iter()
                .all(|b| msg.contains(&b.display().to_string())),
            "{msg}"
        );
    }
}
