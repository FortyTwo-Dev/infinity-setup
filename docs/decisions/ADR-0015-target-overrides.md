# ADR-0015 : Per-manifest target and user-mode overrides

- **Status** : `accepted`
- **Date** : 2026-12-02

## Validation

| Field        | Value |
|--------------|-------|
| Validated    | yes   |
| Validated by | project owner |
| Validated on | 2026-12-02 |

## Context

`target_user` and `user_mode` are configuration fields (ADR-0006, ADR-0012).
That makes them machine-wide: a machine whose host services run under the
system manager but whose applications run rootless needs two config files and
two `--config` invocations. A manifest cannot say "this one is rootful" or
"ignore the machine target and use my own user", and the target name cannot be
built from a variable.

The target account is also validated only in the config, before any manifest is
read; the per-manifest opt-out therefore cannot exist.

## Decision

**1. `target_user` at the top of the manifest.** Three forms:

| TOML | Meaning |
|------|---------|
| absent | use the config default |
| `target_user = "<name>"` | target this account for this manifest |
| `target_user = false` | ignore the config default for this manifest |

`target_user = true` is an error. A string is resolved against the manifest's
`[variable]` table (`@{variable.<key>}`) and validated as a login with the
ADR-0012 rules. The manifest is parsed before the string reaches the modules, so
a bad name fails at `check`.

**2. `user_mode` at the top of the manifest.** `true` or `false` overrides the
config's rootless/rootful choice for that manifest; absent falls back to the
config. The effective mode is `manifest.user_mode.or(config.user_mode)`.

**3. The config target applies only in rootless mode.** With an effective
rootless mode, an absent manifest target falls back to the config target. With
an effective rootful mode, the config target is ignored: a rootful manifest has
no user manager to target. This is what lets one config serve a rootful host
manifest and rootless app manifests.

**4. An explicit target with a rootful mode is an error.** `target_user =
"appmgr"` (or a resolved variable) together with an effective `user_mode =
false` is rejected by `check_target`, before anything runs. The config target
alone is not an error in rootful mode; it is simply not used.

**5. Validation moves to the manifest boundary.** `Config::parse` still
validates the config target name, but no longer rejects `target_user` with
`user_mode = false`: a rootful manifest may ignore that default. The
contradiction is checked per manifest by `Config::check_target`, which `plan`,
`check` and `apply` call before building any step.

## Consequences

- **Positive**: one config serves a rootful host and rootless applications; a
  manifest can opt out of the machine target or switch to the system manager; a
  target name can come from a variable; the contradiction is reported per
  manifest, with the file that is wrong.
- **Negative**: `target_user` and `user_mode` now exist in two places, and the
  precedence must be learned. A config target is silently ignored by a rootful
  manifest (documented, not an error). A rootful manifest with an explicit
  target fails; the operator writes `target_user = false` or removes it.
- **Trade-offs**: the manifest carries an execution-mode override, which is one
  more key at the top of the file. The modules read
  `Config::effective_user_mode` instead of `Config::user_mode`; the change is
  mechanical and centralised.

## Rejected alternatives

- **Two config files** (host and apps): the current workaround; it duplicates
  `templates_dir` and forces two `--config` invocations.
- **A `--user` CLI flag**: rejected in ADR-0012; the target is data.
- **A `[target]` table** (`[target] user = "appmgr"`, `[target] mode =
  "rootless"`): more explicit but a new section for two keys; the top-level
  keys mirror the config and stay close to the manifest.
- **`target_user = true` as "use the config default"**: ambiguous; absence
  already means that, and a boolean true reads like an account name.
- **Per-entry `user`**: rejected in ADR-0012; the run or the manifest owns the
  identity.
