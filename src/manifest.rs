use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;

use crate::template::VerbValue;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PackagesSpec {
    pub update: bool,
    pub upgrade: bool,
    pub install: Vec<String>,
    pub remove: Vec<String>,
    pub autoremove: bool,
    /// Repositories to enable before the package verbs.
    pub repos: Vec<RepoEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepoKind {
    Epel,
    Crb,
    Copr,
    Ppa,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoEntry {
    pub kind: RepoKind,
    /// COPR project (`owner/project`) or PPA (`ppa:owner/archive`).
    pub id: Option<String>,
}

/// One `[[download]]` entry. Fields are stored with `@{variable.*}` references
/// already resolved at parse time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadEntry {
    pub name: Option<String>,
    pub url: String,
    pub dest: String,
    pub headers: Vec<String>,
    pub config_file: Option<String>,
    pub retries: u32,
    pub retry_delay: u64,
    pub sha256: Option<String>,
    pub sha512: Option<String>,
}

impl DownloadEntry {
    /// Optional curl flags: retries, headers and a config file. The result is
    /// inserted into the template command and tokenized there.
    fn curl_args(&self) -> String {
        let mut args = Vec::new();
        if self.retries > 0 {
            args.push(format!(
                "--retry {} --retry-delay {} --retry-connrefused",
                self.retries, self.retry_delay
            ));
        }
        for header in &self.headers {
            args.push(format!("-H {}", quote_command_value(header)));
        }
        if let Some(config) = &self.config_file {
            args.push(format!("--config {}", quote_command_value(config)));
        }
        args.join(" ")
    }
}

fn quote_command_value(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

/// One `[[extract]]` entry. `source` and `dest` are stored with all
/// `@{...}` references resolved at parse time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractEntry {
    pub source: String,
    pub dest: String,
    /// Explicit format override (e.g. "tar.gz", "zip"). When `None`, the
    /// format is auto-detected from the `source` extension.
    pub format: Option<String>,
}

/// One `[[file]]` entry. `source`, `dest` and `content` are stored with all
/// `@{...}` references resolved at parse time. `mkdir` entries have no
/// `source`; content entries have no `source` either.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    pub source: Option<String>,
    pub dest: String,
    /// Inline file content, mutually exclusive with `source` and only valid
    /// with the default `copy` op; rendered as a `write` step.
    pub content: Option<String>,
    /// Managed block name; `content` is the block body. Mutually exclusive with
    /// `source` and rendered as a `block` step.
    pub managed_block: Option<String>,
    pub op: FileOp,
    pub mode: Option<String>,
    pub owner: Option<String>,
    /// Apply mode/owner recursively (`chmod -R` / `chown -Rh`).
    pub recursive: bool,
}

/// Filesystem operation of a `[[file]]` entry, mapped to a contract verb.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileOp {
    #[default]
    Copy,
    Move,
    Symlink,
    Mkdir,
    /// Remove a file or symlink (`rm -f`).
    Remove,
    /// Remove a directory recursively (`rm -rf`).
    #[serde(rename = "remove-dir")]
    RemoveDir,
}

impl FileOp {
    /// The contract verb name used for this operation.
    pub fn verb(&self) -> &'static str {
        match self {
            FileOp::Copy => "copy",
            FileOp::Move => "move",
            FileOp::Symlink => "symlink",
            FileOp::Mkdir => "mkdir",
            FileOp::Remove => "remove",
            FileOp::RemoveDir => "remove-dir",
        }
    }
}

/// Whether a `[[quadlet]]` entry is deployed or removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuadletState {
    #[default]
    Present,
    Absent,
}

/// Whether a `[[restic]]` entry is applied or removes its timer units.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ResticState {
    #[default]
    Present,
    Absent,
}

/// One `[[restic]]` entry (ADR-0027): a repository, a password file, backup
/// paths and an optional retention/timer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResticEntry {
    pub name: String,
    pub state: ResticState,
    pub repository: String,
    pub password_file: String,
    pub paths: Vec<String>,
    pub exclude: Vec<String>,
    pub keep_daily: Option<u32>,
    pub keep_weekly: Option<u32>,
    pub keep_monthly: Option<u32>,
    pub check: bool,
    /// systemd `OnCalendar` value; no timer when absent.
    pub schedule: Option<String>,
}

/// One `[[tls]]` entry (ADR-0026): a root CA or a leaf certificate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlsKind {
    Root,
    Leaf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlsKeyType {
    Rsa,
    Ec,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TlsEntry {
    pub kind: TlsKind,
    pub name: String,
    pub dir: String,
    pub common_name: String,
    /// Subject alternative names, e.g. `DNS:*.example.test`; leaf only.
    pub san: Vec<String>,
    /// The CA name for a leaf; `None` for a root.
    pub ca: Option<String>,
    pub days: u64,
    /// Renew the leaf when it expires within this many days; leaf only.
    pub renew_days: u64,
    pub key_type: TlsKeyType,
    pub key_bits: u32,
    /// Optional OpenSSL configuration file for advanced extensions.
    pub config: Option<String>,
    /// Install the root in the system trust store; root only.
    pub trust: bool,
    /// Owner of the private leaf key, e.g. `appmgr:appmgr`; root only rejects
    /// it. The key stays 0600, so a rootless consumer can read it.
    pub owner: Option<String>,
    /// Units to restart when this entry's certificate was written this apply.
    pub restart: Vec<String>,
}

/// Podman storage and registry operations (ADR-0021): networks, secrets,
/// logins, builds and digest-pinned pulls.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PodmanSpec {
    pub networks: Vec<PodmanNetwork>,
    pub secrets: Vec<PodmanSecret>,
    pub logins: Vec<PodmanLogin>,
    pub builds: Vec<PodmanBuild>,
    pub pulls: Vec<PodmanPull>,
}

impl PodmanSpec {
    /// Whether the section declares no operation at all.
    pub fn is_empty(&self) -> bool {
        self.networks.is_empty()
            && self.secrets.is_empty()
            && self.logins.is_empty()
            && self.builds.is_empty()
            && self.pulls.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PodmanNetwork {
    pub name: String,
    pub subnet: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PodmanSecret {
    pub name: String,
    /// File read by the engine (root during apply) and piped to
    /// `podman secret create`; its content never enters argv or the plan.
    pub file: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PodmanLogin {
    pub registry: String,
    pub username: String,
    /// File read by the engine and piped with `--password-stdin`.
    pub password_file: String,
    /// Optional CA bundle installed in the registry's certs.d directory.
    pub ca_cert: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PodmanBuild {
    pub context: String,
    pub containerfile: String,
    pub tag: String,
    /// Rebuild even when the tag already exists.
    pub force: bool,
    /// Optional expected image ID, compared after the build.
    pub digest: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PodmanPull {
    pub image: String,
    /// The `sha256:` digest parsed from `image`, verified after the pull.
    pub digest: String,
}

/// One `[[git]]` entry (ADR-0019): a repository checked out at `dest`, at
/// `reference` when present or at the remote default branch otherwise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitEntry {
    pub repo: String,
    pub dest: String,
    /// The `ref` field: a branch, tag or commit; detached when set.
    pub reference: Option<String>,
    pub sudo: bool,
}

/// One `[[command]]` entry (ADR-0018): an explicit argv run by the command
/// module, with the ADR-0014 guards and an optional `sudo`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandEntry {
    pub description: String,
    pub argv: Vec<String>,
    pub sudo: bool,
    pub creates: Option<String>,
    pub unless: Option<Vec<String>>,
}

/// One `[[probe]]` verification (ADR-0017, ADR-0023). String fields are
/// resolved at parse time; an entry that fails at apply stops the run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeEntry {
    pub kind: ProbeEntryKind,
    /// Retries after the first attempt.
    pub retries: u32,
    /// Seconds between attempts.
    pub delay: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeEntryKind {
    Systemd {
        unit: String,
        enabled: bool,
    },
    Tcp {
        host: String,
        port: u16,
        timeout: u64,
    },
    Http {
        url: String,
        timeout: u64,
        cacert: Option<String>,
    },
    Dns {
        name: String,
    },
    FirewallPort {
        port: String,
        zone: Option<String>,
    },
    FirewallService {
        service: String,
        zone: Option<String>,
    },
    Container {
        name: String,
    },
    Tls {
        host: String,
        port: u16,
        servername: String,
        cacert: Option<String>,
        timeout: u64,
        min_days: u64,
    },
}

/// Healthcheck fields rendered into a quadlet `[Container]` section.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct QuadletHealthcheck {
    pub cmd: String,
    pub interval: Option<String>,
    pub retries: Option<u32>,
    pub timeout: Option<String>,
    pub start_period: Option<String>,
}

/// One `[[quadlet]]` entry: a containerized service deployed as quadlet unit
/// files rendered from `template` (default `<name>.unit`). String fields are
/// stored with all `@{...}` references resolved at parse time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuadletEntry {
    pub name: String,
    pub template: String,
    pub image: String,
    /// `Present` (default) deploys the units; `Absent` leaves the removal to
    /// the cleanup module, after systemd stops the unit.
    pub state: QuadletState,
    /// Socket-activation listeners, e.g. `"8080"`, `"8443/tcp"`, `"8443/udp"`.
    pub socket: Vec<String>,
    /// Host:container port publications, e.g. `"8080:8080"`.
    pub publish: Vec<String>,
    pub volume: Vec<String>,
    pub env_file: Vec<String>,
    /// Passed through as `Network=` lines (a podman network name or
    /// `container:<name>`).
    pub network: Vec<String>,
    /// `name` or `name:ENV`; rendered as `Secret=` (with `type=env,target=ENV`
    /// in the second form).
    pub secret: Vec<String>,
    /// `KEY=VALUE`, rendered as `Environment=` lines.
    pub environment: Vec<String>,
    /// Rendered as a single `Exec=` line.
    pub exec: Option<String>,
    /// `registry` or `local`, rendered as `AutoUpdate=`.
    pub auto_update: Option<String>,
    /// Rendered as `WorkingDir=`.
    pub working_dir: Option<String>,
    pub healthcheck: Option<QuadletHealthcheck>,
}

/// Target directories of the quadlet module, per mode (ADR-0006): rootless
/// writes the units under the user's home, rootful under `/etc`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuadletDirs {
    pub home: String,
    /// systemd unit dir: `{home}/.config/systemd/user` or `/etc/systemd/system`.
    pub systemd_dir: String,
    /// quadlet dir: `{home}/.config/containers/systemd` or `/etc/containers/systemd`.
    pub quadlet_dir: String,
}

impl QuadletDirs {
    /// Rootless mode (`user_mode = true`).
    pub fn user(home: &str) -> Self {
        QuadletDirs {
            home: home.to_string(),
            systemd_dir: format!("{home}/.config/systemd/user"),
            quadlet_dir: format!("{home}/.config/containers/systemd"),
        }
    }

    /// Target mode (ADR-0012): units are root-owned and read by the target's
    /// rootless manager. Quadlet reads `/etc/containers/systemd/users/<uid>/`
    /// for that account, and the user managers read `/etc/systemd/user/`.
    /// Nothing is written into the account's home, so no unprivileged user can
    /// make root follow a symlink.
    pub fn target(home: &str, uid: u32) -> Self {
        QuadletDirs {
            home: home.to_string(),
            systemd_dir: "/etc/systemd/user".to_string(),
            quadlet_dir: format!("/etc/containers/systemd/users/{uid}"),
        }
    }

    /// Rootful mode (`user_mode = false`): system dirs; `home` stays the
    /// invoking user's home for templates that reference it (e.g. volumes).
    pub fn system(home: &str) -> Self {
        QuadletDirs {
            home: home.to_string(),
            systemd_dir: "/etc/systemd/system".to_string(),
            quadlet_dir: "/etc/containers/systemd".to_string(),
        }
    }
}

impl QuadletEntry {
    /// The template item for this entry: the `@{placeholders}` available to the
    /// `.unit` template, with list fields pre-rendered as text blocks so the
    /// template stays loop-free. `dirs` carries the target directories of the
    /// current mode (`systemd_dir`, `quadlet_dir`, `home`).
    pub fn item(&self, dirs: &QuadletDirs) -> BTreeMap<String, String> {
        let mut item = BTreeMap::new();
        item.insert("name".to_string(), self.name.clone());
        item.insert("home".to_string(), dirs.home.clone());
        item.insert("systemd_dir".to_string(), dirs.systemd_dir.clone());
        item.insert("quadlet_dir".to_string(), dirs.quadlet_dir.clone());
        item.insert("image".to_string(), self.image.clone());
        item.insert("container_name".to_string(), self.name.clone());
        item.insert(
            "listen_lines".to_string(),
            render_listen_lines(&self.socket),
        );
        item.insert(
            "publish_lines".to_string(),
            self.publish
                .iter()
                .map(|p| format!("PublishPort={p}"))
                .collect::<Vec<_>>()
                .join("\n"),
        );
        item.insert(
            "volume_lines".to_string(),
            self.volume
                .iter()
                .map(|v| format!("Volume={v}"))
                .collect::<Vec<_>>()
                .join("\n"),
        );
        item.insert(
            "env_file_lines".to_string(),
            self.env_file
                .iter()
                .map(|e| format!("EnvironmentFile={e}"))
                .collect::<Vec<_>>()
                .join("\n"),
        );
        item.insert(
            "network_lines".to_string(),
            self.network
                .iter()
                .map(|network| format!("Network={network}"))
                .collect::<Vec<_>>()
                .join("\n"),
        );
        item.insert(
            "secret_lines".to_string(),
            self.secret
                .iter()
                .map(|secret| match secret.split_once(':') {
                    Some((name, env)) => format!("Secret={name},type=env,target={env}"),
                    None => format!("Secret={secret}"),
                })
                .collect::<Vec<_>>()
                .join("\n"),
        );
        item.insert(
            "environment_lines".to_string(),
            self.environment
                .iter()
                .map(|environment| format!("Environment={environment}"))
                .collect::<Vec<_>>()
                .join("\n"),
        );
        item.insert(
            "exec_line".to_string(),
            self.exec
                .as_ref()
                .map(|exec| format!("Exec={exec}"))
                .unwrap_or_default(),
        );
        item.insert(
            "auto_update_line".to_string(),
            self.auto_update
                .as_ref()
                .map(|auto_update| format!("AutoUpdate={auto_update}"))
                .unwrap_or_default(),
        );
        item.insert(
            "working_dir_line".to_string(),
            self.working_dir
                .as_ref()
                .map(|working_dir| format!("WorkingDir={working_dir}"))
                .unwrap_or_default(),
        );
        item.insert(
            "healthcheck_lines".to_string(),
            render_healthcheck(self.healthcheck.as_ref()),
        );
        item
    }
}

/// Render the optional healthcheck fields as `[Container]` lines.
fn render_healthcheck(healthcheck: Option<&QuadletHealthcheck>) -> String {
    let Some(healthcheck) = healthcheck else {
        return String::new();
    };
    let mut lines = vec![format!("HealthCmd={}", healthcheck.cmd)];
    if let Some(interval) = &healthcheck.interval {
        lines.push(format!("HealthInterval={interval}"));
    }
    if let Some(retries) = healthcheck.retries {
        lines.push(format!("HealthRetries={retries}"));
    }
    if let Some(timeout) = &healthcheck.timeout {
        lines.push(format!("HealthTimeout={timeout}"));
    }
    if let Some(start_period) = &healthcheck.start_period {
        lines.push(format!("HealthStartPeriod={start_period}"));
    }
    lines.join("\n")
}

/// Render socket entries as `[Socket]` lines: `8080` and `8443/tcp` become
/// `ListenStream=…`, `8443/udp` becomes `ListenDatagram=…`.
fn render_listen_lines(socket: &[String]) -> String {
    socket
        .iter()
        .map(|s| {
            if s.ends_with("/udp") {
                format!("ListenDatagram={}", s.trim_end_matches("/udp"))
            } else {
                format!("ListenStream={}", s.trim_end_matches("/tcp"))
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Validate a raw quadlet entry: unit name charset, digest-pinned image,
/// socket entries as `port[/tcp|/udp]`, and the per-entry container fields.
fn validate_quadlet(entry: &QuadletEntry) -> Result<()> {
    let name = &entry.name;
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        bail!("invalid quadlet unit name: `{name}` (expected [a-zA-Z0-9_.-]+)");
    }
    if entry.state == QuadletState::Absent {
        return Ok(());
    }
    if !entry.image.contains("@sha256:") {
        bail!(
            "quadlet `{name}`: image must be pinned by digest (`{}` -> `<image>@sha256:<digest>`)",
            entry.image
        );
    }
    for s in &entry.socket {
        let (port, proto) = match s.split_once('/') {
            Some((p, pr)) => (p, Some(pr)),
            None => (s.as_str(), None),
        };
        let port_ok = port.parse::<u32>().is_ok_and(|p| (1..=65535).contains(&p));
        if !port_ok {
            bail!("quadlet `{name}`: invalid socket port in `{s}`");
        }
        if let Some(pr) = proto
            && !matches!(pr, "tcp" | "udp")
        {
            bail!("quadlet `{name}`: invalid socket protocol in `{s}` (expected tcp|udp)");
        }
    }
    for network in &entry.network {
        if network.trim().is_empty() {
            bail!("quadlet `{name}`: `network` entries must not be empty");
        }
    }
    for secret in &entry.secret {
        let (secret_name, env) = match secret.split_once(':') {
            Some((secret_name, env)) => (secret_name, Some(env)),
            None => (secret.as_str(), None),
        };
        if secret_name.trim().is_empty() || env.is_some_and(|env| env.trim().is_empty()) {
            bail!("quadlet `{name}`: invalid secret `{secret}` (expected `name` or `name:ENV`)");
        }
    }
    for environment in &entry.environment {
        let valid = environment
            .split_once('=')
            .is_some_and(|(key, _)| !key.trim().is_empty());
        if !valid {
            bail!("quadlet `{name}`: invalid environment `{environment}` (expected KEY=VALUE)");
        }
    }
    if let Some(exec) = &entry.exec
        && exec.trim().is_empty()
    {
        bail!("quadlet `{name}`: `exec` must not be empty");
    }
    if let Some(auto_update) = &entry.auto_update
        && !matches!(auto_update.as_str(), "registry" | "local")
    {
        bail!(
            "quadlet `{name}`: invalid `auto_update` `{auto_update}` (expected registry or local)"
        );
    }
    if let Some(working_dir) = &entry.working_dir
        && working_dir.trim().is_empty()
    {
        bail!("quadlet `{name}`: `working_dir` must not be empty");
    }
    if let Some(healthcheck) = &entry.healthcheck {
        if healthcheck.cmd.trim().is_empty() {
            bail!("quadlet `{name}`: healthcheck `cmd` must not be empty");
        }
        for (label, value) in [
            ("interval", &healthcheck.interval),
            ("timeout", &healthcheck.timeout),
            ("start_period", &healthcheck.start_period),
        ] {
            if let Some(value) = value
                && value.trim().is_empty()
            {
                bail!("quadlet `{name}`: healthcheck `{label}` must not be empty");
            }
        }
        if healthcheck.retries == Some(0) {
            bail!("quadlet `{name}`: healthcheck `retries` must be greater than 0");
        }
    }
    Ok(())
}

/// Parse the `state` of a `[[quadlet]]` entry: `present` (default) or `absent`.
fn parse_quadlet_state(name: &str, raw: Option<&str>) -> Result<QuadletState> {
    match raw {
        None | Some("present") => Ok(QuadletState::Present),
        Some("absent") => Ok(QuadletState::Absent),
        Some(other) => {
            bail!("quadlet `{name}`: unknown state `{other}` (expected present or absent)")
        }
    }
}

/// Validate the item fields whose meaning the module knows, whatever the verb
/// name (ADR-0010): `port` and `to_port` are ports in `1..=65535`, `proto` is
/// `tcp` or `udp`. A field the item does not carry is not an error.
fn validate_item_fields(verb: &str, item: &BTreeMap<String, String>) -> Result<()> {
    for key in ["port", "to_port"] {
        let Some(value) = item.get(key) else {
            continue;
        };
        let port_ok = matches!(value.parse::<u16>(), Ok(port) if port != 0);
        if !port_ok {
            bail!("`{verb}` item field `{key}` must be a port in 1..=65535, got `{value}`");
        }
    }
    if let Some(proto) = item.get("proto")
        && !matches!(proto.as_str(), "tcp" | "udp")
    {
        bail!("`{verb}` item field `proto` must be tcp or udp, got `{proto}`");
    }
    if let Some(zone) = item.get("zone")
        && zone.trim().is_empty()
    {
        bail!("`{verb}` item field `zone` must not be empty");
    }
    Ok(())
}

/// Archive format detected for an extract entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveFormat {
    Tar,
    Zip,
    SevenZ,
}

impl ArchiveFormat {
    /// The contract verb name used for this format.
    pub fn verb(&self) -> &'static str {
        match self {
            ArchiveFormat::Tar => "tar",
            ArchiveFormat::Zip => "zip",
            ArchiveFormat::SevenZ => "sevenz",
        }
    }
}

impl ExtractEntry {
    /// Resolve the archive format: explicit `format` field first, then
    /// auto-detection from the `source` extension.
    pub fn detect_format(&self) -> Result<ArchiveFormat> {
        if let Some(fmt) = &self.format {
            return match fmt.as_str() {
                "tar" | "tar.gz" | "tgz" | "tar.xz" | "txz" | "tar.bz2" | "tbz2" => {
                    Ok(ArchiveFormat::Tar)
                }
                "zip" => Ok(ArchiveFormat::Zip),
                "7z" | "sevenz" => Ok(ArchiveFormat::SevenZ),
                other => bail!("unsupported extract format: {other}"),
            };
        }
        let lower = self.source.to_lowercase();
        if lower.ends_with(".zip") {
            Ok(ArchiveFormat::Zip)
        } else if lower.ends_with(".7z") {
            Ok(ArchiveFormat::SevenZ)
        } else if lower.ends_with(".tar")
            || lower.ends_with(".tar.gz")
            || lower.ends_with(".tgz")
            || lower.ends_with(".tar.xz")
            || lower.ends_with(".txz")
            || lower.ends_with(".tar.bz2")
            || lower.ends_with(".tbz2")
        {
            Ok(ArchiveFormat::Tar)
        } else {
            bail!("cannot detect archive format of: {}", self.source)
        }
    }
}

/// The manifest's target choice (ADR-0015).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetSetting {
    /// `target_user = false`: ignore the config default for this manifest.
    Off,
    /// `target_user = "<name>"`: target this account.
    User(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Manifest {
    /// Target choice for quadlet/systemd in this manifest (ADR-0012,
    /// ADR-0015): absent falls back to the config default, `Off` ignores it,
    /// `User` targets the account.
    pub target_user: Option<TargetSetting>,
    /// Rootless/rootful override for this manifest (ADR-0015); absent falls
    /// back to the config default.
    pub user_mode: Option<bool>,
    pub packages: PackagesSpec,
    /// Per-distribution overrides, keyed by distro id (e.g. "arch").
    pub per_distro: BTreeMap<String, PackagesSpec>,
    /// User-defined variables from the `[variable]` table, referenced as
    /// `@{variable.<key>}` in string fields of other sections.
    pub variables: BTreeMap<String, String>,
    /// Download entries from `[[download]]` tables.
    pub downloads: Vec<DownloadEntry>,
    /// Extract entries from `[[extract]]` tables.
    pub extracts: Vec<ExtractEntry>,
    /// Git entries from `[[git]]` tables (ADR-0019), resolved at parse time.
    pub git: Vec<GitEntry>,
    /// TLS entries from `[[tls]]` tables (ADR-0026).
    pub tls: Vec<TlsEntry>,
    /// Restic entries from `[[restic]]` tables (ADR-0027).
    pub restic: Vec<ResticEntry>,
    /// Podman operations from the `[podman]` section (ADR-0021).
    pub podman: PodmanSpec,
    /// File entries from `[[file]]` tables.
    pub files: Vec<FileEntry>,
    /// Quadlet entries from `[[quadlet]]` tables.
    pub quadlets: Vec<QuadletEntry>,
    /// Probe entries from `[[probe]]` tables (ADR-0017), resolved at parse time.
    pub probes: Vec<ProbeEntry>,
    /// Command entries from `[[command]]` tables (ADR-0018), resolved at parse
    /// time.
    pub commands: Vec<CommandEntry>,
    /// The `[systemd]` section: a generic verb map keyed by verb name
    /// (ADR-0009). Values are stored with `@{...}` references resolved at
    /// parse time; the verb names are validated against the module contract
    /// at plan time (`TemplateSet::validate_values`).
    pub systemd: BTreeMap<String, VerbValue>,
    /// The `[firewalld]` section: a generic verb map keyed by verb name
    /// (ADR-0010), with the same shapes as `[systemd]` plus the array-of-tables
    /// form used by `[[firewalld.forward]]`. The verb names are validated
    /// against the module contract at plan time.
    pub firewalld: BTreeMap<String, VerbValue>,
    /// The `[users]` section: a generic verb map keyed by verb name
    /// (ADR-0011), with the same three value shapes. The verb names are
    /// validated against the module contract at plan time.
    pub users: BTreeMap<String, VerbValue>,
    /// Cross-references resolved at parse time, e.g. `download.rustup.dest`
    /// or `download[0].dest`, referenced as `@{download.<name>.dest}`.
    pub refs: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
enum RawTargetSetting {
    Off(bool),
    User(String),
}

#[derive(Debug, Clone, Default, Deserialize)]
struct RawManifest {
    #[serde(default)]
    target_user: Option<RawTargetSetting>,
    #[serde(default)]
    user_mode: Option<bool>,
    #[serde(default)]
    packages: RawPackages,
    #[serde(default)]
    variable: BTreeMap<String, String>,
    #[serde(default)]
    download: Vec<RawDownload>,
    #[serde(default)]
    extract: Vec<RawExtract>,
    #[serde(default)]
    git: Vec<RawGit>,
    #[serde(default)]
    tls: Vec<RawTls>,
    #[serde(default)]
    restic: Vec<RawRestic>,
    #[serde(default)]
    podman: RawPodman,
    #[serde(default)]
    file: Vec<RawFile>,
    #[serde(default)]
    quadlet: Vec<RawQuadlet>,
    #[serde(default)]
    probe: Vec<RawProbe>,
    #[serde(default)]
    command: Vec<RawCommand>,
    #[serde(default)]
    systemd: BTreeMap<String, RawVerbValue>,
    #[serde(default)]
    firewalld: BTreeMap<String, RawVerbValue>,
    #[serde(default)]
    users: BTreeMap<String, RawVerbValue>,
}

#[derive(Debug, Clone, Deserialize)]
struct RawDownload {
    name: Option<String>,
    url: String,
    dest: String,
    #[serde(default)]
    headers: Vec<String>,
    config_file: Option<String>,
    #[serde(default)]
    retries: u32,
    #[serde(default = "default_retry_delay")]
    retry_delay: u64,
    sha256: Option<String>,
    sha512: Option<String>,
}

fn default_retry_delay() -> u64 {
    2
}

#[derive(Debug, Clone, Deserialize)]
struct RawExtract {
    source: String,
    dest: String,
    format: Option<String>,
}

/// One `[[git]]` entry (ADR-0019): `ref` is a branch, tag or commit.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawGit {
    repo: String,
    dest: String,
    #[serde(rename = "ref")]
    reference: Option<String>,
    #[serde(default)]
    sudo: bool,
}

/// The `[podman]` section (ADR-0021): nested arrays of tables.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPodman {
    #[serde(default)]
    network: Vec<RawPodmanNetwork>,
    #[serde(default)]
    secret: Vec<RawPodmanSecret>,
    #[serde(default)]
    login: Vec<RawPodmanLogin>,
    #[serde(default)]
    build: Vec<RawPodmanBuild>,
    #[serde(default)]
    pull: Vec<RawPodmanPull>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPodmanNetwork {
    name: String,
    subnet: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPodmanSecret {
    name: String,
    file: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPodmanLogin {
    registry: String,
    username: String,
    password_file: String,
    cacert: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPodmanBuild {
    context: String,
    containerfile: Option<String>,
    tag: String,
    #[serde(default)]
    force: bool,
    digest: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPodmanPull {
    image: String,
}

#[derive(Debug, Clone, Deserialize)]
struct RawFile {
    source: Option<String>,
    dest: String,
    content: Option<String>,
    managed_block: Option<String>,
    #[serde(default)]
    op: FileOp,
    mode: Option<String>,
    owner: Option<String>,
    #[serde(default)]
    recursive: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct RawQuadlet {
    name: String,
    template: Option<String>,
    image: Option<String>,
    state: Option<String>,
    #[serde(default)]
    socket: Vec<String>,
    #[serde(default)]
    publish: Vec<String>,
    #[serde(default)]
    volume: Vec<String>,
    #[serde(default)]
    env_file: Vec<String>,
    #[serde(default)]
    network: Vec<String>,
    #[serde(default)]
    secret: Vec<String>,
    #[serde(default)]
    environment: Vec<String>,
    exec: Option<String>,
    auto_update: Option<String>,
    working_dir: Option<String>,
    healthcheck: Option<RawHealthcheck>,
}

/// The `healthcheck` sub-table of a `[[quadlet]]` entry.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawHealthcheck {
    cmd: String,
    interval: Option<String>,
    retries: Option<u32>,
    timeout: Option<String>,
    start_period: Option<String>,
}

/// One `[[probe]]` entry, tagged by `kind` (ADR-0017), with the retry fields
/// shared by every kind (ADR-0023).
#[derive(Debug, Clone, Deserialize)]
struct RawProbe {
    #[serde(flatten)]
    kind: RawProbeKind,
    #[serde(default = "default_probe_retries")]
    retries: u32,
    #[serde(default = "default_probe_delay")]
    delay: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum RawProbeKind {
    Systemd {
        unit: String,
        #[serde(default)]
        enabled: bool,
    },
    Tcp {
        host: String,
        port: u16,
        #[serde(default = "default_probe_timeout")]
        timeout: u64,
    },
    Http {
        url: String,
        #[serde(default = "default_probe_timeout")]
        timeout: u64,
        cacert: Option<String>,
    },
    Dns {
        name: String,
    },
    Firewall {
        port: Option<String>,
        service: Option<String>,
        zone: Option<String>,
    },
    Container {
        name: String,
    },
    Tls {
        host: String,
        port: u16,
        servername: Option<String>,
        cacert: Option<String>,
        #[serde(default = "default_probe_timeout")]
        timeout: u64,
        #[serde(default = "default_probe_min_days")]
        min_days: u64,
    },
}

fn default_probe_timeout() -> u64 {
    5
}

fn default_probe_retries() -> u32 {
    5
}

fn default_probe_delay() -> u64 {
    1
}

fn default_probe_min_days() -> u64 {
    30
}

/// One `[[command]]` entry (ADR-0018): an explicit argv, never a shell string.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCommand {
    description: String,
    argv: Vec<String>,
    #[serde(default)]
    sudo: bool,
    creates: Option<String>,
    unless: Option<Vec<String>>,
}

/// One `[[restic]]` entry (ADR-0027).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRestic {
    name: String,
    state: Option<String>,
    repository: Option<String>,
    password_file: Option<String>,
    #[serde(default)]
    paths: Vec<String>,
    #[serde(default)]
    exclude: Vec<String>,
    keep_daily: Option<u32>,
    keep_weekly: Option<u32>,
    keep_monthly: Option<u32>,
    #[serde(default)]
    check: bool,
    schedule: Option<String>,
}

/// One `[[tls]]` entry (ADR-0026).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTls {
    kind: String,
    name: String,
    dir: String,
    common_name: Option<String>,
    #[serde(default)]
    san: Vec<String>,
    ca: Option<String>,
    days: Option<u64>,
    renew_days: Option<u64>,
    key_type: Option<String>,
    key_bits: Option<u32>,
    config: Option<String>,
    #[serde(default)]
    trust: bool,
    owner: Option<String>,
    #[serde(default)]
    restart: Vec<String>,
}

/// One raw value of a generic verb section (ADR-0009, ADR-0010): a boolean is
/// a flag verb, an array of strings a list verb, an array of tables an item
/// verb (`[[firewalld.forward]]` -> `forward`). Any other TOML type (integer,
/// bare string, sub-table) fails to deserialize, so it is a parse error.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
enum RawVerbValue {
    Flag(bool),
    List(Vec<String>),
    Tables(Vec<BTreeMap<String, toml::Value>>),
}

#[derive(Debug, Clone, Default, Deserialize)]
struct RawPackages {
    #[serde(default)]
    update: Option<bool>,
    #[serde(default)]
    upgrade: Option<bool>,
    #[serde(default)]
    install: Option<Vec<String>>,
    #[serde(default)]
    remove: Option<Vec<String>>,
    #[serde(default)]
    autoremove: Option<bool>,
    #[serde(default)]
    repo: Vec<RawRepo>,
    #[serde(default)]
    distro: BTreeMap<String, RawPackages>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRepo {
    kind: String,
    id: Option<String>,
}

impl RawPackages {
    fn overlay(&self, base: &PackagesSpec) -> Result<PackagesSpec> {
        Ok(PackagesSpec {
            update: self.update.unwrap_or(base.update),
            upgrade: self.upgrade.unwrap_or(base.upgrade),
            install: self.install.clone().unwrap_or_else(|| base.install.clone()),
            remove: self.remove.clone().unwrap_or_else(|| base.remove.clone()),
            autoremove: self.autoremove.unwrap_or(base.autoremove),
            repos: if self.repo.is_empty() {
                base.repos.clone()
            } else {
                parse_repos(&self.repo)?
            },
        })
    }
}

fn parse_repos(raw: &[RawRepo]) -> Result<Vec<RepoEntry>> {
    raw.iter()
        .map(|repo| {
            let kind = match repo.kind.as_str() {
                "epel" => RepoKind::Epel,
                "crb" => RepoKind::Crb,
                "copr" => RepoKind::Copr,
                "ppa" => RepoKind::Ppa,
                other => {
                    bail!("unknown repository kind `{other}` (expected epel, crb, copr or ppa)")
                }
            };
            let id = repo.id.clone();
            match kind {
                RepoKind::Epel | RepoKind::Crb => {
                    if id.is_some() {
                        bail!("repository `{}` does not take an `id`", repo.kind);
                    }
                }
                RepoKind::Copr | RepoKind::Ppa => {
                    let Some(id) = &id else {
                        bail!("repository `{}` requires an `id`", repo.kind);
                    };
                    if id.trim().is_empty()
                        || id.chars().any(|c| c.is_whitespace() || c.is_control())
                    {
                        bail!("repository `{}`: invalid `id` `{id}`", repo.kind);
                    }
                }
            }
            Ok(RepoEntry { kind, id })
        })
        .collect()
}

pub fn parse(content: &str) -> Result<Manifest> {
    let raw: RawManifest = toml::from_str(content).with_context(|| "parsing .isetup file")?;

    let base = raw.packages.overlay(&PackagesSpec::default())?;

    let per_distro: BTreeMap<String, PackagesSpec> = raw
        .packages
        .distro
        .iter()
        .map(|(id, raw_spec)| Ok((id.clone(), raw_spec.overlay(&base)?)))
        .collect::<Result<_>>()?;

    // Resolve @{variable.*} in download/extract fields and build the
    // cross-reference table (@{download.<name>.dest}, @{download[<i>].dest})
    // in one pass.
    let stencil = Manifest {
        target_user: None,
        user_mode: None,
        packages: base.clone(),
        per_distro: per_distro.clone(),
        variables: raw.variable.clone(),
        downloads: Vec::new(),
        extracts: Vec::new(),
        git: Vec::new(),
        tls: Vec::new(),
        restic: Vec::new(),
        podman: PodmanSpec::default(),
        files: Vec::new(),
        quadlets: Vec::new(),
        probes: Vec::new(),
        commands: Vec::new(),
        systemd: BTreeMap::new(),
        firewalld: BTreeMap::new(),
        users: BTreeMap::new(),
        refs: BTreeMap::new(),
    };
    let target_user = resolve_target(&stencil, raw.target_user.as_ref())?;

    let mut downloads = Vec::new();
    let mut refs = BTreeMap::new();
    for (i, d) in raw.download.iter().enumerate() {
        let url = stencil.resolve(&d.url)?;
        let dest = stencil.resolve(&d.dest)?;
        let headers = d
            .headers
            .iter()
            .map(|header| stencil.resolve(header))
            .collect::<Result<Vec<_>>>()?;
        if headers.iter().any(|header| {
            header.trim().is_empty() || header.contains('\n') || header.contains('\r')
        }) {
            bail!("download `{url}`: `headers` entries must not be empty or contain a newline");
        }
        let config_file = d
            .config_file
            .as_ref()
            .map(|config| stencil.resolve(config))
            .transpose()?;
        if let Some(config) = &config_file
            && (config.trim().is_empty() || !Path::new(config).is_absolute())
        {
            bail!("download `{url}`: `config_file` must be an absolute path");
        }
        let sha256 = d.sha256.as_ref().map(|s| stencil.resolve(s)).transpose()?;
        let sha512 = d.sha512.as_ref().map(|s| stencil.resolve(s)).transpose()?;
        if let Some(sha) = &sha512
            && sha.trim().is_empty()
        {
            bail!("download `{url}`: `sha512` must not be empty");
        }
        refs.insert(format!("download[{i}].dest"), dest.clone());
        if let Some(name) = &d.name {
            refs.insert(format!("download.{name}.dest"), dest.clone());
        }
        downloads.push(DownloadEntry {
            name: d.name.clone(),
            url,
            dest,
            headers,
            config_file,
            retries: d.retries,
            retry_delay: d.retry_delay,
            sha256,
            sha512,
        });
    }

    // Extracts may reference download dests, so they resolve after downloads.
    let stencil = Manifest {
        downloads: downloads.clone(),
        refs: refs.clone(),
        ..stencil
    };
    let mut extracts = Vec::new();
    for e in &raw.extract {
        extracts.push(ExtractEntry {
            source: stencil.resolve(&e.source)?,
            dest: stencil.resolve(&e.dest)?,
            format: e.format.clone(),
        });
    }
    let git = parse_git(&stencil, &raw.git)?;
    let tls = parse_tls(&stencil, &raw.tls)?;
    let restic = parse_restic(&stencil, &raw.restic)?;
    let podman = parse_podman(&stencil, &raw.podman)?;

    // File entries resolve last: they may reference download dests as well.
    let mut files = Vec::new();
    for f in &raw.file {
        let source = f.source.as_ref().map(|s| stencil.resolve(s)).transpose()?;
        let content = f.content.as_ref().map(|s| stencil.resolve(s)).transpose()?;
        let managed_block = f
            .managed_block
            .as_ref()
            .map(|s| stencil.resolve(s))
            .transpose()?;
        let dest = stencil.resolve(&f.dest)?;
        let mode = f.mode.as_ref().map(|s| stencil.resolve(s)).transpose()?;
        let owner = f.owner.as_ref().map(|s| stencil.resolve(s)).transpose()?;
        let entry = FileEntry {
            source,
            dest,
            content,
            managed_block,
            op: f.op,
            mode,
            owner,
            recursive: f.recursive,
        };
        validate_file_entry(&entry)?;
        files.push(entry);
    }

    // Quadlet entries resolve last: they may reference download dests too.
    let mut quadlets = Vec::new();
    for q in &raw.quadlet {
        let template = q
            .template
            .clone()
            .map(|t| stencil.resolve(&t))
            .transpose()?
            .unwrap_or_else(|| format!("{}.unit", q.name));
        let state = parse_quadlet_state(&q.name, q.state.as_deref())?;
        let image = q
            .image
            .as_ref()
            .map(|image| stencil.resolve(image))
            .transpose()?;
        let image = match state {
            QuadletState::Present => {
                image.ok_or_else(|| anyhow!("quadlet `{}`: `image` is required", q.name))?
            }
            QuadletState::Absent => image.unwrap_or_default(),
        };
        let socket = resolve_list(&stencil, &q.socket)?;
        let publish = resolve_list(&stencil, &q.publish)?;
        let volume = resolve_list(&stencil, &q.volume)?;
        let env_file = resolve_list(&stencil, &q.env_file)?;
        let network = resolve_list(&stencil, &q.network)?;
        let secret = resolve_list(&stencil, &q.secret)?;
        let environment = resolve_list(&stencil, &q.environment)?;
        let exec = q.exec.as_ref().map(|s| stencil.resolve(s)).transpose()?;
        let auto_update = q
            .auto_update
            .as_ref()
            .map(|s| stencil.resolve(s))
            .transpose()?;
        let working_dir = q
            .working_dir
            .as_ref()
            .map(|s| stencil.resolve(s))
            .transpose()?;
        let healthcheck = q
            .healthcheck
            .as_ref()
            .map(|healthcheck| -> Result<QuadletHealthcheck> {
                Ok(QuadletHealthcheck {
                    cmd: stencil.resolve(&healthcheck.cmd)?,
                    interval: healthcheck
                        .interval
                        .as_ref()
                        .map(|s| stencil.resolve(s))
                        .transpose()?,
                    retries: healthcheck.retries,
                    timeout: healthcheck
                        .timeout
                        .as_ref()
                        .map(|s| stencil.resolve(s))
                        .transpose()?,
                    start_period: healthcheck
                        .start_period
                        .as_ref()
                        .map(|s| stencil.resolve(s))
                        .transpose()?,
                })
            })
            .transpose()?;
        let entry = QuadletEntry {
            name: q.name.clone(),
            template,
            image,
            state,
            socket,
            publish,
            volume,
            env_file,
            network,
            secret,
            environment,
            exec,
            auto_update,
            working_dir,
            healthcheck,
        };
        validate_quadlet(&entry)?;
        quadlets.push(entry);
    }

    // The systemd, firewalld and users sections resolve last as well: their
    // fields may reference variables or download dests, and their keys are
    // verb names (ADR-0009, ADR-0010, ADR-0011), not manifest fields.
    let systemd = resolve_verb_map(&stencil, &raw.systemd)?;
    let firewalld = resolve_verb_map(&stencil, &raw.firewalld)?;
    let users = resolve_verb_map(&stencil, &raw.users)?;
    let probes = parse_probes(&stencil, &raw.probe)?;
    let commands = parse_commands(&stencil, &raw.command)?;

    Ok(Manifest {
        target_user,
        user_mode: raw.user_mode,
        packages: base,
        per_distro,
        variables: raw.variable,
        downloads,
        extracts,
        git,
        tls,
        restic,
        podman,
        files,
        quadlets,
        probes,
        commands,
        systemd,
        firewalld,
        users,
        refs,
    })
}

/// Resolve and validate one `[[probe]]` entry (ADR-0017).
fn parse_probes(stencil: &Manifest, raw: &[RawProbe]) -> Result<Vec<ProbeEntry>> {
    raw.iter()
        .map(|probe| {
            let kind = match &probe.kind {
                RawProbeKind::Systemd { unit, enabled } => {
                    let unit = stencil.resolve(unit)?;
                    if unit.is_empty() {
                        bail!("systemd probe: `unit` must not be empty");
                    }
                    ProbeEntryKind::Systemd {
                        unit,
                        enabled: *enabled,
                    }
                }
                RawProbeKind::Tcp {
                    host,
                    port,
                    timeout,
                } => {
                    let host = stencil.resolve(host)?;
                    if host.is_empty() || *port == 0 || *timeout == 0 {
                        bail!("tcp probe: `host`, `port` and `timeout` must be set (port and timeout > 0)");
                    }
                    ProbeEntryKind::Tcp {
                        host,
                        port: *port,
                        timeout: *timeout,
                    }
                }
                RawProbeKind::Http {
                    url,
                    timeout,
                    cacert,
                } => {
                    let url = stencil.resolve(url)?;
                    if !(url.starts_with("http://") || url.starts_with("https://"))
                        || *timeout == 0
                    {
                        bail!("http probe: `url` must start with http:// or https:// and `timeout` must be > 0");
                    }
                    let cacert = cacert
                        .as_ref()
                        .map(|cacert| stencil.resolve(cacert))
                        .transpose()?;
                    if let Some(cacert) = &cacert
                        && cacert.is_empty()
                    {
                        bail!("http probe for `{url}`: `cacert` must not be empty");
                    }
                    ProbeEntryKind::Http {
                        url,
                        timeout: *timeout,
                        cacert,
                    }
                }
                RawProbeKind::Dns { name } => {
                    let name = stencil.resolve(name)?;
                    if name.is_empty() {
                        bail!("dns probe: `name` must not be empty");
                    }
                    ProbeEntryKind::Dns { name }
                }
                RawProbeKind::Firewall {
                    port,
                    service,
                    zone,
                } => {
                    let zone = zone
                        .as_ref()
                        .map(|zone| stencil.resolve(zone))
                        .transpose()?;
                    if let Some(zone) = &zone
                        && zone.is_empty()
                    {
                        bail!("firewall probe: `zone` must not be empty");
                    }
                    match (port, service) {
                        (Some(port), None) => {
                            let port = stencil.resolve(port)?;
                            if port.is_empty() {
                                bail!("firewall probe: `port` must not be empty");
                            }
                            ProbeEntryKind::FirewallPort { port, zone }
                        }
                        (None, Some(service)) => {
                            let service = stencil.resolve(service)?;
                            if service.is_empty() {
                                bail!("firewall probe: `service` must not be empty");
                            }
                            ProbeEntryKind::FirewallService { service, zone }
                        }
                        _ => bail!(
                            "firewall probe: exactly one of `port` or `service` is required"
                        ),
                    }
                },
                RawProbeKind::Container { name } => {
                    let name = stencil.resolve(name)?;
                    if name.is_empty() {
                        bail!("container probe: `name` must not be empty");
                    }
                    ProbeEntryKind::Container { name }
                }
                RawProbeKind::Tls {
                    host,
                    port,
                    servername,
                    cacert,
                    timeout,
                    min_days,
                } => {
                    let host = stencil.resolve(host)?;
                    if host.is_empty() || *port == 0 || *timeout == 0 || *min_days == 0 {
                        bail!("tls probe: `host`, `port`, `timeout` (all non-zero) and `min_days` (greater than 0) are required");
                    }
                    let servername = match servername {
                        Some(servername) => stencil.resolve(servername)?,
                        None => host.clone(),
                    };
                    if servername.is_empty() {
                        bail!("tls probe: `servername` must not be empty");
                    }
                    let cacert = cacert
                        .as_ref()
                        .map(|cacert| stencil.resolve(cacert))
                        .transpose()?;
                    if let Some(cacert) = &cacert
                        && cacert.is_empty()
                    {
                        bail!("tls probe for `{servername}`: `cacert` must not be empty");
                    }
                    ProbeEntryKind::Tls {
                        host,
                        port: *port,
                        servername,
                        cacert,
                        timeout: *timeout,
                        min_days: *min_days,
                    }
                }
            };
            Ok(ProbeEntry {
                kind,
                retries: probe.retries,
                delay: probe.delay,
            })
        })
        .collect()
}

/// Resolve and validate the `[[restic]]` entries (ADR-0027).
fn parse_restic(stencil: &Manifest, raw: &[RawRestic]) -> Result<Vec<ResticEntry>> {
    raw.iter()
        .map(|entry| {
            let name = stencil.resolve(&entry.name)?;
            if name.is_empty()
                || !name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            {
                bail!("invalid restic name: `{name}` (expected [a-zA-Z0-9_.-]+)");
            }
            let state = match entry.state.as_deref() {
                None | Some("present") => ResticState::Present,
                Some("absent") => ResticState::Absent,
                Some(other) => {
                    bail!("restic `{name}`: unknown state `{other}` (expected present or absent)")
                }
            };
            if state == ResticState::Absent {
                return Ok(ResticEntry {
                    name,
                    state,
                    repository: String::new(),
                    password_file: String::new(),
                    paths: Vec::new(),
                    exclude: Vec::new(),
                    keep_daily: None,
                    keep_weekly: None,
                    keep_monthly: None,
                    check: false,
                    schedule: None,
                });
            }
            let Some(repository) = entry.repository.as_ref() else {
                bail!("restic `{name}`: `repository` is required");
            };
            let repository = stencil.resolve(repository)?;
            if repository.trim().is_empty() {
                bail!("restic `{name}`: `repository` must not be empty");
            }
            let Some(password_file) = entry.password_file.as_ref() else {
                bail!("restic `{name}`: `password_file` is required");
            };
            let password_file = stencil.resolve(password_file)?;
            if password_file.trim().is_empty() || !Path::new(&password_file).is_absolute() {
                bail!("restic `{name}`: `password_file` must be an absolute path");
            }
            let paths = entry
                .paths
                .iter()
                .map(|path| stencil.resolve(path))
                .collect::<Result<Vec<_>>>()?;
            if paths.is_empty() {
                bail!("restic `{name}`: `paths` must not be empty");
            }
            if paths
                .iter()
                .any(|path| path.trim().is_empty() || !Path::new(path).is_absolute())
            {
                bail!("restic `{name}`: `paths` must be absolute and non-empty");
            }
            let exclude = entry
                .exclude
                .iter()
                .map(|pattern| stencil.resolve(pattern))
                .collect::<Result<Vec<_>>>()?;
            if exclude.iter().any(|pattern| pattern.trim().is_empty()) {
                bail!("restic `{name}`: `exclude` entries must not be empty");
            }
            for (field, value) in [
                ("keep_daily", entry.keep_daily),
                ("keep_weekly", entry.keep_weekly),
                ("keep_monthly", entry.keep_monthly),
            ] {
                if value == Some(0) {
                    bail!("restic `{name}`: `{field}` must be greater than 0");
                }
            }
            let schedule = entry
                .schedule
                .as_ref()
                .map(|schedule| stencil.resolve(schedule))
                .transpose()?;
            if let Some(schedule) = &schedule
                && schedule.trim().is_empty()
            {
                bail!("restic `{name}`: `schedule` must not be empty");
            }
            Ok(ResticEntry {
                name,
                state,
                repository,
                password_file,
                paths,
                exclude,
                keep_daily: entry.keep_daily,
                keep_weekly: entry.keep_weekly,
                keep_monthly: entry.keep_monthly,
                check: entry.check,
                schedule,
            })
        })
        .collect()
}

/// Resolve and validate the `[[tls]]` entries (ADR-0026).
fn parse_tls(stencil: &Manifest, raw: &[RawTls]) -> Result<Vec<TlsEntry>> {
    raw.iter()
        .map(|entry| {
            let kind = match entry.kind.as_str() {
                "root" => TlsKind::Root,
                "leaf" => TlsKind::Leaf,
                other => bail!(
                    "tls `{}`: unknown kind `{other}` (expected root or leaf)",
                    entry.name
                ),
            };
            let name = stencil.resolve(&entry.name)?;
            validate_tls_name(&name)?;
            let dir = stencil.resolve(&entry.dir)?;
            if dir.trim().is_empty() || !Path::new(&dir).is_absolute() {
                bail!("tls `{name}`: `dir` must be an absolute path");
            }
            let common_name = entry
                .common_name
                .as_ref()
                .map(|cn| stencil.resolve(cn))
                .transpose()?
                .unwrap_or_else(|| name.clone());
            if common_name.trim().is_empty()
                || common_name.contains('/')
                || common_name.contains('\n')
            {
                bail!("tls `{name}`: invalid `common_name`");
            }
            let san = entry
                .san
                .iter()
                .map(|san| stencil.resolve(san))
                .collect::<Result<Vec<_>>>()?;
            if san.iter().any(|san| san.trim().is_empty()) {
                bail!("tls `{name}`: `san` entries must not be empty");
            }
            let ca = entry
                .ca
                .as_ref()
                .map(|ca| stencil.resolve(ca))
                .transpose()?;
            if let Some(ca) = &ca {
                validate_tls_name(ca)?;
            }
            let days = entry.days.unwrap_or(match kind {
                TlsKind::Root => 3650,
                TlsKind::Leaf => 825,
            });
            if days == 0 {
                bail!("tls `{name}`: `days` must be greater than 0");
            }
            let renew_days = entry.renew_days.unwrap_or(30);
            let key_type = match entry.key_type.as_deref().unwrap_or("rsa") {
                "rsa" => TlsKeyType::Rsa,
                "ec" => TlsKeyType::Ec,
                other => bail!("tls `{name}`: unknown `key_type` `{other}` (expected rsa or ec)"),
            };
            let key_bits = entry.key_bits.unwrap_or(4096);
            if key_type == TlsKeyType::Rsa && key_bits < 2048 {
                bail!("tls `{name}`: RSA `key_bits` must be at least 2048");
            }
            if key_type == TlsKeyType::Ec && entry.key_bits.is_some() {
                bail!("tls `{name}`: `key_bits` is only valid with `key_type = \"rsa\"`");
            }
            let config = entry
                .config
                .as_ref()
                .map(|config| stencil.resolve(config))
                .transpose()?;
            if let Some(config) = &config
                && (config.trim().is_empty() || !Path::new(config).is_absolute())
            {
                bail!("tls `{name}`: `config` must be an absolute path");
            }
            let owner = entry
                .owner
                .as_ref()
                .map(|owner| stencil.resolve(owner))
                .transpose()?;
            if let Some(owner) = &owner
                && (owner.trim().is_empty()
                    || owner.starts_with('-')
                    || owner.chars().any(|c| c.is_whitespace() || c.is_control()))
            {
                bail!("tls `{name}`: invalid `owner` `{owner}`");
            }
            let restart = entry
                .restart
                .iter()
                .map(|unit| stencil.resolve(unit))
                .collect::<Result<Vec<_>>>()?;
            if restart
                .iter()
                .any(|unit| unit.trim().is_empty() || unit.starts_with('-'))
            {
                bail!("tls `{name}`: `restart` units must not be empty or start with `-`");
            }
            match kind {
                TlsKind::Root => {
                    if owner.is_some() {
                        bail!(
                            "tls `{name}`: a root key must stay root-owned; `owner` is leaf-only"
                        );
                    }
                    if ca.is_some() {
                        bail!("tls `{name}`: a root must not set `ca`");
                    }
                    if !san.is_empty() {
                        bail!("tls `{name}`: a root must not set `san`");
                    }
                    if entry.renew_days.is_some() {
                        bail!("tls `{name}`: `renew_days` is only valid on a leaf");
                    }
                }
                TlsKind::Leaf => {
                    let Some(ca) = &ca else {
                        bail!("tls `{name}`: a leaf requires `ca`");
                    };
                    if ca == &name {
                        bail!("tls `{name}`: a leaf cannot use itself as its CA");
                    }
                    if san.is_empty() {
                        bail!("tls `{name}`: a leaf requires at least one `san`");
                    }
                    if renew_days == 0 {
                        bail!("tls `{name}`: leaf `renew_days` must be greater than 0");
                    }
                    if renew_days >= days {
                        bail!("tls `{name}`: leaf `renew_days` must be less than `days`");
                    }
                    if entry.trust {
                        bail!("tls `{name}`: `trust` is only valid on a root");
                    }
                }
            }
            Ok(TlsEntry {
                kind,
                name,
                dir,
                common_name,
                san,
                ca,
                days,
                renew_days: match kind {
                    TlsKind::Root => 0,
                    TlsKind::Leaf => renew_days,
                },
                key_type,
                key_bits,
                config,
                trust: entry.trust,
                owner,
                restart,
            })
        })
        .collect()
}

fn validate_tls_name(name: &str) -> Result<()> {
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        bail!("invalid tls name: `{name}` (expected [a-zA-Z0-9_.-]+)");
    }
    Ok(())
}

/// Resolve and validate the `[podman]` section (ADR-0021).
fn parse_podman(stencil: &Manifest, raw: &RawPodman) -> Result<PodmanSpec> {
    let mut networks = Vec::new();
    for network in &raw.network {
        let name = stencil.resolve(&network.name)?;
        if name.trim().is_empty() {
            bail!("podman network: `name` must not be empty");
        }
        let subnet = network
            .subnet
            .as_ref()
            .map(|subnet| stencil.resolve(subnet))
            .transpose()?;
        if let Some(subnet) = &subnet
            && subnet.trim().is_empty()
        {
            bail!("podman network `{name}`: `subnet` must not be empty");
        }
        networks.push(PodmanNetwork { name, subnet });
    }

    let mut secrets = Vec::new();
    for secret in &raw.secret {
        let name = stencil.resolve(&secret.name)?;
        if name.trim().is_empty() {
            bail!("podman secret: `name` must not be empty");
        }
        let file = stencil.resolve(&secret.file)?;
        if file.trim().is_empty() {
            bail!("podman secret `{name}`: `file` must not be empty");
        }
        secrets.push(PodmanSecret { name, file });
    }

    let mut logins = Vec::new();
    for login in &raw.login {
        let registry = stencil.resolve(&login.registry)?;
        if registry.trim().is_empty() {
            bail!("podman login: `registry` must not be empty");
        }
        let username = stencil.resolve(&login.username)?;
        if username.trim().is_empty() {
            bail!("podman login for `{registry}`: `username` must not be empty");
        }
        let password_file = stencil.resolve(&login.password_file)?;
        if password_file.trim().is_empty() {
            bail!("podman login for `{registry}`: `password_file` must not be empty");
        }
        if registry.contains('/')
            || registry.contains('\\')
            || registry
                .chars()
                .any(|c| c.is_whitespace() || c.is_control())
        {
            bail!("podman login for `{registry}`: invalid registry (no path or whitespace)");
        }
        let ca_cert = login
            .cacert
            .as_ref()
            .map(|ca| stencil.resolve(ca))
            .transpose()?;
        if let Some(ca) = &ca_cert
            && (ca.trim().is_empty() || !Path::new(ca).is_absolute())
        {
            bail!("podman login for `{registry}`: `cacert` must be an absolute path");
        }
        logins.push(PodmanLogin {
            registry,
            username,
            password_file,
            ca_cert,
        });
    }

    let mut builds = Vec::new();
    for build in &raw.build {
        let context = stencil.resolve(&build.context)?;
        if context.trim().is_empty() {
            bail!("podman build: `context` must not be empty");
        }
        let tag = stencil.resolve(&build.tag)?;
        if tag.trim().is_empty() {
            bail!("podman build for `{context}`: `tag` must not be empty");
        }
        let containerfile = build
            .containerfile
            .as_ref()
            .map(|file| stencil.resolve(file))
            .transpose()?
            .unwrap_or_else(|| "Containerfile".to_string());
        if containerfile.trim().is_empty() {
            bail!("podman build for `{tag}`: `containerfile` must not be empty");
        }
        let digest = build
            .digest
            .as_ref()
            .map(|digest| stencil.resolve(digest))
            .transpose()?;
        if let Some(digest) = &digest
            && digest.trim().is_empty()
        {
            bail!("podman build for `{tag}`: `digest` must not be empty");
        }
        builds.push(PodmanBuild {
            context,
            containerfile,
            tag,
            force: build.force,
            digest,
        });
    }

    let mut pulls = Vec::new();
    for pull in &raw.pull {
        let image = stencil.resolve(&pull.image)?;
        if image.trim().is_empty() {
            bail!("podman pull: `image` must not be empty");
        }
        let Some(digest) = pull_digest(&image) else {
            bail!(
                "podman pull: `image` must be pinned by digest (`{image}` -> `<image>@sha256:<64 hex>`)"
            );
        };
        pulls.push(PodmanPull { image, digest });
    }

    Ok(PodmanSpec {
        networks,
        secrets,
        logins,
        builds,
        pulls,
    })
}

/// The `sha256:<64 hex>` digest of a digest-pinned image reference.
fn pull_digest(image: &str) -> Option<String> {
    let (_, digest) = image.rsplit_once('@')?;
    let hex = digest.strip_prefix("sha256:")?;
    if hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(digest.to_string())
    } else {
        None
    }
}

/// Resolve and validate one `[[git]]` entry (ADR-0019).
fn parse_git(stencil: &Manifest, raw: &[RawGit]) -> Result<Vec<GitEntry>> {
    raw.iter()
        .map(|entry| {
            let repo = stencil.resolve(&entry.repo)?;
            if repo.trim().is_empty() {
                bail!("git entry: `repo` must not be empty");
            }
            let dest = stencil.resolve(&entry.dest)?;
            if dest.trim().is_empty() {
                bail!("git entry for `{repo}`: `dest` must not be empty");
            }
            let reference = entry
                .reference
                .as_ref()
                .map(|reference| stencil.resolve(reference))
                .transpose()?;
            if let Some(reference) = &reference {
                if reference.trim().is_empty() {
                    bail!("git entry for `{dest}`: `ref` must not be empty");
                }
                if reference.starts_with('-') {
                    bail!("git entry for `{dest}`: `ref` must not start with `-`");
                }
            }
            Ok(GitEntry {
                repo,
                dest,
                reference,
                sudo: entry.sudo,
            })
        })
        .collect()
}

/// Resolve and validate one `[[command]]` entry (ADR-0018).
fn parse_commands(stencil: &Manifest, raw: &[RawCommand]) -> Result<Vec<CommandEntry>> {
    raw.iter()
        .map(|command| {
            let description = stencil.resolve(&command.description)?;
            if description.trim().is_empty() {
                bail!("command entry: `description` must not be empty");
            }
            if command.argv.is_empty() {
                bail!("command `{description}`: `argv` must not be empty");
            }
            let argv = command
                .argv
                .iter()
                .map(|arg| stencil.resolve(arg))
                .collect::<Result<Vec<_>>>()?;
            if argv[0].is_empty() {
                bail!("command `{description}`: `argv[0]` must not be empty");
            }
            let creates = command
                .creates
                .as_ref()
                .map(|path| stencil.resolve(path))
                .transpose()?;
            if let Some(path) = &creates
                && path.is_empty()
            {
                bail!("command `{description}`: `creates` must not be empty");
            }
            let unless = command
                .unless
                .as_ref()
                .map(|guard| {
                    guard
                        .iter()
                        .map(|arg| stencil.resolve(arg))
                        .collect::<Result<Vec<_>>>()
                })
                .transpose()?;
            if let Some(guard) = &unless {
                if guard.is_empty() {
                    bail!("command `{description}`: `unless` must not be empty");
                }
                if guard[0].is_empty() {
                    bail!("command `{description}`: `unless[0]` must not be empty");
                }
            }
            Ok(CommandEntry {
                description,
                argv,
                sudo: command.sudo,
                creates,
                unless,
            })
        })
        .collect()
}

/// Resolve the manifest's target choice (ADR-0015): `false` disables the
/// config default, a string is resolved against the variables and validated as
/// a login, `true` is meaningless.
fn resolve_target(
    stencil: &Manifest,
    raw: Option<&RawTargetSetting>,
) -> Result<Option<TargetSetting>> {
    match raw {
        None => Ok(None),
        Some(RawTargetSetting::Off(false)) => Ok(Some(TargetSetting::Off)),
        Some(RawTargetSetting::Off(true)) => {
            bail!("`target_user = true` is not valid: use an account name or false")
        }
        Some(RawTargetSetting::User(name)) => {
            let name = stencil.resolve(name)?;
            crate::target::validate_name(&name)?;
            Ok(Some(TargetSetting::User(name)))
        }
    }
}

/// Resolve `@{...}` references in every item of a list field.
fn resolve_list(stencil: &Manifest, list: &[String]) -> Result<Vec<String>> {
    list.iter().map(|s| stencil.resolve(s)).collect()
}

/// Turn a raw generic verb section into its resolved form (ADR-0009,
/// ADR-0010): a boolean stays a flag, a string array becomes a list, an array
/// of tables becomes one item per entry. Verb names are not interpreted here —
/// the module contract validates them at plan time.
fn resolve_verb_map(
    stencil: &Manifest,
    raw: &BTreeMap<String, RawVerbValue>,
) -> Result<BTreeMap<String, VerbValue>> {
    let mut values = BTreeMap::new();
    for (name, raw_value) in raw {
        let value = match raw_value {
            RawVerbValue::Flag(flag) => VerbValue::Flag(*flag),
            RawVerbValue::List(list) => VerbValue::List(resolve_list(stencil, list)?),
            RawVerbValue::Tables(tables) => VerbValue::Items(
                tables
                    .iter()
                    .map(|table| item_from_table(stencil, name, table))
                    .collect::<Result<Vec<_>>>()?,
            ),
        };
        values.insert(name.clone(), value);
    }
    Ok(values)
}

/// Stringify one table of an item verb into the item its placeholders read: a
/// string keeps its text (references resolved), an integer or a boolean keeps
/// its `to_string` form, any other TOML type is a parse error.
fn item_from_table(
    stencil: &Manifest,
    verb: &str,
    table: &BTreeMap<String, toml::Value>,
) -> Result<BTreeMap<String, String>> {
    let mut item = BTreeMap::new();
    for (key, value) in table {
        let text = match value {
            toml::Value::String(text) => stencil.resolve(text)?,
            toml::Value::Integer(integer) => integer.to_string(),
            toml::Value::Boolean(boolean) => boolean.to_string(),
            other => bail!(
                "`{verb}` item field `{key}` must be a string, an integer or a boolean, got {other}"
            ),
        };
        item.insert(key.clone(), text);
    }
    validate_item_fields(verb, &item)?;
    Ok(item)
}

/// Validate a raw file entry: `content` and `source` are mutually exclusive,
/// `content` requires the default `copy` op, a `mkdir` entry takes no
/// `source`, and every other op requires a `source`.
fn validate_file_entry(entry: &FileEntry) -> Result<()> {
    let dest = &entry.dest;
    let op = entry.op;
    if entry.source.is_some() && entry.content.is_some() {
        bail!("file entry for `{dest}`: `source` and `content` are mutually exclusive");
    }
    if entry.source.is_some() && entry.managed_block.is_some() {
        bail!("file entry for `{dest}`: `source` and `managed_block` are mutually exclusive");
    }
    if let Some(name) = &entry.managed_block {
        if entry.content.is_none() {
            bail!("file entry for `{dest}`: `managed_block` requires `content`");
        }
        if op != FileOp::Copy {
            bail!(
                "file entry for `{dest}` with `managed_block` must use the default op `copy` (got `{}`)",
                op.verb()
            );
        }
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        {
            bail!("invalid managed block name: `{name}` (expected [a-zA-Z0-9_.-]+)");
        }
        if entry.recursive {
            bail!("file entry for `{dest}`: `managed_block` cannot be recursive");
        }
    }
    if entry.content.is_some() && op != FileOp::Copy {
        bail!(
            "file entry for `{dest}` with `content` must use the default op `copy` (got `{}`)",
            op.verb()
        );
    }
    if entry.recursive && entry.mode.is_none() && entry.owner.is_none() {
        bail!("file entry for `{dest}`: `recursive` requires `mode` or `owner`");
    }
    if matches!(op, FileOp::Remove | FileOp::RemoveDir)
        && (entry.source.is_some()
            || entry.content.is_some()
            || entry.managed_block.is_some()
            || entry.mode.is_some()
            || entry.owner.is_some()
            || entry.recursive)
    {
        bail!(
            "file entry for `{dest}` with op `{}` takes only `dest`",
            op.verb()
        );
    }
    match op {
        FileOp::Mkdir if entry.source.is_some() => {
            bail!("mkdir entry for `{dest}` must not have a `source`")
        }
        FileOp::Copy if entry.source.is_none() && entry.content.is_none() => {
            bail!("file entry for `{dest}` with op `copy` requires a `source` or `content`")
        }
        FileOp::Move | FileOp::Symlink if entry.source.is_none() => {
            bail!(
                "file entry for `{dest}` with op `{}` requires a `source`",
                op.verb()
            )
        }
        _ => Ok(()),
    }
}

pub fn load(path: &Path) -> Result<Manifest> {
    let content =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    parse(&content)
}

impl Manifest {
    /// Build the effective package specification for a distribution by
    /// applying its `[packages.distro.<id>]` overrides on top of the base
    /// `[packages]` table.
    pub fn packages_for(&self, distro_id: &str) -> PackagesSpec {
        self.per_distro
            .get(distro_id)
            .cloned()
            .unwrap_or_else(|| self.packages.clone())
    }

    /// Substitute `@{...}` references in `text`. `@{variable.<key>}` resolves
    /// against the `[variable]` table; any other expression (e.g.
    /// `@{download.<name>.dest}`) resolves against the pre-computed `refs`
    /// table. Literal `{` and `}` are ordinary characters. Returns an error
    /// for an unknown reference or an unclosed `@{`.
    pub fn resolve(&self, text: &str) -> Result<String> {
        let mut output = String::new();
        let mut rest = text;
        while let Some(start) = rest.find("@{") {
            output.push_str(&rest[..start]);
            let Some(close) = rest[start..].find('}') else {
                bail!("unclosed `@{{` in reference in: {text}");
            };
            let expr = &rest[start + 2..start + close];
            let value = if let Some(key) = expr.strip_prefix("variable.") {
                self.variables
                    .get(key)
                    .ok_or_else(|| anyhow!("unknown variable @{{variable.{key}}}"))?
            } else {
                self.refs
                    .get(expr)
                    .ok_or_else(|| anyhow!("unknown reference: @{{{expr}}}"))?
            };
            output.push_str(value);
            rest = &rest[start + close + 1..];
        }
        output.push_str(rest);
        Ok(output)
    }

    /// Build the items for the download module: one map of placeholder fields
    /// per `[[download]]` entry, with references already resolved at parse time.
    pub fn download_items(&self) -> BTreeMap<String, Vec<BTreeMap<String, String>>> {
        let mut groups: BTreeMap<String, Vec<BTreeMap<String, String>>> = BTreeMap::new();
        for d in &self.downloads {
            let mut fetch = BTreeMap::new();
            fetch.insert("url".to_string(), d.url.clone());
            fetch.insert("dest".to_string(), d.dest.clone());
            fetch.insert("curl_args".to_string(), d.curl_args());
            groups.entry("fetch".to_string()).or_default().push(fetch);
            if let Some(sha256) = &d.sha256 {
                let mut verify = BTreeMap::new();
                verify.insert("dest".to_string(), d.dest.clone());
                verify.insert("sha256".to_string(), sha256.clone());
                groups.entry("verify".to_string()).or_default().push(verify);
            }
            if let Some(sha512) = &d.sha512 {
                let mut verify = BTreeMap::new();
                verify.insert("dest".to_string(), d.dest.clone());
                verify.insert("sha512".to_string(), sha512.clone());
                groups
                    .entry("verify-sha512".to_string())
                    .or_default()
                    .push(verify);
            }
        }
        groups
    }

    /// Build the extract items grouped by contract verb (archive format):
    /// `"tar"` or `"zip"`. Each item carries `source` and `dest` fields.
    pub fn extract_items(&self) -> Result<BTreeMap<String, Vec<BTreeMap<String, String>>>> {
        let mut groups: BTreeMap<String, Vec<BTreeMap<String, String>>> = BTreeMap::new();
        for e in &self.extracts {
            let format = e.detect_format()?;
            let mut item = BTreeMap::new();
            item.insert("source".to_string(), e.source.clone());
            item.insert("dest".to_string(), e.dest.clone());
            groups
                .entry(format.verb().to_string())
                .or_default()
                .push(item);
        }
        Ok(groups)
    }

    /// Build the file items grouped by contract verb: one group per op
    /// (`mkdir`, `copy`, `move`, `symlink`), a `write` group for entries with
    /// inline `content` (item = `{dest, content}`), plus `mode` and `owner`
    /// groups for entries carrying those fields. A `copy` entry with a `mode`
    /// therefore yields two steps (copy, then chmod); a content entry yields a
    /// write step, then chmod/chown when `mode`/`owner` are set.
    pub fn file_items(&self) -> BTreeMap<String, Vec<BTreeMap<String, String>>> {
        let mut groups: BTreeMap<String, Vec<BTreeMap<String, String>>> = BTreeMap::new();
        for f in &self.files {
            if let Some(name) = &f.managed_block {
                let mut item = BTreeMap::new();
                item.insert("dest".to_string(), f.dest.clone());
                item.insert("content".to_string(), f.content.clone().unwrap_or_default());
                item.insert("block".to_string(), name.clone());
                groups.entry("block".to_string()).or_default().push(item);
            } else if let Some(content) = &f.content {
                let mut item = BTreeMap::new();
                item.insert("dest".to_string(), f.dest.clone());
                item.insert("content".to_string(), content.clone());
                groups.entry("write".to_string()).or_default().push(item);
            } else {
                let mut item = BTreeMap::new();
                if let Some(source) = &f.source {
                    item.insert("source".to_string(), source.clone());
                }
                item.insert("dest".to_string(), f.dest.clone());
                groups
                    .entry(f.op.verb().to_string())
                    .or_default()
                    .push(item);
            }

            if let Some(mode) = &f.mode {
                let mut item = BTreeMap::new();
                item.insert("dest".to_string(), f.dest.clone());
                item.insert("mode".to_string(), mode.clone());
                let verb = if f.recursive {
                    "mode-recursive"
                } else {
                    "mode"
                };
                groups.entry(verb.to_string()).or_default().push(item);
            }
            if let Some(owner) = &f.owner {
                let mut item = BTreeMap::new();
                item.insert("dest".to_string(), f.dest.clone());
                item.insert("owner".to_string(), owner.clone());
                let verb = if f.recursive {
                    "owner-recursive"
                } else {
                    "owner"
                };
                groups.entry(verb.to_string()).or_default().push(item);
            }
        }
        groups
    }
}

impl PackagesSpec {
    /// Express the spec as verb values, keyed by verb name, ready to be handed
    /// to a `TemplateSet`. This is the single place that maps the manifest
    /// fields to the module's verb names.
    pub fn verb_values(&self) -> BTreeMap<String, VerbValue> {
        let mut values = BTreeMap::new();
        values.insert("update".to_string(), VerbValue::Flag(self.update));
        values.insert("upgrade".to_string(), VerbValue::Flag(self.upgrade));
        values.insert("install".to_string(), VerbValue::List(self.install.clone()));
        values.insert("remove".to_string(), VerbValue::List(self.remove.clone()));
        values.insert("autoremove".to_string(), VerbValue::Flag(self.autoremove));
        values
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_base_packages() {
        let content = r#"
[packages]
update = true
install = ["git", "curl"]
"#;
        let manifest = parse(content).unwrap();
        assert!(manifest.packages.update);
        assert_eq!(manifest.packages.install, vec!["git", "curl"]);
        assert!(!manifest.packages.upgrade);
    }

    #[test]
    fn empty_file_yields_empty_spec() {
        let manifest = parse("").unwrap();
        assert_eq!(manifest.packages, PackagesSpec::default());
        assert!(manifest.per_distro.is_empty());
    }

    #[test]
    fn parses_package_repositories() {
        let content = r#"
[packages]
install = ["htop"]

[[packages.repo]]
kind = "epel"

[[packages.repo]]
kind = "crb"

[packages.distro.rocky]
install = ["htop"]

[[packages.distro.rocky.repo]]
kind = "copr"
id = "user/project"
"#;
        let manifest = parse(content).unwrap();
        assert_eq!(
            manifest.packages.repos,
            vec![
                RepoEntry {
                    kind: RepoKind::Epel,
                    id: None
                },
                RepoEntry {
                    kind: RepoKind::Crb,
                    id: None
                },
            ]
        );
        assert_eq!(
            manifest.packages_for("rocky").repos,
            vec![RepoEntry {
                kind: RepoKind::Copr,
                id: Some("user/project".to_string())
            }]
        );
    }

    #[test]
    fn rejects_invalid_package_repositories() {
        for content in [
            "[packages]\n[[packages.repo]]\nkind = \"unknown\"\n",
            "[packages]\n[[packages.repo]]\nkind = \"epel\"\nid = \"x\"\n",
            "[packages]\n[[packages.repo]]\nkind = \"crb\"\nid = \"x\"\n",
            "[packages]\n[[packages.repo]]\nkind = \"copr\"\n",
            "[packages]\n[[packages.repo]]\nkind = \"ppa\"\n",
            "[packages]\n[[packages.repo]]\nkind = \"ppa\"\nid = \" \"\n",
        ] {
            assert!(
                crate::manifest::parse(content).is_err(),
                "content: {content}"
            );
        }
    }

    #[test]
    fn distro_override_merges_with_base() {
        let content = r#"
[packages]
update = true
install = ["git"]

[packages.distro.arch]
install = ["git", "base-devel"]
"#;
        let manifest = parse(content).unwrap();

        let fedora = manifest.packages_for("fedora");
        assert_eq!(fedora.install, vec!["git"]);
        assert!(fedora.update);

        let arch = manifest.packages_for("arch");
        assert_eq!(arch.install, vec!["git", "base-devel"]);
        assert!(arch.update);
    }

    #[test]
    fn distro_can_disable_base_flag() {
        let content = r#"
[packages]
update = true

[packages.distro.debian]
update = false
"#;
        let manifest = parse(content).unwrap();
        assert!(!manifest.packages_for("debian").update);
        assert!(manifest.packages_for("fedora").update);
    }

    #[test]
    fn rejects_invalid_toml() {
        assert!(parse("[packages").is_err());
    }

    #[test]
    fn unknown_distro_override_is_kept_as_plain_string() {
        let content = r#"
[packages]
install = ["git"]

[packages.distro.gentoo]
install = ["portage"]
"#;
        let manifest = parse(content).unwrap();
        assert_eq!(manifest.packages_for("fedora").install, vec!["git"]);
        assert!(manifest.per_distro.contains_key("gentoo"));
    }

    #[test]
    fn parses_variable_table() {
        let content = r#"
[variable]
apps_dir = "/opt/apps"
tmp = "/tmp/dl"
"#;
        let manifest = parse(content).unwrap();
        assert_eq!(manifest.variables.get("apps_dir").unwrap(), "/opt/apps");
        assert_eq!(manifest.variables.get("tmp").unwrap(), "/tmp/dl");
    }

    #[test]
    fn empty_file_has_no_variables() {
        let manifest = parse("").unwrap();
        assert!(manifest.variables.is_empty());
    }

    #[test]
    fn resolve_substitutes_variable_references() {
        let manifest = parse("[variable]\napps_dir = \"/opt/apps\"").unwrap();
        assert_eq!(
            manifest
                .resolve("@{variable.apps_dir}/myapp.tar.gz")
                .unwrap(),
            "/opt/apps/myapp.tar.gz"
        );
    }

    #[test]
    fn resolve_handles_multiple_references() {
        let manifest = parse("[variable]\na = \"/a\"\nb = \"/b\"").unwrap();
        assert_eq!(
            manifest.resolve("@{variable.a}/x/@{variable.b}/y").unwrap(),
            "/a/x//b/y"
        );
    }

    #[test]
    fn resolve_leaves_text_without_references_untouched() {
        let manifest = parse("[variable]\na = \"/a\"").unwrap();
        assert_eq!(manifest.resolve("/plain/path").unwrap(), "/plain/path");
    }

    #[test]
    fn resolve_keeps_literal_braces_untouched() {
        let manifest = parse("[variable]\na = \"/a\"").unwrap();
        // Literal { and } are ordinary characters; only @{...} is a reference.
        assert_eq!(
            manifest.resolve("{\"json\": [@{variable.a}]}").unwrap(),
            "{\"json\": [/a]}"
        );
        assert_eq!(manifest.resolve("a}b{c").unwrap(), "a}b{c");
    }

    #[test]
    fn resolve_ignores_at_without_brace() {
        let manifest = parse("").unwrap();
        // Emails and image digests have no brace after the @: untouched.
        assert_eq!(
            manifest.resolve("user@host image@sha256:abc").unwrap(),
            "user@host image@sha256:abc"
        );
    }

    #[test]
    fn resolve_errors_on_unknown_variable() {
        let manifest = parse("[variable]\na = \"/a\"").unwrap();
        let err = manifest.resolve("@{variable.nope}").unwrap_err();
        assert!(err.to_string().contains("@{variable.nope}"), "got: {err}");
    }

    #[test]
    fn resolve_errors_on_non_variable_reference() {
        let manifest = parse("[variable]\na = \"/a\"").unwrap();
        let err = manifest.resolve("@{download.x.dest}").unwrap_err();
        assert!(err.to_string().contains("@{download.x.dest}"), "got: {err}");
    }

    #[test]
    fn resolve_errors_on_unclosed_at_brace() {
        let manifest = parse("[variable]\na = \"/a\"").unwrap();
        let err = manifest.resolve("@{variable.a").unwrap_err();
        assert!(err.to_string().contains("unclosed `@{`"), "got: {err}");
    }

    #[test]
    fn parses_download_entries() {
        let content = r#"
[[download]]
name = "rustup"
url = "https://sh.rustup.rs"
dest = "/tmp/rustup.sh"
sha256 = "abc123"

[[download]]
url = "https://example.com/f.tar.gz"
dest = "/tmp/f.tar.gz"
"#;
        let manifest = parse(content).unwrap();
        assert_eq!(manifest.downloads.len(), 2);
        assert_eq!(manifest.downloads[0].name.as_deref(), Some("rustup"));
        assert_eq!(manifest.downloads[0].sha256.as_deref(), Some("abc123"));
        assert_eq!(manifest.downloads[1].sha256, None);
    }

    #[test]
    fn download_refs_resolve_by_name_and_index() {
        let content = r#"
[variable]
tmp = "/tmp/dl"

[[download]]
name = "rustup"
url = "https://sh.rustup.rs"
dest = "@{variable.tmp}/rustup.sh"
"#;
        let manifest = parse(content).unwrap();
        assert_eq!(manifest.downloads[0].dest, "/tmp/dl/rustup.sh");
        assert_eq!(
            manifest.resolve("@{download.rustup.dest}").unwrap(),
            "/tmp/dl/rustup.sh"
        );
        assert_eq!(
            manifest.resolve("@{download[0].dest}").unwrap(),
            "/tmp/dl/rustup.sh"
        );
    }

    #[test]
    fn download_items_carry_resolved_fields() {
        let content = r#"
[variable]
tmp = "/tmp"

[[download]]
name = "a"
url = "https://x"
dest = "@{variable.tmp}/a.sh"
sha256 = "deadbeef"
"#;
        let manifest = parse(content).unwrap();
        let groups = manifest.download_items();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups["fetch"][0]["url"], "https://x");
        assert_eq!(groups["fetch"][0]["dest"], "/tmp/a.sh");
        assert_eq!(groups["fetch"][0]["curl_args"], "");
        assert_eq!(groups["verify"][0]["sha256"], "deadbeef");
    }

    #[test]
    fn download_extensions_build_curl_args_and_sha512() {
        let content = r#"
[[download]]
url = "https://x/f"
dest = "/tmp/f"
headers = ["X-Test: e2e"]
config_file = "/root/curl.conf"
retries = 3
retry_delay = 1
sha512 = "deadbeef"
"#;
        let manifest = parse(content).unwrap();
        let groups = manifest.download_items();
        let args = &groups["fetch"][0]["curl_args"];
        assert!(args.contains("--retry 3 --retry-delay 1 --retry-connrefused"));
        assert!(args.contains("-H \"X-Test: e2e\""));
        assert!(args.contains("--config \"/root/curl.conf\""));
        assert_eq!(groups["verify-sha512"][0]["sha512"], "deadbeef");
    }

    #[test]
    fn rejects_invalid_download_extensions() {
        for content in [
            "[[download]]\nurl = \"https://x\"\ndest = \"/tmp/x\"\nheaders = [\"\"]\n",
            "[[download]]\nurl = \"https://x\"\ndest = \"/tmp/x\"\nheaders = [\"X: a\\nb\"]\n",
            "[[download]]\nurl = \"https://x\"\ndest = \"/tmp/x\"\nconfig_file = \"relative.conf\"\n",
            "[[download]]\nurl = \"https://x\"\ndest = \"/tmp/x\"\nconfig_file = \"\"\n",
            "[[download]]\nurl = \"https://x\"\ndest = \"/tmp/x\"\nsha512 = \"\"\n",
        ] {
            assert!(
                crate::manifest::parse(content).is_err(),
                "content: {content}"
            );
        }
    }

    #[test]
    fn resolve_errors_on_unknown_download_ref() {
        let manifest = parse("").unwrap();
        assert!(manifest.resolve("@{download.nope.dest}").is_err());
    }

    #[test]
    fn download_with_variable_in_url_resolves() {
        let content = r#"
[variable]
base = "https://cdn.example.com"

[[download]]
url = "@{variable.base}/app.tar.gz"
dest = "/tmp/app.tar.gz"
"#;
        let manifest = parse(content).unwrap();
        assert_eq!(
            manifest.downloads[0].url,
            "https://cdn.example.com/app.tar.gz"
        );
    }

    #[test]
    fn extract_source_references_download_dest() {
        let content = r#"
[variable]
tmp = "/tmp/dl"

[[download]]
name = "app"
url = "https://x/app.tar.gz"
dest = "@{variable.tmp}/app.tar.gz"

[[extract]]
source = "@{download.app.dest}"
dest = "@{variable.tmp}/app"
"#;
        let manifest = parse(content).unwrap();
        assert_eq!(manifest.extracts.len(), 1);
        assert_eq!(manifest.extracts[0].source, "/tmp/dl/app.tar.gz");
        assert_eq!(manifest.extracts[0].dest, "/tmp/dl/app");
    }

    #[test]
    fn extract_items_grouped_by_detected_format() {
        let content = r#"
[[extract]]
source = "/tmp/a.tar.gz"
dest = "/tmp/a"

[[extract]]
source = "/tmp/b.zip"
dest = "/tmp/b"
"#;
        let manifest = parse(content).unwrap();
        let groups = manifest.extract_items().unwrap();
        assert_eq!(groups["tar"].len(), 1);
        assert_eq!(groups["zip"].len(), 1);
        assert_eq!(groups["tar"][0]["source"], "/tmp/a.tar.gz");
    }

    #[test]
    fn extract_format_detection() {
        let cases = [
            ("/x/a.tar", ArchiveFormat::Tar),
            ("/x/a.tar.gz", ArchiveFormat::Tar),
            ("/x/a.tgz", ArchiveFormat::Tar),
            ("/x/a.tar.xz", ArchiveFormat::Tar),
            ("/x/a.zip", ArchiveFormat::Zip),
            ("/x/a.7z", ArchiveFormat::SevenZ),
        ];
        for (src, expected) in cases {
            let e = ExtractEntry {
                source: src.to_string(),
                dest: "/out".to_string(),
                format: None,
            };
            assert_eq!(e.detect_format().unwrap(), expected, "source: {src}");
        }
    }

    #[test]
    fn extract_format_unknown_extension_errors() {
        let e = ExtractEntry {
            source: "/x/a.rar".to_string(),
            dest: "/out".to_string(),
            format: None,
        };
        assert!(e.detect_format().is_err());
    }

    #[test]
    fn extract_explicit_format_wins() {
        let e = ExtractEntry {
            source: "/x/a.bin".to_string(),
            dest: "/out".to_string(),
            format: Some("zip".to_string()),
        };
        assert_eq!(e.detect_format().unwrap(), ArchiveFormat::Zip);
    }

    #[test]
    fn parses_file_entry_with_default_op_copy() {
        let content = r#"
[[file]]
source = "/tmp/a"
dest = "/tmp/b"
"#;
        let manifest = parse(content).unwrap();
        assert_eq!(manifest.files.len(), 1);
        assert_eq!(manifest.files[0].op, FileOp::Copy);
        assert_eq!(manifest.files[0].source.as_deref(), Some("/tmp/a"));
        assert_eq!(manifest.files[0].dest, "/tmp/b");
        assert_eq!(manifest.files[0].mode, None);
        assert_eq!(manifest.files[0].owner, None);
    }

    #[test]
    fn parses_file_entry_with_op_mode_owner() {
        let content = r#"
[[file]]
op = "symlink"
source = "/a"
dest = "/b"
mode = "644"
owner = "root:root"
"#;
        let manifest = parse(content).unwrap();
        assert_eq!(manifest.files[0].op, FileOp::Symlink);
        assert_eq!(manifest.files[0].mode.as_deref(), Some("644"));
        assert_eq!(manifest.files[0].owner.as_deref(), Some("root:root"));
    }

    #[test]
    fn file_op_invalid_value_errors() {
        let content = r#"
[[file]]
op = "delete"
source = "/a"
dest = "/b"
"#;
        assert!(parse(content).is_err());
    }

    #[test]
    fn file_mkdir_without_source_is_valid() {
        let content = r#"
[[file]]
op = "mkdir"
dest = "/tmp/newdir"
"#;
        let manifest = parse(content).unwrap();
        assert_eq!(manifest.files[0].op, FileOp::Mkdir);
        assert_eq!(manifest.files[0].source, None);
    }

    #[test]
    fn file_mkdir_with_source_errors() {
        let content = r#"
[[file]]
op = "mkdir"
source = "/a"
dest = "/tmp/newdir"
"#;
        assert!(parse(content).is_err());
    }

    #[test]
    fn file_copy_without_source_or_content_errors() {
        let content = r#"
[[file]]
dest = "/tmp/b"
"#;
        let err = parse(content).unwrap_err();
        assert!(
            err.to_string().contains("requires a `source` or `content`"),
            "got: {err}"
        );
    }

    #[test]
    fn file_move_and_symlink_require_source() {
        for op in ["move", "symlink"] {
            let content = format!("[[file]]\nop = \"{op}\"\ndest = \"/tmp/b\"\n");
            assert!(parse(&content).is_err(), "op {op} without source must fail");
        }
    }

    #[test]
    fn file_fields_resolve_references_at_parse() {
        let content = r#"
[variable]
tmp = "/tmp/dl"
user = "bob"

[[download]]
name = "app"
url = "https://x/app.bin"
dest = "@{variable.tmp}/app.bin"

[[file]]
source = "@{download.app.dest}"
dest = "@{variable.tmp}/app-copy.bin"
owner = "@{variable.user}"
"#;
        let manifest = parse(content).unwrap();
        assert_eq!(manifest.files[0].source.as_deref(), Some("/tmp/dl/app.bin"));
        assert_eq!(manifest.files[0].dest, "/tmp/dl/app-copy.bin");
        assert_eq!(manifest.files[0].owner.as_deref(), Some("bob"));
    }

    #[test]
    fn file_items_grouped_by_op_verb() {
        let content = r#"
[[file]]
op = "mkdir"
dest = "/tmp/dir"

[[file]]
source = "/tmp/a"
dest = "/tmp/b"

[[file]]
op = "move"
source = "/tmp/c"
dest = "/tmp/d"

[[file]]
op = "symlink"
source = "/tmp/b"
dest = "/tmp/link"
"#;
        let manifest = parse(content).unwrap();
        let groups = manifest.file_items();
        assert_eq!(groups["mkdir"].len(), 1);
        assert_eq!(groups["copy"].len(), 1);
        assert_eq!(groups["move"].len(), 1);
        assert_eq!(groups["symlink"].len(), 1);
        assert_eq!(groups["mkdir"][0]["dest"], "/tmp/dir");
        assert!(!groups["mkdir"][0].contains_key("source"));
        assert_eq!(groups["copy"][0]["source"], "/tmp/a");
        assert_eq!(groups["symlink"][0]["dest"], "/tmp/link");
    }

    #[test]
    fn file_items_copy_with_mode_yields_two_groups() {
        let content = r#"
[[file]]
source = "/tmp/a"
dest = "/tmp/b"
mode = "755"
owner = "root"
"#;
        let manifest = parse(content).unwrap();
        let groups = manifest.file_items();
        assert_eq!(groups["copy"].len(), 1);
        assert_eq!(groups["mode"].len(), 1);
        assert_eq!(groups["mode"][0]["dest"], "/tmp/b");
        assert_eq!(groups["mode"][0]["mode"], "755");
        assert_eq!(groups["owner"].len(), 1);
        assert_eq!(groups["owner"][0]["owner"], "root");
    }

    #[test]
    fn file_items_empty_when_no_file_entries() {
        let manifest = parse("").unwrap();
        assert!(manifest.file_items().is_empty());
    }

    #[test]
    fn parses_file_entry_with_content() {
        let content = r#"
[variable]
dir = "/etc/myapp"

[[file]]
dest = "@{variable.dir}/config.json"
content = "{\"key\": \"value\", \"dir\": \"@{variable.dir}\"}"
"#;
        let manifest = parse(content).unwrap();
        let f = &manifest.files[0];
        assert_eq!(f.op, FileOp::Copy);
        assert_eq!(f.source, None);
        assert_eq!(f.dest, "/etc/myapp/config.json");
        assert_eq!(
            f.content.as_deref(),
            Some("{\"key\": \"value\", \"dir\": \"/etc/myapp\"}")
        );
    }

    #[test]
    fn file_content_keeps_literal_json_braces() {
        let content = r#"
[[file]]
dest = "/tmp/cfg.json"
content = """
{
  "name": "myapp",
  "tags": ["a", "b"],
  "nested": {"enabled": true}
}
"""
"#;
        let manifest = parse(content).unwrap();
        assert_eq!(
            manifest.files[0].content.as_deref(),
            Some(
                "{\n  \"name\": \"myapp\",\n  \"tags\": [\"a\", \"b\"],\n  \"nested\": {\"enabled\": true}\n}\n"
            )
        );
    }

    #[test]
    fn file_content_resolves_download_refs() {
        let content = r#"
[[download]]
name = "cfg"
url = "https://x/cfg.yml"
dest = "/tmp/cfg.yml"

[[file]]
dest = "/etc/app/env"
content = "CONFIG=@{download.cfg.dest}"
"#;
        let manifest = parse(content).unwrap();
        assert_eq!(
            manifest.files[0].content.as_deref(),
            Some("CONFIG=/tmp/cfg.yml")
        );
    }

    #[test]
    fn file_content_and_source_are_mutually_exclusive() {
        let content = r#"
[[file]]
source = "/tmp/a"
dest = "/tmp/b"
content = "hello"
"#;
        let err = parse(content).unwrap_err();
        assert!(err.to_string().contains("mutually exclusive"), "got: {err}");
    }

    #[test]
    fn file_content_with_non_default_op_errors() {
        for op in ["move", "symlink", "mkdir"] {
            let content = format!("[[file]]\nop = \"{op}\"\ndest = \"/tmp/b\"\ncontent = \"x\"\n");
            let err = parse(&content).unwrap_err();
            assert!(
                err.to_string().contains("must use the default op `copy`"),
                "op {op}: got: {err}"
            );
        }
    }

    #[test]
    fn file_content_unclosed_reference_errors() {
        let content = r#"
[[file]]
dest = "/tmp/b"
content = "@{variable.nope"
"#;
        assert!(parse(content).is_err());
    }

    #[test]
    fn file_items_content_entry_goes_to_write_group() {
        let content = r#"
[variable]
dir = "/etc/myapp"

[[file]]
dest = "@{variable.dir}/config.json"
content = "{\"a\": 1}"
mode = "600"
owner = "root"
"#;
        let manifest = parse(content).unwrap();
        let groups = manifest.file_items();
        assert!(!groups.contains_key("copy"));
        assert_eq!(groups["write"].len(), 1);
        assert_eq!(groups["write"][0]["dest"], "/etc/myapp/config.json");
        assert_eq!(groups["write"][0]["content"], "{\"a\": 1}");
        // mode/owner still produce their own groups (chmod/chown after write).
        assert_eq!(groups["mode"][0]["mode"], "600");
        assert_eq!(groups["owner"][0]["owner"], "root");
    }

    #[test]
    fn parses_quadlet_entry_with_default_template() {
        let content = r#"
[[quadlet]]
name = "traefik"
image = "docker.io/traefik:v3.4@sha256:abc123"
socket = ["8080", "8443/tcp", "8443/udp"]
"#;
        let manifest = parse(content).unwrap();
        assert_eq!(manifest.quadlets.len(), 1);
        let q = &manifest.quadlets[0];
        assert_eq!(q.name, "traefik");
        assert_eq!(q.template, "traefik.unit");
        assert_eq!(q.image, "docker.io/traefik:v3.4@sha256:abc123");
        assert_eq!(q.socket, vec!["8080", "8443/tcp", "8443/udp"]);
        assert!(q.publish.is_empty());
    }

    #[test]
    fn quadlet_template_can_be_overridden() {
        let content = r#"
[[quadlet]]
name = "traefik"
template = "web.unit"
image = "docker.io/traefik:v3.4@sha256:abc"
"#;
        let manifest = parse(content).unwrap();
        assert_eq!(manifest.quadlets[0].template, "web.unit");
    }

    #[test]
    fn quadlet_image_without_digest_errors() {
        let content = r#"
[[quadlet]]
name = "traefik"
image = "docker.io/traefik:v3.4"
"#;
        let err = parse(content).unwrap_err();
        assert!(err.to_string().contains("@sha256:"), "got: {err}");
    }

    #[test]
    fn quadlet_invalid_name_errors() {
        let content = r#"
[[quadlet]]
name = "bad name!"
image = "docker.io/x@sha256:abc"
"#;
        assert!(parse(content).is_err());
    }

    #[test]
    fn quadlet_invalid_socket_errors() {
        for socket in ["0", "99999", "8443/sctp", "abc"] {
            let content = format!(
                "[[quadlet]]\nname = \"t\"\nimage = \"docker.io/x@sha256:a\"\nsocket = [\"{socket}\"]\n"
            );
            assert!(parse(&content).is_err(), "socket {socket} must fail");
        }
    }

    #[test]
    fn quadlet_fields_resolve_references() {
        let content = r#"
[variable]
registry = "docker.io"

[[download]]
name = "cfg"
url = "https://x/cfg.yml"
dest = "/tmp/cfg.yml"

[[quadlet]]
name = "app"
image = "@{variable.registry}/app@sha256:abc"
env_file = ["@{download.cfg.dest}"]
"#;
        let manifest = parse(content).unwrap();
        let q = &manifest.quadlets[0];
        assert_eq!(q.image, "docker.io/app@sha256:abc");
        assert_eq!(q.env_file, vec!["/tmp/cfg.yml"]);
    }

    #[test]
    fn quadlet_item_pre_renders_blocks() {
        let manifest = parse(
            r#"
[[quadlet]]
name = "traefik"
image = "docker.io/traefik:v3.4@sha256:abc"
socket = ["8080", "8443/tcp", "8443/udp"]
publish = ["9090:9090"]
volume = ["traefik-data:/data:ro"]
env_file = ["/etc/traefik.env"]
"#,
        )
        .unwrap();
        let item = manifest.quadlets[0].item(&QuadletDirs::user("/home/test"));
        assert_eq!(item["name"], "traefik");
        assert_eq!(item["home"], "/home/test");
        assert_eq!(item["systemd_dir"], "/home/test/.config/systemd/user");
        assert_eq!(item["quadlet_dir"], "/home/test/.config/containers/systemd");
        assert_eq!(item["container_name"], "traefik");
        assert_eq!(item["image"], "docker.io/traefik:v3.4@sha256:abc");
        assert_eq!(
            item["listen_lines"],
            "ListenStream=8080\nListenStream=8443\nListenDatagram=8443"
        );
        assert_eq!(item["publish_lines"], "PublishPort=9090:9090");
        assert_eq!(item["volume_lines"], "Volume=traefik-data:/data:ro");
        assert_eq!(item["env_file_lines"], "EnvironmentFile=/etc/traefik.env");
    }

    #[test]
    fn quadlet_item_empty_lists_render_empty_blocks() {
        let manifest =
            parse("[[quadlet]]\nname = \"app\"\nimage = \"docker.io/app@sha256:abc\"\n").unwrap();
        let item = manifest.quadlets[0].item(&QuadletDirs::user("/home/test"));
        assert_eq!(item["listen_lines"], "");
        assert_eq!(item["publish_lines"], "");
    }

    #[test]
    fn quadlet_dirs_system_mode_targets_etc() {
        let dirs = QuadletDirs::system("/root");
        assert_eq!(dirs.home, "/root");
        assert_eq!(dirs.systemd_dir, "/etc/systemd/system");
        assert_eq!(dirs.quadlet_dir, "/etc/containers/systemd");

        let user = QuadletDirs::user("/home/u");
        assert_eq!(user.systemd_dir, "/home/u/.config/systemd/user");
        assert_eq!(user.quadlet_dir, "/home/u/.config/containers/systemd");
    }

    #[test]
    fn parses_systemd_section_as_verb_map() {
        let content = r#"
[systemd]
reload = true
start = ["traefik.socket", "foo.service"]
restart = ["bar.service"]
"#;
        let manifest = parse(content).unwrap();
        assert_eq!(manifest.systemd["reload"], VerbValue::Flag(true));
        assert_eq!(
            manifest.systemd["start"],
            VerbValue::List(vec![
                "traefik.socket".to_string(),
                "foo.service".to_string()
            ])
        );
        assert_eq!(
            manifest.systemd["restart"],
            VerbValue::List(vec!["bar.service".to_string()])
        );
        assert_eq!(manifest.systemd.len(), 3);
    }

    #[test]
    fn systemd_verb_names_are_arbitrary_keys() {
        // ADR-0009: any key is a verb name; the contract validates it later.
        let content = "[systemd]\nmask = [\"x.service\"]\nreload = false\n";
        let manifest = parse(content).unwrap();
        assert_eq!(
            manifest.systemd["mask"],
            VerbValue::List(vec!["x.service".to_string()])
        );
        assert_eq!(manifest.systemd["reload"], VerbValue::Flag(false));
    }

    #[test]
    fn empty_systemd_section_is_empty_map() {
        let manifest = parse("[systemd]\n").unwrap();
        assert!(manifest.systemd.is_empty());
    }

    #[test]
    fn empty_manifest_has_empty_systemd_and_firewalld() {
        let manifest = parse("").unwrap();
        assert!(manifest.systemd.is_empty());
        assert!(manifest.firewalld.is_empty());
        assert!(Manifest::default().systemd.is_empty());
        assert!(Manifest::default().firewalld.is_empty());
    }

    #[test]
    fn systemd_unit_names_resolve_references() {
        let content = r#"
[variable]
svc = "traefik"

[[download]]
name = "app"
url = "https://x/app.unit"
dest = "/tmp/app.unit"

[systemd]
start = ["@{variable.svc}.socket", "@{download.app.dest}"]
"#;
        let manifest = parse(content).unwrap();
        assert_eq!(
            manifest.systemd["start"],
            VerbValue::List(vec![
                "traefik.socket".to_string(),
                "/tmp/app.unit".to_string()
            ])
        );
    }

    #[test]
    fn systemd_unknown_reference_errors() {
        let content = "[systemd]\nstart = [\"@{variable.nope}.socket\"]\n";
        assert!(parse(content).is_err());
    }

    #[test]
    fn systemd_integer_value_is_parse_error() {
        let content = "[systemd]\nreload = 1\n";
        assert!(parse(content).is_err());
    }

    #[test]
    fn systemd_string_value_is_parse_error() {
        let content = "[systemd]\nstart = \"foo.service\"\n";
        assert!(parse(content).is_err());
    }

    #[test]
    fn systemd_subtable_value_is_parse_error() {
        let content = "[systemd.foo]\nbar = 1\n";
        assert!(parse(content).is_err());
    }

    #[test]
    fn parses_firewalld_section_as_verb_map() {
        let content = r#"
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
        let manifest = parse(content).unwrap();
        assert_eq!(manifest.firewalld["reload"], VerbValue::Flag(true));
        let VerbValue::Items(items) = &manifest.firewalld["forward"] else {
            panic!("expected items")
        };
        assert_eq!(items.len(), 3);
        assert_eq!(items[0]["port"], "443");
        assert_eq!(items[0]["proto"], "tcp");
        assert_eq!(items[0]["to_port"], "8443");
        assert_eq!(items[1]["proto"], "udp");
        assert_eq!(items[2]["port"], "80");
        assert_eq!(items[2]["to_port"], "8080");
    }

    #[test]
    fn firewalld_list_value_resolves_references() {
        let content = r#"
[variable]
port = "9091/tcp"

[firewalld]
add-port = ["9090/tcp", "@{variable.port}"]
"#;
        let manifest = parse(content).unwrap();
        assert_eq!(
            manifest.firewalld["add-port"],
            VerbValue::List(vec!["9090/tcp".to_string(), "9091/tcp".to_string()])
        );
    }

    #[test]
    fn firewalld_item_fields_are_stringified() {
        let content = r#"
[firewalld]

[[firewalld.custom]]
port = 8080
enabled = true
label = "lab"
"#;
        let manifest = parse(content).unwrap();
        let VerbValue::Items(items) = &manifest.firewalld["custom"] else {
            panic!("expected items")
        };
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["port"], "8080");
        assert_eq!(items[0]["enabled"], "true");
        assert_eq!(items[0]["label"], "lab");
    }

    #[test]
    fn firewalld_item_with_some_fields_parses() {
        // ADR-0010: fields are no longer required by name; an item missing a
        // placeholder is skipped at plan time, not rejected at parse time.
        let content = "[[firewalld.forward]]\nport = 443\nproto = \"tcp\"\n";
        let manifest = parse(content).unwrap();
        let VerbValue::Items(items) = &manifest.firewalld["forward"] else {
            panic!("expected items")
        };
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].len(), 2);
        assert!(!items[0].contains_key("to_port"));
    }

    #[test]
    fn firewalld_forward_invalid_proto_errors() {
        let content = "[[firewalld.forward]]\nport = 443\nproto = \"sctp\"\nto_port = 8443\n";
        let err = parse(content).unwrap_err();
        assert!(err.to_string().contains("tcp or udp"), "got: {err}");
    }

    #[test]
    fn firewalld_forward_out_of_range_port_errors() {
        for (port, to_port) in [(0, 8443), (443, 0), (70000, 8443)] {
            let content = format!(
                "[[firewalld.forward]]\nport = {port}\nproto = \"tcp\"\nto_port = {to_port}\n"
            );
            let err = parse(&content).unwrap_err();
            assert!(
                err.to_string().contains("port in 1..=65535"),
                "port={port} to_port={to_port} must fail, got: {err}"
            );
        }
    }

    #[test]
    fn firewalld_item_field_rejects_non_scalar_value() {
        let content = "[[firewalld.forward]]\nport = 1.5\nproto = \"tcp\"\nto_port = 8443\n";
        let err = parse(content).unwrap_err();
        assert!(
            err.to_string().contains("string, an integer or a boolean"),
            "got: {err}"
        );
    }

    #[test]
    fn firewalld_integer_value_is_parse_error() {
        assert!(parse("[firewalld]\nreload = 1\n").is_err());
    }

    #[test]
    fn firewalld_string_value_is_parse_error() {
        assert!(parse("[firewalld]\nreload = \"true\"\n").is_err());
    }

    #[test]
    fn firewalld_subtable_value_is_parse_error() {
        assert!(parse("[firewalld.foo]\nbar = 1\n").is_err());
    }

    #[test]
    fn empty_firewalld_section_is_empty_map() {
        let manifest = parse("[firewalld]\n").unwrap();
        assert!(manifest.firewalld.is_empty());
    }

    #[test]
    fn parses_remove_ops() {
        let manifest = crate::manifest::parse(
            "[[file]]\nop = \"remove\"\ndest = \"/tmp/a\"\n\n[[file]]\nop = \"remove-dir\"\ndest = \"/tmp/b\"\n",
        )
        .unwrap();
        let groups = manifest.file_items();
        assert_eq!(groups["remove"][0]["dest"], "/tmp/a");
        assert_eq!(groups["remove-dir"][0]["dest"], "/tmp/b");
    }

    #[test]
    fn remove_op_rejects_other_fields() {
        let content = "[[file]]\nop = \"remove\"\ndest = \"/tmp/a\"\nmode = \"600\"\n";
        assert!(crate::manifest::parse(content).is_err());
    }

    #[test]
    fn managed_block_goes_to_the_block_group() {
        let manifest = crate::manifest::parse(
            "[[file]]\ndest = \"/etc/hosts\"\nmanaged_block = \"apps\"\ncontent = \"10.0.0.5 traefik\"\n",
        )
        .unwrap();
        let groups = manifest.file_items();
        let item = &groups["block"][0];
        assert_eq!(item["dest"], "/etc/hosts");
        assert_eq!(item["block"], "apps");
        assert_eq!(item["content"], "10.0.0.5 traefik");
    }

    #[test]
    fn managed_block_requires_content_and_a_valid_name() {
        let without_content = "[[file]]\ndest = \"/etc/hosts\"\nmanaged_block = \"apps\"\n";
        assert!(crate::manifest::parse(without_content).is_err());
        let bad_name =
            "[[file]]\ndest = \"/etc/hosts\"\nmanaged_block = \"a b\"\ncontent = \"x\"\n";
        assert!(crate::manifest::parse(bad_name).is_err());
        let with_source = "[[file]]\nsource = \"/a\"\ndest = \"/etc/hosts\"\nmanaged_block = \"apps\"\ncontent = \"x\"\n";
        assert!(crate::manifest::parse(with_source).is_err());
    }

    #[test]
    fn recursive_moves_mode_and_owner_to_the_recursive_verbs() {
        let manifest = crate::manifest::parse(
            "[[file]]\nsource = \"/a\"\ndest = \"/b\"\nmode = \"600\"\nowner = \"appmgr\"\nrecursive = true\n",
        )
        .unwrap();
        let groups = manifest.file_items();
        assert_eq!(groups["mode-recursive"][0]["mode"], "600");
        assert_eq!(groups["owner-recursive"][0]["owner"], "appmgr");
        assert!(!groups.contains_key("mode"));
        assert!(!groups.contains_key("owner"));
    }

    #[test]
    fn recursive_requires_mode_or_owner() {
        let content = "[[file]]\nsource = \"/a\"\ndest = \"/b\"\nrecursive = true\n";
        assert!(crate::manifest::parse(content).is_err());
    }

    #[test]
    fn quadlet_absent_state_parses_without_an_image() {
        let manifest =
            crate::manifest::parse("[[quadlet]]\nname = \"app\"\nstate = \"absent\"\n").unwrap();
        assert_eq!(manifest.quadlets[0].state, QuadletState::Absent);
        assert_eq!(manifest.quadlets[0].image, "");
    }

    #[test]
    fn quadlet_present_requires_an_image() {
        assert!(crate::manifest::parse("[[quadlet]]\nname = \"app\"\n").is_err());
    }

    #[test]
    fn quadlet_unknown_state_is_rejected() {
        let content = "[[quadlet]]\nname = \"app\"\nstate = \"gone\"\n";
        assert!(crate::manifest::parse(content).is_err());
    }

    #[test]
    fn parses_quadlet_container_fields() {
        let manifest = crate::manifest::parse(
            r#"
[[quadlet]]
name = "app"
image = "docker.io/library/alpine@sha256:abc"
network = ["services", "container:wg-easy"]
secret = ["db_password:DB_PASSWORD", "tls"]
environment = ["TZ=UTC"]
exec = "/usr/bin/sleep infinity"
auto_update = "registry"
working_dir = "/tmp"

[quadlet.healthcheck]
cmd = "test -f /tmp/healthy"
interval = "10s"
retries = 3
timeout = "5s"
start_period = "2s"
"#,
        )
        .unwrap();
        let entry = &manifest.quadlets[0];
        assert_eq!(entry.network, ["services", "container:wg-easy"]);
        assert_eq!(entry.secret, ["db_password:DB_PASSWORD", "tls"]);
        assert_eq!(entry.environment, ["TZ=UTC"]);
        assert_eq!(entry.exec.as_deref(), Some("/usr/bin/sleep infinity"));
        assert_eq!(entry.auto_update.as_deref(), Some("registry"));
        assert_eq!(entry.working_dir.as_deref(), Some("/tmp"));
        assert_eq!(
            entry.healthcheck,
            Some(QuadletHealthcheck {
                cmd: "test -f /tmp/healthy".to_string(),
                interval: Some("10s".to_string()),
                retries: Some(3),
                timeout: Some("5s".to_string()),
                start_period: Some("2s".to_string()),
            })
        );
    }

    #[test]
    fn rejects_invalid_quadlet_container_fields() {
        for content in [
            "[[quadlet]]\nname = \"app\"\nimage = \"docker.io/x@sha256:abc\"\nnetwork = [\"\"]\n",
            "[[quadlet]]\nname = \"app\"\nimage = \"docker.io/x@sha256:abc\"\nsecret = [\":ENV\"]\n",
            "[[quadlet]]\nname = \"app\"\nimage = \"docker.io/x@sha256:abc\"\nsecret = [\"name:\"]\n",
            "[[quadlet]]\nname = \"app\"\nimage = \"docker.io/x@sha256:abc\"\nenvironment = [\"NOEQUAL\"]\n",
            "[[quadlet]]\nname = \"app\"\nimage = \"docker.io/x@sha256:abc\"\nexec = \"\"\n",
            "[[quadlet]]\nname = \"app\"\nimage = \"docker.io/x@sha256:abc\"\nauto_update = \"never\"\n",
            "[[quadlet]]\nname = \"app\"\nimage = \"docker.io/x@sha256:abc\"\nworking_dir = \"\"\n",
            "[[quadlet]]\nname = \"app\"\nimage = \"docker.io/x@sha256:abc\"\n\n[quadlet.healthcheck]\ncmd = \"\"\n",
            "[[quadlet]]\nname = \"app\"\nimage = \"docker.io/x@sha256:abc\"\n\n[quadlet.healthcheck]\ncmd = \"true\"\ninterval = \"\"\n",
            "[[quadlet]]\nname = \"app\"\nimage = \"docker.io/x@sha256:abc\"\n\n[quadlet.healthcheck]\ncmd = \"true\"\nretries = 0\n",
        ] {
            assert!(
                crate::manifest::parse(content).is_err(),
                "content: {content}"
            );
        }
    }

    #[test]
    fn parses_probe_kinds() {
        let manifest = crate::manifest::parse(
            r#"
[[probe]]
kind = "systemd"
unit = "a.socket"
enabled = true

[[probe]]
kind = "tcp"
host = "127.0.0.1"
port = 443

[[probe]]
kind = "http"
url = "https://example.com/health"

[[probe]]
kind = "dns"
name = "example.com"

[[probe]]
kind = "firewall"
port = "9090/tcp"

[[probe]]
kind = "container"
name = "app"
"#,
        )
        .unwrap();
        assert_eq!(manifest.probes.len(), 6);
        assert_eq!(
            manifest.probes[0],
            ProbeEntry {
                kind: ProbeEntryKind::Systemd {
                    unit: "a.socket".to_string(),
                    enabled: true
                },
                retries: 5,
                delay: 1,
            }
        );
        assert_eq!(
            manifest.probes[1],
            ProbeEntry {
                kind: ProbeEntryKind::Tcp {
                    host: "127.0.0.1".to_string(),
                    port: 443,
                    timeout: 5
                },
                retries: 5,
                delay: 1,
            }
        );
        assert_eq!(
            manifest.probes[4],
            ProbeEntry {
                kind: ProbeEntryKind::FirewallPort {
                    port: "9090/tcp".to_string(),
                    zone: None,
                },
                retries: 5,
                delay: 1,
            }
        );
    }

    #[test]
    fn rejects_invalid_probe_entries() {
        for content in [
            "[[probe]]\nkind = \"tcp\"\nhost = \"127.0.0.1\"\nport = 0\n",
            "[[probe]]\nkind = \"http\"\nurl = \"ftp://example.com\"\n",
            "[[probe]]\nkind = \"firewall\"\nport = \"9090/tcp\"\nservice = \"https\"\n",
            "[[probe]]\nkind = \"firewall\"\n",
            "[[probe]]\nkind = \"firewall\"\nport = \"9090/tcp\"\nzone = \"\"\n",
            "[[probe]]\nkind = \"unknown\"\n",
            "[[probe]]\nkind = \"systemd\"\n",
            "[[probe]]\nkind = \"http\"\nurl = \"https://example.com\"\ncacert = \"\"\n",
            "[[probe]]\nkind = \"tls\"\nhost = \"\"\nport = 443\n",
            "[[probe]]\nkind = \"tls\"\nhost = \"example.com\"\nport = 0\n",
            "[[probe]]\nkind = \"tls\"\nhost = \"example.com\"\nport = 443\nservername = \"\"\n",
            "[[probe]]\nkind = \"tls\"\nhost = \"example.com\"\nport = 443\ncacert = \"\"\n",
            "[[probe]]\nkind = \"tls\"\nhost = \"example.com\"\nport = 443\nmin_days = 0\n",
        ] {
            assert!(
                crate::manifest::parse(content).is_err(),
                "content: {content}"
            );
        }
    }

    #[test]
    fn parses_probe_retries_and_tls() {
        let manifest = crate::manifest::parse(
            r#"
[[probe]]
kind = "tcp"
host = "127.0.0.1"
port = 443
retries = 0
delay = 2

[[probe]]
kind = "http"
url = "https://example.com/health"
cacert = "/etc/isetup/ca.pem"
retries = 10
delay = 3

[[probe]]
kind = "tls"
host = "example.com"
port = 443
servername = "example.com"
cacert = "/etc/isetup/ca.pem"
min_days = 7
retries = 2
"#,
        )
        .unwrap();
        assert_eq!(manifest.probes[0].retries, 0);
        assert_eq!(manifest.probes[0].delay, 2);
        assert_eq!(
            manifest.probes[1].kind,
            ProbeEntryKind::Http {
                url: "https://example.com/health".to_string(),
                timeout: 5,
                cacert: Some("/etc/isetup/ca.pem".to_string()),
            }
        );
        assert_eq!(manifest.probes[1].retries, 10);
        assert_eq!(
            manifest.probes[2].kind,
            ProbeEntryKind::Tls {
                host: "example.com".to_string(),
                port: 443,
                servername: "example.com".to_string(),
                cacert: Some("/etc/isetup/ca.pem".to_string()),
                timeout: 5,
                min_days: 7,
            }
        );
    }

    #[test]
    fn parses_command_entries() {
        let manifest = crate::manifest::parse(
            r#"
[[command]]
description = "Reload nginx"
argv = ["systemctl", "reload", "nginx"]
sudo = true

[[command]]
description = "Initialize the database"
argv = ["/opt/app/bin/migrate"]
creates = "/var/lib/app/.migrated"
unless = ["test", "-f", "/var/lib/app/.provisioned"]
"#,
        )
        .unwrap();
        assert_eq!(manifest.commands.len(), 2);
        assert_eq!(
            manifest.commands[0],
            CommandEntry {
                description: "Reload nginx".to_string(),
                argv: vec!["systemctl".into(), "reload".into(), "nginx".into()],
                sudo: true,
                creates: None,
                unless: None,
            }
        );
        assert!(!manifest.commands[1].sudo);
        assert_eq!(
            manifest.commands[1].creates.as_deref(),
            Some("/var/lib/app/.migrated")
        );
        assert_eq!(
            manifest.commands[1].unless.as_deref().unwrap(),
            ["test", "-f", "/var/lib/app/.provisioned"]
        );
    }

    #[test]
    fn rejects_invalid_command_entries() {
        for content in [
            "[[command]]\ndescription = \"No argv\"\nargv = []\n",
            "[[command]]\ndescription = \"\"\nargv = [\"true\"]\n",
            "[[command]]\ndescription = \"Empty program\"\nargv = [\"\"]\n",
            "[[command]]\ndescription = \"Empty guard\"\nargv = [\"true\"]\nunless = []\n",
            "[[command]]\ndescription = \"Empty guard program\"\nargv = [\"true\"]\nunless = [\"\"]\n",
            "[[command]]\ndescription = \"Empty creates\"\nargv = [\"true\"]\ncreates = \"\"\n",
            "[[command]]\ndescription = \"Unknown field\"\nargv = [\"true\"]\nbogus = 1\n",
        ] {
            assert!(
                crate::manifest::parse(content).is_err(),
                "content: {content}"
            );
        }
    }

    #[test]
    fn resolves_variables_in_commands() {
        let manifest = crate::manifest::parse(
            r#"
[variable]
apps_dir = "/opt/apps"

[[command]]
description = "Initialize @{variable.apps_dir}"
argv = ["@{variable.apps_dir}/bin/init", "--once"]
creates = "@{variable.apps_dir}/.initialized"
"#,
        )
        .unwrap();
        assert_eq!(
            manifest.commands[0].argv,
            vec!["/opt/apps/bin/init", "--once"]
        );
        assert_eq!(manifest.commands[0].description, "Initialize /opt/apps");
        assert_eq!(
            manifest.commands[0].creates.as_deref(),
            Some("/opt/apps/.initialized")
        );
    }

    #[test]
    fn parses_git_entries() {
        let manifest = crate::manifest::parse(
            r#"
[[git]]
repo = "https://example.com/dotfiles.git"
dest = "/opt/dotfiles"
ref = "v2.1.0"
sudo = true

[[git]]
repo = "https://example.com/app.git"
dest = "/opt/app"
"#,
        )
        .unwrap();
        assert_eq!(
            manifest.git[0],
            GitEntry {
                repo: "https://example.com/dotfiles.git".to_string(),
                dest: "/opt/dotfiles".to_string(),
                reference: Some("v2.1.0".to_string()),
                sudo: true,
            }
        );
        assert_eq!(manifest.git[1].reference, None);
        assert!(!manifest.git[1].sudo);
    }

    #[test]
    fn rejects_invalid_git_entries() {
        for content in [
            "[[git]]\ndest = \"/opt/app\"\n",
            "[[git]]\nrepo = \"https://example.com/app.git\"\n",
            "[[git]]\nrepo = \"\"\ndest = \"/opt/app\"\n",
            "[[git]]\nrepo = \"https://example.com/app.git\"\ndest = \"\"\n",
            "[[git]]\nrepo = \"https://example.com/app.git\"\ndest = \"/opt/app\"\nref = \"\"\n",
            "[[git]]\nrepo = \"https://example.com/app.git\"\ndest = \"/opt/app\"\nref = \"--upload-pack=evil\"\n",
            "[[git]]\nrepo = \"https://example.com/app.git\"\ndest = \"/opt/app\"\nbogus = 1\n",
        ] {
            assert!(
                crate::manifest::parse(content).is_err(),
                "content: {content}"
            );
        }
    }

    #[test]
    fn resolves_variables_in_git() {
        let manifest = crate::manifest::parse(
            r#"
[variable]
src_dir = "/home/app/src"

[[git]]
repo = "https://example.com/app.git"
dest = "@{variable.src_dir}/app"
ref = "main"
"#,
        )
        .unwrap();
        assert_eq!(manifest.git[0].dest, "/home/app/src/app");
        assert_eq!(manifest.git[0].reference.as_deref(), Some("main"));
    }

    #[test]
    fn parses_restic_entries() {
        let manifest = crate::manifest::parse(
            r#"
[[restic]]
name = "atna"
repository = "/srv/restic/atna"
password_file = "/root/restic.pass"
paths = ["/etc/atna", "/home/appmgr"]
exclude = ["*.tmp"]
keep_daily = 7
keep_weekly = 4
check = true
schedule = "daily"
"#,
        )
        .unwrap();
        assert_eq!(
            manifest.restic[0],
            ResticEntry {
                name: "atna".to_string(),
                state: ResticState::Present,
                repository: "/srv/restic/atna".to_string(),
                password_file: "/root/restic.pass".to_string(),
                paths: vec!["/etc/atna".to_string(), "/home/appmgr".to_string()],
                exclude: vec!["*.tmp".to_string()],
                keep_daily: Some(7),
                keep_weekly: Some(4),
                keep_monthly: None,
                check: true,
                schedule: Some("daily".to_string()),
            }
        );
    }

    #[test]
    fn parses_an_absent_restic_entry_with_only_its_name() {
        let manifest =
            crate::manifest::parse("[[restic]]\nname = \"atna\"\nstate = \"absent\"\n").unwrap();
        assert_eq!(manifest.restic[0].state, ResticState::Absent);
        assert!(manifest.restic[0].repository.is_empty());
        assert!(manifest.restic[0].paths.is_empty());
    }

    #[test]
    fn a_present_restic_entry_requires_a_repository_and_password() {
        for content in [
            "[[restic]]\nname = \"atna\"\npassword_file = \"/p\"\npaths = [\"/d\"]\n",
            "[[restic]]\nname = \"atna\"\nrepository = \"/r\"\npaths = [\"/d\"]\n",
        ] {
            assert!(
                crate::manifest::parse(content).is_err(),
                "content: {content}"
            );
        }
    }

    #[test]
    fn rejects_invalid_restic_entries() {
        for content in [
            "[[restic]]\nname = \"\"\nrepository = \"/r\"\npassword_file = \"/p\"\npaths = [\"/d\"]\n",
            "[[restic]]\nname = \"x\"\nrepository = \"\"\npassword_file = \"/p\"\npaths = [\"/d\"]\n",
            "[[restic]]\nname = \"x\"\nrepository = \"/r\"\npassword_file = \"relative\"\npaths = [\"/d\"]\n",
            "[[restic]]\nname = \"x\"\nrepository = \"/r\"\npassword_file = \"/p\"\npaths = []\n",
            "[[restic]]\nname = \"x\"\nrepository = \"/r\"\npassword_file = \"/p\"\npaths = [\"relative\"]\n",
            "[[restic]]\nname = \"x\"\nrepository = \"/r\"\npassword_file = \"/p\"\npaths = [\"/d\"]\nexclude = [\"\"]\n",
            "[[restic]]\nname = \"x\"\nrepository = \"/r\"\npassword_file = \"/p\"\npaths = [\"/d\"]\nkeep_daily = 0\n",
            "[[restic]]\nname = \"x\"\nrepository = \"/r\"\npassword_file = \"/p\"\npaths = [\"/d\"]\nschedule = \"\"\n",
            "[[restic]]\nname = \"x\"\nrepository = \"/r\"\npassword_file = \"/p\"\npaths = [\"/d\"]\nbogus = 1\n",
        ] {
            assert!(
                crate::manifest::parse(content).is_err(),
                "content: {content}"
            );
        }
    }

    #[test]
    fn resolves_variables_in_restic() {
        let manifest = crate::manifest::parse(
            r#"
[variable]
data_dir = "/srv/data"

[[restic]]
name = "atna"
repository = "@{variable.data_dir}/repo"
password_file = "/root/restic.pass"
paths = ["@{variable.data_dir}"]
"#,
        )
        .unwrap();
        assert_eq!(manifest.restic[0].repository, "/srv/data/repo");
        assert_eq!(manifest.restic[0].paths, ["/srv/data"]);
    }

    #[test]
    fn parses_tls_entries() {
        let manifest = crate::manifest::parse(
            r#"
[[tls]]
kind = "root"
name = "atna-root"
dir = "/etc/atna/tls"
trust = true

[[tls]]
kind = "leaf"
name = "wildcard"
dir = "/etc/atna/tls"
ca = "atna-root"
common_name = "*.atnasuite.internal"
san = ["DNS:*.atnasuite.internal", "DNS:atnasuite.internal"]
days = 825
renew_days = 30
key_type = "ec"
"#,
        )
        .unwrap();
        assert_eq!(
            manifest.tls[0],
            TlsEntry {
                kind: TlsKind::Root,
                name: "atna-root".to_string(),
                dir: "/etc/atna/tls".to_string(),
                common_name: "atna-root".to_string(),
                san: Vec::new(),
                ca: None,
                days: 3650,
                renew_days: 0,
                key_type: TlsKeyType::Rsa,
                key_bits: 4096,
                config: None,
                trust: true,
                owner: None,
                restart: Vec::new(),
            }
        );
        assert_eq!(manifest.tls[1].kind, TlsKind::Leaf);
        assert_eq!(manifest.tls[1].key_type, TlsKeyType::Ec);
        assert_eq!(manifest.tls[1].ca.as_deref(), Some("atna-root"));
        assert_eq!(manifest.tls[1].days, 825);
        assert_eq!(manifest.tls[1].renew_days, 30);
    }

    #[test]
    fn rejects_invalid_tls_entries() {
        for content in [
            "[[tls]]\nkind = \"other\"\nname = \"x\"\ndir = \"/etc/x\"\n",
            "[[tls]]\nkind = \"root\"\nname = \"\"\ndir = \"/etc/x\"\n",
            "[[tls]]\nkind = \"root\"\nname = \"x\"\ndir = \"relative\"\n",
            "[[tls]]\nkind = \"root\"\nname = \"x\"\ndir = \"/etc/x\"\ndays = 0\n",
            "[[tls]]\nkind = \"root\"\nname = \"x\"\ndir = \"/etc/x\"\nca = \"y\"\n",
            "[[tls]]\nkind = \"root\"\nname = \"x\"\ndir = \"/etc/x\"\nsan = [\"DNS:x\"]\n",
            "[[tls]]\nkind = \"root\"\nname = \"x\"\ndir = \"/etc/x\"\nrenew_days = 3\n",
            "[[tls]]\nkind = \"leaf\"\nname = \"x\"\ndir = \"/etc/x\"\nsan = [\"DNS:x\"]\n",
            "[[tls]]\nkind = \"leaf\"\nname = \"x\"\ndir = \"/etc/x\"\nca = \"ca\"\n",
            "[[tls]]\nkind = \"leaf\"\nname = \"x\"\ndir = \"/etc/x\"\nca = \"x\"\nsan = [\"DNS:x\"]\n",
            "[[tls]]\nkind = \"leaf\"\nname = \"x\"\ndir = \"/etc/x\"\nca = \"ca\"\nsan = [\"DNS:x\"]\ndays = 10\nrenew_days = 10\n",
            "[[tls]]\nkind = \"leaf\"\nname = \"x\"\ndir = \"/etc/x\"\nca = \"ca\"\nsan = [\"DNS:x\"]\ntrust = true\n",
            "[[tls]]\nkind = \"root\"\nname = \"x\"\ndir = \"/etc/x\"\nkey_type = \"dsa\"\n",
            "[[tls]]\nkind = \"root\"\nname = \"x\"\ndir = \"/etc/x\"\nkey_type = \"ec\"\nkey_bits = 2048\n",
            "[[tls]]\nkind = \"root\"\nname = \"x\"\ndir = \"/etc/x\"\nconfig = \"relative.cnf\"\n",
            "[[tls]]\nkind = \"root\"\nname = \"x\"\ndir = \"/etc/x\"\nbogus = 1\n",
            "[[tls]]\nkind = \"root\"\nname = \"x\"\ndir = \"/etc/x\"\nowner = \"appmgr:appmgr\"\n",
            "[[tls]]\nkind = \"leaf\"\nname = \"x\"\ndir = \"/etc/x\"\nca = \"ca\"\nsan = [\"DNS:x\"]\nowner = \"\"\n",
            "[[tls]]\nkind = \"leaf\"\nname = \"x\"\ndir = \"/etc/x\"\nca = \"ca\"\nsan = [\"DNS:x\"]\nowner = \"-bad\"\n",
        ] {
            assert!(
                crate::manifest::parse(content).is_err(),
                "content: {content}"
            );
        }
    }

    #[test]
    fn resolves_variables_in_tls() {
        let manifest = crate::manifest::parse(
            r#"
[variable]
tls_dir = "/etc/atna/tls"

[[tls]]
kind = "root"
name = "atna-root"
dir = "@{variable.tls_dir}"
"#,
        )
        .unwrap();
        assert_eq!(manifest.tls[0].dir, "/etc/atna/tls");
    }

    #[test]
    fn parses_the_podman_section() {
        let digest = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let manifest = crate::manifest::parse(&format!(
            r#"
[[podman.network]]
name = "services"
subnet = "10.89.0.0/24"

[[podman.secret]]
name = "registry_password"
file = "/root/registry.pass"

[[podman.login]]
registry = "registry.atnasuite.internal:9443"
username = "atna"
password_file = "/root/registry.pass"

[[podman.build]]
context = "/opt/atna/bind"
tag = "localhost/atna-bind:1.0.0"

[[podman.build]]
context = "/opt/other"
containerfile = "Dockerfile"
tag = "localhost/other:1"
force = true
digest = "sha256:abc"

[[podman.pull]]
image = "docker.io/library/alpine@sha256:{digest}"
"#
        ))
        .unwrap();

        assert_eq!(
            manifest.podman.networks[0],
            PodmanNetwork {
                name: "services".to_string(),
                subnet: Some("10.89.0.0/24".to_string()),
            }
        );
        assert_eq!(
            manifest.podman.secrets[0],
            PodmanSecret {
                name: "registry_password".to_string(),
                file: "/root/registry.pass".to_string(),
            }
        );
        assert_eq!(
            manifest.podman.logins[0],
            PodmanLogin {
                registry: "registry.atnasuite.internal:9443".to_string(),
                username: "atna".to_string(),
                password_file: "/root/registry.pass".to_string(),
                ca_cert: None,
            }
        );
        assert_eq!(
            manifest.podman.builds[0],
            PodmanBuild {
                context: "/opt/atna/bind".to_string(),
                containerfile: "Containerfile".to_string(),
                tag: "localhost/atna-bind:1.0.0".to_string(),
                force: false,
                digest: None,
            }
        );
        assert!(manifest.podman.builds[1].force);
        assert_eq!(
            manifest.podman.builds[1].containerfile.as_str(),
            "Dockerfile"
        );
        assert_eq!(
            manifest.podman.pulls[0],
            PodmanPull {
                image: format!("docker.io/library/alpine@sha256:{digest}"),
                digest: format!("sha256:{digest}"),
            }
        );
        assert!(!manifest.podman.is_empty());
    }

    #[test]
    fn rejects_invalid_podman_entries() {
        for content in [
            "[[podman.network]]\nname = \"\"\n",
            "[[podman.network]]\nname = \"services\"\nsubnet = \"\"\n",
            "[[podman.network]]\nname = \"services\"\nbogus = 1\n",
            "[[podman.secret]]\nname = \"\"\nfile = \"/x\"\n",
            "[[podman.secret]]\nname = \"s\"\nfile = \"\"\n",
            "[[podman.login]]\nregistry = \"\"\nusername = \"u\"\npassword_file = \"/x\"\n",
            "[[podman.login]]\nregistry = \"r\"\nusername = \"\"\npassword_file = \"/x\"\n",
            "[[podman.login]]\nregistry = \"r\"\nusername = \"u\"\npassword_file = \"\"\n",
            "[[podman.build]]\ncontext = \"\"\ntag = \"t\"\n",
            "[[podman.build]]\ncontext = \"/c\"\ntag = \"\"\n",
            "[[podman.build]]\ncontext = \"/c\"\ntag = \"t\"\ncontainerfile = \"\"\n",
            "[[podman.build]]\ncontext = \"/c\"\ntag = \"t\"\ndigest = \"\"\n",
            "[[podman.pull]]\nimage = \"docker.io/library/alpine:latest\"\n",
            "[[podman.pull]]\nimage = \"docker.io/library/alpine@sha256:abc\"\n",
            "[[podman.pull]]\nimage = \"docker.io/library/alpine@sha256:zz\"\n",
            "[[podman.pull]]\nimage = \"docker.io/library/alpine@sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\"\nbogus = 1\n",
            "[podman]\nbogus = 1\n",
        ] {
            assert!(
                crate::manifest::parse(content).is_err(),
                "content: {content}"
            );
        }
    }

    #[test]
    fn podman_login_ca_is_validated() {
        let manifest = crate::manifest::parse(
            r#"
[[podman.login]]
registry = "registry.example:9443"
username = "atna"
password_file = "/root/registry.pass"
cacert = "/etc/atna/ca.crt"
"#,
        )
        .unwrap();
        assert_eq!(
            manifest.podman.logins[0].ca_cert.as_deref(),
            Some("/etc/atna/ca.crt")
        );
        for content in [
            "[[podman.login]]\nregistry = \"registry.example\"\nusername = \"u\"\npassword_file = \"/p\"\ncacert = \"relative.crt\"\n",
            "[[podman.login]]\nregistry = \"registry.example\"\nusername = \"u\"\npassword_file = \"/p\"\ncacert = \"\"\n",
            "[[podman.login]]\nregistry = \"registry/example\"\nusername = \"u\"\npassword_file = \"/p\"\n",
        ] {
            assert!(
                crate::manifest::parse(content).is_err(),
                "content: {content}"
            );
        }
    }

    #[test]
    fn resolves_variables_in_podman() {
        let manifest = crate::manifest::parse(
            r#"
[variable]
apps_dir = "/opt/apps"

[[podman.secret]]
name = "token"
file = "@{variable.apps_dir}/token"

[[podman.build]]
context = "@{variable.apps_dir}/bind"
tag = "localhost/bind:1"

[[podman.pull]]
image = "docker.io/library/alpine@sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
"#,
        )
        .unwrap();
        assert_eq!(manifest.podman.secrets[0].file, "/opt/apps/token");
        assert_eq!(manifest.podman.builds[0].context, "/opt/apps/bind");
    }

    #[test]
    fn parses_users_section_as_verb_map() {
        let content = r#"
[users]
group = ["docker"]

[[users.user]]
name = "appmgr"

[[users.user-uid]]
name = "appmgr"
uid = 1500
"#;
        let manifest = parse(content).unwrap();
        assert_eq!(
            manifest.users["group"],
            VerbValue::List(vec!["docker".to_string()])
        );
        assert_eq!(
            manifest.users["user"],
            VerbValue::Items(vec![BTreeMap::from([(
                "name".to_string(),
                "appmgr".to_string()
            )])])
        );
        let VerbValue::Items(items) = &manifest.users["user-uid"] else {
            panic!("expected items")
        };
        assert_eq!(items[0]["name"], "appmgr");
        // An integer item field is stringified like every other item field.
        assert_eq!(items[0]["uid"], "1500");
    }

    #[test]
    fn users_refs_resolve_at_parse() {
        let content = r#"
[variable]
svc = "appmgr"

[[users.user]]
name = "@{variable.svc}"
"#;
        let manifest = parse(content).unwrap();
        let VerbValue::Items(items) = &manifest.users["user"] else {
            panic!("expected items")
        };
        assert_eq!(items[0]["name"], "appmgr");
    }

    #[test]
    fn users_integer_value_is_parse_error() {
        assert!(parse("[users]\nuser = 1\n").is_err());
    }

    #[test]
    fn empty_users_section_is_empty_map() {
        let manifest = parse("[users]\n").unwrap();
        assert!(manifest.users.is_empty());
    }

    #[test]
    fn parses_manifest_target_user() {
        let manifest = parse("target_user = \"appmgr\"\n").unwrap();
        assert_eq!(
            manifest.target_user,
            Some(TargetSetting::User("appmgr".to_string()))
        );
    }

    #[test]
    fn manifest_target_user_off_disables_the_default() {
        let manifest = parse("target_user = false\n").unwrap();
        assert_eq!(manifest.target_user, Some(TargetSetting::Off));
    }

    #[test]
    fn manifest_target_user_true_is_rejected() {
        let err = parse("target_user = true\n").unwrap_err();
        assert!(err.to_string().contains("target_user"), "got: {err}");
    }

    #[test]
    fn manifest_target_user_resolves_variables() {
        let manifest =
            parse("target_user = \"@{variable.app_user}\"\n\n[variable]\napp_user = \"appmgr\"\n")
                .unwrap();
        assert_eq!(
            manifest.target_user,
            Some(TargetSetting::User("appmgr".to_string()))
        );
    }

    #[test]
    fn manifest_target_user_rejects_an_invalid_name() {
        assert!(parse("target_user = \"--service=files\"\n").is_err());
    }

    #[test]
    fn manifest_target_user_defaults_to_none() {
        assert!(parse("").unwrap().target_user.is_none());
    }

    #[test]
    fn manifest_target_user_must_be_a_string() {
        assert!(parse("target_user = 1\n").is_err());
    }

    #[test]
    fn parses_manifest_user_mode() {
        assert_eq!(parse("user_mode = false\n").unwrap().user_mode, Some(false));
        assert_eq!(parse("").unwrap().user_mode, None);
    }

    #[test]
    fn manifest_user_mode_must_be_a_bool() {
        assert!(parse("user_mode = \"false\"\n").is_err());
    }

    #[test]
    fn target_dirs_use_root_owned_system_paths() {
        let dirs = QuadletDirs::target("/home/appmgr", 4711);
        assert_eq!(dirs.home, "/home/appmgr");
        assert_eq!(dirs.systemd_dir, "/etc/systemd/user");
        assert_eq!(dirs.quadlet_dir, "/etc/containers/systemd/users/4711");
    }
}
