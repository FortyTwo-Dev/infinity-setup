use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerbKind {
    Flag,
    List,
    /// Render a multi-line file instead of a one-line command.
    Template,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DistroSpec {
    pub id: String,
    pub manager: String,
    pub template: String,
    pub detect: Vec<String>,
}

/// One declared verb of a module contract (ADR-0011): its kind, plus two
/// optional item policies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerbSpec {
    pub kind: VerbKind,
    /// Hard error when an item does not bind every placeholder of the verb,
    /// instead of silently skipping the step.
    pub strict: bool,
    /// Values merged into every item before substitution; a field provided by
    /// the manifest always wins over its default.
    pub defaults: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contract {
    pub name: String,
    pub order: Vec<String>,
    pub verbs: BTreeMap<String, VerbSpec>,
    pub distros: Vec<DistroSpec>,
}

#[derive(Debug, Deserialize)]
struct RawContract {
    name: String,
    #[serde(default)]
    order: Vec<String>,
    #[serde(default)]
    verbs: BTreeMap<String, RawVerb>,
    #[serde(default)]
    distros: Vec<RawDistro>,
}

#[derive(Debug, Deserialize)]
struct RawVerb {
    kind: String,
    #[serde(default)]
    strict: bool,
    #[serde(default)]
    defaults: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct RawDistro {
    id: String,
    manager: String,
    template: String,
    #[serde(default)]
    detect: Vec<String>,
}

/// Load the module contract from `contract.toml` in `dir`.
pub fn load(dir: &Path) -> Result<Contract> {
    let path = dir.join("contract.toml");
    let content =
        fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    parse(&content)
}

pub fn parse(content: &str) -> Result<Contract> {
    let raw: RawContract = toml::from_str(content).with_context(|| "parsing contract.toml")?;

    let verbs = raw
        .verbs
        .into_iter()
        .map(|(name, verb)| {
            let kind = match verb.kind.as_str() {
                "flag" => VerbKind::Flag,
                "list" => VerbKind::List,
                "template" => VerbKind::Template,
                other => bail!("unknown verb kind for `{name}`: {other}"),
            };
            Ok((
                name,
                VerbSpec {
                    kind,
                    strict: verb.strict,
                    defaults: verb.defaults,
                },
            ))
        })
        .collect::<Result<BTreeMap<_, _>>>()?;

    let distros = raw
        .distros
        .into_iter()
        .map(|d| DistroSpec {
            id: d.id,
            manager: d.manager,
            template: d.template,
            detect: d.detect,
        })
        .collect();

    Ok(Contract {
        name: raw.name,
        order: raw.order,
        verbs,
        distros,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> &'static str {
        r#"name = "packages"
order = ["update", "install"]

[[distros]]
id = "fedora"
manager = "dnf"
template = "dnf.sh"
detect = ["fedora"]

[verbs.update]
kind = "flag"

[verbs.install]
kind = "list"
"#
    }

    #[test]
    fn parses_contract() {
        let contract = parse(sample()).unwrap();
        assert_eq!(contract.order, vec!["update", "install"]);
        assert_eq!(contract.verbs["update"].kind, VerbKind::Flag);
        assert_eq!(contract.verbs["install"].kind, VerbKind::List);
        assert!(!contract.verbs["install"].strict);
        assert!(contract.verbs["install"].defaults.is_empty());
        assert_eq!(contract.distros.len(), 1);
        assert_eq!(contract.distros[0].id, "fedora");
        assert_eq!(contract.distros[0].template, "dnf.sh");
    }

    #[test]
    fn rejects_unknown_verb_kind() {
        let content = "name = \"packages\"\norder = []\n\n[verbs.foo]\nkind = \"nope\"\n";
        assert!(parse(content).is_err());
    }

    #[test]
    fn parses_template_verb_kind() {
        let content =
            "name = \"quadlet\"\norder = [\"socket\"]\n\n[verbs.socket]\nkind = \"template\"\n";
        let contract = parse(content).unwrap();
        assert_eq!(contract.verbs["socket"].kind, VerbKind::Template);
    }

    #[test]
    fn parses_strict_and_defaults() {
        let content = "name = \"users\"\norder = [\"user-subuid\"]\n\n\
             [verbs.user-subuid]\nkind = \"list\"\nstrict = true\n\n\
             [verbs.user-subuid.defaults]\nstart = \"100000\"\nend = \"165535\"\n";
        let contract = parse(content).unwrap();
        let verb = &contract.verbs["user-subuid"];
        assert_eq!(verb.kind, VerbKind::List);
        assert!(verb.strict);
        assert_eq!(verb.defaults["start"], "100000");
        assert_eq!(verb.defaults["end"], "165535");
    }

    #[test]
    fn strict_and_defaults_default_to_off() {
        let content = "name = \"packages\"\n\n[verbs.install]\nkind = \"list\"\n";
        let contract = parse(content).unwrap();
        assert!(!contract.verbs["install"].strict);
        assert!(contract.verbs["install"].defaults.is_empty());
    }
}
