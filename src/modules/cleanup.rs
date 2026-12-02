use anyhow::{Context, Result};

use crate::config::Config;
use crate::manifest::{Manifest, QuadletDirs, QuadletState};
use crate::plan::{Plan, PlanStep, Step};

use super::Module;

/// Last module of the registry: remove the unit files of `[[quadlet]]` entries
/// declared `state = "absent"`, after the systemd module stopped and disabled
/// them (ADR-0016).
pub struct CleanupModule;

impl Module for CleanupModule {
    fn name(&self) -> &str {
        "cleanup"
    }

    fn plan(&self, _distro_id: &str, manifest: &Manifest, config: &Config) -> Result<Plan> {
        let absent = manifest
            .quadlets
            .iter()
            .filter(|entry| entry.state == QuadletState::Absent)
            .collect::<Vec<_>>();
        if absent.is_empty() {
            return Ok(Plan::default());
        }

        let target = config.target(manifest)?;
        let home = match &target {
            Some(target) => target.home.to_string_lossy().into_owned(),
            None => std::env::var("HOME").context("HOME is not set")?,
        };
        let dirs = match &target {
            Some(target) => QuadletDirs::target(&home, target.uid),
            None if config.effective_user_mode(manifest) => QuadletDirs::user(&home),
            None => QuadletDirs::system(&home),
        };

        let mut steps = Vec::new();
        for entry in absent {
            let socket = format!("{}/{}.socket", dirs.systemd_dir, entry.name);
            let container = format!("{}/{}.container", dirs.quadlet_dir, entry.name);
            let argv = vec![
                "rm".to_string(),
                "-f".to_string(),
                "--".to_string(),
                socket.clone(),
                container.clone(),
            ];
            let command = argv.join(" ");
            steps.push(PlanStep::Command(Step {
                description: format!("Remove {} units", entry.name),
                command,
                argv,
                shell: false,
                creates: None,
                unless: None,
                sudo: false,
                allowed_exit_codes: Vec::new(),
            }));
        }
        Ok(Plan { steps })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::target::TargetUser;

    fn manifest_with(content: &str) -> Manifest {
        crate::manifest::parse(content).unwrap()
    }

    fn target_config() -> Config {
        Config {
            resolved_target: Some(TargetUser {
                name: "appmgr".to_string(),
                uid: 4711,
                home: "/home/appmgr".into(),
            }),
            ..Config::default()
        }
    }

    #[test]
    fn absent_entry_removes_the_target_units() {
        let manifest = manifest_with("[[quadlet]]\nname = \"app\"\nstate = \"absent\"\n");
        let plan = CleanupModule
            .plan("fedora", &manifest, &target_config())
            .unwrap();

        assert_eq!(plan.steps.len(), 1);
        let step = plan.steps[0].as_command().expect("expected a command step");
        assert_eq!(
            step.argv,
            vec![
                "rm",
                "-f",
                "--",
                "/etc/systemd/user/app.socket",
                "/etc/containers/systemd/users/4711/app.container"
            ]
        );
        assert!(!step.sudo);
    }

    #[test]
    fn a_present_entry_is_not_cleaned() {
        let manifest =
            manifest_with("[[quadlet]]\nname = \"app\"\nimage = \"docker.io/app@sha256:a\"\n");
        let plan = CleanupModule
            .plan("fedora", &manifest, &target_config())
            .unwrap();
        assert!(plan.is_empty());
    }

    #[test]
    fn rootful_absent_entry_uses_the_system_dirs() {
        let manifest = manifest_with("[[quadlet]]\nname = \"app\"\nstate = \"absent\"\n");
        let config = Config {
            user_mode: false,
            ..Config::default()
        };
        let plan = CleanupModule.plan("fedora", &manifest, &config).unwrap();
        let step = plan.steps[0].as_command().expect("expected a command step");
        assert_eq!(
            step.argv,
            vec![
                "rm",
                "-f",
                "--",
                "/etc/systemd/system/app.socket",
                "/etc/containers/systemd/app.container"
            ]
        );
    }

    #[test]
    fn user_mode_absent_entry_uses_the_home() {
        let manifest = manifest_with("[[quadlet]]\nname = \"app\"\nstate = \"absent\"\n");
        let plan = CleanupModule
            .plan("fedora", &manifest, &Config::default())
            .unwrap();
        let step = plan.steps[0].as_command().expect("expected a command step");
        let home = std::env::var("HOME").unwrap();
        assert_eq!(
            step.argv,
            vec![
                "rm".to_string(),
                "-f".to_string(),
                "--".to_string(),
                format!("{home}/.config/systemd/user/app.socket"),
                format!("{home}/.config/containers/systemd/app.container"),
            ]
        );
    }
}
