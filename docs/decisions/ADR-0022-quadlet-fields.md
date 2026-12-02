# ADR-0022 : Per-entry quadlet container fields

- **Status** : `proposed`
- **Date** : 2026-12-02

## Validation

| Field        | Value |
|--------------|-------|
| Validated    | no    |
| Validated by | -     |
| Validated on | -     |

## Context

A `[[quadlet]]` entry exposed its name, image, socket, published ports, volumes
and an environment file. Everything else had to be hardcoded in a per-service
`.unit` template: the podman network, the secrets, the healthcheck, the
environment, the exec override, `AutoUpdate` and `WorkingDir`. That makes a
shared template impossible for Traefik, BIND, wg-easy or the registry, and a
`[[probe]] kind = "container"` has nothing to check without a healthcheck.

The network and secrets are created by the podman module (ADR-0021), so the
quadlet entry must be able to reference them.

## Decision

**1. Typed fields on `[[quadlet]]`.**

| Field | Rendered as |
|-------|-------------|
| `network = ["services", "container:wg-easy"]` | one `Network=<value>` line per entry (the value is passed through) |
| `secret = ["name", "name:ENV"]` | `Secret=name` or `Secret=name,type=env,target=ENV` |
| `environment = ["KEY=VALUE"]` | one `Environment=` line per entry |
| `exec = "<command>"` | `Exec=<command>` |
| `auto_update = "registry" \| "local"` | `AutoUpdate=<value>` |
| `working_dir = "<path>"` | `WorkingDir=<path>` |
| `healthcheck` | `HealthCmd=`, `HealthInterval=`, `HealthRetries=`, `HealthTimeout=`, `HealthStartPeriod=` |

`healthcheck` is a sub-table (`[quadlet.healthcheck]`) with `cmd` required and
`interval`, `retries`, `timeout`, `start_period` optional. All string fields
resolve `@{...}`.

**2. Validation.** Empty network/secret/environment/exec/working_dir values are
parse errors; a secret is `name` or `name:ENV` with both parts non-empty; an
environment value must be `KEY=VALUE` with a non-empty key; `auto_update` is
`registry` or `local`; a healthcheck needs a non-empty `cmd`, non-empty
durations and `retries > 0`.

**3. Template placeholders.** The shipped `app.unit` gains
`@{network_lines}`, `@{secret_lines}`, `@{environment_lines}`, `@{exec_line}`,
`@{working_dir_line}`, `@{auto_update_line}` and `@{healthcheck_lines}` in its
`[Container]` section. A custom template that wants these fields includes the
placeholders; one that does not keeps its current behaviour. The list fields
render one line per item and an empty string when absent.

**4. The network value is literal.** `network = ["services"]` renders
`Network=services`, which is what `podman network create services` (ADR-0021)
produces; `network = ["services.network"]` is for a `.network` quadlet. The
engine does not rewrite the value.

**5. The healthcheck feeds the container probe.** `[[probe]] kind = "container"`
runs `podman healthcheck run`; the healthcheck declared here is what makes that
probe meaningful. The probe remains responsible for retrying (a later step).

**6. Absent entries.** `state = "absent"` ignores these fields, as it already
ignores the image and sockets; the cleanup removes the units.

## Consequences

- **Positive**: one template serves several services; the network, secrets and
  healthcheck are data, validated at `check`; the container probe has
  something to verify; no raw template edit for a new field.
- **Negative**: a custom template must be updated to use the new placeholders;
  the fields map one-to-one to quadlet keys, so a future quadlet directive needs
  a new field; `environment` values are visible in the plan (they are not
  secrets; use a secret for a credential).
- **Trade-offs**: typed fields are verbose compared to a free-form
  `container_extra`, but they are validated and testable. A secret in
  `environment` would end up in the unit file and the plan; the secret form is
  the documented path.

## Rejected alternatives

- **Hardcoding the lines per service template**: duplicated templates and a
  manifest that cannot say what it needs.
- **A free-form `extra = ["Key=Value"]` list**: unvalidated quadlet syntax; a
  typo becomes a silently ignored unit directive.
- **A `healthcheck` string parsed by a shell**: the fields are a small typed
  record; no parsing or quoting.
- **Rewriting `services` to `services.network`**: the engine cannot know
  whether a podman network or a `.network` quadlet is meant; the value is
  literal and documented.
