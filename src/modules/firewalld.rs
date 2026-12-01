use anyhow::{Result, anyhow};

use crate::config::Config;
use crate::manifest::Manifest;
use crate::plan::Plan;
use crate::template::TemplateSet;

use super::Module;

pub struct FirewalldModule;

impl FirewalldModule {
    fn templates(&self, config: &Config) -> Result<TemplateSet> {
        TemplateSet::load(&config.templates_dir_for("firewalld"))
    }
}

impl Module for FirewalldModule {
    fn name(&self) -> &str {
        "firewalld"
    }

    fn plan(&self, distro_id: &str, manifest: &Manifest, config: &Config) -> Result<Plan> {
        let templates = self.templates(config)?;
        let distro = templates
            .distro(distro_id)
            .ok_or_else(|| anyhow!("unsupported distro: {distro_id}"))?;

        let values = manifest.firewalld.verb_values();
        let steps = templates.steps_for(distro, &values)?;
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

    const TRAEFIK_FORWARDS: &str = r#"
[firewalld]
reload = true

[[firewalld.forward]]
port = 443
proto = "tcp"
to_port = 8443

[[firewalld.forward]]
port = 443
proto = "udp"
to_port = 8443

[[firewalld.forward]]
port = 80
proto = "tcp"
to_port = 8080
"#;

    #[test]
    fn empty_manifest_yields_empty_plan() {
        let module = FirewalldModule;
        let plan = module
            .plan("fedora", &manifest_with(""), &Config::default())
            .unwrap();
        assert!(plan.is_empty());
    }

    #[test]
    fn forward_entries_render_one_sudo_step_each_then_reload() {
        let module = FirewalldModule;
        let plan = module
            .plan(
                "fedora",
                &manifest_with(TRAEFIK_FORWARDS),
                &Config::default(),
            )
            .unwrap();

        // contract order: forward (one step per entry), then reload
        assert_eq!(plan.steps.len(), 4);
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec![
                "firewall-cmd",
                "--permanent",
                "--add-forward-port=port=443:proto=tcp:toport=8443"
            ]
        );
        assert!(cmd(&plan.steps[0]).sudo);
        assert_eq!(
            cmd(&plan.steps[1]).argv,
            vec![
                "firewall-cmd",
                "--permanent",
                "--add-forward-port=port=443:proto=udp:toport=8443"
            ]
        );
        assert_eq!(
            cmd(&plan.steps[2]).argv,
            vec![
                "firewall-cmd",
                "--permanent",
                "--add-forward-port=port=80:proto=tcp:toport=8080"
            ]
        );
        assert_eq!(cmd(&plan.steps[3]).argv, vec!["firewall-cmd", "--reload"]);
        assert!(cmd(&plan.steps[3]).sudo);
    }

    #[test]
    fn reload_false_skips_the_reload_step() {
        let module = FirewalldModule;
        let manifest =
            manifest_with("[[firewalld.forward]]\nport = 80\nproto = \"tcp\"\nto_port = 8080\n");
        let plan = module
            .plan("debian", &manifest, &Config::default())
            .unwrap();
        assert_eq!(plan.steps.len(), 1);
        assert!(cmd(&plan.steps[0]).argv[1] == "--permanent");
    }

    #[test]
    fn invalid_forward_entry_fails_at_parse() {
        // parse-level validation is covered in manifest tests; here we only
        // check the module never sees an invalid entry as a valid manifest.
        for content in [
            "[[firewalld.forward]]\nport = 443\nproto = \"sctp\"\nto_port = 8443\n",
            "[[firewalld.forward]]\nport = 443\nproto = \"tcp\"\nto_port = 0\n",
        ] {
            assert!(
                crate::manifest::parse(content).is_err(),
                "content: {content}"
            );
        }
    }

    #[test]
    fn unsupported_distro_errors() {
        let module = FirewalldModule;
        let manifest = manifest_with("[firewalld]\nreload = true\n");
        assert!(
            module
                .plan("opensuse", &manifest, &Config::default())
                .is_err()
        );
    }
}
