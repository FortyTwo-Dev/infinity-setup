# ADR-0027 : Typed restic module

- **Status** : `proposed`
- **Date** : 2026-12-02

## Validation

| Field        | Value |
|--------------|-------|
| Validated    | no    |
| Validated by | -     |
| Validated on | -     |

## Context

A machine deployment needs backups: initialize a repository, back up the
configuration and application data, apply a retention policy, check the
repository, and run the backup on a schedule. The repository password must never
appear in the plan, the argv or the logs. A restore is an operator action and
must not run on every apply.

`[[command]]` can call restic, but every manifest would repeat the init guard,
the retention flags and the timer units.

## Decision

**1. A `[[restic]]` table.**

| Field | Meaning |
|-------|---------|
| `name` | required, `[a-zA-Z0-9_.-]+`, names the timer units |
| `repository` | required, a path or a restic URL |
| `password_file` | required, absolute; read by restic, never by the engine |
| `paths` | required, absolute backup paths |
| `exclude` | optional patterns |
| `keep_daily`, `keep_weekly`, `keep_monthly` | optional retention; forget/prune when any is set |
| `check` | optional boolean, default false |
| `schedule` | optional systemd `OnCalendar` value; no timer when absent |

Strings resolve `@{...}`; relative paths, empty values, zero retention and
unknown fields are parse errors.

**2. Operations.**

- Init is guarded by `restic -r <repo> --password-file <file> cat config`: an
  initialized repository is left alone.
- Backup runs on every apply:
  `restic -r <repo> --password-file <file> backup <paths...> [--exclude ...]`.
  A new snapshot per apply is deliberate; the backup is the one non-idempotent
  operation, and the document states it.
- Retention runs only when a `keep_*` is set:
  `restic ... forget --prune --keep-daily N ...`.
- `restic ... check` runs when `check = true`.

**3. Secrets.** The password is read by restic from `password_file`; the engine
never opens it. The plan and argv carry the repository and the password-file
path, not the password or its content. A secret value in the repository URL
(e.g. an S3 key) is not supported; use restic's own environment file or a
`[[command]]` with an explicit argv.

**4. Timer.** With `schedule`, the module writes
`/etc/systemd/system/restic-<name>.service` (oneshot, `Environment=HOME=/root`,
`ExecStart` quoted) and `restic-<name>.timer` (`OnCalendar`,
`Persistent=true`), mode 0644, then runs `systemctl daemon-reload` and
`systemctl enable --now restic-<name>.timer`. The service runs the **whole**
sequence: the backup as `ExecStart`, then the retention (`forget --prune`) and
the check as `ExecStartPost` lines when configured. The e2e starts the service
and checks the backup, the retention and the check in its journal. The units
run as root; the backup is a host operation, not a target-session one.

**5. Placement and restore.** The module runs after `probe` and before
`cleanup`: the deployment is verified, then backed up. A restore is an
operator command (`restic restore <snapshot> --target <dir>`); it never runs in
an apply because it would overwrite a live tree. The e2e restores the latest
snapshot and checks the content.

**6. Uninstall.** `state = "absent"` (default `present`) disables
`restic-<name>.timer`, removes the `.service` and `.timer` files and reloads
the system manager. The repository and its data are left untouched: deleting a
backup repository is never implicit.

## Consequences

- **Positive**: a repository, its retention, its check and its timer are
  declarative and validated; the password never enters the plan or the logs;
  init is idempotent; the timer is standard systemd; restore is documented and
  tested; no new dependency (restic is installed by the packages module, here
  from EPEL on Rocky).
- **Negative**: a backup runs on every apply, even a no-op one; the timer and
  the units are rootful; `state = "absent"` removes the timer but not the
  repository; restore is not a manifest operation; the password-file path is
  visible; a repository URL with embedded credentials is not supported.
- **Trade-offs**: the module covers the standard repository/backup/retention
  flow; an exotic backend, a pre/post hook or a cloud credential stays a
  `[[command]]`. The timer duplicates the backup argv in a unit file; a
  generated script would add a file without changing the behaviour.

## Rejected alternatives

- **`[[command]]` per manifest**: duplicated init/retention/timer logic and a
  password path repeated in every deployment.
- **A shell template**: the same duplication in shell, with quoting risk on
  paths and retention flags.
- **A restore in `apply`**: destructive and non-idempotent; a restore is an
  explicit operator decision.
- **Reading the password in the engine and passing it in argv**: visible in
  the plan and the process list.
- **A generated shell script for the timer**: `ExecStart` with the same argv is
  enough; a script is another file to keep in sync.
