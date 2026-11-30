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

/// One `[[download]]` entry. Fields are stored with `{variable.*}` references
/// already resolved at parse time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadEntry {
    pub name: Option<String>,
    pub url: String,
    pub dest: String,
    pub sha256: Option<String>,
}

/// One `[[extract]]` entry. `source` and `dest` are stored with all
/// `{...}` references resolved at parse time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractEntry {
    pub source: String,
    pub dest: String,
    /// Explicit format override (e.g. "tar.gz", "zip"). When `None`, the
    /// format is auto-detected from the `source` extension.
    pub format: Option<String>,
}

/// Archive format detected for an extract entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveFormat {
    Tar,
    Zip,
}

impl ArchiveFormat {
    /// The contract verb name used for this format.
    pub fn verb(&self) -> &'static str {
        match self {
            ArchiveFormat::Tar => "tar",
            ArchiveFormat::Zip => "zip",
        }
    }
}

impl ExtractEntry {
    /// Resolve the archive format: explicit `format` field first, then
    /// auto-detection from the `source` extension.
    pub fn detect_format(&self) -> Result<ArchiveFormat> {
        if let Some(fmt) = &self.format {
            return match fmt.as_str() {
                "tar" | "tar.gz" | "tgz" | "tar.xz" | "txz" | "tar.bz2" | "tbz2" => {
                    Ok(ArchiveFormat::Tar)
                }
                "zip" => Ok(ArchiveFormat::Zip),
                other => bail!("unsupported extract format: {other}"),
            };
        }
        let lower = self.source.to_lowercase();
        if lower.ends_with(".zip") {
            Ok(ArchiveFormat::Zip)
        } else if lower.ends_with(".tar")
            || lower.ends_with(".tar.gz")
            || lower.ends_with(".tgz")
            || lower.ends_with(".tar.xz")
            || lower.ends_with(".txz")
            || lower.ends_with(".tar.bz2")
            || lower.ends_with(".tbz2")
        {
            Ok(ArchiveFormat::Tar)
        } else {
            bail!("cannot detect archive format of: {}", self.source)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Manifest {
    pub packages: PackagesSpec,
    /// Per-distribution overrides, keyed by distro id (e.g. "arch").
    pub per_distro: BTreeMap<String, PackagesSpec>,
    /// User-defined variables from the `[variable]` table, referenced as
    /// `{variable.<key>}` in string fields of other sections.
    pub variables: BTreeMap<String, String>,
    /// Download entries from `[[download]]` tables.
    pub downloads: Vec<DownloadEntry>,
    /// Extract entries from `[[extract]]` tables.
    pub extracts: Vec<ExtractEntry>,
    /// Cross-references resolved at parse time, e.g. `download.rustup.dest`
    /// or `download[0].dest` pointing at the resolved `dest` of a download.
    pub refs: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct RawManifest {
    #[serde(default)]
    packages: RawPackages,
    #[serde(default)]
    variable: BTreeMap<String, String>,
    #[serde(default)]
    download: Vec<RawDownload>,
    #[serde(default)]
    extract: Vec<RawExtract>,
}

#[derive(Debug, Clone, Deserialize)]
struct RawDownload {
    name: Option<String>,
    url: String,
    dest: String,
    sha256: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct RawExtract {
    source: String,
    dest: String,
    format: Option<String>,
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

    let per_distro: BTreeMap<String, PackagesSpec> = raw
        .packages
        .distro
        .iter()
        .map(|(id, raw_spec)| (id.clone(), raw_spec.overlay(&base)))
        .collect();

    // Resolve {variable.*} in download/extract fields and build the
    // cross-reference table ({download.<name>.dest}, {download[<i>].dest})
    // in one pass.
    let stencil = Manifest {
        packages: base.clone(),
        per_distro: per_distro.clone(),
        variables: raw.variable.clone(),
        downloads: Vec::new(),
        extracts: Vec::new(),
        refs: BTreeMap::new(),
    };

    let mut downloads = Vec::new();
    let mut refs = BTreeMap::new();
    for (i, d) in raw.download.iter().enumerate() {
        let url = stencil.resolve(&d.url)?;
        let dest = stencil.resolve(&d.dest)?;
        let sha256 = d.sha256.as_ref().map(|s| stencil.resolve(s)).transpose()?;
        refs.insert(format!("download[{i}].dest"), dest.clone());
        if let Some(name) = &d.name {
            refs.insert(format!("download.{name}.dest"), dest.clone());
        }
        downloads.push(DownloadEntry {
            name: d.name.clone(),
            url,
            dest,
            sha256,
        });
    }

    // Extracts may reference download dests, so they resolve after downloads.
    let stencil = Manifest {
        downloads: downloads.clone(),
        refs: refs.clone(),
        ..stencil
    };
    let mut extracts = Vec::new();
    for e in &raw.extract {
        extracts.push(ExtractEntry {
            source: stencil.resolve(&e.source)?,
            dest: stencil.resolve(&e.dest)?,
            format: e.format.clone(),
        });
    }

    Ok(Manifest {
        packages: base,
        per_distro,
        variables: raw.variable,
        downloads,
        extracts,
        refs,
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

    /// Substitute `{...}` references in `text`. `{variable.<key>}` resolves
    /// against the `[variable]` table; any other expression (e.g.
    /// `{download.<name>.dest}`) resolves against the pre-computed `refs`
    /// table. Returns an error for an unknown reference or an unclosed `{`.
    pub fn resolve(&self, text: &str) -> Result<String> {
        let mut output = String::new();
        let mut rest = text;
        while let Some(start) = rest.find('{') {
            output.push_str(&rest[..start]);
            let Some(close) = rest[start..].find('}') else {
                bail!("unclosed `{{` in reference in: {text}");
            };
            let expr = &rest[start + 1..start + close];
            let value = if let Some(key) = expr.strip_prefix("variable.") {
                self.variables
                    .get(key)
                    .ok_or_else(|| anyhow!("unknown variable: {key}"))?
            } else {
                self.refs
                    .get(expr)
                    .ok_or_else(|| anyhow!("unknown reference: {{{expr}}}"))?
            };
            output.push_str(value);
            rest = &rest[start + close + 1..];
        }
        output.push_str(rest);
        Ok(output)
    }

    /// Build the items for the download module: one map of placeholder fields
    /// per `[[download]]` entry, with references already resolved at parse time.
    pub fn download_items(&self) -> Vec<BTreeMap<String, String>> {
        self.downloads
            .iter()
            .map(|d| {
                let mut item = BTreeMap::new();
                item.insert("url".to_string(), d.url.clone());
                item.insert("dest".to_string(), d.dest.clone());
                if let Some(sha) = &d.sha256 {
                    item.insert("sha256".to_string(), sha.clone());
                }
                item
            })
            .collect()
    }

    /// Build the extract items grouped by contract verb (archive format):
    /// `"tar"` or `"zip"`. Each item carries `source` and `dest` fields.
    pub fn extract_items(&self) -> Result<BTreeMap<String, Vec<BTreeMap<String, String>>>> {
        let mut groups: BTreeMap<String, Vec<BTreeMap<String, String>>> = BTreeMap::new();
        for e in &self.extracts {
            let format = e.detect_format()?;
            let mut item = BTreeMap::new();
            item.insert("source".to_string(), e.source.clone());
            item.insert("dest".to_string(), e.dest.clone());
            groups
                .entry(format.verb().to_string())
                .or_default()
                .push(item);
        }
        Ok(groups)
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

    #[test]
    fn parses_download_entries() {
        let content = r#"
[[download]]
name = "rustup"
url = "https://sh.rustup.rs"
dest = "/tmp/rustup.sh"
sha256 = "abc123"

[[download]]
url = "https://example.com/f.tar.gz"
dest = "/tmp/f.tar.gz"
"#;
        let manifest = parse(content).unwrap();
        assert_eq!(manifest.downloads.len(), 2);
        assert_eq!(manifest.downloads[0].name.as_deref(), Some("rustup"));
        assert_eq!(manifest.downloads[0].sha256.as_deref(), Some("abc123"));
        assert_eq!(manifest.downloads[1].sha256, None);
    }

    #[test]
    fn download_refs_resolve_by_name_and_index() {
        let content = r#"
[variable]
tmp = "/tmp/dl"

[[download]]
name = "rustup"
url = "https://sh.rustup.rs"
dest = "{variable.tmp}/rustup.sh"
"#;
        let manifest = parse(content).unwrap();
        assert_eq!(manifest.downloads[0].dest, "/tmp/dl/rustup.sh");
        assert_eq!(
            manifest.resolve("{download.rustup.dest}").unwrap(),
            "/tmp/dl/rustup.sh"
        );
        assert_eq!(
            manifest.resolve("{download[0].dest}").unwrap(),
            "/tmp/dl/rustup.sh"
        );
    }

    #[test]
    fn download_items_carry_resolved_fields() {
        let content = r#"
[variable]
tmp = "/tmp"

[[download]]
name = "a"
url = "https://x"
dest = "{variable.tmp}/a.sh"
sha256 = "deadbeef"
"#;
        let manifest = parse(content).unwrap();
        let items = manifest.download_items();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["url"], "https://x");
        assert_eq!(items[0]["dest"], "/tmp/a.sh");
        assert_eq!(items[0]["sha256"], "deadbeef");
    }

    #[test]
    fn resolve_errors_on_unknown_download_ref() {
        let manifest = parse("").unwrap();
        assert!(manifest.resolve("{download.nope.dest}").is_err());
    }

    #[test]
    fn download_with_variable_in_url_resolves() {
        let content = r#"
[variable]
base = "https://cdn.example.com"

[[download]]
url = "{variable.base}/app.tar.gz"
dest = "/tmp/app.tar.gz"
"#;
        let manifest = parse(content).unwrap();
        assert_eq!(
            manifest.downloads[0].url,
            "https://cdn.example.com/app.tar.gz"
        );
    }

    #[test]
    fn extract_source_references_download_dest() {
        let content = r#"
[variable]
tmp = "/tmp/dl"

[[download]]
name = "app"
url = "https://x/app.tar.gz"
dest = "{variable.tmp}/app.tar.gz"

[[extract]]
source = "{download.app.dest}"
dest = "{variable.tmp}/app"
"#;
        let manifest = parse(content).unwrap();
        assert_eq!(manifest.extracts.len(), 1);
        assert_eq!(manifest.extracts[0].source, "/tmp/dl/app.tar.gz");
        assert_eq!(manifest.extracts[0].dest, "/tmp/dl/app");
    }

    #[test]
    fn extract_items_grouped_by_detected_format() {
        let content = r#"
[[extract]]
source = "/tmp/a.tar.gz"
dest = "/tmp/a"

[[extract]]
source = "/tmp/b.zip"
dest = "/tmp/b"
"#;
        let manifest = parse(content).unwrap();
        let groups = manifest.extract_items().unwrap();
        assert_eq!(groups["tar"].len(), 1);
        assert_eq!(groups["zip"].len(), 1);
        assert_eq!(groups["tar"][0]["source"], "/tmp/a.tar.gz");
    }

    #[test]
    fn extract_format_detection() {
        let cases = [
            ("/x/a.tar", ArchiveFormat::Tar),
            ("/x/a.tar.gz", ArchiveFormat::Tar),
            ("/x/a.tgz", ArchiveFormat::Tar),
            ("/x/a.tar.xz", ArchiveFormat::Tar),
            ("/x/a.zip", ArchiveFormat::Zip),
        ];
        for (src, expected) in cases {
            let e = ExtractEntry {
                source: src.to_string(),
                dest: "/out".to_string(),
                format: None,
            };
            assert_eq!(e.detect_format().unwrap(), expected, "source: {src}");
        }
    }

    #[test]
    fn extract_format_unknown_extension_errors() {
        let e = ExtractEntry {
            source: "/x/a.rar".to_string(),
            dest: "/out".to_string(),
            format: None,
        };
        assert!(e.detect_format().is_err());
    }

    #[test]
    fn extract_explicit_format_wins() {
        let e = ExtractEntry {
            source: "/x/a.bin".to_string(),
            dest: "/out".to_string(),
            format: Some("zip".to_string()),
        };
        assert_eq!(e.detect_format().unwrap(), ArchiveFormat::Zip);
    }
}
