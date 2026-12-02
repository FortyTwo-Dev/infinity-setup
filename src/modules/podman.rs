use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::config::Config;
use crate::manifest::{
    Manifest, PodmanBuild, PodmanLogin, PodmanNetwork, PodmanPull, PodmanSecret,
};
use crate::plan::{Plan, PlanStep, StdinStep, StdoutGuard, Step, VerifyStep};
use crate::target::TargetUser;

use super::Module;

/// Podman storage and registry operations (ADR-0021), run after `file` (the
/// build contexts and files are in place) and before `quadlet` (the units need
/// the images, networks and secrets).
pub struct PodmanModule;

impl Module for PodmanModule {
    fn name(&self) -> &str {
        "podman"
    }

    fn plan(&self, _distro_id: &str, manifest: &Manifest, config: &Config) -> Result<Plan> {
        if manifest.podman.is_empty() {
            return Ok(Plan::default());
        }
        let user_mode = config.effective_user_mode(manifest);
        let target = config.target(manifest)?;
        let privilege = Privilege::new(target.as_ref(), user_mode);

        let mut steps = Vec::new();
        for network in &manifest.podman.networks {
            steps.push(network_step(network, &privilege));
        }
        for secret in &manifest.podman.secrets {
            steps.push(secret_step(secret, &privilege));
        }
        for login in &manifest.podman.logins {
            steps.extend(login_steps(login, &privilege, target.as_ref(), user_mode)?);
        }
        for build in &manifest.podman.builds {
            steps.extend(build_steps(build, &privilege));
        }
        for pull in &manifest.podman.pulls {
            steps.extend(pull_steps(pull, &privilege));
        }
        Ok(Plan { steps })
    }
}

/// How a podman command reaches the right storage: the target's session (with
/// its HOME and auth file), the invoking user, or root through sudo.
struct Privilege {
    prefix: Vec<String>,
    sudo: bool,
}

impl Privilege {
    fn new(target: Option<&TargetUser>, user_mode: bool) -> Self {
        match target {
            Some(target) => {
                let mut prefix = target.runuser_prefix();
                prefix.push(format!(
                    "REGISTRY_AUTH_FILE={}/.config/containers/auth.json",
                    target.home.display()
                ));
                Privilege {
                    prefix,
                    sudo: false,
                }
            }
            None => Privilege {
                prefix: Vec::new(),
                sudo: !user_mode,
            },
        }
    }

    fn podman(&self, args: &[&str]) -> Vec<String> {
        let mut argv = self.prefix.clone();
        argv.push("podman".to_string());
        argv.extend(args.iter().map(|arg| (*arg).to_string()));
        argv
    }

    fn command(&self, description: String, args: &[&str], unless: Option<Vec<String>>) -> PlanStep {
        let argv = self.podman(args);
        PlanStep::Command(Step {
            description,
            command: argv.join(" "),
            argv,
            shell: false,
            creates: None,
            unless,
            sudo: self.sudo,
            allowed_exit_codes: Vec::new(),
        })
    }

    /// A host command (not podman) in the same session and with the same
    /// privilege: `install` for the certs.d files.
    fn host_command(
        &self,
        description: String,
        args: Vec<String>,
        unless: Option<Vec<String>>,
    ) -> PlanStep {
        let mut argv = self.prefix.clone();
        argv.extend(args);
        PlanStep::Command(Step {
            description,
            command: argv.join(" "),
            argv,
            shell: false,
            creates: None,
            unless,
            sudo: self.sudo,
            allowed_exit_codes: Vec::new(),
        })
    }

    fn stdin(
        &self,
        description: String,
        args: &[&str],
        stdin_file: PathBuf,
        unless: Option<Vec<String>>,
        unless_stdout: Option<StdoutGuard>,
    ) -> PlanStep {
        PlanStep::Stdin(StdinStep {
            description,
            argv: self.podman(args),
            stdin_file,
            unless,
            unless_stdout,
            sudo: self.sudo,
        })
    }

    fn verify(
        &self,
        description: String,
        args: &[&str],
        expected_stdout: Option<String>,
    ) -> PlanStep {
        PlanStep::Verify(VerifyStep {
            description,
            argv: self.podman(args),
            expected_stdout,
            sudo: self.sudo,
        })
    }
}

fn network_step(network: &PodmanNetwork, privilege: &Privilege) -> PlanStep {
    let mut args = vec!["network", "create"];
    if let Some(subnet) = &network.subnet {
        args.push("--subnet");
        args.push(subnet);
    }
    args.push(&network.name);
    let guard = privilege.podman(&["network", "exists", &network.name]);
    privilege.command(
        format!("Create podman network {}", network.name),
        &args,
        Some(guard),
    )
}

fn secret_step(secret: &PodmanSecret, privilege: &Privilege) -> PlanStep {
    let guard = privilege.podman(&["secret", "inspect", &secret.name]);
    privilege.stdin(
        format!("Create podman secret {}", secret.name),
        &["secret", "create", &secret.name, "-"],
        PathBuf::from(&secret.file),
        Some(guard),
        None,
    )
}

/// Install the CA in the consumer's certs.d when one is provided, then log in.
/// The target's `~/.config/containers` is made writable by the target so podman
/// can write its auth file; the CA itself is readable by the target.
fn login_steps(
    login: &PodmanLogin,
    privilege: &Privilege,
    target: Option<&TargetUser>,
    user_mode: bool,
) -> Result<Vec<PlanStep>> {
    let mut steps = Vec::new();
    if let Some(ca) = &login.ca_cert {
        let containers = match target {
            Some(target) => Path::new(&target.home).join(".config/containers"),
            None if user_mode => {
                let home = std::env::var("HOME").context("HOME is not set")?;
                Path::new(&home).join(".config/containers")
            }
            None => PathBuf::from("/etc/containers"),
        };
        let certs_dir = containers.join("certs.d").join(&login.registry);
        steps.push(privilege.host_command(
            format!("Create the registry CA directory {}", certs_dir.display()),
            vec![
                "install".to_string(),
                "-d".to_string(),
                "-m".to_string(),
                "0755".to_string(),
                certs_dir.display().to_string(),
            ],
            None,
        ));
        steps.push(privilege.host_command(
            format!("Install the CA for {}", login.registry),
            vec![
                "install".to_string(),
                "-m".to_string(),
                "0644".to_string(),
                ca.clone(),
                certs_dir.join("ca.crt").display().to_string(),
            ],
            None,
        ));
    }

    let guard = privilege.podman(&["login", "--get-login", &login.registry]);
    steps.push(privilege.stdin(
        format!("Log in to {} as {}", login.registry, login.username),
        &[
            "login",
            "--username",
            &login.username,
            "--password-stdin",
            &login.registry,
        ],
        PathBuf::from(&login.password_file),
        None,
        Some(StdoutGuard {
            argv: guard,
            expected: login.username.clone(),
        }),
    ));
    Ok(steps)
}

fn build_steps(build: &PodmanBuild, privilege: &Privilege) -> Vec<PlanStep> {
    let guard = if build.force {
        None
    } else {
        Some(privilege.podman(&["image", "exists", &build.tag]))
    };
    let mut steps = vec![privilege.command(
        format!("Build image {} from {}", build.tag, build.context),
        &[
            "build",
            "-t",
            &build.tag,
            "-f",
            &build.containerfile,
            &build.context,
        ],
        guard,
    )];
    steps.push(privilege.verify(
        format!("Verify image {}", build.tag),
        &["image", "inspect", "--format", "{{.Id}}", &build.tag],
        build.digest.clone(),
    ));
    steps
}

fn pull_steps(pull: &PodmanPull, privilege: &Privilege) -> Vec<PlanStep> {
    let guard = privilege.podman(&["image", "exists", &pull.image]);
    let steps = vec![
        privilege.command(
            format!("Pull image {}", pull.image),
            &["pull", &pull.image],
            Some(guard),
        ),
        privilege.verify(
            format!("Verify the digest of {}", pull.image),
            &["image", "inspect", "--format", "{{.Digest}}", &pull.image],
            Some(pull.digest.clone()),
        ),
    ];
    steps
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::PodmanSpec;

    const DIGEST: &str = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn manifest_with(podman: PodmanSpec) -> Manifest {
        Manifest {
            podman,
            ..Default::default()
        }
    }

    fn target_config(target: TargetUser) -> Config {
        Config {
            resolved_target: Some(target),
            ..Config::default()
        }
    }

    fn appmgr() -> TargetUser {
        TargetUser {
            name: "appmgr".to_string(),
            uid: 4711,
            home: "/home/appmgr".into(),
        }
    }

    fn plan(podman: PodmanSpec, config: &Config) -> Plan {
        PodmanModule
            .plan("fedora", &manifest_with(podman), config)
            .unwrap()
    }

    #[test]
    fn an_empty_section_yields_no_step() {
        let plan = plan(PodmanSpec::default(), &Config::default());
        assert!(plan.is_empty());
    }

    #[test]
    fn network_creates_with_a_subnet_and_skips_when_present() {
        let plan = plan(
            PodmanSpec {
                networks: vec![PodmanNetwork {
                    name: "services".into(),
                    subnet: Some("10.89.0.0/24".into()),
                }],
                ..Default::default()
            },
            &Config::default(),
        );
        let step = plan.steps[0].as_command().unwrap();
        assert_eq!(
            step.argv,
            vec![
                "podman",
                "network",
                "create",
                "--subnet",
                "10.89.0.0/24",
                "services"
            ]
        );
        assert_eq!(
            step.unless.as_deref().unwrap(),
            ["podman", "network", "exists", "services"]
        );
        assert!(!step.sudo);
    }

    #[test]
    fn the_target_prefix_carries_home_and_the_auth_file() {
        let plan = plan(
            PodmanSpec {
                networks: vec![PodmanNetwork {
                    name: "services".into(),
                    subnet: None,
                }],
                ..Default::default()
            },
            &target_config(appmgr()),
        );
        let step = plan.steps[0].as_command().unwrap();
        assert_eq!(
            step.argv,
            vec![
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
                "REGISTRY_AUTH_FILE=/home/appmgr/.config/containers/auth.json",
                "podman",
                "network",
                "create",
                "services"
            ]
        );
        assert!(!step.sudo);
    }

    #[test]
    fn rootful_mode_uses_sudo() {
        let config = Config {
            user_mode: false,
            ..Config::default()
        };
        let plan = plan(
            PodmanSpec {
                networks: vec![PodmanNetwork {
                    name: "services".into(),
                    subnet: None,
                }],
                ..Default::default()
            },
            &config,
        );
        let step = plan.steps[0].as_command().unwrap();
        assert_eq!(step.argv, vec!["podman", "network", "create", "services"]);
        assert!(step.sudo);
    }

    #[test]
    fn a_secret_is_created_from_stdin_and_skipped_when_present() {
        let plan = plan(
            PodmanSpec {
                secrets: vec![PodmanSecret {
                    name: "registry_password".into(),
                    file: "/root/registry.pass".into(),
                }],
                ..Default::default()
            },
            &Config::default(),
        );
        let step = plan.steps[0].as_stdin().unwrap();
        assert_eq!(
            step.argv,
            vec!["podman", "secret", "create", "registry_password", "-"]
        );
        assert_eq!(step.stdin_file, std::path::Path::new("/root/registry.pass"));
        assert_eq!(
            step.unless.as_deref().unwrap(),
            ["podman", "secret", "inspect", "registry_password"]
        );
        let display = plan.steps[0].to_string();
        assert!(display.contains("stdin /root/registry.pass"));
    }

    #[test]
    fn a_login_uses_password_stdin_and_skips_when_logged_in() {
        let plan = plan(
            PodmanSpec {
                logins: vec![PodmanLogin {
                    registry: "registry.example:9443".into(),
                    username: "atna".into(),
                    password_file: "/root/registry.pass".into(),
                    ca_cert: None,
                }],
                ..Default::default()
            },
            &Config::default(),
        );
        let step = plan.steps[0].as_stdin().unwrap();
        assert_eq!(
            step.argv,
            vec![
                "podman",
                "login",
                "--username",
                "atna",
                "--password-stdin",
                "registry.example:9443"
            ]
        );
        assert!(step.unless.is_none());
        let guard = step.unless_stdout.as_ref().expect("output guard");
        assert_eq!(
            guard.argv,
            ["podman", "login", "--get-login", "registry.example:9443"]
        );
        assert_eq!(guard.expected, "atna");
    }

    #[test]
    fn a_login_installs_its_ca_in_the_user_certs_dir() {
        let plan = plan(
            PodmanSpec {
                logins: vec![PodmanLogin {
                    registry: "registry.example:9443".into(),
                    username: "atna".into(),
                    password_file: "/root/registry.pass".into(),
                    ca_cert: Some("/etc/atna/ca.crt".into()),
                }],
                ..Default::default()
            },
            &Config::default(),
        );
        assert_eq!(plan.steps.len(), 3);
        let dir = plan.steps[0].as_command().unwrap();
        assert!(dir.argv.contains(&"install".to_string()));
        assert!(
            dir.argv
                .iter()
                .any(|arg| arg.ends_with("/.config/containers/certs.d/registry.example:9443"))
        );
        let ca = plan.steps[1].as_command().unwrap();
        assert!(ca.argv.iter().any(|arg| arg == "/etc/atna/ca.crt"));
        assert!(
            ca.argv.iter().any(
                |arg| arg.ends_with("/.config/containers/certs.d/registry.example:9443/ca.crt")
            )
        );
        assert!(plan.steps[2].as_stdin().is_some());
    }

    #[test]
    fn a_target_login_installs_the_ca_under_the_target_home() {
        let plan = plan(
            PodmanSpec {
                logins: vec![PodmanLogin {
                    registry: "registry.example:9443".into(),
                    username: "atna".into(),
                    password_file: "/root/registry.pass".into(),
                    ca_cert: Some("/etc/atna/ca.crt".into()),
                }],
                ..Default::default()
            },
            &target_config(appmgr()),
        );
        assert_eq!(plan.steps.len(), 3);
        let dir = plan.steps[0].as_command().unwrap();
        assert_eq!(&dir.argv[..5], ["runuser", "-u", "appmgr", "--", "env"]);
        assert!(dir.argv.iter().any(|arg| {
            arg.ends_with("/home/appmgr/.config/containers/certs.d/registry.example:9443")
        }));
        let ca = plan.steps[1].as_command().unwrap();
        assert!(ca.argv.iter().any(|arg| {
            arg.ends_with("/home/appmgr/.config/containers/certs.d/registry.example:9443/ca.crt")
        }));
        assert!(!ca.sudo);
    }

    #[test]
    fn a_rootful_login_installs_the_ca_in_etc() {
        let config = Config {
            user_mode: false,
            ..Config::default()
        };
        let plan = plan(
            PodmanSpec {
                logins: vec![PodmanLogin {
                    registry: "registry.example:9443".into(),
                    username: "atna".into(),
                    password_file: "/root/registry.pass".into(),
                    ca_cert: Some("/etc/atna/ca.crt".into()),
                }],
                ..Default::default()
            },
            &config,
        );
        assert_eq!(plan.steps.len(), 3);
        let dir = plan.steps[0].as_command().unwrap();
        assert!(
            dir.argv
                .iter()
                .any(|arg| arg == "/etc/containers/certs.d/registry.example:9443")
        );
        assert!(dir.sudo);
    }

    #[test]
    fn a_build_is_skipped_when_the_tag_exists_and_can_be_forced() {
        let build = PodmanBuild {
            context: "/opt/atna/bind".into(),
            containerfile: "Containerfile".into(),
            tag: "localhost/atna-bind:1.0.0".into(),
            force: false,
            digest: None,
        };
        let planned = plan(
            PodmanSpec {
                builds: vec![build.clone()],
                ..Default::default()
            },
            &Config::default(),
        );
        assert_eq!(planned.steps.len(), 2);
        let command = planned.steps[0].as_command().unwrap();
        assert_eq!(
            command.argv,
            vec![
                "podman",
                "build",
                "-t",
                "localhost/atna-bind:1.0.0",
                "-f",
                "Containerfile",
                "/opt/atna/bind"
            ]
        );
        assert_eq!(
            command.unless.as_deref().unwrap(),
            ["podman", "image", "exists", "localhost/atna-bind:1.0.0"]
        );
        let verify = planned.steps[1].as_verify().unwrap();
        assert_eq!(
            verify.argv,
            vec![
                "podman",
                "image",
                "inspect",
                "--format",
                "{{.Id}}",
                "localhost/atna-bind:1.0.0"
            ]
        );

        let forced = plan(
            PodmanSpec {
                builds: vec![PodmanBuild {
                    force: true,
                    ..build
                }],
                ..Default::default()
            },
            &Config::default(),
        );
        assert!(forced.steps[0].as_command().unwrap().unless.is_none());
    }

    #[test]
    fn a_pull_is_verified_against_its_digest() {
        let image = format!("docker.io/library/alpine@{DIGEST}");
        let plan = plan(
            PodmanSpec {
                pulls: vec![PodmanPull {
                    image: image.clone(),
                    digest: DIGEST.to_string(),
                }],
                ..Default::default()
            },
            &Config::default(),
        );
        assert_eq!(plan.steps.len(), 2);
        let command = plan.steps[0].as_command().unwrap();
        assert_eq!(command.argv, vec!["podman", "pull", image.as_str()]);
        assert_eq!(
            command.unless.as_deref().unwrap(),
            ["podman", "image", "exists", image.as_str()]
        );
        let verify = plan.steps[1].as_verify().unwrap();
        assert_eq!(
            verify.argv,
            vec![
                "podman",
                "image",
                "inspect",
                "--format",
                "{{.Digest}}",
                image.as_str()
            ]
        );
        assert_eq!(verify.expected_stdout.as_deref(), Some(DIGEST));
    }

    #[test]
    fn the_plan_shows_the_login_without_the_password() {
        let plan = plan(
            PodmanSpec {
                logins: vec![PodmanLogin {
                    registry: "registry.example:9443".into(),
                    username: "atna".into(),
                    password_file: "/root/registry.pass".into(),
                    ca_cert: None,
                }],
                ..Default::default()
            },
            &Config::default(),
        );
        let display = plan.steps[0].to_string();
        assert!(display.contains("Log in to registry.example:9443 as atna"));
        assert!(display.contains("--password-stdin"));
        assert!(display.contains("stdin /root/registry.pass"));
        assert!(!display.contains("hunter2"));
    }
}
