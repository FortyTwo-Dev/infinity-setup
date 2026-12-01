# ADR-0005 : Quadlet units generated from template verbs

- **Status** : `deprecated`
- **Date** : 2026-12-01

> Superseded by ADR-0008 for the placeholder syntax: strict template
> placeholders (body, `@dest`, `@description`) are now written `@{name}`,
> not `{name}`.

## Validation

| Field        | Value |
|--------------|-------|
| Validated    | no |
| Validated by | - |
| Validated on | - |

## Context

Deploying a containerized service (e.g. Traefik behind podman quadlet with
socket activation) means writing systemd unit files (`*.container`,
`*.socket`) into `~/.config/containers/systemd/` (rootless) or
`/etc/containers/systemd/`, then `systemctl --user daemon-reload`. Hand-maintained
unit files drift, and the project's hardening policy (digest-pinned images,
`NoNewPrivileges`, `DropCapability=ALL`, ...) is easy to forget.

The template engine (ADR-0004) already translates a declarative manifest into
per-distribution commands. It only renders **one-line commands**: a verb's body
is a single command line, placeholders are whole words, and a missing
placeholder silently skips the step. That model does not fit multi-line unit
files, and a silently skipped or half-rendered unit file is dangerous.

## Decision

Extend the template engine with a third verb kind, `template`, which renders a
**file** instead of a command:

- `contract.toml` declares verbs with `kind = "template"` and an execution
  `order` as before.
- A template file holds one `# @verb: <name>` block per generated file. The
  block body is **multi-line** and is kept verbatim (comments included); two
  new directives apply: `# @dest: <path template>` (where the file is written)
  and the existing `# @description:`.
- A `[[quadlet]]` manifest entry names its template file (`template =
  "traefik.unit"`, defaulting to `<name>.unit`). One template file can hold
  several `@verb` blocks (e.g. `socket` + `container`), each rendered to its
  own file via `@dest`. All files of a module's template directory are
  loadable; distro entries keep naming their default template.
- **Socket activation**: quadlet does not generate `.socket` files (verified
  on podman 6.1.3: the generator ignores them), so the engine places the
  socket itself as a **native systemd unit** in `~/.config/systemd/user/`
  (`@dest: {home}/.config/systemd/user/{name}.socket` with `[Socket]`
  `ListenStream=`/`ListenDatagram=`). systemd activates the quadlet-generated
  `<name>.service` on the first connection.
- Substitution in template bodies uses `{placeholder}` **anywhere in the
  text** (not only whole words): `substitute_text`. List fields of the entry
  (`socket`, `publish`, `volume`, `env_file`) are pre-rendered by the module
  into text blocks (`listen_lines`, ...) so templates stay loop-free.
- A plan step is either a command or a file write: `PlanStep::Command(Step)` |
  `PlanStep::Write(WriteStep { dest, content, mode, owner, sudo })`. The
  runner creates parent directories, writes the file, then applies
  `chmod`/`chown` when present.

**Strictness** (differs from command verbs on purpose): for a `template` verb,
a missing `@dest`, an empty body, or an unknown `{placeholder}` in the body or
in `@dest` is a **hard error** naming the template file and verb. Command verbs
keep the silent-skip semantics (an entry without `sha256` simply has no
`verify` step). The user writes the templates, so an unbound template is a user
error that must fail loudly, never produce an empty or misplaced file.

A `check` command runs every module's `plan()` in this strict mode and reports
per module, without executing anything: it validates the manifest, the
template files, and that every placeholder is bound.

Validation of `[[quadlet]]` entries at parse time: `image` must be digest-pinned
(`@sha256:`), `name` is restricted to `[a-zA-Z0-9_.-]`, each `socket` entry is
`port` or `port/tcp|udp`.

## Consequences

- **Positive**: unit files become declarative and validated; the hardening
  policy lives once in the template; adding a service = one template file + one
  manifest entry, no Rust change. `check` catches template errors before any
  `apply`.
- **Negative**: `steps_for` becomes fallible (`Result`), `Plan` holds an enum
  instead of plain steps; template bodies cannot contain a literal `{`.
- **Trade-offs**: rootless only in this ADR (`~/.config/containers/systemd`,
  `systemctl --user`); a `user_mode = false` config (ADR-0006) will switch to
  `/etc/containers/systemd/` later.

## Rejected alternatives

- **Heredoc shell steps** (`sh -c 'cat > file <<EOF …'`): rejected — escaping
  hazards, secrets could leak into process args/logs, and no validation.
- **Shipping ready-made unit files and copying them via `[[file]]`**: kept as a
  fallback, but rejected as the primary path — hand-maintained units drift and
  skip validation; the template carries the policy once.
- **Loops/conditionals inside templates**: rejected — the module pre-renders
  list fields into text blocks, templates stay dumb and testable.
