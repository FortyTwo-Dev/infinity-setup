# ADR-0003 : Declarative `.isetup` manifest (TOML)

- **Status** : `deprecated`
- **Date** : 2026-09-24

> Superseded by ADR-0008 for the placeholder syntax: references are now
> written `@{name}` (e.g. `@{variable.<key>}`), not `{name}`.

## Validation

| Field       | Value |
|-------------|-------|
| Validated   | yes |
| Validated by | FortyTwo_Dev |
| Validated on | 2026-09-24 |

## Context

Approach A (ADR-0002) executes annotated bash scripts as-is, one script per
distribution. It works, but it does not scale: each new distribution means a
new script, and the generic behavior (install the same set of packages
everywhere) must be re-declared per distribution.

The project needs a single, declarative description of *what* a machine should
have, decoupled from *how* each distribution provides it. This is approach B
from ADR-0002.

## Decision

A **declarative manifest** with the `.isetup` extension, written in **TOML**.

```toml
[packages]
update = true
install = ["git", "curl", "htop"]

[packages.distro.arch]
install = ["git", "curl", "htop", "base-devel"]
```

Rules:

- The top-level section per module (`[packages]`) is the base specification,
  valid for every supported distribution.
- `[packages.distro.<id>]` sections carry **overrides** that are merged on top
  of the base spec for that distribution (`<id>` is any distribution id known to
  the module contract, see ADR-0004). A field absent from the override inherits
  the base value.
- Values are **intentions, not commands**:
  - `update` / `upgrade` / `autoremove` are booleans (flags).
  - `install` / `remove` are lists of package names.
- Distribution ids are plain strings; they are not validated against a
  hardcoded enum. A `distro.<id>` for an unknown distribution is kept and
  resolved only if that distribution is declared in the module contract.
- A `plan`/`apply` command resolves the manifest for one distribution and hands
  the resulting spec to the module.

## Why TOML

- First-class in the Rust ecosystem (`toml` + `serde`), consistent with
  `Cargo.toml`.
- Unambiguous spec, no YAML traps (Norway problem, implicit typing, anchors).
- No order is expressed in the manifest: the **execution order** of verbs lives
  in the module contract (see ADR-0004), not in the manifest.

## Consequences

- Two new dependencies: `serde` (derive) and `toml`.
- The `.isetup` file expresses *what*, the module templates express *how*.
- Overrides are shallow per field; lists are replaced, not concatenated.

## Rejected alternatives

- **YAML** : more human-readable but a loose spec and a parsing dependency
  (`serde_yaml`) with more edge cases.
- **JSON** : no comments, verbose.
- **One script per distribution (approach A)** : already rejected in ADR-0002;
  does not scale.
