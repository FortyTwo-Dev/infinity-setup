# ADR-0007 : systemd and firewalld modules

- **Status** : `deprecated`
- **Date** : 2026-12-01

> Superseded by ADR-0009 for the `[systemd]` section shape and by ADR-0010
> for the `[firewalld]` section shape: both sections are now generic verb maps
> (`BTreeMap<String, VerbValue>`), not the fixed `SystemdSpec` /
> `FirewalldSpec` structs this ADR describes.

## Validation

| Field        | Value |
|--------------|-------|
| Validated    | no |
| Validated by | - |
| Validated on | - |

## Context

After the quadlet module (ADR-0005), two operations remain manual on a fresh
machine: telling systemd to pick up generated units and (re)start services,
and opening inbound ports through the host firewall. Traefik behind socket
activation needs exactly this: `systemctl --user daemon-reload && systemctl
--user start traefik.socket`, and forward ports `443/tcp+udp -> 8443`,
`80/tcp -> 8080` on firewalld.

Both are intents, not commands: which manager (`--user` vs system) and which
firewall backend depend on the machine, exactly like the package manager in
ADR-0004.

## Decision

Two new modules, driven by the manifest and rendered through the template
engine:

```toml
[systemd]
reload = true
start = ["traefik.socket"]
restart = ["foo.service"]

[firewalld]
reload = true

[[firewalld.forward]]
port = 443
proto = "tcp"
to_port = 8443
```

- **systemd** (`templates/systemd/`): contract `order = ["reload", "start",
  "restart"]` with kinds `flag`/`list`/`list`; the spec exposes
  `verb_values()` like `PackagesSpec`. The `{packages}` placeholder carries
  the unit list. Two template files: `user.sh` (`systemctl --user …`, no
  sudo) and `system.sh` (`systemctl …` with `@requires: sudo`); the module
  picks one via `steps_for_in` according to `user_mode` (ADR-0006).
- **firewalld** (`templates/firewalld/`): contract `order = ["forward",
  "reload"]`. The `forward` verb is a `list` fed with one item per
  `[[firewalld.forward]]` entry and renders
  `firewall-cmd --permanent --add-forward-port=port={port}:proto={proto}:toport={to_port}`;
  `reload` is a flag rendering `firewall-cmd --reload`. Both carry
  `@requires: sudo`. Entries are validated at parse time: `proto` is `tcp` or
  `udp`, ports are in `1..=65535`.
- To support inline placeholders inside a single argument, the command-verb
  substitution now replaces `{key}` anywhere in a word (not only whole-word
  placeholders); the silent-skip semantics for command verbs are unchanged
  (an item missing a field still yields no step).
- Execution order in the registry: `…, quadlet, systemd, firewalld` — units
  are written first, then systemd reloads/starts them, then the firewall is
  opened.

## Consequences

- **Positive**: services and firewall rules become declarative and validated
  (`check` catches a bad proto/port before anything runs); the traefik
  socket-activation case is fully covered by the manifest. Rootless and
  rootful machines are both served through `user_mode`.
- **Negative**: firewalld only (no nftables/ufw backend yet); forward ports
  are permanent + reload, there is no "remove" verb yet.
- **Trade-offs**: the systemd module assumes `systemctl` exists on every
  supported distro (true for the four contract distros).

## Rejected alternatives

- **Hardcoding the traefik steps in the quadlet module**: rejected — the
  module would know about one service and could not express arbitrary units.
- **A generic `[[command]]` manifest section running raw commands**: rejected
  — escapes the template/validation model of ADR-0004 and reintroduces
  unvalidated shell.
- **`firewall-cmd` without `--permanent` + `--reload`**: rejected — runtime
  rules vanish on reboot; permanent + reload is the declarative form.
