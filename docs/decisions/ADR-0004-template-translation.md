# ADR-0004 : Template-driven command translation (approach B)

- **Status** : `deprecated`
- **Date** : 2026-09-24

> Superseded by ADR-0008 for the placeholder syntax: template placeholders
> are now written `@{name}` (e.g. `@{packages}`), not `{name}`.

## Validation

| Field       | Value |
|-------------|-------|
| Validated   | yes |
| Validated by | FortyTwo_Dev |
| Validated on | 2026-09-24 |

## Context

Each distribution's package manager has a different philosophy for the same
intent. A naive 1:1 mapping is wrong:

- **dnf** refreshes indexes implicitly; `check-update` exits `100` when updates
  exist.
- **apt** needs two explicit steps (`update` then `upgrade`), and `upgrade` is
  distinct from the riskier `dist-upgrade`.
- **pacman** forbids partial upgrades (`pacman -Sy` alone is unsafe); refresh
  and upgrade are fused into `-Syu`. It also has no `autoremove` equivalent.

Encoding these commands directly in Rust would freeze the "philosophy" of each
package manager into compiled code, and adding a verb or a distribution would
require a rebuild.

## Decision

Commands are **not written in Rust**. They live in per-package-manager
templates, and a small contract file harmonizes them and **declares the
supported distributions** (data-driven, no hardcoded enum).

Layout under `templates/packages/`:

- `contract.toml` — the **contract**: the module name, the ordered list of
  verbs, the kind of each verb (`flag` for booleans, `list` for package lists),
  and the `[[distros]]` table listing every supported distribution (its `id`,
  its package `manager`, its `template` file, and the `os-release` ids it
  `detect`s).
- `dnf.sh`, `apt.sh`, `pacman.sh` — one `# @verb: <name>` block per command,
  using the same prefixed-annotation syntax as `scripts/` (ADR-0001). The
  package list is substituted at the `{packages}` placeholder.

```toml
# contract.toml
order = ["update", "install"]

[[distros]]
id = "fedora"
manager = "dnf"
template = "dnf.sh"
detect = ["fedora"]
```

```bash
# dnf.sh
# @verb: install
# @description: Install packages
# @requires: sudo
dnf install -y {packages}
```

Rules:

- A verb in the contract but absent from a template (e.g. `autoremove` for
  pacman) is silently skipped.
- `@requires: sudo` marks the step to run under `sudo`; `@exit-codes` lists
  additional success codes.
- The order in `contract.toml` is the execution order; it is independent of the
  order of fields in the `.isetup` manifest.
- Adding a distribution means adding a `[[distros]]` entry plus a template
  file: no Rust change, no recompilation.

## Consequences

- `distro.rs` keeps only `os-release` detection and returns candidate id
  strings; no enum, no command strings, no distro list remain in Rust.
- A new verb or distribution is added by editing templates, not by recompiling.
- The three responsibilities are separated: the `.isetup` says *what*, the
  contract says *which distributions, in what order and shape*, the templates
  say *how*.

## Rejected alternatives

- **Commands hardcoded in Rust (initial approach B)** : faster to write but
  freezes package-manager semantics into compiled code.
- **A hardcoded `Distro` enum** : simple but forces a rebuild to add a
  distribution; a user cannot add local support without changing the software.
- **A single `contract.toml` containing raw commands** : would mix the contract
  and the commands, and TOML is not executable on its own.
