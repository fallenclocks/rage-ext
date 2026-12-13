//! Offline host services for single-player RAGE integrations.
pub mod streaming;

pub type TickId = u64;

use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AnimDictStatus {
    Unloaded,
    Loading,
    Loaded,
    Missing,
}
