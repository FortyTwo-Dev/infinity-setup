use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::template::VerbValue;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PackagesSpec {
    pub update: bool,
    pub upgrade: bool,
    pub install: Vec<String>,
    pub remove: Vec<String>,
    pub autoremove: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Manifest {
    pub packages: PackagesSpec,
    /// Per-distribution overrides, keyed by distro id (e.g. "arch").
    pub per_distro: BTreeMap<String, PackagesSpec>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct RawManifest {
    #[serde(default)]
    packages: RawPackages,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct RawPackages {
    #[serde(default)]
    update: Option<bool>,
    #[serde(default)]
    upgrade: Option<bool>,
    #[serde(default)]
    install: Option<Vec<String>>,
    #[serde(default)]
    remove: Option<Vec<String>>,
    #[serde(default)]
    autoremove: Option<bool>,
    #[serde(default)]
    distro: BTreeMap<String, RawPackages>,
}

impl RawPackages {
    fn overlay(&self, base: &PackagesSpec) -> PackagesSpec {
        PackagesSpec {
            update: self.update.unwrap_or(base.update),
            upgrade: self.upgrade.unwrap_or(base.upgrade),
            install: self.install.clone().unwrap_or_else(|| base.install.clone()),
            remove: self.remove.clone().unwrap_or_else(|| base.remove.clone()),
            autoremove: self.autoremove.unwrap_or(base.autoremove),
        }
    }
}

pub fn parse(content: &str) -> Result<Manifest> {
    let raw: RawManifest = toml::from_str(content).with_context(|| "parsing .isetup file")?;

    let base = raw.packages.overlay(&PackagesSpec::default());

    let per_distro = raw
        .packages
        .distro
        .iter()
        .map(|(id, raw_spec)| (id.clone(), raw_spec.overlay(&base)))
        .collect();

    Ok(Manifest {
        packages: base,
        per_distro,
    })
}

pub fn load(path: &Path) -> Result<Manifest> {
    let content =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    parse(&content)
}

impl Manifest {
    /// Build the effective package specification for a distribution by
    /// applying its `[packages.distro.<id>]` overrides on top of the base
    /// `[packages]` table.
    pub fn packages_for(&self, distro_id: &str) -> PackagesSpec {
        self.per_distro
            .get(distro_id)
            .cloned()
            .unwrap_or_else(|| self.packages.clone())
    }
}

impl PackagesSpec {
    /// Express the spec as verb values, keyed by verb name, ready to be handed
    /// to a `TemplateSet`. This is the single place that maps the manifest
    /// fields to the module's verb names.
    pub fn verb_values(&self) -> BTreeMap<String, VerbValue> {
        let mut values = BTreeMap::new();
        values.insert("update".to_string(), VerbValue::Flag(self.update));
        values.insert("upgrade".to_string(), VerbValue::Flag(self.upgrade));
        values.insert("install".to_string(), VerbValue::List(self.install.clone()));
        values.insert("remove".to_string(), VerbValue::List(self.remove.clone()));
        values.insert("autoremove".to_string(), VerbValue::Flag(self.autoremove));
        values
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_base_packages() {
        let content = r#"
[packages]
update = true
install = ["git", "curl"]
"#;
        let manifest = parse(content).unwrap();
        assert!(manifest.packages.update);
        assert_eq!(manifest.packages.install, vec!["git", "curl"]);
        assert!(!manifest.packages.upgrade);
    }

    #[test]
    fn empty_file_yields_empty_spec() {
        let manifest = parse("").unwrap();
        assert_eq!(manifest.packages, PackagesSpec::default());
        assert!(manifest.per_distro.is_empty());
    }

    #[test]
    fn distro_override_merges_with_base() {
        let content = r#"
[packages]
update = true
install = ["git"]

[packages.distro.arch]
install = ["git", "base-devel"]
"#;
        let manifest = parse(content).unwrap();

        let fedora = manifest.packages_for("fedora");
        assert_eq!(fedora.install, vec!["git"]);
        assert!(fedora.update);

        let arch = manifest.packages_for("arch");
        assert_eq!(arch.install, vec!["git", "base-devel"]);
        assert!(arch.update);
    }

    #[test]
    fn distro_can_disable_base_flag() {
        let content = r#"
[packages]
update = true

[packages.distro.debian]
update = false
"#;
        let manifest = parse(content).unwrap();
        assert!(!manifest.packages_for("debian").update);
        assert!(manifest.packages_for("fedora").update);
    }

    #[test]
    fn rejects_invalid_toml() {
        assert!(parse("[packages").is_err());
    }

    #[test]
    fn unknown_distro_override_is_kept_as_plain_string() {
        let content = r#"
[packages]
install = ["git"]

[packages.distro.gentoo]
install = ["portage"]
"#;
        let manifest = parse(content).unwrap();
        assert_eq!(manifest.packages_for("fedora").install, vec!["git"]);
        assert!(manifest.per_distro.contains_key("gentoo"));
    }
}
