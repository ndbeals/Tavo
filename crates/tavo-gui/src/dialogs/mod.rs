//! The dialogs of screens 22, 26 and 27. Each opens only while no other is up, and changes nothing until it is
//! confirmed. They take the profile they are about when they open: the active one may change
//! under them.

pub mod add_app;
pub mod confirm;
pub mod delete_profile;
pub mod new_profile;
pub mod save_to_mouse;
pub mod scan_games;
#[cfg(test)]
mod tests;
