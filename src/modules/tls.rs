use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

use crate::config::Config;
use crate::manifest::{Manifest, TlsEntry, TlsKeyType, TlsKind};
use crate::plan::{Plan, PlanStep, Step};

use super::Module;

/// Root CA and leaf certificate generation (ADR-0026), before podman and
/// quadlet so the units can consume the certificates.
pub struct TlsModule;

impl Module for TlsModule {
    fn name(&self) -> &str {
        "tls"
    }

    fn plan(&self, distro_id: &str, manifest: &Manifest, config: &Config) -> Result<Plan> {
        let mut steps = Vec::new();
        for entry in &manifest.tls {
            steps.push(step(
                format!("Create TLS directory {}", entry.dir),
                vec![
                    "install".to_string(),
                    "-d".to_string(),
                    "-m".to_string(),
                    "0755".to_string(),
                    entry.dir.clone(),
                ],
                false,
                None,
            ));
            match entry.kind {
                TlsKind::Root => steps.extend(root_steps(entry, distro_id)?),
                TlsKind::Leaf => steps.extend(leaf_steps(entry)),
            }
            if !entry.restart.is_empty() {
                steps.extend(restart_steps(entry, config, manifest)?);
            }
        }
        Ok(Plan { steps })
    }
}

fn root_steps(entry: &TlsEntry, distro_id: &str) -> Result<Vec<PlanStep>> {
    let cert = cert_path(entry);
    let key = key_path(entry);
    let guard = vec![
        "test".to_string(),
        "-s".to_string(),
        cert.display().to_string(),
    ];

    let mut steps = vec![
        step(
            format!("Generate the root key for {}", entry.name),
            keygen(entry, &key),
            false,
            Some(guard.clone()),
        ),
        step(
            format!("Protect the root key for {}", entry.name),
            chmod(&key, "600"),
            false,
            None,
        ),
        changed(step(
            format!("Write the root certificate {}", entry.name),
            root_request(entry, &key, &cert),
            false,
            Some(guard),
        )),
        step(
            format!("Make the root certificate readable {}", entry.name),
            chmod(&cert, "644"),
            false,
            None,
        ),
    ];

    if entry.trust {
        let (anchor, update) = trust_command(distro_id, &entry.name)?;
        steps.push(step(
            format!(
                "Install the root certificate {} in the trust store",
                entry.name
            ),
            vec![
                "install".to_string(),
                "-m".to_string(),
                "0644".to_string(),
                cert.display().to_string(),
                anchor.display().to_string(),
            ],
            true,
            None,
        ));
        steps.push(step(
            format!("Refresh the system trust store for {}", entry.name),
            update,
            true,
            None,
        ));
    }
    Ok(steps)
}

fn leaf_steps(entry: &TlsEntry) -> Vec<PlanStep> {
    let cert = cert_path(entry);
    let key = key_path(entry);
    let csr = csr_path(entry);
    let ca = entry
        .ca
        .as_ref()
        .expect("a leaf always has a CA after validation");
    let ca_cert = Path::new(&entry.dir).join(format!("{ca}.crt"));
    let ca_key = Path::new(&entry.dir).join(format!("{ca}.key"));
    let guard = vec![
        "openssl".to_string(),
        "x509".to_string(),
        "-checkend".to_string(),
        (entry.renew_days * 86_400).to_string(),
        "-noout".to_string(),
        "-in".to_string(),
        cert.display().to_string(),
    ];

    let mut steps = vec![
        step(
            format!("Generate the leaf key for {}", entry.name),
            keygen(entry, &key),
            false,
            Some(guard.clone()),
        ),
        step(
            format!("Protect the leaf key for {}", entry.name),
            chmod(&key, "600"),
            false,
            None,
        ),
    ];
    if let Some(owner) = &entry.owner {
        steps.push(step(
            format!("Give the leaf key {} to {owner}", entry.name),
            vec![
                "chown".to_string(),
                "--".to_string(),
                owner.clone(),
                key.display().to_string(),
            ],
            false,
            None,
        ));
    }
    steps.extend([
        step(
            format!("Create the certificate request for {}", entry.name),
            leaf_request(entry, &key, &csr),
            false,
            Some(guard.clone()),
        ),
        changed(step(
            format!("Issue the leaf certificate {} from {ca}", entry.name),
            vec![
                "openssl".to_string(),
                "x509".to_string(),
                "-req".to_string(),
                "-in".to_string(),
                csr.display().to_string(),
                "-CA".to_string(),
                ca_cert.display().to_string(),
                "-CAkey".to_string(),
                ca_key.display().to_string(),
                "-CAcreateserial".to_string(),
                "-days".to_string(),
                entry.days.to_string(),
                "-sha256".to_string(),
                "-copy_extensions".to_string(),
                "copy".to_string(),
                "-out".to_string(),
                cert.display().to_string(),
            ],
            false,
            Some(guard),
        )),
        step(
            format!("Make the leaf certificate readable {}", entry.name),
            chmod(&cert, "644"),
            false,
            None,
        ),
    ]);
    steps
}

/// Mark a certificate write as a change, so `IfChanged`/`restart-if-changed`
/// can react to it.
fn changed(step: PlanStep) -> PlanStep {
    match step {
        PlanStep::Command(step) => PlanStep::Changed(step),
        other => other,
    }
}

/// Restart the consumer units only when this entry wrote a certificate. The
/// session is the target user's when the manifest targets one, the invoking
/// user's in rootless mode, and the system manager under sudo in rootful mode.
fn restart_steps(entry: &TlsEntry, config: &Config, manifest: &Manifest) -> Result<Vec<PlanStep>> {
    let target = config.target(manifest)?;
    let mut argv = match &target {
        Some(target) => target.runuser_prefix(),
        None => Vec::new(),
    };
    argv.push("systemctl".to_string());
    if target.is_some() || config.effective_user_mode(manifest) {
        argv.push("--user".to_string());
    }
    argv.push("restart".to_string());
    argv.extend(entry.restart.iter().cloned());
    let sudo = target.is_none() && !config.effective_user_mode(manifest);
    let restart = Step {
        description: format!(
            "Restart consumers after a certificate change for {}",
            entry.name
        ),
        command: argv.join(" "),
        argv,
        shell: false,
        creates: None,
        unless: None,
        sudo,
        allowed_exit_codes: Vec::new(),
    };
    Ok(vec![PlanStep::IfChanged(restart)])
}

/// The private-key generation command, RSA or EC P-256.
fn keygen(entry: &TlsEntry, key: &Path) -> Vec<String> {
    match entry.key_type {
        TlsKeyType::Rsa => vec![
            "openssl".to_string(),
            "genrsa".to_string(),
            "-out".to_string(),
            key.display().to_string(),
            entry.key_bits.to_string(),
        ],
        TlsKeyType::Ec => vec![
            "openssl".to_string(),
            "ecparam".to_string(),
            "-genkey".to_string(),
            "-name".to_string(),
            "prime256v1".to_string(),
            "-out".to_string(),
            key.display().to_string(),
        ],
    }
}

fn root_request(entry: &TlsEntry, key: &Path, cert: &Path) -> Vec<String> {
    let mut argv = vec![
        "openssl".to_string(),
        "req".to_string(),
        "-x509".to_string(),
        "-new".to_string(),
        "-key".to_string(),
        key.display().to_string(),
    ];
    if let Some(config) = &entry.config {
        argv.push("-config".to_string());
        argv.push(config.clone());
    } else {
        argv.push("-addext".to_string());
        argv.push("basicConstraints=critical,CA:TRUE".to_string());
        argv.push("-addext".to_string());
        argv.push("keyUsage=critical,keyCertSign,cRLSign".to_string());
    }
    argv.extend([
        "-sha256".to_string(),
        "-days".to_string(),
        entry.days.to_string(),
        "-subj".to_string(),
        format!("/CN={}", entry.common_name),
        "-out".to_string(),
        cert.display().to_string(),
    ]);
    argv
}

fn leaf_request(entry: &TlsEntry, key: &Path, csr: &Path) -> Vec<String> {
    let mut argv = vec![
        "openssl".to_string(),
        "req".to_string(),
        "-new".to_string(),
        "-key".to_string(),
        key.display().to_string(),
    ];
    if let Some(config) = &entry.config {
        argv.push("-config".to_string());
        argv.push(config.clone());
    }
    argv.extend([
        "-subj".to_string(),
        format!("/CN={}", entry.common_name),
        "-addext".to_string(),
        format!("subjectAltName={}", entry.san.join(",")),
        "-out".to_string(),
        csr.display().to_string(),
    ]);
    argv
}

fn trust_command(distro_id: &str, name: &str) -> Result<(PathBuf, Vec<String>)> {
    match distro_id {
        "fedora" | "rocky" => Ok((
            PathBuf::from(format!("/etc/pki/ca-trust/source/anchors/{name}.crt")),
            vec!["update-ca-trust".to_string()],
        )),
        "debian" | "ubuntu" => Ok((
            PathBuf::from(format!("/usr/local/share/ca-certificates/{name}.crt")),
            vec!["update-ca-certificates".to_string()],
        )),
        "arch" => Ok((
            PathBuf::from(format!(
                "/etc/ca-certificates/trust-source/anchors/{name}.crt"
            )),
            vec!["trust".to_string(), "extract-compat".to_string()],
        )),
        other => bail!("tls `{name}`: trust is not supported on `{other}`"),
    }
}

fn cert_path(entry: &TlsEntry) -> PathBuf {
    Path::new(&entry.dir).join(format!("{}.crt", entry.name))
}

fn key_path(entry: &TlsEntry) -> PathBuf {
    Path::new(&entry.dir).join(format!("{}.key", entry.name))
}

fn csr_path(entry: &TlsEntry) -> PathBuf {
    Path::new(&entry.dir).join(format!("{}.csr", entry.name))
}

fn chmod(path: &Path, mode: &str) -> Vec<String> {
    vec![
        "chmod".to_string(),
        mode.to_string(),
        path.display().to_string(),
    ]
}

fn step(
    description: String,
    argv: Vec<String>,
    sudo: bool,
    unless: Option<Vec<String>>,
) -> PlanStep {
    PlanStep::Command(Step {
        description,
        command: argv.join(" "),
        argv,
        shell: false,
        creates: None,
        unless,
        sudo,
        allowed_exit_codes: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::target::TargetUser;

    fn manifest_with(content: &str) -> Manifest {
        crate::manifest::parse(content).unwrap()
    }

    fn cmd(step: &PlanStep) -> &Step {
        step.as_command().expect("expected a command step")
    }

    fn plan(content: &str, distro: &str) -> Plan {
        TlsModule
            .plan(distro, &manifest_with(content), &Config::default())
            .unwrap()
    }

    const ROOT: &str = r#"
[[tls]]
kind = "root"
name = "atna-root"
dir = "/etc/atna/tls"
days = 3650
trust = true
"#;

    const LEAF: &str = r#"
[[tls]]
kind = "leaf"
name = "wildcard"
dir = "/etc/atna/tls"
ca = "atna-root"
common_name = "*.atnasuite.internal"
san = ["DNS:*.atnasuite.internal", "DNS:atnasuite.internal"]
days = 825
renew_days = 30
"#;

    #[test]
    fn an_empty_section_yields_no_step() {
        assert!(plan("", "fedora").is_empty());
    }

    #[test]
    fn a_root_is_generated_once_with_ca_extensions_and_trusted() {
        let plan = plan(ROOT, "fedora");
        assert_eq!(plan.steps.len(), 7);
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec!["install", "-d", "-m", "0755", "/etc/atna/tls"]
        );
        let key = cmd(&plan.steps[1]);
        assert_eq!(
            key.argv,
            vec![
                "openssl",
                "genrsa",
                "-out",
                "/etc/atna/tls/atna-root.key",
                "4096"
            ]
        );
        assert_eq!(
            key.unless.as_deref().unwrap(),
            ["test", "-s", "/etc/atna/tls/atna-root.crt"]
        );
        let request = cmd(&plan.steps[3]);
        assert!(
            request
                .argv
                .contains(&"basicConstraints=critical,CA:TRUE".to_string())
        );
        assert_eq!(request.argv.last().unwrap(), "/etc/atna/tls/atna-root.crt");
        let anchor = cmd(&plan.steps[5]);
        assert_eq!(
            anchor.argv,
            vec![
                "install",
                "-m",
                "0644",
                "/etc/atna/tls/atna-root.crt",
                "/etc/pki/ca-trust/source/anchors/atna-root.crt"
            ]
        );
        assert!(anchor.sudo);
        assert_eq!(cmd(&plan.steps[6]).argv, vec!["update-ca-trust"]);
        assert!(cmd(&plan.steps[6]).sudo);
    }

    #[test]
    fn a_leaf_is_guarded_by_its_expiry_and_copies_the_san() {
        let plan = plan(LEAF, "fedora");
        // No directory step: the leaf shares the root's directory, but the
        // module creates it for every entry.
        assert_eq!(plan.steps.len(), 6);
        let key = cmd(&plan.steps[1]);
        assert_eq!(
            key.unless.as_deref().unwrap(),
            [
                "openssl",
                "x509",
                "-checkend",
                "2592000",
                "-noout",
                "-in",
                "/etc/atna/tls/wildcard.crt"
            ]
        );
        let request = cmd(&plan.steps[3]);
        assert!(request.argv.contains(
            &"subjectAltName=DNS:*.atnasuite.internal,DNS:atnasuite.internal".to_string()
        ));
        let issue = cmd(&plan.steps[4]);
        assert!(issue.argv.contains(&"-copy_extensions".to_string()));
        assert_eq!(
            issue.argv[issue.argv.iter().position(|a| a == "-CA").unwrap() + 1],
            "/etc/atna/tls/atna-root.crt"
        );
    }

    #[test]
    fn a_leaf_key_can_be_owned_by_the_rootless_consumer() {
        let content = r#"
[[tls]]
kind = "leaf"
name = "web"
dir = "/etc/atna/tls"
ca = "atna-root"
san = ["DNS:web.atnasuite.internal"]
owner = "appmgr:appmgr"
"#;
        let plan = plan(content, "fedora");
        assert_eq!(
            cmd(&plan.steps[3]).argv,
            vec!["chown", "--", "appmgr:appmgr", "/etc/atna/tls/web.key"]
        );
        assert_eq!(
            cmd(&plan.steps[2]).argv,
            vec!["chmod", "600", "/etc/atna/tls/web.key"]
        );
    }

    #[test]
    fn a_leaf_restart_is_conditional() {
        let content = r#"
[[tls]]
kind = "leaf"
name = "web"
dir = "/home/e2e/tls"
ca = "atna-root"
san = ["DNS:web.atnasuite.internal"]
restart = ["traefik.service"]
"#;
        let plan = plan(content, "fedora");
        // dir, key, chmod, request, (changed) issue, chmod, restart
        assert!(plan.steps[4].as_changed().is_some());
        let restart = plan.steps[6]
            .as_if_changed()
            .expect("the restart is conditional");
        assert_eq!(
            restart.argv,
            vec!["systemctl", "--user", "restart", "traefik.service"]
        );
        assert!(!restart.sudo);
    }

    #[test]
    fn a_restart_runs_in_the_target_session() {
        let content = r#"
[[tls]]
kind = "leaf"
name = "web"
dir = "/home/appmgr/tls"
ca = "atna-root"
san = ["DNS:web.atnasuite.internal"]
restart = ["traefik.service"]
"#;
        let config = Config {
            resolved_target: Some(TargetUser {
                name: "appmgr".to_string(),
                uid: 4711,
                home: "/home/appmgr".into(),
            }),
            ..Config::default()
        };
        let plan = TlsModule
            .plan("fedora", &manifest_with(content), &config)
            .unwrap();
        let restart = plan.steps.last().unwrap().as_if_changed().unwrap();
        assert_eq!(&restart.argv[..5], ["runuser", "-u", "appmgr", "--", "env"]);
        assert!(restart.argv.ends_with(&[
            "systemctl".to_string(),
            "--user".to_string(),
            "restart".to_string(),
            "traefik.service".to_string()
        ]));
        assert!(!restart.sudo);
    }

    #[test]
    fn a_rootful_restart_uses_sudo() {
        let content = r#"
[[tls]]
kind = "leaf"
name = "web"
dir = "/etc/atna/tls"
ca = "atna-root"
san = ["DNS:web.atnasuite.internal"]
restart = ["traefik.service"]
"#;
        let config = Config {
            user_mode: false,
            ..Config::default()
        };
        let plan = TlsModule
            .plan("fedora", &manifest_with(content), &config)
            .unwrap();
        let restart = plan.steps.last().unwrap().as_if_changed().unwrap();
        assert_eq!(
            restart.argv,
            vec!["systemctl", "restart", "traefik.service"]
        );
        assert!(restart.sudo);
    }

    #[test]
    fn trust_is_distro_specific() {
        let debian = plan(ROOT, "debian");
        assert_eq!(
            cmd(&debian.steps[5]).argv.last().unwrap(),
            "/usr/local/share/ca-certificates/atna-root.crt"
        );
        assert_eq!(cmd(&debian.steps[6]).argv, vec!["update-ca-certificates"]);

        let arch = plan(ROOT, "arch");
        assert_eq!(
            cmd(&arch.steps[5]).argv.last().unwrap(),
            "/etc/ca-certificates/trust-source/anchors/atna-root.crt"
        );
        assert_eq!(cmd(&arch.steps[6]).argv, vec!["trust", "extract-compat"]);
    }

    #[test]
    fn an_ec_leaf_uses_p256() {
        let content = r#"
[[tls]]
kind = "leaf"
name = "ec"
dir = "/etc/atna/tls"
ca = "atna-root"
san = ["DNS:ec.atnasuite.internal"]
key_type = "ec"
"#;
        let plan = plan(content, "fedora");
        assert_eq!(
            cmd(&plan.steps[1]).argv,
            vec![
                "openssl",
                "ecparam",
                "-genkey",
                "-name",
                "prime256v1",
                "-out",
                "/etc/atna/tls/ec.key"
            ]
        );
    }

    #[test]
    fn trust_on_an_unsupported_distro_fails() {
        let error = TlsModule
            .plan("opensuse", &manifest_with(ROOT), &Config::default())
            .unwrap_err();
        assert!(error.to_string().contains("trust is not supported"));
    }
}
