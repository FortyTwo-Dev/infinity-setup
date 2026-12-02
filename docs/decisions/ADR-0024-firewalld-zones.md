# ADR-0024 : Explicit firewalld zones

- **Status** : `proposed`
- **Date** : 2026-12-02

## Validation

| Field        | Value |
|--------------|-------|
| Validated    | no    |
| Validated by | -     |
| Validated on | -     |

## Context

The firewalld module always used the default zone. A host deployment usually
has several: `public` for the exposed services, `internal` for the LAN or the
registry, sometimes `external` for masquerade. The module also had no
masquerade verb, and a firewall probe could only query the default zone.

The section is a generic verb map (ADR-0010): the contract owns the verb names
and the execution order, and an item table supplies the template fields.

## Decision

**1. Zone-scoped item verbs.** New verbs take one item per rule:

| Verb | Item fields | Command |
|------|-------------|---------|
| `add-port-zone` | `zone`, `value` | `--permanent --zone=<z> --add-port=<value>` |
| `remove-port-zone` | `zone`, `value` | `--permanent --zone=<z> --remove-port=<value>` |
| `query-port-zone` | `zone`, `value` | `--zone=<z> --query-port=<value>` (exit 1 accepted) |
| `add-service-zone` | `zone`, `value` | `--permanent --zone=<z> --add-service=<value>` |
| `remove-service-zone` | `zone`, `value` | `--permanent --zone=<z> --remove-service=<value>` |
| `query-service-zone` | `zone`, `value` | `--zone=<z> --query-service=<value>` |
| `forward-zone` | `zone`, `port`, `proto`, `to_port` | `--permanent --zone=<z> --add-forward-port=…` |
| `masquerade` | `zone` | `--permanent --zone=<z> --add-masquerade` |
| `remove-masquerade` | `zone` | `--permanent --zone=<z> --remove-masquerade` |

`value` is the port or service string, as with the existing list verbs;
`forward-zone` reuses the numeric `port`/`to_port` and `proto` fields and the
same validation. A `zone` field must not be empty.

**2. Contract order.** Removals (including zone removals), forwards (default
then zone), additions (default then zone), masquerade, `add-rich-rule`,
`reload`, then the queries. The order lives in the contract, not in the
manifest.

**3. The existing verbs stay unchanged.** `add-port`, `add-service`,
`remove-*`, `forward`, `query-*` still target the default zone. A manifest can
mix default and zone-scoped rules; a deployment that needs one zone everywhere
uses only zone verbs or configures the default zone with a command.

**4. The firewall probe takes a zone.** `[[probe]] kind = "firewall"` gains an
optional `zone`; the query becomes
`firewall-cmd --zone=<z> --query-port=<value>` (or `--query-service`). Without
it, the default zone is queried, as before.

## Consequences

- **Positive**: the internal/public split is declarative; masquerade is
  available; the probe verifies the zone that was configured; the existing
  verbs keep working; zone rules are validated at `check`.
- **Negative**: a port/service zone rule is an item table with `value`, not the
  `add-port = ["9090/tcp"]` shorthand; nine new verbs; zones are not created
  (firewalld ships `public`, `internal`, `external`, …; a custom zone is a
  `[[command]]` or a future feature); rich rules have no zone verb yet.
- **Trade-offs**: new verbs duplicate the command shape of the default ones,
  which is the price of keeping the existing verb map and its order. A typed
  `[[firewalld.rule]]` model would be smaller but would replace the current
  section and its compatibility.

## Rejected alternatives

- **A section-level `zone` only**: one zone per manifest, while a host needs
  public and internal rules in the same run; a second manifest would be
  required just for the zone.
- **A `zone:value` prefix in the existing lists**: ambiguous for ports,
  services and IPv6, and invisible to validation.
- **A typed `[[firewalld.rule]]` section replacing the verb map**: a larger
  migration for the same commands; the verb map and its contract order stay.
- **`--zone` on every existing verb without a new name**: it would change the
  meaning of a list entry and require a zone for all of them; the new verbs are
  explicit and backward compatible.
