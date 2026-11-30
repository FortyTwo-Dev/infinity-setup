use anyhow::{Result, bail};

use crate::modules::Module;
use crate::modules::packages::PackagesModule;

/// Return the module registered under `name`, or an error for an unknown one.
pub fn module_for(name: &str) -> Result<Box<dyn Module>> {
    match name {
        "packages" => Ok(Box::new(PackagesModule)),
        other => bail!("unknown module: {other}"),
    }
}
