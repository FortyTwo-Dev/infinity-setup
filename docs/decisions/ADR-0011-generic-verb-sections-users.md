# ADR-0011 : Generic verb section — `[users]` user management

- **Status** : `proposed`
- **Date** : 2026-12-01

## Validation

| Field        | Value |
|--------------|-------|
| Validated    | no    |
| Validated by | -     |
| Validated on | -     |

## Context

The target deployment is a VPS whose applications run under a dedicated,
unprivileged account (`appmgr`), with rootless Podman and Quadlet. Traefik
receives public traffic through systemd socket activation — no `PublishPort`,
so neither pasta nor NAT — and `appmgr` owns its quadlet units, its user
systemd manager and its subordinate ID ranges.

Bringing such an account up is a sequence of well-known operations: create a
group, create a (system) login, pin its uid/gid, set its home, shell and
supplementary groups, assign subordinate UID/GID ranges for rootless Podman,
enable lingering so the user manager starts at boot, and eventually remove it.
These are intents, and their commands differ across distributions only in
details.

ADR-0009 and ADR-0010 already established the answer for `[systemd]` and
`[firewalld]`: a manifest section whose keys are verb names and whose values
are data, validated against the module contract at `check`/`plan` time, with
the commands in `templates/<module>/`. The same model applies to account
management, with two constraints the earlier sections did not have:

- **Optional attributes.** A login may or may not declare a `uid`, a `shell`
  or a subordinate ID range. The command-verb engine silently drops a step
  when an item does not bind every `@{placeholder}` (ADR-0004); applied to an
  account, that means "no user created, no error". The engine needs an
  opt-in strict mode.
- **Secrets.** A password verb would put the secret in the plan output and in
  a process argument (`echo name:password | chpasswd`). It must not exist in
  the shipped contract.

## Decision

**1. `[users]` is a generic verb map.** `Manifest.users` is a
`BTreeMap<String, VerbValue>`, deserialized through the same untagged
`RawVerbValue` and resolved by the same `resolve_verb_map` as `[systemd]` and
`[firewalld]`: a boolean is a flag, an array of strings a list, an array of
tables one item per entry. `@{variable.*}` and `@{download.*.dest}`
references are resolved at parse time, as everywhere else.

**2. Two opt-in, generic item policies on contract verbs.** `[verbs.<name>]`
gains two optional keys. Both default to the current behaviour, so existing
contracts are unchanged:

- `strict = true` — for a command or template verb, every `@{placeholder}`
  used by the command (or by the template body, `@dest`, `@description`) must
  be bound by the effective item. An unbound placeholder is a hard error
  naming the verb, the template file and the placeholder, instead of a
  skipped step. Flag verbs do not substitute and are unaffected.
- `[verbs.<name>.defaults]` — values merged into every item before
  substitution; a field provided by the manifest always wins over its
  default. This is what makes `start`/`end` optional without hardcoding the
  default in Rust.

**Data never becomes shell source.** A command whose raw template contains a
shell operator runs through `sh -c`, and that decision is taken from the raw
template, never from the substituted text: a value containing `;` or `&&`
cannot turn a plain `useradd` into a shell command. When a command does run
through a shell, every substituted value is restricted to a conservative
character set (letters, digits, spaces and `_ - . / : , = @ % +`); a value the
shell would interpret is a hard error naming the verb and the field. This is a
boundary guarantee, not semantic validation: it is what keeps a manifest value
from injecting a root command through the `grep || usermod` guard.

**3. Shipped contract** (`templates/users/`), one template file for the four
supported distributions (`useradd`, `usermod`, `groupadd`, `groupdel` and
`loginctl` are shadow-utils/logind everywhere):

| Verb | Item fields | Command | `@exit-codes` |
|------|-------------|---------|---------------|
| `group` | `name` | `groupadd @{name}` | 9 |
| `user` | `name` | `useradd -m -U @{name}` | 9 |
| `user-system` | `name` | `useradd -r -m -U @{name}` | 9 |
| `group-gid` | `name`, `gid` | `groupmod -g @{gid} @{name}` | |
| `user-uid` | `name`, `uid` | `usermod -u @{uid} @{name}` | |
| `user-gid` | `name`, `gid` | `usermod -g @{gid} @{name}` | |
| `user-home` | `name`, `home` | `usermod -d @{home} -m @{name}` | |
| `user-chown` | `name`, `home` | `chown -Rh -- @{name}: @{home}` | |
| `user-shell` | `name`, `shell` | `usermod -s @{shell} @{name}` | |
| `user-groups` | `name`, `groups` | `usermod -aG @{groups} @{name}` | |
| `user-lock` | `name` | `usermod -L @{name}` | |
| `user-subuid` | `name`, `start`, `end` | `{ test -e /etc/subuid \|\| touch /etc/subuid; } && { cut -d: -f1 /etc/subuid \| grep -qxF -- '@{name}' \|\| usermod --add-subuids @{start}-@{end} @{name}; }` | |
| `user-subgid` | `name`, `start`, `end` | `{ test -e /etc/subgid \|\| touch /etc/subgid; } && { cut -d: -f1 /etc/subgid \| grep -qxF -- '@{name}' \|\| usermod --add-subgids @{start}-@{end} @{name}; }` | |
| `user-linger` | `name` | `loginctl enable-linger @{name}` | |
| `user-linger-disable` | `name` | `loginctl disable-linger @{name}` | |
| `user-terminate` | `name` | `loginctl terminate-user @{name}; pkill -u @{name} \|\| true; sleep 1` | |
| `user-remove` | `name` | `userdel -r @{name}` | 6 |
| `user-remove-keep-home` | `name` | `userdel @{name}` | 6 |
| `group-remove` | `name` | `groupdel @{name}` | 6 |

`order = ["group", "user", "user-system", "group-gid", "user-uid",
"user-gid", "user-home", "user-chown", "user-shell", "user-groups",
"user-lock", "user-subuid", "user-subgid", "user-linger",
"user-linger-disable", "user-terminate", "user-remove",
"user-remove-keep-home", "group-remove"]`: creations first, attribute
corrections next, subordinate IDs and lingering, then session termination and
removal (never lock the machine mid-run). Every verb is `strict = true`;
`user-subuid` and `user-subgid` declare `defaults.start = "100000"` and
`defaults.end = "165535"`.

`user` and `user-system` create the private group with `-U`; a manifest must
not also declare a same-name `[[users.group]]` entry (the `groupadd` would
collide). An explicit gid is corrected afterwards with `group-gid` and
`user-gid`.

`user-subuid` and `user-subgid` create the subordinate ID file when it is
absent (a fresh Arch image may not ship it), match the account name literally
(`cut -d: -f1 | grep -qxF`) so a name containing `.` cannot match another
account, and only add a range when the account has none. A range already
assigned by `useradd` (the Fedora default) is never rewritten: the tool
guarantees "this account has subordinate IDs", not an exact range.
`defaults` applies per field: an item that provides only `start` leaves `end`
at its default, and vice versa.

`user-terminate` ends the account's sessions and user manager, kills any
remaining process of the account (`pkill -u`) and waits a second before
removal: `loginctl terminate-user` alone can leave a user-manager child, and
`userdel` then refuses with exit 8 (observed on Debian). `user-remove` deletes
the home; `user-remove-keep-home` keeps it, for an uninstall that preserves
keys and state. `user-lock` locks the password of an account that already
exists: `user-system` returns 9 on an existing login and leaves its password
untouched, so a second run must lock it explicitly.

**4. List values become items keyed `name`.** `group = ["docker"]` is a list
whose entries become items `{name = "docker"}`, one command per entry — a
single account or group per invocation, exactly the ADR-0010 rendering rule.
The conversion helper private to `firewalld` is shared, with the target field
as a parameter (`value` for firewalld, `name` for users).

**5. Validation split: the engine, not a manifest police.**

- In Rust: only what the engine needs to function — the three value shapes,
  and the verb names and kinds, in `TemplateSet::validate_values`. The numeric
  value of `uid`, `gid`, `start` and `end`, the coherence of a `start`/`end`
  range, and the syntax of a login, a group or a shell are **not** validated.
  The shell-safety check above is the one exception: it does not judge what a
  value means, only that it can never become shell source.
- A malformed value fails at `apply`, loudly, in the command (`usermod`
  rejects it); `check` catches a *missing* field through `strict`. Writing a
  manifest that works is the manifest author's job, by design: the project
  ships an engine, not an opinionated turnkey configuration.
- This deliberately stops short of the field-level checks ADR-0010 added for
  `port`/`to_port`/`proto`; those predate this ADR and are left as they are.

**6. Module and registry.** `src/modules/users.rs` names no verb: it loads
`templates/users/`, checks the distribution, converts lists to items,
validates the values and renders. It runs **after `packages`** (a package may
provide a login shell or `podman`) and before `file`, `quadlet` and `systemd`,
which may reference the account (`[[file]] owner`, target-user units).

**7. No password verb.** A login is created locked; the operator sets the
secret out of band.

**8. Verification.** Unit tests cover parsing, validation, ordering, strict
failures and defaults. `tests/vm/e2e-users.sh` creates a group and a user,
pins the uid, sets a supplementary group and a shell, assigns subordinate IDs,
enables lingering, applies the manifest **twice** (idempotency), then removes
the account, asserting each state with `getent`, `id`, `grep /etc/subuid` and
`loginctl`. It runs on Fedora, Debian and Arch (dnf, apt and pacman
families).

## Consequences

- **Positive**: the whole account lifecycle is data; a custom `templates_dir`
  can add `user-expire`, `user-primary-group` or `user-lock` with zero Rust
  changes. `strict` turns a forgotten field into a `check` error instead of a
  silently missing account. `defaults` keeps the common subordinate ID range
  implicit. The VPS bootstrap needs no `UsersSpec`.
- **Negative**: two generic engine features (`strict`, `defaults`) enter the
  contract, and the manifest grows one entry per attribute (a dozen entries
  for `appmgr`). `useradd -U` and an explicit same-name group are mutually
  exclusive. An existing subordinate ID range is never rewritten.
- **Trade-offs**: a malformed id or an incoherent `start`/`end` range is only
  caught at `apply`, not at `check`; the engine does not police manifest
  values by design. The cost of that freedom is a later, less precise error.
  A value substituted into a shell command is restricted to a conservative
  character set, so a path containing a quote, a `$` or a glob is rejected
  there, while a plain command is unaffected.

## Deferred

- **ADR-0012** — driving another user's rootless session: `quadlet` writes
  under `getent passwd appmgr`'s home with `owner`, and `systemd` drives
  `systemctl --user` of `appmgr` from a root-run `apply`. Without it, the
  bootstrap is split between a root run (packages, users) and a run as
  `appmgr` (quadlet, systemd).
- **ADR-0013** — socket-activated Traefik: named listeners
  (`FileDescriptorName=web`/`websecure`), one `.socket` per listener, no
  `PublishPort`, a dedicated Podman network for backends, and
  `net.ipv4.ip_unprivileged_port_start` for the rootless bind of 80/443.

## Rejected alternatives

- **A typed `UsersSpec`** (like `PackagesSpec`): every new attribute or
  operation would need a Rust change and a release, the exact problem
  ADR-0009 solved.
- **Pre-rendering `useradd` flags in Rust** (`uid_arg = "-u 1001"`): the flag
  syntax would leave the templates, breaking ADR-0004 ("the templates say
  how").
- **One table per account fanning out to one verb per field**: nicer to read,
  but it puts a field→verb mapping rule in Rust, cannot carry booleans or
  arrays without new conventions, and departs from "the keys are verb names".
- **A `password` verb**: leaks the secret into `plan` output and `argv`.
- **`getent … || …` guards instead of `@exit-codes`**: same idempotency, more
  shell in every template; the existing exit-code mechanism already expresses
  "already exists" and "already absent".
- **Validating the login charset in Rust**: would reject a custom verb using
  `name` for another purpose.
