# ADR-0028 : Package repositories

- **Status** : `proposed`
- **Date** : 2026-12-02

## Validation

| Field        | Value |
|--------------|-------|
| Validated    | no    |
| Validated by | -     |
| Validated on | -     |

## Context

The Rocky deployment needs packages outside BaseOS/AppStream: EPEL for restic
and htop, CRB for build dependencies, and possibly COPR (Fedora/Rocky) or a PPA
(Debian/Ubuntu). The packages module could install `epel-release`, but a
repository is not a package: CRB is a repo toggle, COPR/PPA take an identifier,
and the command differs per distribution. A manifest should not have to spell
out the distro matrix.

## Decision

**1. A `[[packages.repo]]` array.**

| `kind` | `id` | Enabled by |
|--------|------|------------|
| `epel` | forbidden | `dnf install -y epel-release` (fedora, rocky) |
| `crb` | forbidden | `dnf install -y dnf-plugins-core`, then `dnf config-manager --set-enabled crb` (rocky) |
| `copr` | required, `owner/project` | `dnf install -y dnf-plugins-core`, then `dnf copr enable -y <id>` (fedora, rocky) |
| `ppa` | required, `ppa:owner/archive` | `apt-get install -y software-properties-common`, then `add-apt-repository -y <id>` (debian, ubuntu) |

The entries live in the base `[packages]` table or in a per-distro override
(`[[packages.distro.rocky.repo]]`); a per-distro list replaces the base list,
like the other package fields. Unknown kinds, a missing COPR/PPA id, an id with
whitespace and an id on EPEL/CRB are parse errors.

**2. A distro that cannot provide a kind is a plan error.** `crb` on Fedora,
`epel` on Debian, `ppa` on Arch and every kind on an unsupported distro fail at
`check`, rather than silently doing nothing or running the wrong command.

**3. The repository steps run before the package verbs**, with sudo. The prep
package (`dnf-plugins-core`, `software-properties-common`) is installed first
and is idempotent. The repository commands themselves are idempotent; no guard
is needed (an already-enabled repo is set again).

**4. The package verbs are unchanged.** A pinned version stays a package
string (`pkg-1.2.3` on dnf, `pkg=1.2.3` on apt), a local RPM/DEB is an absolute
path in `install`, and groupinstall/hold remain follow-ups rather than new
repository kinds.

## Consequences

- **Positive**: EPEL/CRB/COPR/PPA are declarative, validated and ordered before
  the install; the distro matrix lives in one tested place; restic and htop on
  Rocky no longer need a manual `epel-release`; per-distro overrides work.
- **Negative**: not a generic repository URL or a signed `.repo` file; Arch has
  no repository kind; a repository the distro cannot provide fails at `check`;
  the prep package is installed even if the repository is already enabled.
- **Trade-offs**: a typed kind per ecosystem is smaller and safer than a raw
  command; an exotic repository stays a `[[command]]` with explicit argv.

## Rejected alternatives

- **A generic `repo = ["epel", ...]` list passed to a shell template**: the
  template would branch per kind and distro in shell, with quoting and no
  validation.
- **A raw `repo` command in the manifest**: the same as `[[command]]`, but
  duplicated per deployment and hidden from `check`.
- **Enabling EPEL automatically on every Rocky manifest**: a package side
  effect the manifest did not ask for.
- **One repository kind named `dnf`/`apt`**: it would expose the package manager
  rather than the intent (EPEL, CRB, COPR, PPA).
