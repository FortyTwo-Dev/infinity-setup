# ADR-0009 : Generic verb sections — `[systemd]` as a verb map

- **Status** : `proposed`
- **Date** : 2026-12-01

## Validation

| Field        | Value |
|--------------|-------|
| Validated    | no |
| Validated by | - |
| Validated on | - |

## Context

ADR-0007 gave `[systemd]` a fixed shape: the Rust struct `SystemdSpec` with
hardcoded `reload` / `start` / `restart` fields and a `verb_values()` mapper.
Every new verb (`enable`, `disable`, `stop`, `mask`, ...) meant a Rust
change, a recompile and a new release — even though the template engine
(ADR-0004) already interprets verb names as data. A user with a custom
`templates_dir` (ADR-0006) who declares their own verb blocks in
`templates/systemd/*.sh` could not use them from the manifest at all.

## Decision

A manifest section whose keys are verb names is a **generic verb map**:
`Manifest.systemd` is a `BTreeMap<String, VerbValue>`; the `SystemdSpec`
struct is gone.

- The TOML keys of `[systemd]` are verb names. A **boolean** value maps to
  `VerbValue::Flag`, an **array of strings** to `VerbValue::List`. Unit names
  keep `@{variable.<key>}` / `@{download.<name>.dest}` references resolved at
  parse time, like every other string field of the manifest.
- Any other TOML type (integer, string, sub-table) is a **parse error**: the
  section deserializes through an untagged
  `RawVerbValue { Flag(bool), List(Vec<String>) }` inside the map, so no
  other shape can come through.
- Validation against the contract lives in the template engine:
  `TemplateSet::validate_values(&values)` is a hard error when a name is not
  declared in `contract.toml` (typo protection, e.g. `enabel`; the error
  lists the known verbs) or when the value variant does not match the
  declared `VerbKind` (`flag` <-> `Flag`, `list` <-> `List`/`Items`,
  `template` <-> `Items`).
- The systemd module holds no verb name anymore: `plan()` loads the
  templates, checks the distro, calls
  `templates.validate_values(&manifest.systemd)?`, picks `user.sh` /
  `system.sh` from `config.user_mode` (ADR-0006) and calls
  `templates.steps_for_in(template, &manifest.systemd)?`.
- The shipped contract extends its `order` to
  `["reload", "enable", "start", "restart", "stop", "disable"]` (`reload` =
  `flag`, the rest = `list`), and `templates/systemd/user.sh` and
  `system.sh` gain the matching `enable` / `disable` / `stop` verb blocks
  (`systemctl [--user] enable|disable|stop @{packages}`; `@requires: sudo`
  only in `system.sh`).

## Consequences

- **Positive**: any verb declared in `templates/systemd/contract.toml` is
  usable from the manifest, and a custom `templates_dir` (ADR-0006) can
  declare entirely new verbs (e.g. `mask`) with **zero Rust changes**. Typos
  and kind mismatches fail at `check`/`plan`, before anything runs.
  Execution order stays owned by the contract, not by the manifest.
- **Negative**: `[systemd]` loses the per-field defaults and the fixed field
  list of the struct; an unknown *key* is only caught at plan time (contract
  validation), not at TOML parse time — but `check`/`plan` always run that
  validation before any command executes.
- **Trade-offs**: the map is unchecked at parse time by design, because the
  contract itself is data loaded per run (and may come from a custom
  `templates_dir`); the price is the `validate_values` pass, which is what
  makes typo protection possible at all.

## Rejected alternatives

- **Keep `SystemdSpec` and add one field per verb**: rejected — every new
  verb would need a Rust change and a release; verbs-as-data is the whole
  point of ADR-0004.
- **Accept any TOML value and coerce it later**: rejected — silent coercion
  hides manifest mistakes; only a boolean and a string array are meaningful
  for a systemd verb.
- **Validate verb names in the manifest parser against a hardcoded list**:
  rejected — the contract is loaded per run and may live in a custom
  `templates_dir`; name validation belongs to the template engine
  (`validate_values`), the only place that sees the contract.
