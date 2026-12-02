use anyhow::{Result, anyhow, bail};

use crate::config::Config;
use crate::manifest::{Manifest, PackagesSpec, RepoKind};
use crate::plan::{Plan, PlanStep, Step};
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
        let mut steps = repo_steps(distro_id, &spec)?;
        let values = spec.verb_values();
        steps.extend(templates.steps_for(distro, &values)?);

        Ok(Plan { steps })
    }
}

/// Enable the declared repositories before any package verb. The distro decides
/// which kinds exist; a kind the distro cannot provide is a plan error, not a
/// silently skipped repository.
fn repo_steps(distro_id: &str, spec: &PackagesSpec) -> Result<Vec<PlanStep>> {
    let mut steps = Vec::new();
    for repo in &spec.repos {
        match (repo.kind, distro_id) {
            (RepoKind::Epel, "fedora" | "rocky") => steps.push(command_step(
                "Enable the EPEL repository",
                vec!["dnf", "install", "-y", "epel-release"],
            )),
            (RepoKind::Crb, "rocky") => {
                steps.push(command_step(
                    "Install dnf-plugins-core for the CRB repository",
                    vec!["dnf", "install", "-y", "dnf-plugins-core"],
                ));
                steps.push(command_step(
                    "Enable the CRB repository",
                    vec!["dnf", "config-manager", "--set-enabled", "crb"],
                ));
            }
            (RepoKind::Copr, "fedora" | "rocky") => {
                let id = repo.id.as_deref().expect("a COPR id is validated");
                steps.push(command_step(
                    "Install dnf-plugins-core for the COPR repository",
                    vec!["dnf", "install", "-y", "dnf-plugins-core"],
                ));
                steps.push(command_step(
                    format!("Enable the COPR repository {id}"),
                    vec!["dnf", "copr", "enable", "-y", id],
                ));
            }
            (RepoKind::Ppa, "debian" | "ubuntu") => {
                let id = repo.id.as_deref().expect("a PPA id is validated");
                steps.push(command_step(
                    "Install software-properties-common for the PPA",
                    vec!["apt-get", "install", "-y", "software-properties-common"],
                ));
                steps.push(command_step(
                    format!("Add the PPA {id}"),
                    vec!["add-apt-repository", "-y", id],
                ));
            }
            (kind, distro) => bail!("repository {kind:?} is not supported on {distro}"),
        }
    }
    Ok(steps)
}

fn command_step(description: impl Into<String>, argv: Vec<&str>) -> PlanStep {
    let argv = argv.into_iter().map(str::to_string).collect::<Vec<_>>();
    let command = argv.join(" ");
    PlanStep::Command(Step {
        description: description.into(),
        command,
        argv,
        shell: false,
        creates: None,
        unless: None,
        sudo: true,
        allowed_exit_codes: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(step: &crate::plan::PlanStep) -> &crate::plan::Step {
        step.as_command().expect("expected a command step")
    }
    use crate::manifest::{PackagesSpec, RepoEntry, RepoKind};

    fn spec(update: bool, install: &[&str]) -> PackagesSpec {
        PackagesSpec {
            update,
            upgrade: false,
            install: install.iter().map(|s| (*s).to_string()).collect(),
            remove: vec![],
            autoremove: false,
            repos: vec![],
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

    fn entry(kind: RepoKind, id: Option<&str>) -> RepoEntry {
        RepoEntry {
            kind,
            id: id.map(str::to_string),
        }
    }

    #[test]
    fn rocky_enables_epel_and_crb_before_install() {
        let mut spec = spec(false, &["htop"]);
        spec.repos = vec![entry(RepoKind::Epel, None), entry(RepoKind::Crb, None)];
        let plan = PackagesModule
            .plan("rocky", &manifest_with(spec), &Config::default())
            .unwrap();
        let argv = plan
            .steps
            .iter()
            .map(|step| cmd(step).argv.clone())
            .collect::<Vec<_>>();
        assert_eq!(
            argv,
            vec![
                vec!["dnf", "install", "-y", "epel-release"],
                vec!["dnf", "install", "-y", "dnf-plugins-core"],
                vec!["dnf", "config-manager", "--set-enabled", "crb"],
                vec!["dnf", "install", "-y", "htop"],
            ]
        );
        assert!(plan.steps.iter().all(|step| cmd(step).sudo));
    }

    #[test]
    fn debian_adds_a_ppa_before_install() {
        let mut spec = spec(false, &["git"]);
        spec.repos = vec![entry(RepoKind::Ppa, Some("ppa:user/archive"))];
        let plan = PackagesModule
            .plan("ubuntu", &manifest_with(spec), &Config::default())
            .unwrap();
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec!["apt-get", "install", "-y", "software-properties-common"]
        );
        assert_eq!(
            cmd(&plan.steps[1]).argv,
            vec!["add-apt-repository", "-y", "ppa:user/archive"]
        );
        assert_eq!(
            cmd(&plan.steps[2]).argv,
            vec!["apt-get", "install", "-y", "git"]
        );
    }

    #[test]
    fn a_repository_the_distro_cannot_provide_is_an_error() {
        let mut spec = spec(false, &[]);
        spec.repos = vec![entry(RepoKind::Ppa, Some("ppa:user/archive"))];
        let error = PackagesModule
            .plan("arch", &manifest_with(spec), &Config::default())
            .unwrap_err();
        assert!(error.to_string().contains("not supported on arch"));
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
                repos: vec![],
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
