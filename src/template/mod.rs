pub mod contract;
pub mod verbs;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result};

use crate::plan::Step;
use crate::template::contract::{Contract, DistroSpec, VerbKind};
use crate::template::verbs::{Verb, parse};

#[derive(Debug, Clone)]
pub enum VerbValue {
    Flag(bool),
    List(Vec<String>),
    /// One item per entry, each item carrying named fields used as
    /// placeholders in the template (e.g. `{url}`, `{dest}`, `{sha256}`).
    Items(Vec<BTreeMap<String, String>>),
}

#[derive(Debug, Clone)]
pub struct TemplateSet {
    pub contract: Contract,
    /// Verb sets per template file name (e.g. "dnf.sh" -> verbs).
    pub templates: BTreeMap<String, BTreeMap<String, Verb>>,
}

impl TemplateSet {
    /// Load the module contract and every package-manager template in `dir`.
    pub fn load(dir: &Path) -> Result<Self> {
        let contract = contract::load(dir)?;

        let mut templates = BTreeMap::new();
        for distro in &contract.distros {
            if templates.contains_key(&distro.template) {
                continue;
            }
            let script_path = dir.join(&distro.template);
            let script_content = fs::read_to_string(&script_path)
                .with_context(|| format!("reading {}", script_path.display()))?;
            let verbs = parse(&script_content)?;
            templates.insert(distro.template.clone(), verbs);
        }

        Ok(TemplateSet {
            contract,
            templates,
        })
    }

    /// Find a distribution by id.
    pub fn distro(&self, id: &str) -> Option<&DistroSpec> {
        self.contract.distros.iter().find(|d| d.id == id)
    }

    /// Resolve a detected candidate id to a known distribution.
    pub fn resolve_candidate(&self, candidate: &str) -> Option<&DistroSpec> {
        self.contract
            .distros
            .iter()
            .find(|d| d.detect.iter().any(|c| c == candidate))
    }

    /// Find the distribution for the current machine from its candidates.
    pub fn detect(&self, candidates: &[String]) -> Option<&DistroSpec> {
        candidates.iter().find_map(|c| self.resolve_candidate(c))
    }

    /// Assemble concrete steps for a distribution, following the contract
    /// order. Verbs missing from the template (e.g. `autoremove` on pacman) are
    /// silently skipped, as are inactive flags, empty lists and items whose
    /// fields do not cover every placeholder of the command.
    pub fn steps_for(
        &self,
        distro: &DistroSpec,
        values: &BTreeMap<String, VerbValue>,
    ) -> Vec<Step> {
        let verbs = self.templates.get(&distro.template);

        let mut steps = Vec::new();
        for name in &self.contract.order {
            let Some(kind) = self.contract.verbs.get(name) else {
                continue;
            };
            let Some(value) = values.get(name) else {
                continue;
            };
            let Some(verb) = verbs.and_then(|v| v.get(name)) else {
                continue;
            };
            steps.extend(steps_for_verb(name, *kind, value, verb));
        }
        steps
    }
}

/// Build the steps for one verb. A `List` value yields a single step whose
/// `{packages}` placeholder expands to the whole list; an `Items` value yields
/// one step per item, each item's fields substituting the `{placeholders}`.
fn steps_for_verb(name: &str, kind: VerbKind, value: &VerbValue, verb: &Verb) -> Vec<Step> {
    if verb.command.trim().is_empty() {
        return Vec::new();
    }

    let description = verb.description.clone().unwrap_or_else(|| name.to_string());
    let make = |argv: Vec<String>| Step {
        description: description.clone(),
        argv,
        sudo: verb.sudo,
        allowed_exit_codes: verb.exit_codes.clone(),
    };

    match (kind, value) {
        (VerbKind::Flag, VerbValue::Flag(true)) => {
            vec![make(verbatim_argv(&verb.command))]
        }
        (VerbKind::Flag, VerbValue::Flag(false)) => Vec::new(),
        (VerbKind::List, VerbValue::List(list)) if !list.is_empty() => {
            vec![make(build_argv_list(&verb.command, list))]
        }
        (VerbKind::List, VerbValue::Items(items)) => items
            .iter()
            .filter_map(|item| build_argv(&verb.command, item).map(make))
            .collect(),
        _ => Vec::new(),
    }
}

/// Split a command into argv verbatim (no placeholder expansion).
fn verbatim_argv(command: &str) -> Vec<String> {
    command.split_whitespace().map(str::to_string).collect()
}

/// Expand a command template into an argv, substituting `{packages}` with the
/// package list.
fn build_argv_list(command: &str, packages: &[String]) -> Vec<String> {
    command
        .split_whitespace()
        .flat_map(|word| {
            if word == "{packages}" {
                packages.to_vec()
            } else {
                vec![word.to_string()]
            }
        })
        .collect()
}

/// Expand a command template into an argv, substituting each `{key}`
/// placeholder with the matching field of `subs`. Returns `None` when a
/// placeholder has no matching key (the step is then skipped).
fn build_argv(command: &str, subs: &BTreeMap<String, String>) -> Option<Vec<String>> {
    let mut argv = Vec::new();
    for word in command.split_whitespace() {
        if word.starts_with('{') && word.ends_with('}') {
            let key = &word[1..word.len() - 1];
            argv.push(subs.get(key)?.clone());
        } else {
            argv.push(word.to_string());
        }
    }
    Some(argv)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set() -> TemplateSet {
        let contract = contract::parse(
            "name = \"packages\"\norder = [\"update\", \"install\", \"autoremove\"]\n\n\
             [[distros]]\nid = \"fedora\"\nmanager = \"dnf\"\ntemplate = \"dnf.sh\"\ndetect = [\"fedora\"]\n\n\
             [verbs.update]\nkind = \"flag\"\n\n\
             [verbs.install]\nkind = \"list\"\n\n\
             [verbs.autoremove]\nkind = \"flag\"\n",
        )
        .unwrap();

        let mut templates = BTreeMap::new();
        let mut verbs = BTreeMap::new();
        verbs.insert(
            "install".to_string(),
            Verb {
                name: "install".into(),
                description: None,
                sudo: true,
                exit_codes: vec![],
                command: "dnf install -y {packages}".into(),
            },
        );
        verbs.insert(
            "update".to_string(),
            Verb {
                name: "update".into(),
                description: None,
                sudo: false,
                exit_codes: vec![100],
                command: "dnf check-update".into(),
            },
        );
        templates.insert("dnf.sh".to_string(), verbs);

        TemplateSet {
            contract,
            templates,
        }
    }

    fn values() -> BTreeMap<String, VerbValue> {
        let mut values = BTreeMap::new();
        values.insert("update".to_string(), VerbValue::Flag(true));
        values.insert(
            "install".to_string(),
            VerbValue::List(vec!["git".to_string(), "curl".to_string()]),
        );
        values
    }

    #[test]
    fn assembles_steps_in_contract_order() {
        let set = set();
        let distro = set.distro("fedora").unwrap();
        let steps = set.steps_for(distro, &values());

        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0].argv, vec!["dnf", "check-update"]);
        assert_eq!(steps[1].argv, vec!["dnf", "install", "-y", "git", "curl"]);
    }

    #[test]
    fn resolves_candidate_via_detect() {
        let set = set();
        assert_eq!(set.resolve_candidate("fedora").unwrap().id, "fedora");
        assert!(set.resolve_candidate("rhel").is_none());
    }

    #[test]
    fn detects_first_matching_candidate() {
        let set = set();
        let candidates = vec!["pop".to_string(), "fedora".to_string()];
        assert_eq!(set.detect(&candidates).unwrap().id, "fedora");
        assert!(set.detect(&["gentoo".to_string()]).is_none());
    }

    #[test]
    fn skips_inactive_flags_and_empty_lists() {
        let set = set();
        let mut values = BTreeMap::new();
        values.insert("update".to_string(), VerbValue::Flag(false));
        values.insert("install".to_string(), VerbValue::List(vec![]));

        let distro = set.distro("fedora").unwrap();
        assert!(set.steps_for(distro, &values).is_empty());
    }

    #[test]
    fn skips_verb_missing_from_template() {
        let set = set();
        let mut values = values();
        values.insert("autoremove".to_string(), VerbValue::Flag(true));

        let distro = set.distro("fedora").unwrap();
        let steps = set.steps_for(distro, &values);
        // autoremove is declared in the contract but absent from the template.
        assert_eq!(steps.len(), 2);
    }

    #[test]
    fn builds_argv_list_with_and_without_packages() {
        assert_eq!(
            build_argv_list("dnf install -y {packages}", &["git".into(), "curl".into()]),
            vec!["dnf", "install", "-y", "git", "curl"]
        );
        assert_eq!(
            build_argv_list("dnf check-update", &[]),
            vec!["dnf", "check-update"]
        );
    }

    #[test]
    fn builds_argv_from_item_placeholders() {
        let mut item = BTreeMap::new();
        item.insert("url".to_string(), "https://example.com/f".to_string());
        item.insert("dest".to_string(), "/tmp/f".to_string());
        assert_eq!(
            build_argv("curl -fSL -o {dest} {url}", &item),
            Some(vec![
                "curl".to_string(),
                "-fSL".to_string(),
                "-o".to_string(),
                "/tmp/f".to_string(),
                "https://example.com/f".to_string()
            ])
        );
    }

    #[test]
    fn build_argv_returns_none_on_missing_placeholder() {
        let item = BTreeMap::new();
        assert_eq!(build_argv("curl -o {dest} {url}", &item), None);
    }

    #[test]
    fn items_generate_one_step_per_entry() {
        let mut contract = set().contract;
        contract.order = vec!["fetch".to_string()];
        contract.verbs.insert("fetch".to_string(), VerbKind::List);

        let mut verb = BTreeMap::new();
        verb.insert(
            "fetch".to_string(),
            Verb {
                name: "fetch".into(),
                description: Some("Download".into()),
                sudo: false,
                exit_codes: vec![],
                command: "curl -fSL -o {dest} {url}".into(),
            },
        );
        let mut templates = BTreeMap::new();
        templates.insert("dnf.sh".to_string(), verb);
        let set = TemplateSet {
            contract,
            templates,
        };

        let mut item1 = BTreeMap::new();
        item1.insert("url".to_string(), "https://a".to_string());
        item1.insert("dest".to_string(), "/tmp/a".to_string());
        let mut item2 = BTreeMap::new();
        item2.insert("url".to_string(), "https://b".to_string());
        item2.insert("dest".to_string(), "/tmp/b".to_string());

        let mut values = BTreeMap::new();
        values.insert("fetch".to_string(), VerbValue::Items(vec![item1, item2]));

        let distro = set.distro("fedora").unwrap();
        let steps = set.steps_for(distro, &values);
        assert_eq!(steps.len(), 2);
        assert_eq!(
            steps[0].argv,
            vec!["curl", "-fSL", "-o", "/tmp/a", "https://a"]
        );
        assert_eq!(
            steps[1].argv,
            vec!["curl", "-fSL", "-o", "/tmp/b", "https://b"]
        );
    }

    #[test]
    fn items_skip_entries_with_missing_placeholder() {
        let mut contract = set().contract;
        contract.order = vec!["verify".to_string()];
        contract.verbs.insert("verify".to_string(), VerbKind::List);

        let mut verb = BTreeMap::new();
        verb.insert(
            "verify".to_string(),
            Verb {
                name: "verify".into(),
                description: None,
                sudo: false,
                exit_codes: vec![],
                command: "echo {sha256} {dest} | sha256sum -c -".into(),
            },
        );
        let mut templates = BTreeMap::new();
        templates.insert("dnf.sh".to_string(), verb);
        let set = TemplateSet {
            contract,
            templates,
        };

        let mut with_sha = BTreeMap::new();
        with_sha.insert("dest".to_string(), "/tmp/a".to_string());
        with_sha.insert("sha256".to_string(), "abc".to_string());
        let mut without_sha = BTreeMap::new();
        without_sha.insert("dest".to_string(), "/tmp/b".to_string());

        let mut values = BTreeMap::new();
        values.insert(
            "verify".to_string(),
            VerbValue::Items(vec![with_sha, without_sha]),
        );

        let distro = set.distro("fedora").unwrap();
        let steps = set.steps_for(distro, &values);
        // The entry without sha256 is skipped.
        assert_eq!(steps.len(), 1);
        assert_eq!(
            steps[0].argv,
            vec!["echo", "abc", "/tmp/a", "|", "sha256sum", "-c", "-"]
        );
    }
}
