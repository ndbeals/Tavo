use async_hid::HidError;

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum HidppError {
    #[error("HID++ error {0:#04x}")]
    Protocol(u8),
    #[error("device offline")]
    DeviceOffline,
    #[error("no reply in time")]
    Timeout,
    #[error("receiver disconnected")]
    Disconnected,
    #[error("refused: {0}")]
    Refused(String),
    #[error("HID I/O: {0}")]
    Io(String),
    #[error("feature {0:#06x} not supported")]
    NoFeature(u16),
}

impl From<HidError> for HidppError {
    fn from(e: HidError) -> Self {
        match e {
            HidError::Disconnected | HidError::NotConnected => Self::Disconnected,
            e => Self::Io(e.to_string()),
        }
    }
}
