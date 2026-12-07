//! One HID++ 2.0 device: its feature table, capabilities and the calls the daemon makes, behind the safety gates.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tavo_core::{
    Battery, Capabilities, DeviceId, DeviceInfo, DeviceKind, DpiCaps, Lighting, LightingEffect,
    LightingZone, Link, Mode, OnboardProfile, ProfileSlot, ZoneLocation,
};
use tokio::sync::OnceCell;

use crate::feature_ids::*;
use crate::{Connection, HidppError, decode};

/// Feature type flags 0x40 (hidden) and 0x20 (engineering): factory/test features, never called.
const HIDDEN_OR_ENGINEERING: u8 = 0x60;

pub struct Device {
    conn: Arc<Connection>,
    index: u8,
    protocol: (u8, u8),
    name: String,
    /// DEVICE_NAME getDeviceType, when the device has that feature.
    kind: Option<u8>,
    /// (feature ID, type flags) by feature index.
    features: Vec<(u16, u8)>,
    capabilities: Capabilities,
    /// (sector size, sector count, button count) from getProfilesDescr.
    descr: OnceCell<(u16, u8, u8)>,
    /// Whether this program holds the DPI lights (LED_CONTROL fn 3 = 1), as G HUB does before it
    /// shows a level.
    led_ready: AtomicBool,
}

impl Device {
    /// Reads the protocol version, feature table, name and kind of the device at `index`, and a
    /// pointing device's capabilities.
    pub async fn open(conn: Arc<Connection>, index: u8) -> Result<Device, HidppError> {
        let v = conn.request(index, 0, 1, &[0, 0, 0x5A]).await?; // IRoot.getProtocolVersion
        let fs = conn
            .request(index, 0, 0, &FEATURE_SET.to_be_bytes())
            .await?[0]; // IRoot.getFeature
        if fs == 0 {
            return Err(HidppError::NoFeature(FEATURE_SET));
        }
        let count = conn.request(index, fs, 0, &[]).await?[0]; // IFeatureSet.getCount, excludes ROOT
        let mut features = vec![(ROOT, 0)];
        for i in 1..=count {
            let p = conn.request(index, fs, 1, &[i]).await?; // IFeatureSet.getFeatureID
            features.push((u16::from_be_bytes([p[0], p[1]]), p[2]));
        }
        let mut dev = Device {
            conn,
            index,
            protocol: (v[0], v[1]),
            name: String::new(),
            kind: None,
            features,
            capabilities: Capabilities {
                dpi: None,
                report_rates_hz: Vec::new(),
                lighting: Vec::new(),
                onboard_profiles: false,
                buttons: None,
                battery: false,
            },
            descr: OnceCell::new(),
            led_ready: AtomicBool::new(false),
        };
        dev.name = dev.read_name().await?;
        dev.kind = dev.read_kind().await?;
        // anything but a mouse is only ever asked its name and kind
        if dev.is_pointer() {
            dev.capabilities = dev.read_capabilities().await?;
        }
        Ok(dev)
    }

    pub fn info(&self, id: DeviceId, link: Link) -> DeviceInfo {
        DeviceInfo {
            id,
            name: self.name.clone(),
            link,
            protocol: self.protocol,
            capabilities: self.capabilities.clone(),
        }
    }

    /// One request to `feature`. Refuses firmware-update features, hidden/engineering features, and anything
    /// that writes flash (ONBOARD_PROFILES 6-8, persistent setZoneEffect): those go through `FlashWriter`.
    pub async fn call(
        &self,
        feature: u16,
        function: u8,
        params: &[u8],
    ) -> Result<[u8; 16], HidppError> {
        if feature == ONBOARD_PROFILES && (6..=8).contains(&function) {
            return Err(refused("flash writes go through FlashWriter"));
        }
        if feature == COLOR_LED_EFFECTS && function == 3 && params.get(12).is_some_and(|&b| b != 0)
        {
            return Err(refused("persistent lighting writes flash"));
        }
        self.call_unchecked(feature, function, params).await
    }

    /// `call` without the flash-write refusals; only for flash.rs.
    pub(crate) async fn call_unchecked(
        &self,
        feature: u16,
        function: u8,
        params: &[u8],
    ) -> Result<[u8; 16], HidppError> {
        if function > 0x0F || params.len() > 16 {
            return Err(refused(format!(
                "function {function} with {} params",
                params.len()
            )));
        }
        if is_forbidden(feature) {
            return Err(refused(format!(
                "{feature:#06x} is a firmware-update feature"
            )));
        }
        let index = self
            .features
            .iter()
            .position(|f| f.0 == feature)
            .ok_or(HidppError::NoFeature(feature))?;
        if self.features[index].1 & HIDDEN_OR_ENGINEERING != 0 {
            return Err(refused(format!(
                "{feature:#06x} is a hidden or engineering feature"
            )));
        }
        self.conn
            .request(self.index, index as u8, function, params)
            .await
    }

    /// The device has `feature` and it isn't hidden or engineering.
    fn has(&self, feature: u16) -> bool {
        self.features
            .iter()
            .any(|&(id, flags)| id == feature && flags & HIDDEN_OR_ENGINEERING == 0)
    }

    /// Where `feature` sits in this device's table, to match its notifications.
    pub fn feature_index(&self, feature: u16) -> Option<u8> {
        self.features
            .iter()
            .position(|f| f.0 == feature)
            .map(|i| i as u8)
    }

    async fn read_name(&self) -> Result<String, HidppError> {
        if !self.has(DEVICE_NAME) {
            return Ok(String::new());
        }
        let len = self.call(DEVICE_NAME, 0, &[]).await?[0] as usize; // getDeviceNameCount
        let mut name = Vec::with_capacity(len);
        while name.len() < len {
            let p = self.call(DEVICE_NAME, 1, &[name.len() as u8]).await?; // getDeviceName(offset)
            name.extend_from_slice(&p[..(len - name.len()).min(16)]);
        }
        Ok(String::from_utf8_lossy(&name).into_owned())
    }

    /// DEVICE_NAME getDeviceType: 0 keyboard, 1 remote, 2 numpad, 3 mouse, 4 trackpad, 5 trackball, …
    async fn read_kind(&self) -> Result<Option<u8>, HidppError> {
        if !self.has(DEVICE_NAME) {
            return Ok(None);
        }
        Ok(Some(self.call(DEVICE_NAME, 2, &[]).await?[0]))
    }

    /// What it says it is; `None` when it doesn't say.
    pub fn device_kind(&self) -> Option<DeviceKind> {
        Some(match self.kind? {
            0 | 2 => DeviceKind::Keyboard,
            3..=5 => DeviceKind::Mouse,
            8 => DeviceKind::Headset,
            _ => DeviceKind::Other,
        })
    }

    /// A mouse, trackpad or trackball. False for keyboards and for devices that don't say.
    pub fn is_pointer(&self) -> bool {
        self.device_kind() == Some(DeviceKind::Mouse)
    }

    async fn read_capabilities(&self) -> Result<Capabilities, HidppError> {
        let dpi = if self.has(ADJUSTABLE_DPI) {
            let p = self.call(ADJUSTABLE_DPI, 1, &[0]).await?; // getSensorDpiList, sensor 0
            let words: Vec<u16> = p[1..15]
                .chunks(2)
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            Some(DpiCaps {
                values: decode::dpi_list(&words),
            })
        } else {
            None
        };
        let report_rates_hz = if self.has(REPORT_RATE) {
            decode::report_rates_hz(self.call(REPORT_RATE, 0, &[]).await?[0]) // getReportRateList
        } else {
            Vec::new()
        };
        let mut lighting = Vec::new();
        if self.has(COLOR_LED_EFFECTS) {
            let zones = self.call(COLOR_LED_EFFECTS, 0, &[]).await?[0]; // getInfo
            for zone in 0..zones {
                let z = self.call(COLOR_LED_EFFECTS, 1, &[zone]).await?; // getZoneInfo
                let mut effects = Vec::new();
                for i in 0..z[3] {
                    let e = self.call(COLOR_LED_EFFECTS, 2, &[zone, i]).await?; // getZoneEffectInfo
                    effects.push(match u16::from_be_bytes([e[2], e[3]]) {
                        0x00 => LightingEffect::Off,
                        0x01 => LightingEffect::Fixed,
                        0x03 => LightingEffect::Cycle,
                        0x0A => LightingEffect::Breathing,
                        id => LightingEffect::Other(id),
                    });
                }
                let location = match u16::from_be_bytes([z[1], z[2]]) {
                    1 => ZoneLocation::Primary,
                    2 => ZoneLocation::Logo,
                    l => ZoneLocation::Other(l),
                };
                lighting.push(LightingZone {
                    index: zone,
                    location,
                    effects,
                });
            }
        }
        let buttons = if self.has(MOUSE_BUTTON_SPY) {
            Some(self.call(MOUSE_BUTTON_SPY, 0, &[]).await?[0]) // button count
        } else {
            None
        };
        Ok(Capabilities {
            dpi,
            report_rates_hz,
            lighting,
            onboard_profiles: self.has(ONBOARD_PROFILES),
            buttons,
            battery: self.has(BATTERY_VOLTAGE),
        })
    }

    pub async fn dpi(&self) -> Result<u16, HidppError> {
        let p = self.call(ADJUSTABLE_DPI, 2, &[0]).await?; // getSensorDpi, sensor 0
        Ok(u16::from_be_bytes([p[1], p[2]]))
    }

    /// RAM only, works in onboard mode. Returns the value read back.
    pub async fn set_dpi(&self, dpi: u16) -> Result<u16, HidppError> {
        if let Some(caps) = &self.capabilities.dpi
            && !caps.values.contains(&dpi)
        {
            return Err(refused(format!(
                "{dpi} DPI is not a value the sensor takes"
            )));
        }
        let [hi, lo] = dpi.to_be_bytes();
        self.call(ADJUSTABLE_DPI, 3, &[0, hi, lo]).await?; // setSensorDpi
        self.dpi().await
    }

    pub async fn report_rate_hz(&self) -> Result<u16, HidppError> {
        let p = self.call(REPORT_RATE, 1, &[]).await?; // getReportRate, interval in ms
        Ok(1000 / p[0].max(1) as u16)
    }

    /// Needs host mode (the mouse rejects it in onboard mode); doesn't switch. Returns the value read back.
    pub async fn set_report_rate(&self, hz: u16) -> Result<u16, HidppError> {
        if !self.capabilities.report_rates_hz.contains(&hz) {
            return Err(refused(format!(
                "{hz} Hz not in {:?}",
                self.capabilities.report_rates_hz
            )));
        }
        self.call(REPORT_RATE, 2, &[(1000 / hz) as u8]).await?; // setReportRate(ms)
        self.report_rate_hz().await
    }

    pub async fn mode(&self) -> Result<Mode, HidppError> {
        match self.call(ONBOARD_PROFILES, 2, &[]).await?[0] {
            // getOnboardMode
            1 => Ok(Mode::Onboard),
            2 => Ok(Mode::Host),
            m => Err(HidppError::Io(format!("unknown onboard mode {m}"))),
        }
    }

    /// setOnboardMode: a mode switch, not a flash write.
    pub async fn set_mode(&self, mode: Mode) -> Result<(), HidppError> {
        let m = match mode {
            Mode::Onboard => 1,
            Mode::Host => 2,
        };
        self.call(ONBOARD_PROFILES, 1, &[m]).await.map(drop)
    }

    /// setZoneEffect takes the effect's index in the zone's list, not its ID.
    pub async fn set_lighting(&self, zone: u8, lighting: Lighting) -> Result<(), HidppError> {
        lighting.check().map_err(refused)?;
        let want = lighting.effect();
        // The 10 effect bytes (docs/protocol.md)
        let mut bytes = [0u8; 10];
        match lighting {
            // [r][g][b][02 as G HUB sends]
            Lighting::Off => bytes[3] = 0x02,
            // The frame has no intensity byte, so the colour is dimmed instead (100 % is exact).
            Lighting::Fixed { rgb, brightness } => {
                let dim = |c: u8| ((u16::from(c) * u16::from(brightness) + 50) / 100) as u8;
                bytes[..4].copy_from_slice(&[dim(rgb[0]), dim(rgb[1]), dim(rgb[2]), 0x02]);
            }
            // [00 x5][period ms, big-endian][intensity %]
            Lighting::Cycle {
                period_ms,
                brightness,
            } => {
                bytes[5..7].copy_from_slice(&period_ms.to_be_bytes());
                bytes[7] = brightness;
            }
            // Never guessed: it has to be checked on the mouse first.
            Lighting::Breathing { .. } => {
                return Err(refused(
                    "breathing lighting's bytes aren't known".to_owned(),
                ));
            }
        }
        let effect = self
            .capabilities
            .lighting
            .iter()
            .find(|z| z.index == zone)
            .and_then(|z| z.effects.iter().position(|e| *e == want))
            .ok_or_else(|| refused(format!("zone {zone} has no {want:?} effect")))?;
        // [zone][effect index][10 effect bytes][persist]; persist stays 0: RAM only, no flash
        let mut params = [0u8; 13];
        params[..2].copy_from_slice(&[zone, effect as u8]);
        params[2..12].copy_from_slice(&bytes);
        self.call(COLOR_LED_EFFECTS, 3, &params).await.map(drop)
    }

    /// LED_CONTROL fn 5: shows DPI level 1 to 5 on the DPI lights, as G HUB does after a DPI change
    /// (docs/protocol.md; whether it's RAM only is still being checked on the mouse).
    pub async fn show_dpi_level(&self, level: u8) -> Result<(), HidppError> {
        if !(1..=5).contains(&level) {
            return Err(refused(format!("DPI level {level} not in 1..=5")));
        }
        // Without G HUB's set-up the mouse answers fn 5 with error 0x02 (hardware, 2026-12-06).
        // Requests as G HUB sent them (captures 002, 003): count, each LED's info, fn 2, then fn 3
        // with 1 (software takes the lights; 0 gives them back) and the state.
        if !self.led_ready.load(Ordering::SeqCst) {
            self.led_call(0, &[]).await?;
            for led in 0..3 {
                self.led_call(1, &[led]).await?;
            }
            self.led_call(2, &[]).await?;
            self.led_call(3, &[1]).await?;
            self.led_call(6, &[1]).await?;
            self.led_ready.store(true, Ordering::SeqCst);
        }
        self.led_call(5, &[1, 0, 2, 0, level]).await
    }

    /// Gives the DPI lights back to the mouse's firmware, if `show_dpi_level` took them.
    pub async fn release_dpi_lights(&self) -> Result<(), HidppError> {
        match self.led_ready.swap(false, Ordering::SeqCst) {
            true => self.led_call(3, &[0]).await,
            false => Ok(()),
        }
    }

    /// The mouse lost power or its link and has forgotten that software holds the lights: the next
    /// `show_dpi_level` sets them up again.
    pub fn forget_dpi_lights(&self) {
        self.led_ready.store(false, Ordering::SeqCst);
    }

    /// An LED_CONTROL call whose protocol error says which function the mouse refused.
    async fn led_call(&self, function: u8, params: &[u8]) -> Result<(), HidppError> {
        match self.call(LED_CONTROL, function, params).await {
            Err(e @ HidppError::Protocol(_)) => {
                Err(refused(format!("LED_CONTROL fn {function}: {e}")))
            }
            other => other.map(drop),
        }
    }

    /// `percent` is always None: the daemon fills it from a curve.
    pub async fn battery(&self) -> Result<Battery, HidppError> {
        Ok(decode::battery(&self.call(BATTERY_VOLTAGE, 0, &[]).await?)) // getBatteryInfo
    }

    /// Sector 0, the list of profile sectors.
    pub async fn profile_directory(&self) -> Result<Vec<ProfileSlot>, HidppError> {
        Ok(decode::profile_directory(&self.read_sector(0).await?))
    }

    /// From getProfilesDescr, read once.
    pub async fn sector_size(&self) -> Result<u16, HidppError> {
        Ok(self.descr().await?.0)
    }

    /// Number of profile sectors, from getProfilesDescr.
    pub async fn sector_count(&self) -> Result<u8, HidppError> {
        Ok(self.descr().await?.1)
    }

    /// Layout (libratbag): memory model, profile format, macro format, profile count, OOB profile
    /// count, button count, sector count, sector size (u16 BE), …
    async fn descr(&self) -> Result<(u16, u8, u8), HidppError> {
        let d = self.descr.get_or_try_init(|| async {
            let p = self.call(ONBOARD_PROFILES, 0, &[]).await?; // getProfilesDescr
            match u16::from_be_bytes([p[7], p[8]]) {
                // a profile's fields reach byte 208, then the CRC; a sector is never larger than 4 KiB
                n if (210..=4096).contains(&n) => Ok((n, p[6], p[5])),
                n => Err(HidppError::Io(format!("unexpected flash sector size {n}"))),
            }
        });
        d.await.copied()
    }

    /// The remap table's length: the button count from getProfilesDescr, at most 16. Not read from
    /// the table, which a crash may have left with zeros in it.
    pub async fn remap_len(&self) -> Result<usize, HidppError> {
        match self.descr().await?.2 {
            // an empty table would take left click away
            0 => Err(HidppError::Io("getProfilesDescr gives no buttons".into())),
            n => Ok(usize::from(n).min(16)),
        }
    }

    /// MOUSE_BUTTON_SPY getRemapTable (fn 3), [`Device::remap_len`] long.
    pub async fn remap_table(&self) -> Result<Vec<u8>, HidppError> {
        let len = self.remap_len().await?;
        let p = self.call(MOUSE_BUTTON_SPY, 3, &[]).await?;
        Ok(p[..len].to_vec())
    }

    /// The remap table as the mouse leaves the factory: entry n is n, one per button (H1, 2026-12-04).
    pub async fn factory_remap_table(&self) -> Result<Vec<u8>, HidppError> {
        let len = self.remap_len().await?;
        Ok((1..=len as u8).collect())
    }

    /// MOUSE_BUTTON_SPY setRemapTable (fn 4): RAM only.
    pub async fn set_remap_table(&self, table: &[u8]) -> Result<(), HidppError> {
        if table.len() > 16 {
            return Err(refused("remap table is at most 16 bytes"));
        }
        self.call(MOUSE_BUTTON_SPY, 4, table).await.map(drop)
    }

    /// ONBOARD_PROFILES getCurrentProfile (fn 4): the slot the mouse runs, 1 to 5.
    pub async fn current_profile(&self) -> Result<u8, HidppError> {
        Ok(self.call(ONBOARD_PROFILES, 4, &[]).await?[1])
    }

    /// ONBOARD_PROFILES setCurrentProfile (fn 3): selects a slot, no flash write.
    pub async fn set_current_profile(&self, slot: u8) -> Result<(), HidppError> {
        if !(1..=5).contains(&slot) {
            return Err(refused(format!("profile slot {slot} not in 1..=5")));
        }
        self.call(ONBOARD_PROFILES, 3, &[0, slot]).await.map(drop)
    }

    /// memoryRead (read-only), 16 bytes per call. The mouse rejects offsets past size-16, so the last read
    /// starts there (as G HUB and libratbag do).
    pub async fn read_sector(&self, sector: u16) -> Result<Vec<u8>, HidppError> {
        let size = self.sector_size().await?;
        let [s0, s1] = sector.to_be_bytes();
        let mut data = vec![0; size as usize];
        for offset in (0..size).step_by(16) {
            let offset = offset.min(size - 16);
            let [o0, o1] = offset.to_be_bytes();
            let p = self.call(ONBOARD_PROFILES, 5, &[s0, s1, o0, o1]).await?;
            data[offset as usize..][..16].copy_from_slice(&p);
        }
        Ok(data)
    }

    /// The profile the mouse shipped with, from its ROM (read-only). G502 LIGHTSPEED, 2026-12-07:
    /// sector 0x0101 holds it; 0x0100 holds no profile and 0x0102 is refused. Its CRC doesn't hold,
    /// so `crc_ok` is false and means nothing here.
    pub async fn factory_profile(&self) -> Result<OnboardProfile, HidppError> {
        self.onboard_profile(0x0101).await
    }

    pub async fn onboard_profile(&self, sector: u16) -> Result<OnboardProfile, HidppError> {
        Ok(decode::onboard_profile(
            sector,
            &self.read_sector(sector).await?,
        ))
    }

    /// MOUSE_BUTTON_SPY start (fn 1) or stop (fn 2). Button reports arrive as notifications.
    pub async fn spy(&self, enabled: bool) -> Result<(), HidppError> {
        if enabled {
            // G HUB and the probe (where spy worked on hardware) read the remap table before starting.
            self.call(MOUSE_BUTTON_SPY, 3, &[]).await?;
        }
        self.call(MOUSE_BUTTON_SPY, if enabled { 1 } else { 2 }, &[])
            .await
            .map(drop)
    }
}

pub(crate) fn refused(why: impl Into<String>) -> HidppError {
    HidppError::Refused(why.into())
}

#[cfg(test)]
mod tests {
    use tavo_core::{ChargeStatus, DeviceId, LightingEffect, LightingZone, Link, ZoneLocation};

    use super::*;
    use crate::fixtures::{
        SECTOR1, directory, hex, open_g502, profiles_descr, reply, sector_reads,
    };

    #[tokio::test]
    async fn device_type_decides_pointer() {
        assert!(open_g502(vec![]).await.0.is_pointer());
        let (l, s, w, _ctl) = crate::fixtures::g502_as(crate::fixtures::KEYBOARD, vec![]);
        let keyboard = Device::open(
            Arc::new(Connection::spawn(l, s, w)),
            crate::fixtures::DEVICE,
        )
        .await
        .unwrap();
        assert!(!keyboard.is_pointer());
    }

    fn refused<T>(r: Result<T, HidppError>) -> bool {
        matches!(r, Err(HidppError::Refused(_)))
    }

    #[tokio::test(start_paused = true)]
    async fn opens_g502_capabilities() {
        let (dev, _) = open_g502(vec![]).await;
        let info = dev.info(
            DeviceId::new(0x046D, 0xC539, 1),
            Link::Receiver {
                pid: 0xC539,
                index: 1,
            },
        );
        assert_eq!(
            (info.name.as_str(), info.protocol),
            ("G502 LIGHTSPEED", (4, 2))
        );
        let c = info.capabilities;
        assert_eq!(c.report_rates_hz, [1000, 500, 250, 125]);
        use LightingEffect::*;
        let effects = vec![Off, Fixed, Cycle, Breathing];
        let zone = |index, location| LightingZone {
            index,
            location,
            effects: effects.clone(),
        };
        assert_eq!(
            c.lighting,
            [zone(0, ZoneLocation::Primary), zone(1, ZoneLocation::Logo)]
        );
        assert_eq!(c.buttons, Some(11));
        assert!(c.onboard_profiles && c.battery);
        let dpi = c.dpi.unwrap().values;
        assert_eq!(
            (dpi[..2].to_vec(), dpi.last()),
            (vec![100, 150], Some(&25600))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn refuses_dfu_and_engineering() {
        let (dev, ctl) = open_g502(vec![]).await;
        let before = ctl.writes().len();
        assert!(refused(dev.call(0x00D0, 0, &[]).await)); // DFU, absent: refused, not NoFeature
        assert!(refused(dev.call(0x1802, 0, &[]).await)); // flags 0x60
        assert!(refused(dev.call(0x1E00, 0, &[]).await)); // flags 0x40
        assert!(refused(dev.call(ONBOARD_PROFILES, 7, &[0; 16]).await));
        assert!(refused(dev.call(ONBOARD_PROFILES, 0x16, &[]).await)); // would wrap to fn 6 in the frame
        let mut persist = [0u8; 13];
        persist[12] = 1;
        assert!(refused(dev.call(COLOR_LED_EFFECTS, 3, &persist).await));
        assert_eq!(
            dev.call(0x2202, 0, &[]).await,
            Err(HidppError::NoFeature(0x2202))
        );
        assert_eq!(ctl.writes().len(), before);
    }

    #[tokio::test(start_paused = true)]
    async fn lighting_never_persists() {
        let (dev, ctl) = open_g502(vec![reply(0x07, 3, &[], &[])]).await;
        let red = Lighting::Fixed {
            rgb: [255, 0, 0],
            brightness: 100,
        };
        dev.set_lighting(0, red).await.unwrap();
        let mut want = vec![0u8; 20];
        want[..10].copy_from_slice(&hex("1101073b0001ff000002"));
        assert_eq!(ctl.writes().last(), Some(&want));
    }

    #[tokio::test(start_paused = true)]
    async fn dpi_level_goes_to_led_control_only_for_levels_1_to_5() {
        let script = [0, 1, 1, 1, 2, 3, 6, 5, 5, 3].map(|function| reply(0x08, function, &[], &[]));
        let (dev, ctl) = open_g502(script.to_vec()).await;
        let before = ctl.writes().len();
        assert!(refused(dev.show_dpi_level(0).await));
        assert!(refused(dev.show_dpi_level(6).await));
        assert_eq!(ctl.writes().len(), before);
        dev.show_dpi_level(3).await.unwrap();
        // feature index 8 (0x1300): G HUB's set-up once, then function 5 with 01 00 02 00 NN
        let sent: Vec<u8> = ctl.writes()[before..].iter().map(|w| w[3] >> 4).collect();
        assert_eq!(sent, [0, 1, 1, 1, 2, 3, 6, 5]);
        // fn 3 takes the lights (1), as G HUB's request does
        assert_eq!(ctl.writes()[before + 5][4], 1);
        let mut want = vec![0u8; 20];
        want[..9].copy_from_slice(&hex("1101085b0100020003"));
        assert_eq!(ctl.writes().last(), Some(&want));
        // the set-up isn't repeated
        dev.show_dpi_level(4).await.unwrap();
        assert_eq!(ctl.writes().len(), before + 9);
        // giving them back is fn 3 with 0, once
        dev.release_dpi_lights().await.unwrap();
        let w = ctl.writes().last().unwrap().clone();
        assert_eq!((w[3] >> 4, w[4]), (3, 0));
        let n = ctl.writes().len();
        dev.release_dpi_lights().await.unwrap();
        assert_eq!(ctl.writes().len(), n);
    }

    #[tokio::test(start_paused = true)]
    async fn fixed_is_dimmed_by_its_brightness() {
        let (dev, ctl) = open_g502(vec![reply(0x07, 3, &[], &[])]).await;
        let half = Lighting::Fixed {
            rgb: [255, 100, 1],
            brightness: 50,
        };
        dev.set_lighting(0, half).await.unwrap();
        // 255 -> 128, 100 -> 50, 1 -> 1 (rounded); the 02 stays
        let mut want = vec![0u8; 20];
        want[..10].copy_from_slice(&hex("1101073b000180320102"));
        assert_eq!(ctl.writes().last(), Some(&want));
    }

    #[tokio::test(start_paused = true)]
    async fn cycle_encodes_like_the_capture() {
        let (dev, ctl) = open_g502(vec![reply(0x07, 3, &[], &[])]).await;
        // G HUB's startup write to the primary zone: 16000 ms at 40 % (docs/protocol.md)
        let cycle = Lighting::Cycle {
            period_ms: 16_000,
            brightness: 40,
        };
        dev.set_lighting(0, cycle).await.unwrap();
        let mut want = vec![0u8; 20];
        want[..14].copy_from_slice(&hex("1101073b000200000000003e8028"));
        assert_eq!(ctl.writes().last(), Some(&want));
    }

    #[tokio::test(start_paused = true)]
    async fn persist_byte_is_zero() {
        let (dev, ctl) = open_g502(vec![reply(0x07, 3, &[], &[]); 3]).await;
        let cycle = Lighting::Cycle {
            period_ms: 20_000,
            brightness: 100,
        };
        let fixed = Lighting::Fixed {
            rgb: [255; 3],
            brightness: 100,
        };
        for lighting in [Lighting::Off, fixed, cycle] {
            dev.set_lighting(0, lighting).await.unwrap();
            // 4 header bytes, then params; param 12 is persist
            assert_eq!(ctl.writes().last().unwrap()[16], 0);
        }
        let before = ctl.writes().len();
        let breathing = Lighting::Breathing {
            rgb: [255; 3],
            period_ms: 4000,
            brightness: 80,
        };
        assert!(refused(dev.set_lighting(0, breathing).await));
        assert_eq!(ctl.writes().len(), before);
    }

    #[tokio::test(start_paused = true)]
    async fn dpi_outside_list_refused() {
        let (dev, ctl) = open_g502(vec![]).await;
        let before = ctl.writes().len();
        assert!(refused(dev.set_dpi(123).await));
        assert_eq!(ctl.writes().len(), before);
    }

    #[tokio::test(start_paused = true)]
    async fn oversized_sector_refused() {
        // getProfilesDescr claims 4097-byte sectors
        let (dev, ctl) = open_g502(vec![reply(
            0x09,
            0,
            &[],
            &[0, 0, 0, 0, 0, 0, 0, 0x10, 0x01],
        )])
        .await;
        let before = ctl.writes().len();
        assert!(matches!(dev.read_sector(1).await, Err(HidppError::Io(_))));
        assert_eq!(
            ctl.writes().len(),
            before + 1,
            "only getProfilesDescr was sent"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn rate_outside_list_refused() {
        let (dev, ctl) = open_g502(vec![]).await;
        let before = ctl.writes().len();
        assert!(refused(dev.set_report_rate(333).await));
        assert_eq!(ctl.writes().len(), before);
    }

    #[tokio::test(start_paused = true)]
    async fn reads_settings_and_profiles() {
        let mut more = vec![
            reply(0x0C, 3, &[0, 0x06, 0x40], &[]),
            reply(0x0C, 2, &[0], &[0, 0x06, 0x40]),
            reply(0x0B, 1, &[], &[2]),
            reply(0x09, 2, &[], &[1]),
            reply(0x06, 0, &[], &hex("101e00")),
            profiles_descr(),
        ];
        more.extend(sector_reads(0, &directory()));
        more.extend(sector_reads(1, &hex(SECTOR1)));
        let (dev, _) = open_g502(more).await;
        assert_eq!(dev.set_dpi(1600).await, Ok(1600));
        assert_eq!(dev.report_rate_hz().await, Ok(500));
        assert_eq!(dev.mode().await, Ok(Mode::Onboard));
        let b = dev.battery().await.unwrap();
        assert_eq!(
            (b.millivolts, b.status, b.percent),
            (4126, ChargeStatus::Discharging, None)
        );
        let slots = dev.profile_directory().await.unwrap();
        let slots: Vec<_> = slots.iter().map(|s| (s.sector, s.enabled)).collect();
        assert_eq!(
            slots,
            [(1, true), (2, false), (3, false), (4, false), (5, false)]
        );
        let p = dev.onboard_profile(1).await.unwrap();
        assert!(p.crc_ok);
        assert_eq!(p.dpi_stages, [400, 1200, 2400, 2600, 2900]);
    }

    #[tokio::test(start_paused = true)]
    async fn remap_length_is_descr_button_count() {
        // a crash left G4 out of the table: the length still comes from getProfilesDescr (11)
        let (dev, _) = open_g502(vec![
            profiles_descr(),
            reply(0x0A, 3, &[], &[1, 2, 3, 0, 5]),
        ])
        .await;
        assert_eq!(
            dev.remap_table().await,
            Ok(vec![1, 2, 3, 0, 5, 0, 0, 0, 0, 0, 0])
        );
        assert_eq!(dev.factory_remap_table().await, Ok((1..=11).collect()));
    }

    #[tokio::test(start_paused = true)]
    async fn no_buttons_in_descr_is_an_error() {
        let descr = reply(0x09, 0, &[], &[0, 0, 0, 0, 0, 0, 0, 0x00, 0xFF]);
        let (dev, _) = open_g502(vec![descr]).await;
        assert!(matches!(dev.remap_table().await, Err(HidppError::Io(_))));
    }

    #[tokio::test(start_paused = true)]
    async fn set_remap_table_sends_fn4() {
        let (dev, ctl) = open_g502(vec![reply(0x0A, 4, &[1, 2, 3], &[])]).await;
        assert_eq!(dev.set_remap_table(&[1, 2, 3]).await, Ok(()));
        let w = ctl.writes().last().unwrap().clone();
        assert_eq!((w[2], w[3] >> 4, &w[4..7]), (0x0A, 4, &[1, 2, 3][..]));
        assert!(refused(dev.set_remap_table(&[0; 17]).await));
    }

    #[tokio::test(start_paused = true)]
    async fn slot_select_range() {
        let (dev, ctl) = open_g502(vec![reply(0x09, 3, &[0, 2], &[])]).await;
        let before = ctl.writes().len();
        assert!(refused(dev.set_current_profile(0).await));
        assert!(refused(dev.set_current_profile(6).await));
        assert_eq!(ctl.writes().len(), before);
        assert_eq!(dev.set_current_profile(2).await, Ok(()));
    }

    #[tokio::test(start_paused = true)]
    async fn current_profile_reads_fn4() {
        let (dev, _) = open_g502(vec![reply(0x09, 4, &[], &[0, 3])]).await;
        assert_eq!(dev.current_profile().await, Ok(3));
    }

    #[tokio::test(start_paused = true)]
    async fn sector_count_is_descr_byte_6() {
        let (dev, _) = open_g502(vec![reply(
            0x09,
            0,
            &[],
            &[0, 0, 0, 0, 0, 0, 5, 0x00, 0xFF],
        )])
        .await;
        assert_eq!(dev.sector_count().await, Ok(5));
    }
}
