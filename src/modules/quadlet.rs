use std::collections::BTreeMap;

use anyhow::{Context, Result, anyhow, bail};

use crate::config::Config;
use crate::manifest::{Manifest, QuadletDirs};
use crate::plan::Plan;
use crate::target::TargetUser;
use crate::template::{TemplateSet, VerbValue};

use super::Module;

pub struct QuadletModule;

impl QuadletModule {
    fn templates(&self, config: &Config) -> Result<TemplateSet> {
        TemplateSet::load(&config.templates_dir_for("quadlet"))
    }
}

impl Module for QuadletModule {
    fn name(&self) -> &str {
        "quadlet"
    }

    fn plan(&self, distro_id: &str, manifest: &Manifest, config: &Config) -> Result<Plan> {
        let templates = self.templates(config)?;
        let _distro = templates
            .distro(distro_id)
            .ok_or_else(|| anyhow!("unsupported distro: {distro_id}"))?;

        if manifest.quadlets.is_empty() {
            return Ok(Plan::default());
        }
        // ADR-0012: with target_user, the units belong to another account's
        // home and are chowned to it; without it, the invoking user is the
        // target, as before.
        let target = match manifest
            .target_user
            .as_deref()
            .or(config.target_user.as_deref())
        {
            Some(name) => {
                if !config.user_mode {
                    bail!("`target_user` requires `user_mode = true`");
                }
                Some(TargetUser::resolve(name)?)
            }
            None => None,
        };
        let home = match &target {
            Some(target) => target.home.to_string_lossy().into_owned(),
            None => std::env::var("HOME").context("HOME is not set")?,
        };
        // ADR-0006: user_mode selects the target directories — rootless units
        // under ~/.config, rootful units under /etc. ADR-0012: with a target
        // user, the units are root-owned system paths read by that account's
        // rootless manager, never written into its home.
        let dirs = match &target {
            Some(target) => QuadletDirs::target(&home, target.uid),
            None if config.user_mode => QuadletDirs::user(&home),
            None => QuadletDirs::system(&home),
        };

        // Each entry renders its own template file: the `container` verb
        // always, the `socket` verb only when socket activation is declared.
        let mut steps = Vec::new();
        for entry in &manifest.quadlets {
            let item = entry.item(&dirs);
            let mut values: BTreeMap<String, VerbValue> = BTreeMap::new();
            values.insert(
                "container".to_string(),
                VerbValue::Items(vec![item.clone()]),
            );
            if !entry.socket.is_empty() {
                values.insert("socket".to_string(), VerbValue::Items(vec![item]));
            }
            steps.extend(templates.steps_for_in(&entry.template, &values)?);
        }
        Ok(Plan { steps })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::PlanStep;

    fn manifest_with(content: &str) -> Manifest {
        crate::manifest::parse(content).unwrap()
    }

    fn write(step: &PlanStep) -> &crate::plan::WriteStep {
        step.as_write().expect("expected a write step")
    }

    #[test]
    fn empty_manifest_yields_empty_plan() {
        let module = QuadletModule;
        let plan = module
            .plan("fedora", &manifest_with(""), &Config::default())
            .unwrap();
        assert!(plan.is_empty());
    }

    #[test]
    fn entry_with_socket_renders_socket_and_container() {
        let module = QuadletModule;
        let manifest = manifest_with(
            r#"
[[quadlet]]
name = "traefik"
template = "app.unit"
image = "docker.io/traefik:v3.4@sha256:abc"
socket = ["8080", "8443/tcp", "8443/udp"]
"#,
        );
        let plan = module
            .plan("fedora", &manifest, &Config::default())
            .unwrap();
        let home = std::env::var("HOME").unwrap();

        assert_eq!(plan.steps.len(), 2);
        let socket = write(&plan.steps[0]);
        assert_eq!(
            socket.dest,
            format!("{home}/.config/systemd/user/traefik.socket")
        );
        assert!(
            socket
                .content
                .contains("ListenStream=8080\nListenStream=8443\nListenDatagram=8443")
        );
        assert!(socket.content.contains("WantedBy=sockets.target"));

        let container = write(&plan.steps[1]);
        assert_eq!(
            container.dest,
            format!("{home}/.config/containers/systemd/traefik.container")
        );
        assert!(
            container
                .content
                .contains("Image=docker.io/traefik:v3.4@sha256:abc")
        );
        assert!(container.content.contains("ContainerName=traefik"));
        assert!(container.content.contains("NoNewPrivileges=true"));
        // A socket-activated service must not be started at boot before its
        // socket (the shipped app.unit no longer installs it at default.target).
        assert!(
            !container
                .content
                .lines()
                .any(|line| line.trim() == "WantedBy=default.target"),
            "a socket-activated service must not be installed at default.target"
        );
    }

    #[test]
    fn entry_without_socket_renders_container_only() {
        let module = QuadletModule;
        let manifest = manifest_with(
            r#"
[[quadlet]]
name = "app"
image = "docker.io/app@sha256:def"
publish = ["9090:9090"]
"#,
        );
        let plan = module.plan("arch", &manifest, &Config::default()).unwrap();

        assert_eq!(plan.steps.len(), 1);
        let container = write(&plan.steps[0]);
        assert!(container.dest.ends_with("app.container"));
        assert!(container.content.contains("PublishPort=9090:9090"));
        assert!(!container.content.contains("[Socket]"));
        assert!(
            !container
                .content
                .lines()
                .any(|line| line.trim() == "WantedBy=default.target")
        );
    }

    #[test]
    fn multiple_entries_render_in_manifest_order() {
        let module = QuadletModule;
        let manifest = manifest_with(
            r#"
[[quadlet]]
name = "a"
template = "app.unit"
image = "docker.io/a@sha256:1"

[[quadlet]]
name = "b"
template = "app.unit"
image = "docker.io/b@sha256:2"
socket = ["8080"]
"#,
        );
        let plan = module
            .plan("debian", &manifest, &Config::default())
            .unwrap();
        assert_eq!(plan.steps.len(), 3);
        assert!(write(&plan.steps[0]).dest.ends_with("a.container"));
        assert!(write(&plan.steps[1]).dest.ends_with("b.socket"));
        assert!(write(&plan.steps[2]).dest.ends_with("b.container"));
    }

    #[test]
    fn missing_template_file_errors() {
        let module = QuadletModule;
        let manifest = manifest_with(
            r#"
[[quadlet]]
name = "app"
template = "does-not-exist.unit"
image = "docker.io/app@sha256:def"
"#,
        );
        let err = module
            .plan("fedora", &manifest, &Config::default())
            .unwrap_err();
        assert!(
            err.to_string().contains("does-not-exist.unit"),
            "got: {err}"
        );
    }

    #[test]
    fn refs_resolved_at_parse_flow_into_rendered_content() {
        let module = QuadletModule;
        let manifest = manifest_with(
            r#"
[variable]
registry = "docker.io"

[[quadlet]]
name = "app"
image = "@{variable.registry}/app@sha256:abc"
"#,
        );
        let plan = module
            .plan("fedora", &manifest, &Config::default())
            .unwrap();
        assert_eq!(plan.steps.len(), 1);
        assert!(
            write(&plan.steps[0])
                .content
                .contains("Image=docker.io/app@sha256:abc")
        );
    }

    #[test]
    fn unsupported_distro_errors() {
        let module = QuadletModule;
        let manifest =
            manifest_with("[[quadlet]]\nname = \"app\"\nimage = \"docker.io/app@sha256:a\"\n");
        assert!(
            module
                .plan("opensuse", &manifest, &Config::default())
                .is_err()
        );
    }

    #[test]
    fn rootful_mode_targets_system_dirs() {
        let module = QuadletModule;
        let manifest = manifest_with(
            r#"
[[quadlet]]
name = "traefik"
template = "app.unit"
image = "docker.io/traefik:v3.4@sha256:abc"
socket = ["8443/tcp"]
"#,
        );
        let config = Config {
            user_mode: false,
            ..Config::default()
        };
        let plan = module.plan("fedora", &manifest, &config).unwrap();

        assert_eq!(plan.steps.len(), 2);
        let socket = write(&plan.steps[0]);
        assert_eq!(socket.dest, "/etc/systemd/system/traefik.socket");
        let container = write(&plan.steps[1]);
        assert_eq!(container.dest, "/etc/containers/systemd/traefik.container");
        assert!(socket.content.contains("ListenStream=8443"));
    }

    #[test]
    fn user_mode_targets_user_dirs() {
        let module = QuadletModule;
        let manifest = manifest_with(
            r#"
[[quadlet]]
name = "app"
template = "app.unit"
image = "docker.io/app@sha256:def"
"#,
        );
        let plan = module
            .plan("fedora", &manifest, &Config::default())
            .unwrap();
        let home = std::env::var("HOME").unwrap();

        assert_eq!(plan.steps.len(), 1);
        assert_eq!(
            write(&plan.steps[0]).dest,
            format!("{home}/.config/containers/systemd/app.container")
        );
    }

    #[test]
    fn target_user_writes_root_owned_system_units() {
        let module = QuadletModule;
        let manifest = manifest_with(
            r#"
[[quadlet]]
name = "traefik"
template = "app.unit"
image = "docker.io/traefik:v3.4@sha256:abc"
socket = ["8443/tcp"]
"#,
        );
        let config = Config {
            target_user: Some("root".to_string()),
            ..Config::default()
        };
        let plan = module.plan("fedora", &manifest, &config).unwrap();

        assert_eq!(plan.steps.len(), 2);
        let socket = write(&plan.steps[0]);
        assert_eq!(socket.dest, "/etc/systemd/user/traefik.socket");
        assert_eq!(socket.owner, None);
        assert!(!socket.sudo);

        let container = write(&plan.steps[1]);
        assert_eq!(
            container.dest,
            "/etc/containers/systemd/users/0/traefik.container"
        );
        assert_eq!(container.owner, None);
    }

    #[test]
    fn manifest_target_user_wins_over_config_target_user() {
        let module = QuadletModule;
        let manifest = manifest_with(
            r#"
target_user = "root"

[[quadlet]]
name = "app"
image = "docker.io/app@sha256:def"
"#,
        );
        let config = Config {
            target_user: Some("daemon".to_string()),
            ..Config::default()
        };
        let plan = module.plan("fedora", &manifest, &config).unwrap();

        assert_eq!(
            write(&plan.steps[0]).dest,
            "/etc/containers/systemd/users/0/app.container"
        );
        assert_eq!(write(&plan.steps[0]).owner, None);
    }

    #[test]
    fn target_user_requires_rootless_mode() {
        let module = QuadletModule;
        let manifest =
            manifest_with("[[quadlet]]\nname = \"app\"\nimage = \"docker.io/app@sha256:def\"\n");
        let config = Config {
            user_mode: false,
            target_user: Some("root".to_string()),
            ..Config::default()
        };
        assert!(module.plan("fedora", &manifest, &config).is_err());
    }
}
