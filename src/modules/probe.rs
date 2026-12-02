use anyhow::Result;

use crate::config::Config;
use crate::manifest::{Manifest, ProbeEntry};
use crate::plan::{Plan, PlanStep, ProbeKind, ProbeStep, Step};
use crate::target::TargetUser;

use super::Module;

/// Strict verifications, after every deployment module and before the cleanup:
/// a failing probe stops the run (ADR-0017).
pub struct ProbeModule;

impl Module for ProbeModule {
    fn name(&self) -> &str {
        "probe"
    }

    fn plan(&self, _distro_id: &str, manifest: &Manifest, config: &Config) -> Result<Plan> {
        if manifest.probes.is_empty() {
            return Ok(Plan::default());
        }
        // Resolve the target only when a probe actually enters its session: a
        // tcp/http/dns probe does not need the account to exist (ADR-0015).
        let needs_target = manifest.probes.iter().any(|probe| {
            matches!(
                probe,
                ProbeEntry::Systemd { .. } | ProbeEntry::Container { .. }
            )
        });
        let target = if needs_target {
            config.target(manifest)?
        } else {
            None
        };
        let user_mode = config.effective_user_mode(manifest);
        let mut steps = Vec::new();
        for probe in &manifest.probes {
            steps.extend(probe_steps(probe, target.as_ref(), user_mode));
        }
        Ok(Plan { steps })
    }
}

/// The steps of one probe. A systemd probe with `enabled = true` yields two.
fn probe_steps(probe: &ProbeEntry, target: Option<&TargetUser>, user_mode: bool) -> Vec<PlanStep> {
    match probe {
        ProbeEntry::Systemd { unit, enabled } => {
            let mut steps = vec![systemd_step(target, user_mode, "is-active", unit, false)];
            if *enabled {
                steps.push(systemd_step(target, user_mode, "is-enabled", unit, true));
            }
            steps
        }
        ProbeEntry::Tcp {
            host,
            port,
            timeout,
        } => vec![PlanStep::Probe(ProbeStep {
            description: format!("Probe TCP {host}:{port}"),
            kind: ProbeKind::Tcp {
                host: host.clone(),
                port: *port,
                timeout: *timeout,
            },
        })],
        ProbeEntry::Http { url, timeout } => vec![command_step(
            format!("Probe {url}"),
            vec![
                "curl".to_string(),
                "--fail".to_string(),
                "--silent".to_string(),
                "--show-error".to_string(),
                "--output".to_string(),
                "/dev/null".to_string(),
                "--max-time".to_string(),
                timeout.to_string(),
                url.clone(),
            ],
            false,
        )],
        ProbeEntry::Dns { name } => vec![PlanStep::Probe(ProbeStep {
            description: format!("Probe DNS {name}"),
            kind: ProbeKind::Resolve { name: name.clone() },
        })],
        ProbeEntry::FirewallPort { port } => vec![command_step(
            format!("Probe firewall port {port}"),
            vec!["firewall-cmd".to_string(), format!("--query-port={port}")],
            true,
        )],
        ProbeEntry::FirewallService { service } => vec![command_step(
            format!("Probe firewall service {service}"),
            vec![
                "firewall-cmd".to_string(),
                format!("--query-service={service}"),
            ],
            true,
        )],
        ProbeEntry::Container { name } => {
            let (mut argv, sudo) = match target {
                Some(target) => (target.runuser_prefix(), false),
                None => (Vec::new(), !user_mode),
            };
            argv.extend([
                "podman".to_string(),
                "healthcheck".to_string(),
                "run".to_string(),
                name.clone(),
            ]);
            vec![command_step(format!("Probe container {name}"), argv, sudo)]
        }
    }
}

/// A `systemctl [--user] <verb> <unit>` probe, wrapped in `runuser` when the
/// manifest targets another account. `enabled` distinguishes the message only.
fn systemd_step(
    target: Option<&TargetUser>,
    user_mode: bool,
    verb: &str,
    unit: &str,
    enabled: bool,
) -> PlanStep {
    let mut argv = target.map(TargetUser::runuser_prefix).unwrap_or_default();
    argv.push("systemctl".to_string());
    argv.push("--quiet".to_string());
    if target.is_some() || user_mode {
        argv.push("--user".to_string());
    }
    argv.push(verb.to_string());
    argv.push(unit.to_string());
    let action = if enabled { "enabled" } else { "active" };
    command_step(
        format!("Probe {unit} is {action}"),
        argv,
        target.is_none() && !user_mode,
    )
}

fn command_step(description: String, argv: Vec<String>, sudo: bool) -> PlanStep {
    let command = argv.join(" ");
    PlanStep::Command(Step {
        description,
        command,
        argv,
        shell: false,
        creates: None,
        unless: None,
        sudo,
        allowed_exit_codes: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn empty_section_yields_no_step() {
        let plan = ProbeModule
            .plan("fedora", &manifest_with(""), &Config::default())
            .unwrap();
        assert!(plan.is_empty());
    }

    #[test]
    fn systemd_probe_uses_the_user_manager() {
        let manifest = manifest_with("[[probe]]\nkind = \"systemd\"\nunit = \"a.socket\"\n");
        let plan = ProbeModule
            .plan("fedora", &manifest, &Config::default())
            .unwrap();
        let step = plan.steps[0].as_command().unwrap();
        assert_eq!(
            step.argv,
            vec!["systemctl", "--quiet", "--user", "is-active", "a.socket"]
        );
        assert!(!step.sudo);
    }

    #[test]
    fn systemd_probe_uses_the_system_manager_when_rootful() {
        let manifest = manifest_with("[[probe]]\nkind = \"systemd\"\nunit = \"a.service\"\n");
        let config = Config {
            user_mode: false,
            ..Config::default()
        };
        let plan = ProbeModule.plan("fedora", &manifest, &config).unwrap();
        let step = plan.steps[0].as_command().unwrap();
        assert_eq!(
            step.argv,
            vec!["systemctl", "--quiet", "is-active", "a.service"]
        );
        assert!(step.sudo);
    }

    #[test]
    fn systemd_probe_is_wrapped_for_the_target() {
        let manifest = manifest_with("[[probe]]\nkind = \"systemd\"\nunit = \"a.socket\"\n");
        let plan = ProbeModule
            .plan("fedora", &manifest, &target_config())
            .unwrap();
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
                "systemctl",
                "--quiet",
                "--user",
                "is-active",
                "a.socket"
            ]
        );
        assert!(!step.sudo);
    }

    #[test]
    fn systemd_enabled_probe_adds_is_enabled() {
        let manifest =
            manifest_with("[[probe]]\nkind = \"systemd\"\nunit = \"a.socket\"\nenabled = true\n");
        let plan = ProbeModule
            .plan("fedora", &manifest, &Config::default())
            .unwrap();
        assert_eq!(plan.steps.len(), 2);
        assert_eq!(
            plan.steps[1].as_command().unwrap().argv,
            vec!["systemctl", "--quiet", "--user", "is-enabled", "a.socket"]
        );
    }

    #[test]
    fn tcp_and_dns_are_probe_steps() {
        let manifest = manifest_with(
            "[[probe]]\nkind = \"tcp\"\nhost = \"127.0.0.1\"\nport = 443\n\n[[probe]]\nkind = \"dns\"\nname = \"example.com\"\n",
        );
        let plan = ProbeModule
            .plan("fedora", &manifest, &Config::default())
            .unwrap();
        assert_eq!(plan.steps.len(), 2);
        assert!(plan.steps[0].as_probe().is_some());
        assert!(plan.steps[1].as_probe().is_some());
    }

    #[test]
    fn http_probe_uses_curl() {
        let manifest =
            manifest_with("[[probe]]\nkind = \"http\"\nurl = \"https://example.com/health\"\n");
        let plan = ProbeModule
            .plan("fedora", &manifest, &Config::default())
            .unwrap();
        assert_eq!(
            plan.steps[0].as_command().unwrap().argv,
            vec![
                "curl",
                "--fail",
                "--silent",
                "--show-error",
                "--output",
                "/dev/null",
                "--max-time",
                "5",
                "https://example.com/health"
            ]
        );
    }

    #[test]
    fn firewall_probe_is_strict_and_sudo() {
        let manifest = manifest_with("[[probe]]\nkind = \"firewall\"\nport = \"9090/tcp\"\n");
        let plan = ProbeModule
            .plan("fedora", &manifest, &Config::default())
            .unwrap();
        let step = plan.steps[0].as_command().unwrap();
        assert_eq!(step.argv, vec!["firewall-cmd", "--query-port=9090/tcp"]);
        assert!(step.sudo);
    }

    #[test]
    fn container_probe_runs_as_the_target() {
        let manifest = manifest_with("[[probe]]\nkind = \"container\"\nname = \"app\"\n");
        let plan = ProbeModule
            .plan("fedora", &manifest, &target_config())
            .unwrap();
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
                "podman",
                "healthcheck",
                "run",
                "app"
            ]
        );
        assert!(!step.sudo);
    }

    #[test]
    fn container_probe_uses_the_invoking_user_by_default() {
        let manifest = manifest_with("[[probe]]\nkind = \"container\"\nname = \"app\"\n");
        let plan = ProbeModule
            .plan("fedora", &manifest, &Config::default())
            .unwrap();
        let step = plan.steps[0].as_command().unwrap();
        assert_eq!(step.argv, vec!["podman", "healthcheck", "run", "app"]);
        assert!(!step.sudo);
    }

    #[test]
    fn container_probe_is_rootful_in_rootful_mode() {
        let manifest = manifest_with("[[probe]]\nkind = \"container\"\nname = \"app\"\n");
        let config = Config {
            user_mode: false,
            ..Config::default()
        };
        let plan = ProbeModule.plan("fedora", &manifest, &config).unwrap();
        let step = plan.steps[0].as_command().unwrap();
        assert_eq!(step.argv, vec!["podman", "healthcheck", "run", "app"]);
        assert!(step.sudo);
    }

    #[test]
    fn tcp_probe_does_not_resolve_the_target() {
        let manifest =
            manifest_with("[[probe]]\nkind = \"tcp\"\nhost = \"127.0.0.1\"\nport = 443\n");
        let config = Config {
            target_user: Some("no-such-target-e2e".to_string()),
            ..Config::default()
        };
        let plan = ProbeModule.plan("fedora", &manifest, &config).unwrap();
        assert!(plan.steps[0].as_probe().is_some());
    }
}
