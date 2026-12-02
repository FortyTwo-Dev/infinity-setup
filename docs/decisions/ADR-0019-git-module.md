# ADR-0019 : Git module

- **Status** : `accepted`
- **Date** : 2026-12-02

## Validation

| Field        | Value |
|--------------|-------|
| Validated    | yes   |
| Validated by | project owner |
| Validated on | 2026-12-02 |

## Context

A manifest can download an archive and extract it, but many sources are git
repositories: dotfiles, application sources, deployment scripts. The
`[[command]]` module can run `git clone` behind a `creates` guard, but it never
updates the checkout, and a `dest` that exists but is not a repository is
silently accepted because the path exists. A template would be distro-specific
while the git commands are the same everywhere.

## Decision

**1. A `[[git]]` table.** Each entry carries:

| Field | Meaning |
|-------|---------|
| `repo` | required, the clone URL or path |
| `dest` | required, the checkout directory |
| `ref` | optional branch, tag or commit; detached checkout |
| `sudo` | optional boolean, default `false` |

String fields resolve `@{...}` at parse time. An entry with an empty `repo`,
`dest` or `ref`, a `ref` starting with `-`, or an unknown field is a parse
error.

**2. Convergence.**

- A clone step `git clone -- <repo> <dest>` runs unless
  `git -C <dest> rev-parse --git-dir` succeeds: an existing repository is not
  cloned again, and the guard runs with the entry's `sudo` so a root-owned
  destination is seen by root.
- With `ref`: `git -C <dest> fetch --prune --tags origin`, then
  `git -C <dest> checkout --detach <ref>`. Fetching every ref (not a single
  ref) makes a branch, a tag and a commit reachable from either available;
  fetching one raw commit is refused by many servers. The checkout is detached,
  so the state is reproducible.
- Without `ref`: `git -C <dest> pull --ff-only`, which advances the checked-out
  branch only by fast-forward.
- Every step runs with the entry's `sudo`, and a second `apply` is idempotent.

**3. No destructive convergence.** The module never runs `reset --hard`, never
forces a checkout and never deletes `dest`. A dirty worktree, a divergence or a
`dest` that is not a repository fails the apply; the user resolves it.

**4. Placement and implementation.** The module runs after `extract` and before
`file`: sources are acquired first, then configured. It builds `Step`s directly
instead of going through a template, because the argv is identical on every
distribution; a template per distro would only duplicate the same content.

**5. Identity.** A clone runs as the invoking identity, plus `sudo` when asked.
It does not enter a `target_user` session. Credentials (SSH keys, HTTPS tokens)
belong to the user's git configuration; the module does not manage them.

## Consequences

- **Positive**: a repository is a declarative entry, validated by `check`, and
  re-applying converges it; the plan is pure (the destination check is a
  run-time guard, not a plan-time filesystem read, so `sudo` and target
  visibility do not change it); no new dependency.
- **Negative**: a `ref` leaves a detached HEAD; the clone is complete (no
  `depth`); submodules are not initialized; a dirty or diverged checkout fails
  instead of self-healing; `dest`'s parent must already exist (use a `[[file]]`
  `mkdir` entry); git must be installed (the `packages` module can do it);
  credentials are out of scope.
- **Trade-offs**: fetching all refs is a little more traffic than one refspec,
  in exchange for branch, tag and reachable-commit support with one code path.
  A tag moved on the remote may not be updated by `fetch --tags` (git refuses to
  update an existing tag without a force); that is deliberate.

## Rejected alternatives

- **A `creates = <dest>` guard**: a directory that exists but is not a
  repository would skip the clone and leave a broken state; the `rev-parse`
  guard tests the property that matters.
- **A plan-time `dest/.git` check**: it reads the filesystem during `plan`,
  behaves differently under `sudo` or an unreadable target home, and duplicates
  a check the runner already supports as a guard.
- **`reset --hard` or `checkout --force`**: it silently destroys local work; a
  deployment tool must not do that without an explicit, separate decision.
- **A template per distribution**: the git argv is identical across distros;
  the template layer would add files and a contract for no variation.
- **Fetching a single refspec**: `git fetch origin <sha>` is refused by many
  servers; `--tags --prune origin` plus `checkout --detach <ref>` covers
  branches, tags and reachable commits.
- **`depth` and submodules in v1**: useful follow-ups, but each adds a clone
  variant and its own tests; the first version stays a complete clone.
