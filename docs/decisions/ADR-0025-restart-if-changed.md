# ADR-0025 : Restart units only when something changed

- **Status** : `proposed`
- **Date** : 2026-12-02

## Validation

| Field        | Value |
|--------------|-------|
| Validated    | no    |
| Validated by | -     |
| Validated on | -     |

## Context

`[systemd] restart` always runs. A re-apply with no changes therefore restarts
Traefik, BIND and every other listed unit for no reason, dropping connections
and reloading state. `start` and `enable` already have guards; `restart` cannot
use the same guard (skipping when the unit is active would defeat a restart).

The engine does know the changes that matter for a unit: the `file` module and
the `quadlet` module report whether they wrote a file or kept it unchanged
(write-if-changed, ADR-0014/ADR-0016).

## Decision

**1. A `restart-if-changed` verb.** The systemd contract gains a list verb
`restart-if-changed`, with the same command as `restart`:

```
[systemd]
restart-if-changed = ["traefik.service", "bind.service"]
```

The module renders this verb separately and wraps each rendered step in a new
`PlanStep::IfChanged`. The other verbs render and order as before.

**2. The runner tracks a changed flag.** `write_step` returns whether it wrote
(an unchanged file returns `false`); `apply` accumulates that flag across the
plan. An `IfChanged` step runs only when the flag is true; otherwise it prints
`(skipped: nothing changed)`. The write-if-changed rule means a converged
re-apply leaves the flag false and skips every conditional restart.

**3. `restart` keeps its meaning.** It remains the explicit, unconditional
restart for a manifest that deliberately wants one. A normal apply uses
`restart-if-changed`; an operator who wants a restart on a no-op run says so
with `restart`.

**4. Placement.** The conditional restarts are appended after the normal
systemd steps (reload, enable, start). A manifest that mixes
`restart-if-changed` with `stop` or `disable` would restart after stopping; that
combination is contradictory and not supported. The uninstall path uses
`stop`/`disable` only.

**5. Scope of "changed".** Only a changed `file`/`quadlet` write sets the flag.
A `[[command]]`, a package update or a podman build that modifies state does
not; a unit whose content is changed by a command needs `restart` explicitly.
The flag is global to the apply, not per unit: one changed write restarts every
unit listed in `restart-if-changed`.

## Consequences

- **Positive**: a converged apply no longer restarts running services; the
  no-op case is visible in the log; the explicit `restart` is still available;
  the flag comes from the existing write-if-changed behaviour, not from a new
  diff mechanism.
- **Negative**: the flag is global, so an unrelated file change restarts all
  listed units; command-driven changes are invisible; `restart-if-changed` is
  appended after the normal verbs and is incompatible with a stop/disable in
  the same section; a first apply with no writes (e.g. units installed outside
  the manifest) skips the restart.
- **Trade-offs**: a per-unit changed path would be more precise, but the
  systemd module only sees unit names and would need a mapping from units to
  files for both quadlet and native units. The global flag is the smallest
  correct improvement for the deployment's complaint and can be refined later.

## Rejected alternatives

- **Documenting "use `start` instead of `restart`"**: `start` is a no-op on an
  active unit, so a changed unit would never pick up its new content; the
  deployment still needs a restart path.
- **Guarding `restart` with `is-active`**: skipping when active prevents the
  restart exactly when it is needed.
- **A per-unit file mapping now**: it requires a mapping for native units and
  custom templates; the global flag already removes the no-op restarts.
- **Comparing unit files in the systemd module**: the module does not write the
  files and would duplicate the write-if-changed state the runner already has.
