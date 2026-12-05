//! The file forms of the profile's config types.

mod buttons;
mod profile;

pub(crate) use buttons::{button_key, read_buttons};
pub(crate) use profile::{read_id_map, stage_number};
