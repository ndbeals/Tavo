//! HID++ 2.0 feature IDs this project uses (labels from Solaar's feature table).

pub const ROOT: u16 = 0x0000;
pub const FEATURE_SET: u16 = 0x0001;
pub const DEVICE_NAME: u16 = 0x0005;
pub const BATTERY_VOLTAGE: u16 = 0x1001;
pub const ADJUSTABLE_DPI: u16 = 0x2201;
pub const REPORT_RATE: u16 = 0x8060;
pub const COLOR_LED_EFFECTS: u16 = 0x8070;
/// The DPI level lights. Only function 5 is used (docs/protocol.md).
pub const LED_CONTROL: u16 = 0x1300;
/// Writes go to flash.
pub const ONBOARD_PROFILES: u16 = 0x8100;
pub const MOUSE_BUTTON_SPY: u16 = 0x8110;
pub const WIRELESS_DEVICE_STATUS: u16 = 0x1D4B;

/// Firmware-update (DFU) features. Sending anything to them can brick the mouse.
pub fn is_forbidden(id: u16) -> bool {
    matches!(id, 0x00C0..=0x00C3 | 0x00D0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forbidden_ids() {
        assert!(is_forbidden(0x00D0) && is_forbidden(0x00C2));
        assert!(!is_forbidden(ONBOARD_PROFILES));
    }
}
