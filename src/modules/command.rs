use std::path::PathBuf;

use anyhow::Result;

use crate::config::Config;
use crate::manifest::Manifest;
use crate::plan::{Plan, PlanStep, Step};

use super::Module;

/// One-off commands declared with an explicit argv (ADR-0018), run after
/// firewalld and before the probe module.
pub struct CommandModule;

impl Module for CommandModule {
    fn name(&self) -> &str {
        "command"
    }

    fn plan(&self, _distro_id: &str, manifest: &Manifest, _config: &Config) -> Result<Plan> {
        let steps = manifest
            .commands
            .iter()
            .map(|command| {
                PlanStep::Command(Step {
                    description: command.description.clone(),
                    command: display_argv(&command.argv),
                    argv: command.argv.clone(),
                    shell: false,
                    creates: command.creates.as_ref().map(PathBuf::from),
                    unless: command.unless.clone(),
                    sudo: command.sudo,
                    allowed_exit_codes: Vec::new(),
                })
            })
            .collect();
        Ok(Plan { steps })
    }
}

/// Render an argv for the plan: plain when unambiguous, Rust-escaped otherwise
/// (so an argument with a space or a newline stays on one readable line). This
/// rendering is for display only; the runner executes `argv`.
fn display_argv(argv: &[String]) -> String {
    fn plain(arg: &str) -> bool {
        !arg.is_empty()
            && arg.chars().all(|c| {
                c.is_ascii_alphanumeric()
                    || matches!(c, '-' | '_' | '.' | '/' | ':' | '=' | '@' | ',' | '+')
            })
    }
    argv.iter()
        .map(|arg| {
            if plain(arg) {
                arg.clone()
            } else {
                format!("{arg:?}")
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::CommandEntry;

    fn manifest_with(commands: Vec<CommandEntry>) -> Manifest {
        Manifest {
            commands,
            ..Default::default()
        }
    }

    fn entry(description: &str, argv: &[&str]) -> CommandEntry {
        CommandEntry {
            description: description.to_string(),
            argv: argv.iter().map(|arg| (*arg).to_string()).collect(),
            sudo: false,
            creates: None,
            unless: None,
        }
    }

    #[test]
    fn no_command_yields_no_step() {
        let plan = CommandModule
            .plan("fedora", &manifest_with(Vec::new()), &Config::default())
            .unwrap();
        assert!(plan.is_empty());
    }

    #[test]
    fn argv_is_executed_without_a_shell() {
        let manifest = manifest_with(vec![entry(
            "Reload nginx",
            &["systemctl", "reload", "nginx"],
        )]);
        let plan = CommandModule
            .plan("fedora", &manifest, &Config::default())
            .unwrap();
        let step = plan.steps[0].as_command().unwrap();
        assert_eq!(step.argv, vec!["systemctl", "reload", "nginx"]);
        assert_eq!(step.command, "systemctl reload nginx");
        assert!(!step.shell);
        assert!(!step.sudo);
    }

    #[test]
    fn sudo_and_guards_are_carried() {
        let manifest = manifest_with(vec![CommandEntry {
            description: "Initialize the database".to_string(),
            argv: vec!["/opt/app/bin/migrate".to_string()],
            sudo: true,
            creates: Some("/var/lib/app/.migrated".to_string()),
            unless: Some(vec![
                "test".to_string(),
                "-f".to_string(),
                "/var/lib/app/.provisioned".to_string(),
            ]),
        }]);
        let plan = CommandModule
            .plan("fedora", &manifest, &Config::default())
            .unwrap();
        let step = plan.steps[0].as_command().unwrap();
        assert!(step.sudo);
        assert_eq!(
            step.creates.as_deref(),
            Some(std::path::Path::new("/var/lib/app/.migrated"))
        );
        assert_eq!(
            step.unless.as_deref().unwrap(),
            ["test", "-f", "/var/lib/app/.provisioned"]
        );
    }

    #[test]
    fn the_plan_shows_the_description_and_the_argv() {
        let manifest = manifest_with(vec![entry("Reload nginx", &["systemctl", "reload"])]);
        let plan = CommandModule
            .plan("fedora", &manifest, &Config::default())
            .unwrap();
        let display = plan.steps[0].to_string();
        assert!(display.contains("Reload nginx"));
        assert!(display.contains("$ systemctl reload"));
    }

    #[test]
    fn the_plan_quotes_ambiguous_arguments() {
        let manifest = manifest_with(vec![entry(
            "Say hello",
            &["/usr/bin/printf", "%s\n", "hello world"],
        )]);
        let plan = CommandModule
            .plan("fedora", &manifest, &Config::default())
            .unwrap();
        let display = plan.steps[0].to_string();
        assert!(display.contains(r#"$ /usr/bin/printf "%s\n" "hello world""#));
    }
}
