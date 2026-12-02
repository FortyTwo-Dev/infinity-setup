use std::collections::BTreeMap;

use anyhow::{Result, anyhow};

use crate::config::Config;
use crate::manifest::Manifest;
use crate::plan::{Plan, PlanStep, Step};
use crate::target::TargetUser;
use crate::template::TemplateSet;

use super::Module;

pub struct SystemdModule;

impl SystemdModule {
    fn templates(&self, config: &Config) -> Result<TemplateSet> {
        TemplateSet::load(&config.templates_dir_for("systemd"))
    }
}

impl Module for SystemdModule {
    fn name(&self) -> &str {
        "systemd"
    }

    fn plan(&self, distro_id: &str, manifest: &Manifest, config: &Config) -> Result<Plan> {
        let templates = self.templates(config)?;
        let _distro = templates
            .distro(distro_id)
            .ok_or_else(|| anyhow!("unsupported distro: {distro_id}"))?;

        // ADR-0009: [systemd] is a generic verb map — validate it against the
        // contract (unknown verb, kind mismatch), then render it as-is.
        templates.validate_values(&manifest.systemd)?;

        // `restart-if-changed` is rendered separately: the runner runs it only
        // when an earlier file/quadlet write changed something (ADR-0025).
        let mut values = manifest.systemd.clone();
        let restart_if_changed = values.remove("restart-if-changed");

        // A manifest that declares no systemd verb needs no target: do not
        // resolve a machine-wide target before the [users] module could create
        // it (ADR-0012).
        if values.is_empty() && restart_if_changed.is_none() {
            return Ok(Plan::default());
        }

        // ADR-0012: a configured target selects the rootless template; the
        // account itself is resolved only when a step actually renders, so an
        // inactive section does not require the account to exist yet.
        let target_configured = config.target_name(manifest).is_some();
        let template = if target_configured || config.effective_user_mode(manifest) {
            "user.sh"
        } else {
            "system.sh"
        };
        let rendered = templates.steps_for_in(template, &values)?;
        let restarts = match restart_if_changed {
            Some(value) => {
                let only_restart = BTreeMap::from([("restart-if-changed".to_string(), value)]);
                templates.steps_for_in(template, &only_restart)?
            }
            None => Vec::new(),
        };
        if rendered.is_empty() && restarts.is_empty() {
            return Ok(Plan::default());
        }
        let Some(target) = config.target(manifest)? else {
            let mut steps = rendered;
            steps.extend(restarts.into_iter().map(if_changed));
            return Ok(Plan { steps });
        };

        let mut steps = Vec::with_capacity(rendered.len() + restarts.len() + 2);
        steps.push(command_step(
            "Enable lingering for the target user",
            format!("loginctl enable-linger {}", target.name),
        ));
        steps.push(command_step(
            "Start the target user manager",
            format!("systemctl start user@{}.service", target.uid),
        ));
        steps.extend(
            rendered
                .into_iter()
                .map(|step| wrap_as_target(step, &target)),
        );
        steps.extend(
            restarts
                .into_iter()
                .map(|step| if_changed(wrap_as_target(step, &target))),
        );
        Ok(Plan { steps })
    }
}

/// Mark a command step as conditional on an earlier write.
fn if_changed(step: PlanStep) -> PlanStep {
    match step {
        PlanStep::Command(step) => PlanStep::IfChanged(step),
        other => other,
    }
}

/// A root command of the target preflight (`loginctl`, `systemctl`).
fn command_step(description: &str, command: String) -> PlanStep {
    let argv = command.split_whitespace().map(str::to_string).collect();
    PlanStep::Command(Step {
        description: description.to_string(),
        command,
        argv,
        shell: false,
        creates: None,
        unless: None,
        sudo: false,
        allowed_exit_codes: Vec::new(),
    })
}

/// Run one rendered `user.sh` command inside the target's session:
/// `runuser -u <name> -- env XDG_RUNTIME_DIR=… DBUS_SESSION_BUS_ADDRESS=… <cmd>`.
/// The resulting step runs as root and never through a shell; a command that
/// needed a shell is passed as `sh -c <command>` to `runuser`.
fn wrap_as_target(step: PlanStep, target: &TargetUser) -> PlanStep {
    let PlanStep::Command(step) = step else {
        return step;
    };
    let prefix = target.runuser_prefix();
    let mut argv = prefix.clone();
    if step.shell {
        argv.push("sh".to_string());
        argv.push("-c".to_string());
        argv.push(step.command.clone());
    } else {
        argv.extend(step.argv.iter().cloned());
    }
    let command = argv.join(" ");
    // A guard must run inside the target's session too, or `systemctl --user`
    // would query the root manager.
    let unless = step.unless.map(|guard| {
        let mut guard_argv = prefix;
        guard_argv.extend(guard);
        guard_argv
    });
    PlanStep::Command(Step {
        description: step.description,
        command,
        argv,
        shell: false,
        creates: step.creates,
        unless,
        sudo: false,
        allowed_exit_codes: step.allowed_exit_codes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(step: &crate::plan::PlanStep) -> &crate::plan::Step {
        step.as_command().expect("expected a command step")
    }

    fn manifest_with(content: &str) -> Manifest {
        crate::manifest::parse(content).unwrap()
    }

    fn user_config() -> Config {
        Config::default()
    }

    fn rootful_config() -> Config {
        Config {
            user_mode: false,
            ..Config::default()
        }
    }

    #[test]
    fn empty_manifest_yields_empty_plan() {
        let module = SystemdModule;
        let plan = module
            .plan("fedora", &manifest_with(""), &user_config())
            .unwrap();
        assert!(plan.is_empty());
    }

    #[test]
    fn reload_only_runs_daemon_reload_as_user() {
        let module = SystemdModule;
        let manifest = manifest_with("[systemd]\nreload = true\n");
        let plan = module.plan("fedora", &manifest, &user_config()).unwrap();

        assert_eq!(plan.steps.len(), 1);
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec!["systemctl", "--user", "daemon-reload"]
        );
        assert!(!cmd(&plan.steps[0]).sudo);
    }

    #[test]
    fn start_and_restart_expand_the_unit_lists() {
        let module = SystemdModule;
        let manifest = manifest_with(
            "[systemd]\nstart = [\"a.socket\", \"b.service\"]\nrestart = [\"c.service\"]\n",
        );
        let plan = module.plan("arch", &manifest, &user_config()).unwrap();

        // contract order: reload, start, restart
        assert_eq!(plan.steps.len(), 2);
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec!["systemctl", "--user", "start", "a.socket", "b.service"]
        );
        assert_eq!(
            cmd(&plan.steps[1]).argv,
            vec!["systemctl", "--user", "restart", "c.service"]
        );
    }

    #[test]
    fn restart_if_changed_is_conditional() {
        let module = SystemdModule;
        let manifest = manifest_with(
            "[systemd]\nstart = [\"a.socket\"]\nrestart-if-changed = [\"a.socket\"]\n",
        );
        let plan = module.plan("arch", &manifest, &user_config()).unwrap();
        assert_eq!(plan.steps.len(), 2);
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec!["systemctl", "--user", "start", "a.socket"]
        );
        let conditional = plan.steps[1]
            .as_if_changed()
            .expect("restart-if-changed is an IfChanged step");
        assert_eq!(
            conditional.argv,
            vec!["systemctl", "--user", "restart", "a.socket"]
        );
        assert!(
            plan.steps[1]
                .to_string()
                .contains("only if a previous write changed")
        );
    }

    #[test]
    fn restart_if_changed_alone_renders_a_conditional_step() {
        let module = SystemdModule;
        let manifest = manifest_with("[systemd]\nrestart-if-changed = [\"a.service\"]\n");
        let plan = module.plan("arch", &manifest, &user_config()).unwrap();
        assert_eq!(plan.steps.len(), 1);
        assert_eq!(
            plan.steps[0].as_if_changed().unwrap().argv,
            vec!["systemctl", "--user", "restart", "a.service"]
        );
    }

    #[test]
    fn restart_if_changed_is_wrapped_for_the_target() {
        let module = SystemdModule;
        let config = Config {
            resolved_target: Some(TargetUser {
                name: "appmgr".to_string(),
                uid: 4711,
                home: "/home/appmgr".into(),
            }),
            ..Config::default()
        };
        let manifest = manifest_with("[systemd]\nrestart-if-changed = [\"a.service\"]\n");
        let plan = module.plan("arch", &manifest, &config).unwrap();
        let conditional = plan
            .steps
            .last()
            .unwrap()
            .as_if_changed()
            .expect("the restart is conditional");
        assert_eq!(
            &conditional.argv[..5],
            ["runuser", "-u", "appmgr", "--", "env"]
        );
        assert!(conditional.argv.ends_with(&[
            "systemctl".to_string(),
            "--user".to_string(),
            "restart".to_string(),
            "a.service".to_string()
        ]));
    }

    #[test]
    fn rootful_mode_uses_system_manager_under_sudo() {
        let module = SystemdModule;
        let manifest = manifest_with("[systemd]\nreload = true\nstart = [\"a.socket\"]\n");
        let plan = module.plan("fedora", &manifest, &rootful_config()).unwrap();

        assert_eq!(plan.steps.len(), 2);
        assert_eq!(cmd(&plan.steps[0]).argv, vec!["systemctl", "daemon-reload"]);
        assert!(cmd(&plan.steps[0]).sudo);
        assert_eq!(
            cmd(&plan.steps[1]).argv,
            vec!["systemctl", "start", "a.socket"]
        );
        assert!(cmd(&plan.steps[1]).sudo);
    }

    #[test]
    fn inactive_flags_and_empty_lists_are_skipped() {
        let module = SystemdModule;
        let manifest = manifest_with("[systemd]\nreload = false\nstart = []\n");
        let plan = module.plan("fedora", &manifest, &user_config()).unwrap();
        assert!(plan.is_empty());
    }

    #[test]
    fn unit_names_resolved_at_parse_flow_into_steps() {
        let module = SystemdModule;
        let manifest = manifest_with(
            "[variable]\nsvc = \"traefik\"\n\n[systemd]\nstart = [\"@{variable.svc}.socket\"]\n",
        );
        let plan = module.plan("fedora", &manifest, &user_config()).unwrap();
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec!["systemctl", "--user", "start", "traefik.socket"]
        );
    }

    #[test]
    fn unsupported_distro_errors() {
        let module = SystemdModule;
        let manifest = manifest_with("[systemd]\nreload = true\n");
        assert!(module.plan("opensuse", &manifest, &user_config()).is_err());
    }

    #[test]
    fn unknown_verb_errors_at_plan() {
        let module = SystemdModule;
        let manifest = manifest_with("[systemd]\nenabel = [\"x.service\"]\n");
        let err = module
            .plan("fedora", &manifest, &user_config())
            .unwrap_err();
        let msg = format!("{err:#}");
        assert!(msg.contains("unknown verb `enabel`"), "got: {msg}");
        // The known verbs of the contract are listed (typo protection).
        for known in ["reload", "start", "restart"] {
            assert!(msg.contains(known), "known verb {known} missing: {msg}");
        }
    }

    #[test]
    fn kind_mismatch_errors_at_plan() {
        let module = SystemdModule;
        // reload is a flag verb: a list value is a hard error.
        let manifest = manifest_with("[systemd]\nreload = [\"x.service\"]\n");
        let err = module
            .plan("fedora", &manifest, &user_config())
            .unwrap_err();
        assert!(format!("{err:#}").contains("`reload`"), "got: {err:#}");
        // start is a list verb: a bool value is a hard error.
        let manifest = manifest_with("[systemd]\nstart = true\n");
        let err = module
            .plan("fedora", &manifest, &user_config())
            .unwrap_err();
        assert!(format!("{err:#}").contains("`start`"), "got: {err:#}");
    }

    #[test]
    fn steps_follow_contract_order_not_manifest_order() {
        let module = SystemdModule;
        // Manifest order is restart, reload, start; contract order wins.
        let manifest = manifest_with(
            "[systemd]\nrestart = [\"c.service\"]\nreload = true\nstart = [\"a.socket\"]\n",
        );
        let plan = module.plan("fedora", &manifest, &user_config()).unwrap();

        assert_eq!(plan.steps.len(), 3);
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec!["systemctl", "--user", "daemon-reload"]
        );
        assert_eq!(
            cmd(&plan.steps[1]).argv,
            vec!["systemctl", "--user", "start", "a.socket"]
        );
        assert_eq!(
            cmd(&plan.steps[2]).argv,
            vec!["systemctl", "--user", "restart", "c.service"]
        );
    }

    #[test]
    fn enable_list_renders_systemctl_user_enable() {
        let module = SystemdModule;
        let manifest = manifest_with("[systemd]\nenable = [\"a.service\", \"b.socket\"]\n");
        let plan = module.plan("fedora", &manifest, &user_config()).unwrap();

        assert_eq!(plan.steps.len(), 1);
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec!["systemctl", "--user", "enable", "a.service", "b.socket"]
        );
        assert!(!cmd(&plan.steps[0]).sudo);
    }

    #[test]
    fn status_verbs_are_informational() {
        let module = SystemdModule;
        let manifest = manifest_with(
            "[systemd]\nis-active = [\"a.socket\"]\nis-enabled = [\"a.socket\"]\nstatus = [\"a.socket\"]\n",
        );
        let plan = module.plan("fedora", &manifest, &user_config()).unwrap();

        assert_eq!(plan.steps.len(), 3);
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec!["systemctl", "--user", "status", "a.socket"]
        );
        assert_eq!(cmd(&plan.steps[0]).allowed_exit_codes, vec![3, 4]);
        assert_eq!(
            cmd(&plan.steps[1]).argv,
            vec!["systemctl", "--user", "is-active", "a.socket"]
        );
        assert_eq!(cmd(&plan.steps[1]).allowed_exit_codes, vec![3, 4]);
        assert_eq!(
            cmd(&plan.steps[2]).argv,
            vec!["systemctl", "--user", "is-enabled", "a.socket"]
        );
        assert_eq!(cmd(&plan.steps[2]).allowed_exit_codes, vec![1]);
    }

    #[test]
    fn rootful_enable_uses_system_manager_under_sudo() {
        let module = SystemdModule;
        let manifest = manifest_with("[systemd]\nenable = [\"a.service\"]\n");
        let plan = module.plan("fedora", &manifest, &rootful_config()).unwrap();

        assert_eq!(plan.steps.len(), 1);
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec!["systemctl", "enable", "a.service"]
        );
        assert!(cmd(&plan.steps[0]).sudo);
    }

    #[test]
    fn all_contract_verbs_render_in_contract_order() {
        let module = SystemdModule;
        // Declared in reverse contract order on purpose.
        let manifest = manifest_with(
            "[systemd]\ndisable = [\"f.service\"]\nstop = [\"e.socket\"]\nrestart = [\"d.service\"]\nstart = [\"c.socket\"]\nenable = [\"b.service\"]\nreload = true\n",
        );
        let plan = module.plan("fedora", &manifest, &user_config()).unwrap();

        let commands: Vec<String> = plan.steps.iter().map(|s| cmd(s).command.clone()).collect();
        assert_eq!(
            commands,
            vec![
                "systemctl --user daemon-reload",
                "systemctl --user enable b.service",
                "systemctl --user start c.socket",
                "systemctl --user restart d.service",
                "systemctl --user stop e.socket",
                "systemctl --user disable f.service",
            ]
        );
    }

    #[test]
    fn custom_verb_from_custom_templates_dir_needs_no_rust_change() {
        // ADR-0009 + ADR-0006: a custom templates_dir declares its own verbs;
        // the module renders them without any Rust change.
        let dir =
            std::env::temp_dir().join(format!("isetup-systemd-custom-{}", std::process::id()));
        let module_dir = dir.join("systemd");
        std::fs::create_dir_all(&module_dir).unwrap();
        std::fs::write(
            module_dir.join("contract.toml"),
            "name = \"systemd\"\norder = [\"mask\"]\n\n\
             [[distros]]\nid = \"fedora\"\nmanager = \"systemd\"\ntemplate = \"system.sh\"\ndetect = [\"fedora\"]\n\n\
             [verbs.mask]\nkind = \"list\"\n",
        )
        .unwrap();
        std::fs::write(
            module_dir.join("user.sh"),
            "# @verb: mask\nsystemctl --user mask @{packages}\n",
        )
        .unwrap();
        std::fs::write(
            module_dir.join("system.sh"),
            "# @verb: mask\n# @requires: sudo\nsystemctl mask @{packages}\n",
        )
        .unwrap();

        let config = Config {
            templates_dir: dir.clone(),
            ..Config::default()
        };
        let manifest = manifest_with("[systemd]\nmask = [\"x.service\"]\n");
        let plan = SystemdModule.plan("fedora", &manifest, &config).unwrap();
        assert_eq!(plan.steps.len(), 1);
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec!["systemctl", "--user", "mask", "x.service"]
        );

        // A verb the custom contract does not declare still errors.
        let manifest = manifest_with("[systemd]\nstart = [\"x.service\"]\n");
        assert!(SystemdModule.plan("fedora", &manifest, &config).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn target_user_starts_the_manager_and_wraps_commands() {
        let module = SystemdModule;
        let manifest = manifest_with("[systemd]\nreload = true\nstart = [\"a.socket\"]\n");
        let config = Config {
            resolved_target: Some(crate::target::TargetUser {
                name: "appmgr".to_string(),
                uid: 4711,
                home: "/home/appmgr".into(),
            }),
            ..Config::default()
        };
        let plan = module.plan("fedora", &manifest, &config).unwrap();

        // Two preflight steps, then the two rendered verbs, wrapped.
        assert_eq!(plan.steps.len(), 4);
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec!["loginctl", "enable-linger", "appmgr"]
        );
        assert_eq!(
            cmd(&plan.steps[1]).argv,
            vec!["systemctl", "start", "user@4711.service"]
        );
        assert_eq!(
            cmd(&plan.steps[2]).command,
            "runuser -u appmgr -- env -C /home/appmgr \
             XDG_RUNTIME_DIR=/run/user/4711 \
             DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/4711/bus \
             HOME=/home/appmgr \
             systemctl --user daemon-reload"
        );
        assert!(!cmd(&plan.steps[2]).sudo);
        assert!(!cmd(&plan.steps[2]).shell);
        assert_eq!(
            cmd(&plan.steps[3]).command,
            "runuser -u appmgr -- env -C /home/appmgr \
             XDG_RUNTIME_DIR=/run/user/4711 \
             DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/4711/bus \
             HOME=/home/appmgr \
             systemctl --user start a.socket"
        );
        assert_eq!(
            cmd(&plan.steps[3]).unless,
            Some(
                [
                    "runuser",
                    "-u",
                    "appmgr",
                    "--",
                    "env",
                    "-C",
                    "/home/appmgr",
                    "XDG_RUNTIME_DIR=/run/user/4711",
                    "DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/4711/bus",
                    "HOME=/home/appmgr",
                    "systemctl",
                    "--user",
                    "is-active",
                    "a.socket",
                ]
                .into_iter()
                .map(String::from)
                .collect()
            )
        );
    }

    #[test]
    fn target_user_with_no_rendered_step_does_not_resolve_the_target() {
        let module = SystemdModule;
        let manifest = manifest_with("[systemd]\nreload = false\nstart = []\n");
        let config = Config {
            target_user: Some("no-such-user-xyz".to_string()),
            ..Config::default()
        };
        assert!(
            module
                .plan("fedora", &manifest, &config)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn target_user_requires_rootless_mode() {
        let module = SystemdModule;
        let manifest = manifest_with("target_user = \"root\"\n\n[systemd]\nreload = true\n");
        let config = Config {
            user_mode: false,
            ..Config::default()
        };
        assert!(module.plan("fedora", &manifest, &config).is_err());
    }

    #[test]
    fn a_rootful_manifest_ignores_the_config_target() {
        let module = SystemdModule;
        let manifest = manifest_with("[systemd]\nreload = true\n");
        let config = Config {
            user_mode: false,
            target_user: Some("root".to_string()),
            ..Config::default()
        };
        let plan = module.plan("fedora", &manifest, &config).unwrap();

        assert_eq!(cmd(&plan.steps[0]).argv, vec!["systemctl", "daemon-reload"]);
        assert!(cmd(&plan.steps[0]).sudo);
    }

    #[test]
    fn no_systemd_work_does_not_resolve_the_target() {
        let module = SystemdModule;
        let manifest = manifest_with("");
        let config = Config {
            target_user: Some("no-such-user-xyz".to_string()),
            ..Config::default()
        };
        assert!(
            module
                .plan("fedora", &manifest, &config)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn manifest_target_user_requires_rootless_mode() {
        let module = SystemdModule;
        let manifest = manifest_with("target_user = \"root\"\n\n[systemd]\nreload = true\n");
        let config = Config {
            user_mode: false,
            ..Config::default()
        };
        assert!(module.plan("fedora", &manifest, &config).is_err());
    }

    #[test]
    fn shell_command_is_passed_to_sh_inside_runuser() {
        let dir = std::env::temp_dir().join(format!("isetup-systemd-shell-{}", std::process::id()));
        let module_dir = dir.join("systemd");
        std::fs::create_dir_all(&module_dir).unwrap();
        std::fs::write(
            module_dir.join("contract.toml"),
            "name = \"systemd\"\norder = [\"start\"]\n\n\
             [[distros]]\nid = \"fedora\"\nmanager = \"systemd\"\ntemplate = \"user.sh\"\ndetect = [\"fedora\"]\n\n\
             [verbs.start]\nkind = \"list\"\n",
        )
        .unwrap();
        std::fs::write(
            module_dir.join("user.sh"),
            "# @verb: start\nsystemctl --user start @{packages} | cat\n",
        )
        .unwrap();

        let config = Config {
            templates_dir: dir.clone(),
            resolved_target: Some(crate::target::TargetUser {
                name: "appmgr".to_string(),
                uid: 4711,
                home: "/home/appmgr".into(),
            }),
            ..Config::default()
        };
        let manifest = manifest_with("[systemd]\nstart = [\"a.socket\"]\n");
        let plan = SystemdModule.plan("fedora", &manifest, &config).unwrap();

        let last = cmd(plan.steps.last().unwrap());
        assert!(
            last.argv.ends_with(&[
                "sh".to_string(),
                "-c".to_string(),
                "systemctl --user start a.socket | cat".to_string()
            ]),
            "got: {:?}",
            last.argv
        );
        assert!(!last.shell);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
