# ADR-0012 : Target user for rootless quadlet and systemd units

- **Status** : `proposed`
- **Date** : 2026-12-01

## Validation

| Field        | Value |
|--------------|-------|
| Validated    | no    |
| Validated by | -     |
| Validated on | -     |

## Context

The VPS bootstrap runs as a sudoers account (`rocky`) through `sudo`, so the
process is root. The applications must run as a dedicated unprivileged account
(`appmgr`), created by the `[users]` module (ADR-0011), with rootless Podman and
Quadlet.

Today `quadlet` writes its units under the invoking user's `$HOME`, and
`systemd` drives `systemctl --user` of the invoking user. From a root run that
is the wrong session: the units would land in `/root/.config/` and the root
manager would be told to reload them.

The target must therefore be expressed as manifest data, and — for `quadlet`
and `systemd` — root must never write into a directory the target account
controls: an unprivileged account can place a symlink under its own home, and a
later root run that follows it (to write or `chown`) escalates that account to
root. The units belong in root-owned system paths that the target's rootless
manager reads. The other modules keep their existing semantics; a `[[file]]`
entry pointed into a home by a manifest is the manifest author's responsibility.

The bootstrap is naturally two manifests — one that creates the account, one
that targets it for the applications — and one command may process several
manifests in order.

## Decision

**1. `target_user` is a top-level manifest key; the config value is the machine
default.** The manifest wins, the config applies when the manifest omits it, and
there is no CLI flag: `--user` would collide with `systemctl --user` and the
target is a property of the run, not of one invocation. `target_user` implies
the rootless mode: setting it together with `user_mode = false` is an error,
because there is no user manager to target in rootful mode. One target per
manifest; several accounts mean several manifests, which one `apply` can run in
order.

**2. Several manifests are processed in order.** `apply a.isetup b.isetup`
loads, plans and applies `a` completely, then does the same for `b`. A manifest
that creates the account (no `target_user`, only `[users]`) followed by one that
targets it therefore works in a single command. A **single** manifest that both
creates and targets the account in the same plan does not: the registry order is
the order of plan construction, not execution, so the target is resolved before
the `[users]` steps run. `plan` and `check` do not apply anything, so a target
created by an earlier manifest must already exist for them.

**3. The account is resolved with `getent passwd -- <name>` at plan time.** A
new `TargetUser { name, uid, home }` type parses the passwd line. The name is
validated (non-empty, no leading `-`, no `:`/`/`/`\`, no whitespace or control
character) and the returned login must equal the requested one; an unknown
account is a hard error naming it, before any step is built. `--` stops a value
starting with `-` from becoming a `getent` option, and the lookup follows the
host's NSS (LDAP, sssd) instead of reading `/etc/passwd`.

**4. `quadlet` writes root-owned system units, never into the home.** With a
target, the placeholders resolve to:

- `quadlet_dir` = `/etc/containers/systemd/users/<uid>` — the per-uid rootless
  search path of the Quadlet generator, read by that account's user manager;
- `systemd_dir` = `/etc/systemd/user` — the system-wide user unit directory,
  read by every user manager.

No `owner` is set and the runner performs no `chown`: the files are root-owned,
and the account cannot replace them with a symlink. The `home` placeholder stays
the target's passwd home, for volumes and environment files. The native socket
in `/etc/systemd/user` is visible to every user manager; names must therefore be
unique on the host, which a single target per manifest makes manageable. The
shipped `templates/quadlet/app.unit` no longer installs a socket-activated
container at `default.target`: the service started at boot before its socket,
and the socket refused to listen. The socket activates the service on the first
connection. A non-socket container therefore starts only when a `[systemd]`
verb starts it; a manifest that wants such a service at boot adds the
`[Install] WantedBy=default.target` section to its copied template.

**5. `systemd` drives the target's user manager.** With a target, the module
renders `user.sh` and runs, in order:

1. `loginctl enable-linger <name>` — idempotent, also run by `user-linger`;
2. `systemctl start user@<uid>.service` — starts the account's manager and
   returns once it is active, so the next command does not race it;
3. each verb as
   `runuser -u <name> -- env XDG_RUNTIME_DIR=/run/user/<uid>
   DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/<uid>/bus <command>`.

`runuser` (util-linux) is used rather than `machinectl shell` (no
systemd-machined dependency) or `sudo -u` (no extra sudoers rule). The step is
built with `sudo = false` and `shell = false`; when the original template needed
a shell, `sh -c <command>` is passed to `runuser` so the operators stay inside
the target session. A manifest whose `[systemd]` section is empty is returned
before the target is resolved, so a bootstrap manifest is not blocked by a
machine-wide default; the preflight is emitted only when at least one step
renders.

**6. `apply` requires root when the effective target is set.** It writes
root-owned system paths and calls `runuser`; `main` checks the effective uid
before running and fails with a clear message otherwise. `plan` and `check` stay
unprivileged: they only resolve the account and render steps.

**7. Verification.** Unit tests cover the passwd parser and name validation, the
config rules, the manifest/config precedence, the system paths in `quadlet`, and
the preflight plus `runuser` wrapping in `systemd` (including the `sh -c`
branch); the target is injected as a `TargetUser` fixture, so the module tests
do not read the account database. `tests/vm/e2e-target-user.sh` applies a
bootstrap manifest and an apps manifest in one command, with a config that
names a different account to prove the manifest wins, then asserts the
root-owned system units and directories, the generated service's source path,
the socket active in the target's manager, and the unprivileged failure with a
config that names no target. Verified on Fedora and Debian.

## Consequences

- **Positive**: one root command bootstraps the machine and starts the app
  lifecycle in `appmgr`; `quadlet` and `systemd` never write into the account's
  home, so a symlink planted by that account cannot escalate it; the target is
  manifest data, the config is only a default; `plan`/`check` validate the
  account before anything runs.
- **Negative**: one target per manifest; a manifest that creates the account and
  targets it in the same plan is unsupported (split it in two and pass both
  paths); the native socket in `/etc/systemd/user` is shared by all user
  managers, so names must be unique; `apply` must run as root; `runuser`,
  `getent` and the Quadlet per-uid path become runtime assumptions.
- **Trade-offs**: the preflight steps are generated in Rust rather than from a
  template, because they are the mechanics of targeting a user, not manifest
  commands. The target's home is fixed by the passwd entry. The socket's global
  location is a systemd limitation: there is no per-uid system-wide user unit
  directory.

## Rejected alternatives

- **A `--user <name>` CLI flag**: rejected — the target is manifest data with a
  machine default, it would have to be repeated on every invocation, and the
  name collides with `systemctl --user`.
- **Writing the units into the target's home and chowning them**: rejected after
  review — the account owns its home and can replace a directory or a file with
  a symlink to `/etc` or `/etc/shadow`; a later root write or `chown` follows it
  and escalates the account. Root-owned system paths remove the vector.
- **A `USER`-style switch for the rest of the manifest**: rejected — TOML tables
  are unordered (the parser keeps them in a `BTreeMap`) and the execution order
  belongs to the contract, so "the rest" has no reliable meaning. Identity is
  carried by the run, or by each entry in a future ADR.
- **Re-exec the whole process as the target** (`runuser -u appmgr --
  infinity-setup apply apps.isetup`): kept possible manually, but rejected as
  the built-in mechanism — it requires the target to read the binary and the
  templates, and it prevents the root phases from running in the same command.
- **A `run_as` field per step or per entry**: more granular, but it turns the
  execution identity into per-item data in every contract and exposes a
  privilege boundary to the manifest.
- **`machinectl shell <name>@ ...`**: rejected — needs systemd-machined and a
  session, for no benefit over `runuser`.
- **Reading `/etc/passwd` directly**: rejected — bypasses NSS (LDAP, sssd), and
  the supported distributions all provide `getent`.
