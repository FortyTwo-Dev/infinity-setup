use std::path::Path;

use anyhow::{Result, anyhow};

use crate::manifest::Manifest;
use crate::plan::Plan;
use crate::template::TemplateSet;

use super::Module;

const TEMPLATES_DIR: &str = "templates/packages";

pub struct PackagesModule;

impl PackagesModule {
    fn templates(&self) -> Result<TemplateSet> {
        TemplateSet::load(Path::new(TEMPLATES_DIR))
    }
}

impl Module for PackagesModule {
    fn name(&self) -> &str {
        "packages"
    }

    fn plan(&self, distro_id: &str, manifest: &Manifest) -> Result<Plan> {
        let templates = self.templates()?;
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
            packages: spec,
            per_distro: Default::default(),
            variables: Default::default(),
            downloads: Vec::new(),
            extracts: Vec::new(),
            files: Vec::new(),
            quadlets: Vec::new(),
            refs: Default::default(),
        }
    }

    #[test]
    fn plan_builds_steps_via_template() {
        let module = PackagesModule;
        let manifest = manifest_with(spec(true, &["git", "curl"]));
        let plan = module.plan("fedora", &manifest).unwrap();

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
            files: Vec::new(),
            quadlets: Vec::new(),
            refs: Default::default(),
        };
        let plan = module.plan("arch", &manifest).unwrap();
        assert!(plan.is_empty());
    }

    #[test]
    fn pacman_install_uses_noconfirm() {
        let module = PackagesModule;
        let manifest = manifest_with(spec(false, &["git"]));
        let plan = module.plan("arch", &manifest).unwrap();
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec!["pacman", "-S", "--noconfirm", "git"]
        );
    }

    #[test]
    fn unsupported_distro_errors() {
        let module = PackagesModule;
        let manifest = manifest_with(spec(false, &["git"]));
        assert!(module.plan("opensuse", &manifest).is_err());
    }
}
