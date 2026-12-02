# ADR-0014 : Step guards, idempotent writes and explicit unit modes

- **Status** : `accepted`
- **Date** : 2026-12-02

## Validation

| Field        | Value |
|--------------|-------|
| Validated    | yes   |
| Validated by | project owner |
| Validated on | 2026-12-02 |

## Context

A second `apply` re-runs everything: downloads are fetched again, archives are
extracted again, files are rewritten even when their content is identical. The
engine has no way to say "this command is already done", no `creates`/`unless`
guard, and the runner always writes.

Two reliability problems follow:

- A file written for a target account is created with the process umask. Under
  `umask 077`, the root-owned quadlet and socket units are `0600`: the account's
  user manager cannot read them. Under `umask 000`, they are writable by the
  account.
- `apply a.isetup b.isetup` applies `a` before it discovers that `b` needs
  root. A non-root run leaves `a` half-applied.

Finally, `[systemd] restart` runs even when nothing changed, because the plan
does not carry a "changed" state. That is a larger design and is not decided
here.

## Decision

**1. Two template guards, with distinct semantics.**

- `# @creates: <path>` — a path template. If the path exists, the step is
  skipped (`skipped: <path> exists`). It says "the command's output is already
  there".
- `# @unless: <command>` — a command line tokenized with the same argv rules
  (ADR-0013), without a shell. The runner executes it with the verb's `sudo`
  before the step; if it exits `0`, the step is skipped (`skipped: <reason> is
  already satisfied`). A non-zero exit means "not satisfied, run the step"; a
  command that cannot run (missing binary) is an error. It says "the condition
  is already met" (e.g. `systemctl is-enabled`).

Both templates substitute `@{…}` from the item (or the joined package list); an
unbound placeholder is a hard error naming the verb and the template. When both
are present, `creates` is checked first. The guard's output is suppressed so the
apply log stays readable; a failing guard is a condition, not a step failure.

The shipped templates use them: `download` `fetch` and `extract` `tar`/`zip`
declare `# @creates: @{dest}`; `systemd` `enable` declares
`# @unless: systemctl [--user] is-enabled @{packages}` and `start` declares
`# @unless: systemctl [--user] is-active @{packages}`, so a re-apply does not
re-enable or re-start what is already in place.

**2. Write-if-changed.** `write_step` reads the destination and compares its
content. When it is identical, the file is not rewritten (the mtime is
preserved) and the log says `unchanged: <path>`; `mode` and `owner` are still
applied. When it differs, the file is written as before.

**3. Explicit modes.** A `WriteStep` for a target unit carries `mode = "644"`,
and the runner creates the parent directories it needs with `0755`, whatever
the process umask. This keeps root-owned target units readable by the account's
user manager and not writable by it. The mode is applied to the directories the
runner creates, never to a pre-existing one, and no `chown` is involved.

**4. Root preflight across manifests.** `apply a b` loads and validates every
manifest, and checks the root requirement once, before applying the first one.
A non-root run fails before `a` instead of after it. `plan` and `check` run the
same validation without the root requirement.

## Consequences

- **Positive**: a re-apply is convergent — downloads, archives and unchanged
  files are skipped; the plan says what it skipped. Target units are readable
  under any umask. A non-root multi-manifest run has no partial effect.
- **Negative**: a download or an extraction is not refreshed when the
  destination already exists; the operator must remove it. `creates` checks
  existence only, not content. `unless` runs a guard command on every apply
  (a small process, output suppressed), and a guard whose binary is missing
  fails the step rather than silently running it.
- **Trade-offs**: the guards are execution-time checks; a path created by an
  earlier step in the same plan is seen by a later one. `restart only if
  changed` is deferred: the runner does not yet carry a `changed` state between
  steps.

## Rejected alternatives

- **Always rewrite**: simple, but it churns mtimes, invalidates caches and
  restarts, and writes a file the account already has.
- **`unless` as a second path**: rejected — it would be the same test as
  `creates`, with a different name; `unless` is a guard command.
- **Check the guard in the template with `test -e … ||`**: reintroduces shell in
  every template and makes `check` weaker; a guard is engine data.
- **A `force` flag per download/extract**: a second way to express the same
  thing; `creates` is the general mechanism.
- **Chowning the directories to the target**: rejected in ADR-0012 (symlink
  escalation); the units stay root-owned and readable, not writable.
- **A per-manifest root check**: leaves the earlier manifest applied on failure;
  the preflight decides before any effect.
