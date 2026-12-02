# ADR-0016 : File lifecycle and unit cleanup

- **Status** : `accepted`
- **Date** : 2026-12-02

## Validation

| Field        | Value |
|--------------|-------|
| Validated    | yes   |
| Validated by | project owner |
| Validated on | 2026-12-02 |

## Context

The engine can create and change files, but it cannot remove one. A `[[file]]`
with `content` rewrites the whole file, which is wrong for `/etc/hosts`,
`authorized_keys` or `sshd_config`: the block has to be managed without touching
the rest. Mode and owner are not recursive. And `[[quadlet]]` only deploys: the
root-owned units it wrote stay in `/etc/...` after an uninstall, because
`user-remove` does not know about them.

The uninstall also has an ordering constraint: systemd must stop and disable a
unit **before** its files are removed, and the user must be removed **after** the
services that run as that user.

## Decision

**1. Two removal operations on `[[file]]`.**

- `op = "remove"` → `rm -f -- '<dest>'` (file or symlink);
- `op = "remove-dir"` → `rm -rf -- '<dest>'` (directory).

They take only `dest`: no `source`, `content`, `managed_block`, `mode`, `owner`
or `recursive` (a parse error). `rm -f` makes a re-run idempotent. `remove-dir`
is a separate, explicit op because `rm -rf` is destructive; the project does
not hide it behind a flag.

**2. Managed blocks.** A `[[file]]` entry with `managed_block = "<name>"` and
`content = "<body>"` manages one marked block:

```
# BEGIN infinity-setup:<name>
<body>
# END infinity-setup:<name>
```

The runner reads the file at apply time, replaces the block when both markers
are present, appends the block when the file has none, and **fails** when only
one marker is present or the end precedes the begin. The rest of the file is
preserved, and the write-if-changed rule (ADR-0014) keeps a re-apply silent.
The block name is validated as `[a-zA-Z0-9_.-]+`; `content` is required and
`source` is forbidden.

**3. Recursive mode and owner.** `recursive = true` on a `[[file]]` entry
moves its `mode`/`owner` post-steps to `mode-recursive` and `owner-recursive`
(`chmod -R --`, `chown -Rh --`). `recursive` without `mode` or `owner` is a
parse error; it is ignored on a managed block.

**4. Absent quadlet entries and a cleanup phase.** `[[quadlet]]` gains
`state = "present" | "absent"` (default `present`). An absent entry requires no
image; the quadlet module deploys only present entries. A new `cleanup` module,
**last in the registry**, removes `<name>.socket` from the systemd directory and
`<name>.container` from the quadlet directory of the effective mode (target,
user or system), with one `rm -f -- <socket> <container>` step per entry.

The manifest keeps the order explicit: `[systemd] stop` and `disable` run before
the cleanup because the systemd module precedes it. When the account itself must
be removed, it goes in a second manifest, because the `[users]` module runs
before systemd: `apply stop.isetup remove-user.isetup` (ADR-0012's ordered
manifests). The cleanup removes the conventional `<name>.socket` and
`<name>.container`; a custom template writing another path is removed with
`file remove`.

## Consequences

- **Positive**: an uninstall is declarative and ordered (stop/disable, remove the
  units, remove the account); `/etc/hosts` and `authorized_keys` are edited
  without rewriting the file; recursive ownership works. The new operations are
  data plus small, tested Rust.
- **Negative**: `remove-dir` is destructive by nature, even explicit; a managed
  block whose markers are corrupted fails the apply (by design); a custom
  quadlet template's non-conventional paths are not cleaned automatically; a user
  removal needs a second manifest.
- **Trade-offs**: the cleanup computes the conventional unit paths instead of
  reading the template's `@dest`; the marker lines are reserved in a managed
  file; the cleanup runs as the invoking identity (root for a target or rootful
  apply, the user in user mode), no `sudo`.

## Rejected alternatives

- **One `remove` with `rm -rf`**: a single typo deletes a tree; two ops keep the
  intent visible.
- **Rewriting the whole file for a managed block**: loses the lines the system or
  another tool added; the markers are the whole point.
- **A `sed`/`awk` step in the template**: fragile quoting, no validation, and it
  escapes the write-if-changed/mode rules.
- **Handling `state = "absent"` in the quadlet phase**: the files would be
  removed before `systemctl disable` reads them, and the unit would not be
  stopped; the cleanup phase after systemd is the ordering that works.
- **An implicit unit removal in `user-remove`**: the users module would know
  about quadlet paths; each module keeps its ownership, and the manifest states
  what it removes.
