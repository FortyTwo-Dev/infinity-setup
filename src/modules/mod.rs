pub mod cleanup;
pub mod command;
pub mod download;
pub mod extract;
pub mod file;
pub mod firewalld;
pub mod git;
pub mod packages;
pub mod podman;
pub mod probe;
pub mod quadlet;
pub mod registry;
pub mod restic;
pub mod systemd;
pub mod tls;
pub mod users;

use std::collections::BTreeMap;

use anyhow::Result;

use crate::config::Config;
use crate::manifest::Manifest;
use crate::plan::Plan;
use crate::template::VerbValue;

pub trait Module {
    /// The module name, as declared in its contract (`name = "..."`).
    fn name(&self) -> &str;
    /// Build the plan for one distribution. `config` carries the CLI config
    /// (ADR-0006): templates load from `config.templates_dir_for(<module>)`.
    fn plan(&self, distro_id: &str, manifest: &Manifest, config: &Config) -> Result<Plan>;
}

/// Convert each `List` value into one item per entry, keyed by `field`
/// (ADR-0010 for firewalld's `value`, ADR-0011 for users' `name`). A module
/// whose commands take one argument per invocation uses this so that a list
/// renders one step per entry. `Flag` and `Items` values pass through.
pub(crate) fn list_values_to_items(
    values: &BTreeMap<String, VerbValue>,
    field: &str,
) -> BTreeMap<String, VerbValue> {
    values
        .iter()
        .map(|(name, value)| {
            let value = match value {
                VerbValue::List(entries) => VerbValue::Items(
                    entries
                        .iter()
                        .map(|entry| BTreeMap::from([(field.to_string(), entry.clone())]))
                        .collect(),
                ),
                other => other.clone(),
            };
            (name.clone(), value)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_values_become_items_keyed_by_field() {
        let values = BTreeMap::from([
            (
                "add-port".to_string(),
                VerbValue::List(vec!["9090/tcp".to_string(), "9091/tcp".to_string()]),
            ),
            ("reload".to_string(), VerbValue::Flag(true)),
        ]);
        let items = list_values_to_items(&values, "value");

        assert_eq!(
            items["add-port"],
            VerbValue::Items(vec![
                BTreeMap::from([("value".to_string(), "9090/tcp".to_string())]),
                BTreeMap::from([("value".to_string(), "9091/tcp".to_string())]),
            ])
        );
        assert_eq!(items["reload"], VerbValue::Flag(true));
    }

    #[test]
    fn items_and_flags_pass_through() {
        let item = BTreeMap::from([("name".to_string(), "appmgr".to_string())]);
        let values = BTreeMap::from([
            ("user".to_string(), VerbValue::Items(vec![item.clone()])),
            ("user-linger".to_string(), VerbValue::Flag(true)),
        ]);
        let converted = list_values_to_items(&values, "name");

        assert_eq!(converted["user"], VerbValue::Items(vec![item]));
        assert_eq!(converted["user-linger"], VerbValue::Flag(true));
    }

    #[test]
    fn empty_map_stays_empty() {
        assert!(list_values_to_items(&BTreeMap::new(), "name").is_empty());
    }
}
