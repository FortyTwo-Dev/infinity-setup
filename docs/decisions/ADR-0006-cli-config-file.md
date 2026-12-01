# ADR-0006 : CLI configuration file

- **Status** : `proposed`
- **Date** : 2026-12-01

## Validation

| Field        | Value |
|--------------|-------|
| Validated    | no |
| Validated by | - |
| Validated on | - |

## Context

The CLI currently hardcodes two behaviors: every module loads its templates
from `templates/<module>/` relative to the current working directory
(`const TEMPLATES_DIR` in each module), and the quadlet module is rootless
only (ADR-0005): unit files always land in `~/.config/...` and systemd is
driven with `systemctl --user`. Both need to become configurable without
recompiling:

- A user (or a deployment) may keep its template tree elsewhere — a fork with
  site-specific templates, a read-only `/usr/share/infinity-setup/templates`,
  or a per-project override. Requiring `cd` into the source checkout is
  fragile: `apply` from another directory silently loads the wrong templates
  or none.
- A server provisioned as root wants quadlet units in `/etc/containers/systemd/`
  and native systemd units in `/etc/systemd/system/`, not in a user's home.

## Decision

A single TOML config file, loaded at startup, with **file-level precedence**:

1. `--config <path>` flag (error if the file is missing or invalid);
2. `$XDG_CONFIG_HOME/infinity-setup/config.toml` (default
   `~/.config/infinity-setup/config.toml`) when it exists;
3. `/etc/infinity-setup/config.toml` when it exists;
4. built-in defaults.

The first file found wins as a whole; fields absent from it fall back to
their defaults (no per-field merge across files). Fields:

```toml
# Root of the template tree; each module loads <templates_dir>/<module>/.
# Default: "templates" (relative to the cwd).
templates_dir = "/usr/share/infinity-setup/templates"

# true (default): rootless — quadlet units in ~/.config/containers/systemd/,
# native systemd units in ~/.config/systemd/user/, `systemctl --user`.
# false: rootful — /etc/containers/systemd/ and /etc/systemd/system/,
# system commands run under sudo. The CLI is then expected to run as root.
user_mode = true
```

ADR-0012 adds a `target_user` field: the machine default account whose
rootless `quadlet` and `systemd` session is targeted. A manifest's top-level
`target_user` wins over this default.

Wiring:

- `src/config.rs` owns `Config { templates_dir: PathBuf, user_mode: bool }`
  and the precedence chain. No new dependency (`toml` + `serde` are already
  used for the manifest).
- `Module::plan` takes a `&Config` parameter; each module loads its templates
  from `config.templates_dir.join("<module>")` instead of a hardcoded
  `TEMPLATES_DIR` constant. The constants are removed.
- `user_mode` is consumed by the quadlet module (ADR-0005's rootless-only
  limitation): the item placeholders gain `systemd_dir` and `quadlet_dir`,
  resolved to `~/.config/systemd/user` + `~/.config/containers/systemd`
  (user mode) or `/etc/systemd/system` + `/etc/containers/systemd` (root
  mode). The shipped `templates/quadlet/app.unit` `@dest` lines use those
  placeholders. The systemd module (ADR-0007) picks its `user.sh` /
  `system.sh` template the same way.

## Consequences

- **Positive**: templates are relocatable without recompiling; rootful
  deployments get system paths; `--config` makes CI/tests hermetic (point at
  a fixture tree). One precedence chain, easy to document and test.
- **Negative**: file-level precedence means a user file cannot override a
  single field of the system file (it replaces it entirely); `templates_dir`
  relative paths still resolve against the cwd.
- **Trade-offs**: rootful mode assumes the process runs as root for writes
  under `/etc` (the runner's write steps do not sudo the write itself); this
  is documented here rather than hidden.

## Rejected alternatives

- **Per-field merge across config files** (system file as base, user file
  overriding individual keys): more flexible but surprising (a field cannot
  be reset to its default from the user file) and harder to reason about;
  file-level precedence is the XDG convention.
- **Environment variables** (`INFINITY_SETUP_TEMPLATES_DIR`, ...): no
  discovery, no validation, easy to set wrong in a shell profile; the config
  file is inspectable and versionable.
- **CLI flags for every field** (`--templates-dir`, `--rootful`): clutters
  every invocation; only `--config` is kept as the flag, everything else
  lives in the file.
