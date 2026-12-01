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
(`appmgr`), created in the same run by the `[users]` module, with rootless
Podman and Quadlet (ADR-0011).

Today `quadlet` writes its units under the invoking user's `$HOME`, and
`systemd` drives `systemctl --user` of the invoking user. From a root run that
is the wrong session: the units would land in `/root/.config/` and the root
manager would be told to reload them. The bootstrap is therefore split in two
runs — root for `[packages]` and `[users]`, then
`runuser -u appmgr -- infinity-setup apply apps.isetup` — which requires the
target to read the binary and the templates, and to own a readable config.

The goal is one root run, with the app lifecycle (quadlet, systemd) executed
in the target account's session, and the target expressed as machine data, not
as a command-line flag: `--user` would collide with `systemctl --user` and is a
property of the machine, not of one invocation.

## Decision

**1. `target_user` is a config-file key (ADR-0006), not a CLI flag.** When it is
set, `quadlet` and `systemd` work for that account; every other module
(`packages`, `users`, `download`, `extract`, `file`, `firewalld`) runs as the
invoking root, unchanged. `target_user` implies the rootless mode: setting it
together with `user_mode = false` is a config error, because there is no user
manager to target in rootful mode.

**2. The account is resolved with `getent passwd <name>` at plan time.** A new
`TargetUser { name, uid, home }` type parses the passwd line. An unknown account
is a hard error naming it, before any step is built. `getent` is used instead of
`/etc/passwd` so the lookup follows the host's NSS (LDAP, sssd); the project
already depends on `getent` being present on its supported distributions.

**3. `quadlet` writes into the target's home.** `home` comes from `TargetUser`
instead of `$HOME`, so the `systemd_dir` and `quadlet_dir` placeholders resolve
under `~appmgr`. Each rendered file carries `owner = "<name>:"`: the runner,
already root, writes the file and `chown`s it, and `chown name:` sets the
account's login group. Parent directories created by the runner stay
root-owned and world-readable; the user manager only reads the units. A later
`[[file]]` entry can hand the directory to the account if it needs to edit its
own units.

**4. `systemd` drives the target's user manager.** With `target_user` set the
module always renders `user.sh` (the rootless variant) and runs, in order:

1. `loginctl enable-linger <name>` — idempotent, also run by `user-linger`;
2. `systemctl start user@<uid>.service` — starts the account's manager and
   returns once it is active, so the next command does not race it;
3. each verb as
   `runuser -u <name> -- env XDG_RUNTIME_DIR=/run/user/<uid>
   DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/<uid>/bus <command>`.

`runuser` (util-linux) is used rather than `machinectl shell` (no
systemd-machined dependency) or `sudo -u` (no extra sudoers rule). The step is
built with `sudo = false` and `shell = false`; when the original template
needed a shell, `sh -c <command>` is passed as the `runuser` command so the
operators stay inside the target session. The preflight steps are emitted only
when `[systemd]` declares at least one verb.

**5. `apply` requires root when `target_user` is set.** It writes under another
account's home and calls `runuser`; `main` checks the effective uid before
running and fails with a clear message otherwise. `plan` and `check` stay
unprivileged: they only resolve the account and render steps.

**6. Ordering.** The registry already runs `users` before `quadlet` and
`systemd`, so the account exists when the target is resolved. The target may
also be an account created outside the tool; the preflight enables lingering
either way.

**7. Verification.** Unit tests cover the passwd parser, the config rules, the
target home and owner in `quadlet`, and the preflight plus `runuser` wrapping in
`systemd`. `tests/vm/e2e-target-user.sh` runs the root phase (account, uid,
subordinate IDs, lingering), writes a config with `target_user`, applies an
apps manifest with a socket-activated quadlet unit and a `[systemd]` reload and
start, then asserts the files are owned by the account and the unit is active
in its user manager. Run on Fedora, with Debian as the second family.

## Consequences

- **Positive**: one root run bootstraps the machine and starts the app
  lifecycle in `appmgr`; the target is a machine property, editable without
  recompiling; `plan`/`check` validate the account exists before anything runs.
- **Negative**: `target_user` is global to the config, not per manifest or per
  entry; one machine cannot target two accounts in one run. `apply` must run as
  root. `runuser` and `getent` become runtime assumptions (util-linux and
  glibc, present on the supported distributions).
- **Trade-offs**: the preflight steps are generated in Rust rather than from a
  template, because they are the mechanics of targeting a user, not manifest
  commands. The target's home is fixed by the passwd entry; a manifest cannot
  relocate it for the quadlet paths.

## Rejected alternatives

- **A `--user <name>` CLI flag**: rejected — the target is a property of the
  machine, it would have to be repeated on every invocation, and the name
  collides with `systemctl --user` in every discussion.
- **Re-exec the whole process as the target** (`runuser -u appmgr --
  infinity-setup apply apps.isetup`): kept possible manually, but rejected as
  the built-in mechanism — it requires the target to read the binary and the
  templates, it splits the manifest in two, and it prevents the root phases
  (`packages`, `users`) from running in the same command.
- **A `run_as` field per step or per entry**: more granular, but it turns the
  execution identity into per-item data in every contract and exposes a
  privilege boundary to the manifest; the account is a machine-level setting.
- **`machinectl shell <name>@ ...`**: rejected — needs systemd-machined and a
  session, for no benefit over `runuser`.
- **Reading `/etc/passwd` directly**: rejected — bypasses NSS (LDAP, sssd), and
  the supported distributions all provide `getent`.
