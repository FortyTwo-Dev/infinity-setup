# ADR-0018 : Constrained command module

- **Status** : `accepted`
- **Date** : 2026-12-02

## Validation

| Field        | Value |
|--------------|-------|
| Validated    | yes   |
| Validated by | project owner |
| Validated on | 2026-12-02 |

## Context

The modules cover packages, files, quadlets, systemd units, the firewall and
strict probes. A manifest still needs the occasional one-off: reload a unit,
run an importer, initialize a database. Today the only way is to edit a
template, which belongs to a module contract and a distribution, or to add a
new module for a machine-local step.

ADR-0007 rejected a generic `[[command]]` section running raw commands, because
it escapes the template/validation model and reintroduces unvalidated shell.
ADR-0013 names the "constrained command module" as the alternative to carrying
an explicit argv in every template. This ADR defines that module.

## Decision

**1. A `[[command]]` table.** Each entry carries:

| Field | Meaning |
|-------|---------|
| `description` | required, shown in the plan and the errors |
| `argv` | required, non-empty array of strings executed as-is |
| `sudo` | optional boolean, default `false` |
| `creates` | optional path: skip when it exists (ADR-0014) |
| `unless` | optional argv: skip when it exits 0 (ADR-0014) |

String fields resolve `@{...}` at parse time. An entry with an empty `argv`, an
empty `argv[0]`, an empty `description`, an empty `creates`, an empty `unless`
or an unknown field is a parse error.

**2. Explicit argv, no shell.** The module builds a `Step` with `shell = false`;
the runner executes `argv` directly. There is no string parsing, quoting,
expansion, redirection or pipe. An explicit `sh -c` inside `argv` is the
manifest author's choice, not something the module introduces. The plan renders
each argument plain when unambiguous and Rust-escaped (double quotes, control
characters escaped) otherwise; that rendering is for display only.

**3. Guards and failure.** `creates` and `unless` keep the ADR-0014 semantics:
`creates` skips the command when the path exists, `unless` skips it when its
argv exits 0 (run with the same `sudo`, output suppressed). A non-zero exit of
the command itself fails the apply and names the argv and the code.

**4. Placement.** The module runs after `firewalld` and before `probe`: the
command sees the deployed files, units, services and firewall, and the probes
then verify the result. There is one phase only; a command that must run
*before* a service starts is expressed with `file` plus `[systemd]`, or with
ordered manifests (ADR-0012).

**5. Identity.** A command runs as the invoking identity, plus `sudo` when
asked. It does not enter a `target_user` session: a step that must run as the
service account belongs in a systemd unit or a template.

## Consequences

- **Positive**: a one-off is declarative, validated by `check`, and reuses the
  existing guard and privilege handling; no new dependency and no new Step
  variant; the registry order is pinned by a test.
- **Negative**: `argv` is an escape hatch (any program, including a shell, can
  be invoked); one fixed phase; output is streamed, not captured; no retry.
- **Trade-offs**: an explicit `sh -c` bypasses the intent of the constraint, but
  it is visible in the manifest and in the plan, unlike an implicit shell that
  the module would add. The module does not police the programs it runs.

## Rejected alternatives

- **`command = "string"` parsed by the tokenizer**: quoting and ambiguity come
  back into the manifest, and the command would have two representations. An
  explicit argv is unambiguous and directly testable.
- **A raw shell section**: rejected by ADR-0007; it weakens `check` and
  reintroduces unvalidated shell.
- **Per-command `before`/`after` phases**: two orderings to validate and
  document. One phase plus `file`/`[systemd]` or ordered manifests covers the
  pre-start case without a second mechanism.
- **A new template per one-off**: a repository change, per distribution, for a
  machine-local step; it does not fit manifest data.
- **A `run-as = "<user>"` field**: it duplicates the target-session handling for
  one entry; a systemd unit is the right tool for a service account.
