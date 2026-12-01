pub mod download;
pub mod extract;
pub mod file;
pub mod firewalld;
pub mod packages;
pub mod quadlet;
pub mod registry;
pub mod systemd;

use anyhow::Result;

use crate::config::Config;
use crate::manifest::Manifest;
use crate::plan::Plan;

pub trait Module {
    /// The module name, as declared in its contract (`name = "..."`).
    fn name(&self) -> &str;
    /// Build the plan for one distribution. `config` carries the CLI config
    /// (ADR-0006): templates load from `config.templates_dir_for(<module>)`.
    fn plan(&self, distro_id: &str, manifest: &Manifest, config: &Config) -> Result<Plan>;
}
