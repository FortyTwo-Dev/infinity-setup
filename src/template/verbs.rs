use std::collections::BTreeMap;

use anyhow::Result;

use crate::directive;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verb {
    pub name: String,
    pub description: Option<String>,
    /// Target path template of a `template` verb (`# @dest: @{home}/.../@{name}.socket`).
    pub dest: Option<String>,
    /// Path template that makes the command "done" when it exists (`# @creates:`).
    pub creates: Option<String>,
    /// Path template that skips the command when it exists (`# @unless:`).
    pub unless: Option<String>,
    pub sudo: bool,
    pub exit_codes: Vec<i32>,
    /// Last non-comment body line: the command of a command verb.
    pub command: String,
    /// All non-empty body lines joined with '\n', comments included: the body
    /// of a `template` verb.
    pub body: String,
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
        dest: None,
        creates: None,
        unless: None,
        sudo: false,
        exit_codes: Vec::new(),
        command: String::new(),
        body: String::new(),
    }
}

/// Record a non-directive line: appended to the verb's body (kept for
/// `template` verbs), and set as the command when it is not a comment.
fn record_command(current: &mut Option<Verb>, line: &str) {
    let trimmed = line.trim();
    let Some(verb) = current.as_mut() else {
        return;
    };
    if trimmed.is_empty() {
        return;
    }
    if !verb.body.is_empty() {
        verb.body.push('\n');
    }
    verb.body.push_str(trimmed);
    if !trimmed.starts_with('#') {
        verb.command = trimmed.to_string();
    }
}

/// Apply a single directive field to the current verb.
fn apply_field(verb: &mut Verb, key: &str, value: &str) {
    match key {
        "description" => verb.description = Some(value.to_string()),
        "dest" => verb.dest = Some(value.to_string()),
        "creates" => verb.creates = Some(value.to_string()),
        "unless" => verb.unless = Some(value.to_string()),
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
dnf install -y @{packages}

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
        assert_eq!(install.command, "dnf install -y @{packages}");
        assert!(install.sudo);
        assert_eq!(install.description.as_deref(), Some("Install packages"));

        let update = &verbs["update"];
        assert_eq!(update.command, "dnf check-update");
        assert_eq!(update.exit_codes, vec![100]);
    }

    #[test]
    fn template_verb_keeps_multiline_body_and_dest() {
        let content = r#"#!/usr/bin/env bash
# @verb: socket
# @dest: @{home}/.config/containers/systemd/@{name}.socket
# @description: Socket unit
[Unit]
# a comment is kept in the body
Description=Socket
[Socket]
@{listen_lines}
"#;
        let verbs = parse(content).unwrap();
        let socket = &verbs["socket"];
        assert_eq!(
            socket.dest.as_deref(),
            Some("@{home}/.config/containers/systemd/@{name}.socket")
        );
        assert_eq!(
            socket.body,
            "[Unit]\n# a comment is kept in the body\nDescription=Socket\n[Socket]\n@{listen_lines}"
        );
        // The command of a template verb is its last non-comment line.
        assert_eq!(socket.command, "@{listen_lines}");
    }

    #[test]
    fn command_verb_body_holds_single_line() {
        let verbs = parse(sample()).unwrap();
        assert_eq!(verbs["install"].body, "dnf install -y @{packages}");
        assert!(verbs["install"].dest.is_none());
        assert!(verbs["install"].creates.is_none());
        assert!(verbs["install"].unless.is_none());
    }

    #[test]
    fn parses_creates_and_unless_directives() {
        let content =
            "# @verb: fetch\n# @creates: @{dest}\n# @unless: /tmp/never\ncurl -o @{dest} @{url}\n";
        let verbs = parse(content).unwrap();
        assert_eq!(verbs["fetch"].creates.as_deref(), Some("@{dest}"));
        assert_eq!(verbs["fetch"].unless.as_deref(), Some("/tmp/never"));
    }
}
