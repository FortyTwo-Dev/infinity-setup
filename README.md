# infinity-setup

A Rust CLI that automates the setup and configuration of Linux machines
(desktop and server), across distributions, driven by a declarative
`.isetup` manifest.

## Concept

Instead of one large script per machine or per distribution, a manifest
declares *what* a machine should have, and modules translate that intent into
concrete commands for each distribution's package manager.

```toml
# example.isetup
[packages]
update = true
install = ["git", "curl", "htop"]

[packages.distro.arch]
install = ["git", "curl", "htop", "base-devel"]
```

A manifest can target another account's rootless session with
`target_user = "appmgr"` at the top of the file, or `target_user = false` to
ignore the machine default from the config. A `user_mode` key overrides the
config's rootless/rootful choice for that manifest.

The commands themselves live outside the code, in `templates/`: a
`contract.toml` declares the supported distributions and verbs, while
per-package-manager templates (`dnf.sh`, `apt.sh`, `pacman.sh`) carry the
concrete commands.

See `docs/` for conventions, architecture decisions, testing policy, and git
workflow.

## Manifest sections

Each section is optional; `example.isetup` documents every field and the ADRs in
`docs/decisions/` record the design.

- `[packages]` and `[packages.distro.<id>]` — update, upgrade, install, remove,
  autoremove, EPEL/CRB/COPR/PPA repositories, with per-distribution overrides.
- `[[users.*]]` — groups, system and login accounts, uid/gid, home, shell,
  subordinate ids, linger, removal.
- `[[download]]`, `[[extract]]`, `[[git]]` — fetch a file (headers, a curl config
  file, retries, SHA256/SHA512), an archive (tar, zip, 7z) or a repository; git
  converges a checkout at a branch, tag or commit.
- `[[tls]]` — an internal root CA and leaf certificates (SAN, 0600 keys,
  renewal, distribution trust, optional OpenSSL config).
- `[podman]` — networks, secrets, registry logins, builds and digest-pinned
  pulls in the target account's rootless storage. Secrets are read from files
  and piped on stdin; they never appear in the manifest, the plan or the logs.
- `[[file]]` — copy, move, symlink, mkdir, remove, remove-dir, inline content,
  managed block, mode/owner (recursive when asked).
- `[[quadlet]]`, `[systemd]` — container units (with network, secrets,
  healthcheck, environment, exec, auto_update, working_dir) and the systemd
  verbs (reload/enable/start/restart/restart-if-changed/stop/disable/status/
  is-active/is-enabled).
- `[firewalld]` — permanent ports, services, forward ports, rich rules,
  masquerade and queries, including explicit zone-scoped rules.
- `[[command]]` — a one-off command with an explicit argv (no shell string),
  `sudo`, and `creates`/`unless` guards.
- `[[restic]]` — repository, backup, retention, check and an optional
  systemd timer; the password is read from a file, restore stays manual.
- `[[probe]]` — strict systemd, TCP, HTTP(S), TLS (chain, hostname and
  expiry), DNS, firewall and container checks; retries/delay on every probe,
  an optional internal CA; a failing probe stops the apply.

## Multiple manifests

`plan`, `apply` and `check` accept several manifests and process them in order:

```bash
infinity-setup check bootstrap.isetup apps.isetup
infinity-setup apply bootstrap.isetup apps.isetup
```

Before the first effect, every plan and template is validated, and `apply`
also checks the runtime inputs it can see (file sources, build contexts,
password/config files, CA certificates). A path produced by one of the
manifests is accepted; a path created by a `[[command]]` is invisible. A later
manifest may target an account an earlier one creates: validation uses a
synthetic target, then apply resolves the real account.

The uninstall order is explicit: `[systemd]` stop/disable, then a
`[[quadlet]]` entry with `state = "absent"` (removed by the cleanup phase after
systemd), then the account removal in a second manifest, because `[users]` runs
before systemd.

A TLS `restart` needs the consumer unit to exist: use
`[systemd] restart-if-changed` on a first deploy, and a TLS-only renewal
manifest (with `restart`) afterwards. The TLS module runs before
`quadlet`/`systemd`, so a `restart` in a first-deploy manifest would target a
unit that does not exist yet.

`[[command]]` and `[[git]]` run as the invoking identity, not in a
`target_user` session; `[podman]`, `[systemd]` and `[[probe]]` enter the target
session when the manifest targets one.

## Usage

```
infinity-setup detect                      # print the detected distribution
infinity-setup plan <manifest.isetup>       # print what would run
infinity-setup apply <manifest.isetup>      # actually run it
infinity-setup check <manifest.isetup>      # validate manifest + templates, run nothing
```

Add `--distro <id>` to `plan`, `apply` or `check` to override the detected
distribution.

## Development

- `cargo build`
- `cargo test`

### Testing on real distributions (QEMU VMs)

`scripts/vm-test.sh` boots a cloud VM with QEMU/KVM and runs
`detect` / `plan` / `apply` inside it. Base images and VM disks live in
`vms/` (git-ignored); nothing is installed on the host.

```bash
scripts/vm-test.sh up fedora      # download image, boot VM, copy payload (ports: fedora 2222, ubuntu 2223, debian 2224, arch 2225, rocky 2226)
scripts/vm-test.sh test fedora    # detect + plan + apply inside the VM
scripts/vm-test.sh ssh fedora     # open a shell in the VM
scripts/vm-test.sh down fedora    # stop the VM
scripts/vm-test.sh status         # list running VMs
```

Supported distros: `fedora`, `rocky`, `ubuntu`, `debian`, `arch`.

Read `AGENTS.md` before contributing.
