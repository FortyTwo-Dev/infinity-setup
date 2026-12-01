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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contract {
    pub name: String,
    pub order: Vec<String>,
    pub verbs: BTreeMap<String, VerbKind>,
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
            Ok((name, kind))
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
        assert_eq!(contract.verbs["update"], VerbKind::Flag);
        assert_eq!(contract.verbs["install"], VerbKind::List);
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
        assert_eq!(contract.verbs["socket"], VerbKind::Template);
    }
}
