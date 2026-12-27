//! File I/O and data loading.
//!
//! OTBM map parser, XML config parsers, protobuf appearances,
//! player data serialization.
//! Maps to C++ `src/io/`.

pub mod appearances;
pub mod map_serialize;
pub mod otbm;
pub mod spawns;
pub mod text;
pub mod weekly_tasks;
pub mod xml;

pub use appearances::load_appearances;
pub use otbm::load_otbm;
pub use xml::{get_all_mounts, get_outfits_for_sex, MOUNTS, OUTFITS};
pub use xml::{load_mounts, load_outfits, MountData, OutfitData};
pub use xml::{load_vocations, VocationData};
pub use xml::load_imbuements_xml;
