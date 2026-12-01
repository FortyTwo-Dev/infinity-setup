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
    /// The module name, as declared in its contract (`name = "..."`).
    fn name(&self) -> &str;
    fn plan(&self, distro_id: &str, manifest: &Manifest) -> Result<Plan>;
}
