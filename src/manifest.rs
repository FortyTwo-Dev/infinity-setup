use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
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
    /// User-defined variables from the `[variable]` table, referenced as
    /// `{variable.<key>}` in string fields of other sections.
    pub variables: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct RawManifest {
    #[serde(default)]
    packages: RawPackages,
    #[serde(default)]
    variable: BTreeMap<String, String>,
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
        variables: raw.variable,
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

    /// Substitute `{variable.<key>}` references in `text` using the
    /// manifest's `[variable]` table. Returns an error for an unknown key
    /// or an unclosed `{`.
    // Used by the download/extract modules (next branches); only tests call
    // it for now.
    #[allow(dead_code)]
    pub fn resolve(&self, text: &str) -> Result<String> {
        let mut output = String::new();
        let mut rest = text;
        while let Some(start) = rest.find('{') {
            output.push_str(&rest[..start]);
            let Some(close) = rest[start..].find('}') else {
                bail!("unclosed `{{` in variable reference in: {text}");
            };
            let expr = &rest[start + 1..start + close];
            let key = expr
                .strip_prefix("variable.")
                .ok_or_else(|| anyhow!("unknown variable reference: {{{expr}}}"))?;
            let value = self
                .variables
                .get(key)
                .ok_or_else(|| anyhow!("unknown variable: {key}"))?;
            output.push_str(value);
            rest = &rest[start + close + 1..];
        }
        output.push_str(rest);
        Ok(output)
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

    #[test]
    fn parses_variable_table() {
        let content = r#"
[variable]
apps_dir = "/opt/apps"
tmp = "/tmp/dl"
"#;
        let manifest = parse(content).unwrap();
        assert_eq!(manifest.variables.get("apps_dir").unwrap(), "/opt/apps");
        assert_eq!(manifest.variables.get("tmp").unwrap(), "/tmp/dl");
    }

    #[test]
    fn empty_file_has_no_variables() {
        let manifest = parse("").unwrap();
        assert!(manifest.variables.is_empty());
    }

    #[test]
    fn resolve_substitutes_variable_references() {
        let manifest = parse("[variable]\napps_dir = \"/opt/apps\"").unwrap();
        assert_eq!(
            manifest
                .resolve("{variable.apps_dir}/myapp.tar.gz")
                .unwrap(),
            "/opt/apps/myapp.tar.gz"
        );
    }

    #[test]
    fn resolve_handles_multiple_references() {
        let manifest = parse("[variable]\na = \"/a\"\nb = \"/b\"").unwrap();
        assert_eq!(
            manifest.resolve("{variable.a}/x/{variable.b}/y").unwrap(),
            "/a/x//b/y"
        );
    }

    #[test]
    fn resolve_leaves_text_without_references_untouched() {
        let manifest = parse("[variable]\na = \"/a\"").unwrap();
        assert_eq!(manifest.resolve("/plain/path").unwrap(), "/plain/path");
    }

    #[test]
    fn resolve_errors_on_unknown_variable() {
        let manifest = parse("[variable]\na = \"/a\"").unwrap();
        assert!(manifest.resolve("{variable.nope}").is_err());
    }

    #[test]
    fn resolve_errors_on_non_variable_reference() {
        let manifest = parse("[variable]\na = \"/a\"").unwrap();
        assert!(manifest.resolve("{download.x.dest}").is_err());
    }

    #[test]
    fn resolve_errors_on_unclosed_brace() {
        let manifest = parse("[variable]\na = \"/a\"").unwrap();
        assert!(manifest.resolve("{variable.a").is_err());
    }
}
