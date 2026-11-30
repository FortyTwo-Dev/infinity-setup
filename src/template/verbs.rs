use std::collections::BTreeMap;

use anyhow::Result;

use crate::directive;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verb {
    pub name: String,
    pub description: Option<String>,
    pub sudo: bool,
    pub exit_codes: Vec<i32>,
    pub command: String,
}

/// Parse the `# @verb` blocks of a package-manager template into a map keyed
/// by verb name.
pub fn parse(content: &str) -> Result<BTreeMap<String, Verb>> {
    let mut verbs: BTreeMap<String, Verb> = BTreeMap::new();
    let mut current: Option<Verb> = None;

    for line in content.lines() {
        let Some((key, value)) = directive::parse(line)? else {
            record_command(&mut current, line);
            continue;
        };

        if key == "verb" {
            if let Some(verb) = current.take() {
                verbs.insert(verb.name.clone(), verb);
            }
            current = Some(new_verb(value));
            continue;
        }

        if let Some(verb) = current.as_mut() {
            apply_field(verb, key, value);
        }
    }

    if let Some(verb) = current {
        verbs.insert(verb.name.clone(), verb);
    }

    Ok(verbs)
}

fn new_verb(name: &str) -> Verb {
    Verb {
        name: name.to_string(),
        description: None,
        sudo: false,
        exit_codes: Vec::new(),
        command: String::new(),
    }
}

/// Record a non-directive line as the current verb's command.
fn record_command(current: &mut Option<Verb>, line: &str) {
    let trimmed = line.trim();
    let Some(verb) = current.as_mut() else {
        return;
    };
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return;
    }
    verb.command = trimmed.to_string();
}

/// Apply a single directive field to the current verb.
fn apply_field(verb: &mut Verb, key: &str, value: &str) {
    match key {
        "description" => verb.description = Some(value.to_string()),
        "requires" => verb.sudo = directive::requires_contains(value, "sudo"),
        "exit-codes" => verb.exit_codes = directive::parse_exit_codes(value),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> &'static str {
        r#"#!/usr/bin/env bash
# @module: packages
# @distro: fedora

# @verb: install
# @description: Install packages
# @requires: sudo
dnf install -y {packages}

# @verb: update
# @exit-codes: 100
dnf check-update
"#
    }

    #[test]
    fn parses_verbs() {
        let verbs = parse(sample()).unwrap();
        assert_eq!(verbs.len(), 2);

        let install = &verbs["install"];
        assert_eq!(install.command, "dnf install -y {packages}");
        assert!(install.sudo);
        assert_eq!(install.description.as_deref(), Some("Install packages"));

        let update = &verbs["update"];
        assert_eq!(update.command, "dnf check-update");
        assert_eq!(update.exit_codes, vec![100]);
    }
}
