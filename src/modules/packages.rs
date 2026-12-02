use anyhow::{Result, anyhow};

use crate::config::Config;
use crate::manifest::Manifest;
use crate::plan::Plan;
use crate::template::TemplateSet;

use super::Module;

pub struct PackagesModule;

impl PackagesModule {
    fn templates(&self, config: &Config) -> Result<TemplateSet> {
        TemplateSet::load(&config.templates_dir_for("packages"))
    }
}

impl Module for PackagesModule {
    fn name(&self) -> &str {
        "packages"
    }

    fn plan(&self, distro_id: &str, manifest: &Manifest, config: &Config) -> Result<Plan> {
        let templates = self.templates(config)?;
        let distro = templates
            .distro(distro_id)
            .ok_or_else(|| anyhow!("unsupported distro: {distro_id}"))?;

        let spec = manifest.packages_for(distro_id);
        let values = spec.verb_values();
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
    use crate::manifest::PackagesSpec;

    fn spec(update: bool, install: &[&str]) -> PackagesSpec {
        PackagesSpec {
            update,
            upgrade: false,
            install: install.iter().map(|s| (*s).to_string()).collect(),
            remove: vec![],
            autoremove: false,
        }
    }

    fn manifest_with(spec: PackagesSpec) -> Manifest {
        Manifest {
            target_user: None,
            user_mode: None,
            packages: spec,
            per_distro: Default::default(),
            variables: Default::default(),
            downloads: Vec::new(),
            extracts: Vec::new(),
            git: Vec::new(),
            tls: Vec::new(),
            restic: Vec::new(),
            podman: Default::default(),
            files: Vec::new(),
            quadlets: Vec::new(),
            probes: Vec::new(),
            commands: Vec::new(),
            systemd: Default::default(),
            firewalld: Default::default(),
            users: Default::default(),
            refs: Default::default(),
        }
    }

    #[test]
    fn plan_builds_steps_via_template() {
        let module = PackagesModule;
        let manifest = manifest_with(spec(true, &["git", "curl"]));
        let plan = module
            .plan("fedora", &manifest, &Config::default())
            .unwrap();

        assert_eq!(plan.steps.len(), 2);
        assert_eq!(cmd(&plan.steps[0]).argv, vec!["dnf", "check-update"]);
        assert_eq!(cmd(&plan.steps[0]).allowed_exit_codes, vec![100]);
        assert!(!cmd(&plan.steps[0]).sudo);
        assert_eq!(
            cmd(&plan.steps[1]).argv,
            vec!["dnf", "install", "-y", "git", "curl"]
        );
        assert!(cmd(&plan.steps[1]).sudo);
    }

    #[test]
    fn pacman_plan_skips_autoremove() {
        let module = PackagesModule;
        let manifest = Manifest {
            target_user: None,
            user_mode: None,
            packages: PackagesSpec {
                update: false,
                upgrade: false,
                install: vec![],
                remove: vec![],
                autoremove: true,
            },
            per_distro: Default::default(),
            variables: Default::default(),
            downloads: Vec::new(),
            extracts: Vec::new(),
            git: Vec::new(),
            tls: Vec::new(),
            restic: Vec::new(),
            podman: Default::default(),
            files: Vec::new(),
            quadlets: Vec::new(),
            probes: Vec::new(),
            commands: Vec::new(),
            systemd: Default::default(),
            firewalld: Default::default(),
            users: Default::default(),
            refs: Default::default(),
        };
        let plan = module.plan("arch", &manifest, &Config::default()).unwrap();
        assert!(plan.is_empty());
    }

    #[test]
    fn pacman_install_uses_noconfirm() {
        let module = PackagesModule;
        let manifest = manifest_with(spec(false, &["git"]));
        let plan = module.plan("arch", &manifest, &Config::default()).unwrap();
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec!["pacman", "-S", "--noconfirm", "git"]
        );
    }

    #[test]
    fn unsupported_distro_errors() {
        let module = PackagesModule;
        let manifest = manifest_with(spec(false, &["git"]));
        assert!(
            module
                .plan("opensuse", &manifest, &Config::default())
                .is_err()
        );
    }

    #[test]
    fn templates_dir_override_loads_custom_tree() {
        let dir = std::env::temp_dir().join(format!("isetup-tpl-override-{}", std::process::id()));
        let pkg = dir.join("packages");
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(
            pkg.join("contract.toml"),
            "name = \"packages\"\norder = [\"install\"]\n\n\
             [[distros]]\nid = \"fedora\"\nmanager = \"dnf\"\ntemplate = \"custom.sh\"\ndetect = [\"fedora\"]\n\n\
             [verbs.install]\nkind = \"list\"\n",
        )
        .unwrap();
        std::fs::write(
            pkg.join("custom.sh"),
            "# @verb: install\n# @description: Install packages\n# @requires: sudo\ndnf install -y --allowerasing @{packages}\n",
        )
        .unwrap();

        let config = Config {
            templates_dir: dir,
            ..Config::default()
        };
        let module = PackagesModule;
        let manifest = manifest_with(spec(false, &["git"]));
        let plan = module.plan("fedora", &manifest, &config).unwrap();

        assert_eq!(plan.steps.len(), 1);
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec!["dnf", "install", "-y", "--allowerasing", "git"]
        );
        assert!(cmd(&plan.steps[0]).sudo);
    }

    #[test]
    fn templates_dir_pointing_nowhere_errors() {
        let config = Config {
            templates_dir: std::env::temp_dir()
                .join(format!("isetup-no-such-dir-{}", std::process::id())),
            ..Config::default()
        };
        let module = PackagesModule;
        let manifest = manifest_with(spec(false, &["git"]));
        assert!(module.plan("fedora", &manifest, &config).is_err());
    }
}
