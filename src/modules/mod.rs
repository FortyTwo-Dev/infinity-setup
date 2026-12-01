pub mod download;
pub mod extract;
pub mod file;
pub mod packages;
pub mod quadlet;
pub mod registry;

use anyhow::Result;

use crate::manifest::Manifest;
use crate::plan::Plan;

pub trait Module {
    fn plan(&self, distro_id: &str, manifest: &Manifest) -> Result<Plan>;
}
