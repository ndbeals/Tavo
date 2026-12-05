//! The file forms of the profile's config types.

mod buttons;
mod profile;

pub(crate) use buttons::{button_key, is_macro_name, read_buttons, read_macros};
pub(crate) use profile::{read_id_map, stage_number};
