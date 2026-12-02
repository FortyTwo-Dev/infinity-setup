# ADR-0021 : Podman storage and registry operations

- **Status** : `proposed`
- **Date** : 2026-12-02

## Validation

| Field        | Value |
|--------------|-------|
| Validated    | no    |
| Validated by | -     |
| Validated on | -     |

## Context

`[[command]]` and `[[git]]` run as the invoking identity. They cannot create a
network, a secret, build an image or log in to a registry in the rootless
storage of `target_user`, which is exactly what a rootless deployment of
Traefik/BIND/registry needs. A `[[quadlet]]` entry could reference an image but
nothing prepared the network, the secret or the image beforehand.

Secrets make the naive solution wrong: putting a password in argv or in an
environment variable exposes it in `plan`, the process list and the logs.

## Decision

**1. A `[podman]` section with five typed operations.**

| Table | Fields | Command |
|-------|--------|---------|
| `[[podman.network]]` | `name`, optional `subnet` | `podman network create [--subnet <cidr>] <name>` |
| `[[podman.secret]]` | `name`, `file` | `podman secret create <name> -` |
| `[[podman.login]]` | `registry`, `username`, `password_file`, optional `cacert` | `podman login --username <u> --password-stdin <registry>` |
| `[[podman.build]]` | `context`, `containerfile` (default `Containerfile`), `tag`, `force`, optional `digest` | `podman build -t <tag> -f <file> <context>` |
| `[[podman.pull]]` | `image` (digest-pinned) | `podman pull <image>` |

Strings resolve `@{...}` at parse time; unknown fields and empty required fields
are parse errors. A pull without a `sha256:<64 hex>` digest is rejected. The
operations run in this order: network, secret, login, build, pull.

**2. The target session.** A rootless target command is executed as:

```
runuser -u <name> -- env -C <home> \
  XDG_RUNTIME_DIR=/run/user/<uid> \
  DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/<uid>/bus \
  HOME=<home> REGISTRY_AUTH_FILE=<home>/.config/containers/auth.json \
  podman ...
```

`env -C <home>` is not cosmetic: rootless podman re-executes itself and tries
to change to the original working directory. When the engine runs from a
root-only directory (the invoking account's home), the target cannot chdir
there and every rootless command fails with `cannot chdir to …: Permission
denied`. Running from the target's home fixes it. Without a target, the
invoking user's environment is used; the rootful mode uses `sudo podman`.

**3. Secrets never enter argv, the plan or the logs.** A new `PlanStep::Stdin`
runs a command whose input is a file opened by the engine (root during apply)
and piped to its stdin. The plan displays the path, never the content. A
secret is created with `podman secret create <name> -`; a login uses
`--password-stdin`. `check` and `plan` never open or apply anything.

**4. Idempotence is a run-time guard.**

| Operation | Guard |
|-----------|-------|
| network | `podman network exists <name>` |
| secret | `podman secret inspect <name>` |
| login | `podman login --get-login <registry>` prints the requested username |
| build | `podman image exists <tag>` unless `force = true` |
| pull | `podman image exists <image@digest>` |

A converged run skips the operation; a guard runs with the same target session
and privilege. An existing secret or login is not updated: rotate by removing
the object or the auth entry (documented; no implicit overwrite).

**5. Digest verification.** A pull keeps the digest from the manifest and adds
a `PlanStep::Verify` step:
`podman image inspect --format '{{.Digest}}' <image>` must print that digest.
A build always inspects `{{.Id}}` after the build; if `digest` is declared, the
ID must match it. A local build has no registry digest, so the optional value
is an image ID, not a `sha256:` registry digest.

**6. Placement and login order.** The module runs after `file` and before
`quadlet`: the build context and files are in place, and the units consume the
images, networks and secrets. The internal registry is a quadlet service and
must already be running when a manifest logs in to it, so the registry lives in
an earlier manifest:

```
apply 10-registry.isetup 20-apps.isetup
```

A single manifest that deploys its own registry and then logs in to it is not
supported (the registry is not up when the login runs); that is documented. A
late login phase was rejected because private images must be pulled before the
quadlet units start.

## Consequences

- **Positive**: rootless network/secret/build/pull/login works in the target's
  storage; no secret in argv or logs; images are digest-pinned and verified;
  a converged run does nothing; the registry order is explicit through
  manifests.
- **Negative**: podman must be installed; builds are full and unpinned (the tag
  is the contract); a secret/login rotation needs an explicit removal; the
  login guard accepts any logged-in user for the registry; a local registry
  with a self-signed certificate needs the CA in the target's
  `~/.config/containers/certs.d`; the build context must be readable by the
  target.
- **Trade-offs**: `Stdin` and `Verify` are new plan variants instead of fields
  on every `Step`; they keep secret-bearing and output-checking commands
  explicit, and the runner reuses the same privilege and guard code. The
  target session runs from the target's home, which is also the sane default
  for its tools.

## Rejected alternatives

- **`[[command]]` with `runuser`**: the command module does not enter a target
  session (documented); a caller could build the prefix by hand, but secrets
  would still lack a stdin path and the storage would be easy to get wrong.
- **Password in argv or an environment variable**: visible in `plan`, the
  process list and the logs.
- **A late login phase after systemd**: private images must be pulled before
  the quadlet units start; the registry must be in an earlier manifest anyway.
- **Pulling by tag**: not reproducible and not verifiable; the digest is
  required.
- **A template per distribution**: podman's argv is identical everywhere.
- **Updating an existing secret/login**: implicit overwrite hides rotation and
  makes the guard dishonest; removal is explicit.
