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
- Manifest: packages (with per-distro overrides and EPEL/CRB/COPR/PPA
  repositories), users, download, extract, git,
  tls (root/leaf, SAN, renewal, trust, OpenSSL config), restic (init/backup/
  retention/check/timer), file (copy/move/symlink/
  mkdir/remove/remove-dir, managed blocks, recursive mode/owner), podman
  (network/secret/login/build/pull), quadlet (socket,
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

Items 1 to 8 are implemented and tested on Rocky, including the TLS/CA
generation, trust and leaf renewal.

## Remaining work

### TLS / CA — done

A typed module generates the root CA and leaf, with SAN, 0600 keys, renewal,
distribution trust and an optional OpenSSL config. The advanced cases
(intermediate CA, HSM, CRL/OCSP) stay `[[command]]`; reloading the consumer is
explicit (`restart`/`restart-if-changed`).

### restic — done

A typed module initializes, backs up, applies retention, checks and installs a
systemd timer; the password is read by restic from a file. Restore is an
operator command, tested by the e2e.

### Extensions

- packages: pinned versions, groupinstall, hold, local RPM (repositories are
  done, ADR-0028).
- extract: other formats beyond tar/zip/7z.
- download: other checksum algorithms and a typed auth option beyond the curl
  config file.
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
  synthetic target; use `check a b` or apply). The apply runtime preflight is
  best-effort: a file created by a `[[command]]` is invisible.
- `restart-if-changed` is global to the apply and tracks file/quadlet writes,
  not command side effects.
- podman login is an early step: the registry must be running from an earlier
  manifest (`apply registry.isetup apps.isetup`).
- The firewalld zones are explicit verbs; a custom zone is a command or a future
  feature. Rich rules have no zone verb yet.
- A local registry with a self-signed certificate needs its CA in the target's
  `~/.config/containers/certs.d`.
- A TLS root is create-only; replacing it is a manual removal. A leaf renewal
  reloads the consumer only through the explicit `restart` list, which requires
  the unit to exist (first deploy: `[systemd] restart-if-changed`).
- A restic backup runs on every apply; the timer units are rootful and are not
  removed by an absent entry.
