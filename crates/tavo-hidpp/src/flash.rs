//! The only way to write flash (ONBOARD_PROFILES memoryAddrWrite/memoryWrite/memoryWriteEnd). Flash wears out,
//! so every write is checked against the sector rules and a rate limit.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::time::Instant;

use tavo_core::ProfileSlot;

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
        self.check_rate()?;
        if checked_directory(dev)
            .await?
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
        self.check_rate()?;
        let dir = checked_directory(dev).await?;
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

    fn check_rate(&mut self) -> Result<(), HidppError> {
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
        if self.writes.len() >= MAX_SECTORS_PER_WINDOW {
            return Err(refused("16 flash sectors written in the last 10 minutes"));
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

/// The profile directory, refused when its CRC doesn't match: a write must not trust a bad read.
async fn checked_directory(dev: &Device) -> Result<Vec<ProfileSlot>, HidppError> {
    let dir = dev.read_sector(0).await?;
    if !crc_ok(&dir) {
        return Err(refused("the profile directory (sector 0) has a bad CRC"));
    }
    Ok(decode::profile_directory(&dir))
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
        SECTOR_SIZE, SECTOR1, directory, hex, open_g502, profiles_descr, reply, sector_reads,
        sector_write_acks,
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
        assert!(refused(flash.check_rate()));
        // the first write leaves the 10-minute window
        tokio::time::advance(Duration::from_secs(120)).await;
        assert!(flash.check_rate().is_ok());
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
}
