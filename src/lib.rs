//! Get information about TF2 items, effects, skins and more.
//!
//! ```no_run
//! let tf2 = tf2_utilities::Tf2::new("your_steam_api_key")?;
//! let schema = tf2.schema();
//! println!("{:?}", schema.sku_from_name("Mann Co. Supply Crate Key")); // Some("5021;6")
//! # Ok::<(), tf2_utilities::UpdateError>(())
//! ```

mod checks;
mod client;
pub mod inventory;
mod names;
pub mod schema;
pub mod sku;
mod vdf;

pub use client::{DownloadError, Tf2, UpdateError};
pub use inventory::{InventoryError, InventoryItem};
pub use names::NameOptions;
pub use schema::{RawSchema, Schema, SchemaError, SchemaItem};
pub use sku::{Item, SkuError, is_valid_sku};
pub use vdf::VdfError;
