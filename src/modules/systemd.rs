use anyhow::{Result, anyhow};

use crate::config::Config;
use crate::manifest::Manifest;
use crate::plan::Plan;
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
        // ADR-0006: user_mode selects the template — rootless drives the user
        // manager (`systemctl --user`, no sudo), rootful the system manager
        // under sudo.
        let template = if config.user_mode {
            "user.sh"
        } else {
            "system.sh"
        };
        let steps = templates.steps_for_in(template, &manifest.systemd)?;
        Ok(Plan { steps })
    }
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
}
