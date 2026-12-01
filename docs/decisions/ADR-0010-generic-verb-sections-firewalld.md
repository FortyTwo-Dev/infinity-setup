# ADR-0010 : Generic verb sections — `[firewalld]` as a verb map

- **Status** : `proposed`
- **Date** : 2026-12-01

## Validation

| Field        | Value |
|--------------|-------|
| Validated    | no    |
| Validated by | -     |
| Validated on | -     |

## Context

ADR-0009 turned `[systemd]` into a generic verb map: the keys of the section
are verb names, the values are data, and the module holds no verb name at all.
`[firewalld]` kept the ADR-0007 shape — the Rust structs `FirewalldSpec` and
`ForwardPort`, the fixed `reload` / `forward` fields, and a `verb_values()`
mapper — so every new firewalld operation (open a port, allow a service, add a
rich rule, and their removal counterparts) needed a Rust change, a recompile
and a release, even though the template engine already interprets verb names
as data (ADR-0004).

`[firewalld]` also carries a value shape `[systemd]` never had: an array of
tables (`[[firewalld.forward]]`), where each entry feeds one command through
several named placeholders (`@{port}`, `@{proto}`, `@{to_port}`). A generic
verb map must accept that form as data too, otherwise `forward` cannot move,
and a user with a custom `templates_dir` (ADR-0006) could not declare such a
verb at all.

Finally, firewalld verbs are structurally different from systemd's: a
firewalld command takes **one** argument per invocation
(`--add-port=9090/tcp`), so a list of entries must render one command per
entry, whereas `systemctl enable a b` takes the whole list as one joined
argument.

## Decision

`[firewalld]` is a **generic verb map**, exactly like `[systemd]` (ADR-0009):
`Manifest.firewalld` is a `BTreeMap<String, VerbValue>`. The `FirewalldSpec`
struct, the `ForwardPort` struct and the `verb_values()` mapper are gone.

**1. Three value forms, keyed by verb name.** Deserialization goes through an
untagged `RawVerbValue` inside the map, so no other TOML type can come through:

| TOML value | `VerbValue` | Example |
|------------|-------------|---------|
| boolean | `Flag(bool)` | `reload = true` |
| array of strings | `List(Vec<String>)` | `add-port = ["9090/tcp", "9091/tcp"]` |
| array of tables | `Items(Vec<BTreeMap<String, String>>)` | `[[firewalld.forward]]` |

An integer, a bare string or a sub-table in the section is a **parse error**.
`@{variable.*}` / `@{download.*.dest}` references are resolved at parse time in
strings, as for every other manifest field (ADR-0008).

**2. Table items are stringified once, at parse time.** One table becomes one
item: a `String` keeps its text (references resolved), an `Integer` or a
`Boolean` becomes its `to_string()` form, any other TOML type (float, array,
nested table, date) is a parse error. Placeholders are text, so the item model
stays `BTreeMap<String, String>` like every other `Items` value of the engine
(quadlet, file `write`).

**3. Field validation replaces verb-name validation.** For every table item,
whatever the verb it belongs to: a `port` or a `to_port` field must be a
`u16` in `1..=65535`, and a `proto` field must be `tcp` or `udp`. The module
knows what a port is, not which verb carries one — a custom verb
(`[[firewalld.masquerade]]`) is validated on the same fields. Missing fields
are not an error here: a command verb whose item does not cover every
placeholder is silently skipped, as ADR-0004 already states. Verb **names**
are validated against the contract at `check`/`plan` time
(`TemplateSet::validate_values`), so a typo such as `add-por` fails loudly and
the error lists the known verbs.

**4. `List` becomes `Items` in the module, one item per entry.** firewalld
takes a single argument per command, so the module maps every `List` entry to
an item carrying the conventional `value` field, rendered by `@{value}` in the
template. This is the deliberate difference with systemd, whose `list` verbs
join the entries into the single `@{packages}` placeholder
(`systemctl enable a b`): same kind in the contract, different rendering, and
the template decides which by the placeholder it uses. `Flag` and `Items`
values pass through unchanged.

**5. The module holds no verb name.** `plan()` loads the templates, checks the
distro, converts lists to items, calls `templates.validate_values(&values)?`,
then `templates.steps_for(distro, &values)?`. Order comes from the contract.

**6. The shipped contract and template** (`templates/firewalld/`):

```toml
order = ["remove-port", "remove-service", "forward", "add-port",
         "add-service", "add-rich-rule", "reload"]
```

`reload` is a `flag`, every other verb a `list`; all render with
`@requires: sudo`. The order is significant: removals run **first**, so a
port that moves from one binding to another is freed before the new rule is
added; additions follow; `reload` is **last**, so a single reload applies the
whole batch instead of one per rule.

```bash
# @verb: add-port
# @description: Open a permanent port
# @requires: sudo
firewall-cmd --permanent --add-port=@{value}
```

`forward` keeps its named placeholders
(`--add-forward-port=port=@{port}:proto=@{proto}:toport=@{to_port}`), which is
what `[[firewalld.forward]]` items provide.

**7. Backward compatibility.** The two forms of ADR-0007 keep working with the
same rendering: `[firewalld] reload = true` is a `Flag`, and each
`[[firewalld.forward]]` entry is an item of the `forward` verb.

## Consequences

- **Positive**: any verb declared in `templates/firewalld/contract.toml` is
  usable from the manifest, and a custom `templates_dir` (ADR-0006) can
  declare entirely new table-driven verbs (e.g. `[[firewalld.rich-rule]]`)
  with **zero Rust changes**. Typo protection and kind mismatches fail at
  `check`/`plan`, before anything runs. Existing manifests are unaffected.
- **Negative**: the section loses the parse-time guarantee that a `forward`
  entry is complete — a table missing `to_port` is no longer a parse error,
  its step is silently skipped at plan time (ADR-0004 semantics). A mistyped
  field name (`toPort`) has the same effect, and the manifest is unchecked at
  parse time by design, because the contract arrives per run.
- **Trade-offs**: field-level validation is verb-agnostic, so it only covers
  the fields the module can interpret (`port`, `to_port`, `proto`); a custom
  verb's own fields are only checked by its template. The trade is one small
  validator against a Rust change per verb.

## Rejected alternatives

- **Keep `FirewalldSpec` and add one field per verb**: rejected — every new
  verb would need a Rust change and a release, the exact problem ADR-0009
  solved for `[systemd]`.
- **Keep `[[firewalld.forward]]` as a typed struct beside the generic map**:
  rejected — two value models in one section, and the table form stays
  unreachable for custom verbs.
- **Join a firewalld list into one argument, like `@{packages}`**: rejected —
  `firewall-cmd --add-port=9090/tcp 9091/tcp` is invalid; one entry must
  produce one command.
- **Accept floats and nested tables and stringify them recursively**:
  rejected — a placeholder is a single word; rendering a table into a command
  line silently produces a broken `firewall-cmd` call.
