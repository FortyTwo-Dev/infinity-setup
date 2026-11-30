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
    /// silently skipped, as are inactive flags and empty lists.
    pub fn steps_for(
        &self,
        distro: &DistroSpec,
        values: &BTreeMap<String, VerbValue>,
    ) -> Vec<Step> {
        let verbs = self.templates.get(&distro.template);

        self.contract
            .order
            .iter()
            .filter_map(|name| {
                let kind = self.contract.verbs.get(name)?;
                let value = values.get(name)?;
                let verb = verbs.and_then(|v| v.get(name))?;
                step_for(name, *kind, value, verb)
            })
            .collect()
    }
}

/// Build one step from a verb's declared kind, its runtime value and its
/// concrete template. Returns `None` when the step must be skipped (inactive
/// flag, empty list, empty command, or a kind/value mismatch).
fn step_for(name: &str, kind: VerbKind, value: &VerbValue, verb: &Verb) -> Option<Step> {
    if verb.command.trim().is_empty() {
        return None;
    }

    let packages: Option<&[String]> = match (kind, value) {
        (VerbKind::Flag, VerbValue::Flag(true)) => None,
        (VerbKind::Flag, VerbValue::Flag(false)) => return None,
        (VerbKind::List, VerbValue::List(list)) => {
            if list.is_empty() {
                return None;
            }
            Some(list)
        }
        _ => return None,
    };

    let argv = build_argv(&verb.command, packages);

    Some(Step {
        description: verb.description.clone().unwrap_or_else(|| name.to_string()),
        argv,
        sudo: verb.sudo,
        allowed_exit_codes: verb.exit_codes.clone(),
    })
}

/// Expand a command template into an argv, substituting `{packages}` with the
/// package list when present.
fn build_argv(command: &str, packages: Option<&[String]>) -> Vec<String> {
    command
        .split_whitespace()
        .flat_map(|word| {
            if word == "{packages}" {
                packages.map_or_else(Vec::new, |pkgs| pkgs.to_vec())
            } else {
                vec![word.to_string()]
            }
        })
        .collect()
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
    fn builds_argv_with_and_without_packages() {
        assert_eq!(
            build_argv(
                "dnf install -y {packages}",
                Some(&["git".into(), "curl".into()])
            ),
            vec!["dnf", "install", "-y", "git", "curl"]
        );
        assert_eq!(
            build_argv("dnf check-update", None),
            vec!["dnf", "check-update"]
        );
    }
}
