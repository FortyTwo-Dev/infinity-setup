# Plan — v1 and the real deployment

Roadmap and notes for the first stable version and for the Rocky Linux 10
deployment it must support. This is a living document; it complements the ADRs
in `docs/decisions/` (which record *why*) by recording *what* remains.

## Vision

A Rust CLI that automates the installation and configuration of Linux machines
(desktop and server) across distributions, driven by a declarative `.isetup`
manifest. Modules translate the manifest into concrete argv steps; the commands
live in `templates/` (contract + per-distro scripts) or in the module when the
argv is distribution-independent.

## Current state

- Rust CLI: `detect`, `check`, `plan`, `apply`; several manifests per command,
  a two-pass preflight, `--config` and `--distro`.
- Manifest: packages (with per-distro overrides), users, download, extract, git,
  file (copy/move/symlink/mkdir/remove/remove-dir, managed blocks, recursive
  mode/owner), podman (network/secret/login/build/pull), quadlet (socket,
  container, per-entry network/secret/healthcheck/environment/exec/auto_update/
  working_dir, `state = "absent"`), systemd (verb map, `restart-if-changed`),
  firewalld (default and explicit zones, masquerade, forward), command (explicit
  argv, guards), probe (systemd/tcp/http/tls/dns/firewall/container, retries,
  internal CA, certificate expiry), cleanup.
- Target mode: `target_user` / `user_mode` per manifest, rootless target session
  with `runuser`, HOME, XDG/DBUS and the registry auth file; rootful uses sudo.
- Reliability: argv tokenizer, `creates`/`unless` guards, write-if-changed,
  0644/0755 modes, idempotent probes, digest-pinned pulls, secret stdin,
  two-pass preflight, restart only after a changed write.
- Tests: unit tests per module and feature; e2e scripts run in QEMU VMs for
  fedora, rocky, ubuntu, debian and arch (`scripts/vm-test.sh`). The Rocky 10
  suite covers file, command, git, download, extract, users, systemd, probe,
  quadlet, firewalld, preflight, podman and target-user.
- ADRs 0013–0019 are accepted; 0020–0025 are implemented and await validation.

## Deploy-ready definition

A root run, one config, several manifests, must be able to:

1. create `appmgr` (system, nologin, locked, subuid/subgid, linger);
2. create the podman `services` network, the secrets, build BIND and log in to
   the registry in `appmgr`'s session;
3. generate the CA and the wildcard, deploy BIND/Traefik/registry/apps as
   rootless targeted units;
4. open the host ports in the right firewalld zone;
5. verify with probes (service, port, HTTP/TLS, DNS, firewall, container) with
   retries;
6. survive a reboot;
7. fail without a half-applied state when a later manifest is invalid;
8. uninstall in order: stop/disable, quadlet `absent` cleanup, then remove the
   account in a second manifest.

Items 1, 2, 4, 5, 6 (via systemd), 7 and 8 are implemented and tested on Rocky.
Item 3 still needs the TLS/CA generation step (the typed module or the official
templates described below).

## Remaining work

### TLS / CA

Generate a root CA and a wildcard leaf, with SAN for the zone and `*.zone`,
keys 0600, renewal of the leaf from the existing root, trust in the system
store, and a reload of Traefik. A typed module is preferred; if it stays a
command template, it must be official and documented. The certificates must be
generated before `quadlet` (a separate manifest is the current workaround, as
`[[command]]` runs after `quadlet` in the same manifest).

### restic

Init, backup, forget/prune, check, restore; repository and password from files,
never in the plan; retention; a systemd timer; a restore test. Typed module or
official templates.

### Extensions

- packages: EPEL/CRB/COPR/PPA repositories, pinned versions, groupinstall, hold,
  local RPM.
- extract: 7z and other formats.
- download: auth/headers (secrets from files), retries, checksums other than
  sha256.
- git: credentials, submodules, shallow clone — only if needed.

### Documentation and release

- README and `--help` kept in sync with every section and multi-manifest order.
- Uninstall order, `command`/`git` target limitation, restart-if-changed scope,
  podman login order documented.
- Accept or correct ADRs 0020–0025.
- `develop` → `main`, tag `v1.0.0`, after the deploy-ready definition holds.

## Known limitations

- `[[command]]` and `[[git]]` run as the invoking identity, not in a
  `target_user` session.
- `plan a b` cannot resolve a target that `a` creates (validation uses a
  synthetic target; use `check a b` or apply).
- `restart-if-changed` is global to the apply and tracks file/quadlet writes,
  not command side effects.
- podman login is an early step: the registry must be running from an earlier
  manifest (`apply registry.isetup apps.isetup`).
- The firewalld zones are explicit verbs; a custom zone is a command or a future
  feature. Rich rules have no zone verb yet.
- A local registry with a self-signed certificate needs its CA in the target's
  `~/.config/containers/certs.d`.
