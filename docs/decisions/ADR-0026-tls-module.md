# ADR-0026 : Typed TLS/CA module

- **Status** : `proposed`
- **Date** : 2026-12-02

## Validation

| Field        | Value |
|--------------|-------|
| Validated    | no    |
| Validated by | -     |
| Validated on | -     |

## Context

The deployment needs an internal root CA and a wildcard leaf for Traefik, the
registry and the apps. The certificates must have the right SAN, private keys
must stay `0600`, the root must be trusted by the host, and a leaf must be
renewed before it expires. A `[[command]]` with openssl can do it, but every
manifest would repeat the same incantations and the renewal/permission logic
would live in each deployment.

A shell template per distribution would duplicate that logic and make SAN,
quoting and key modes easy to get wrong. A module that exposes every openssl
option would become a copy of the openssl CLI and still miss the exotic flows.

## Decision

**1. A typed `[[tls]]` section with two kinds.**

| Field | Root | Leaf |
|-------|------|------|
| `kind` | `root` | `leaf` |
| `name` | required, `[a-zA-Z0-9_.-]+` | required |
| `dir` | required, absolute | required, absolute |
| `common_name` | optional, defaults to `name` | optional, defaults to `name` |
| `san` | forbidden | required, at least one |
| `ca` | forbidden | required, a root name in the same `dir` |
| `days` | default 3650 | default 825 |
| `renew_days` | forbidden | default 30, must be `< days` |
| `key_type` | `rsa` (default) or `ec` (P-256) | same |
| `key_bits` | RSA only, default 4096, at least 2048 | same |
| `config` | optional OpenSSL config, absolute | same |
| `trust` | optional, install the root | forbidden |
| `owner` | forbidden (the root key stays root-owned) | optional `user[:group]` for the leaf key |
| `restart` | optional units to restart after a write | same |

Strings resolve `@{...}`; empty names, relative paths, empty SANs, a leaf
without a CA/SAN, `renew_days >= days`, `trust` on a leaf and unknown fields
are parse errors.

**2. Generation and renewal.**

- Root: `install -d -m 0755 <dir>`, then `openssl genrsa` (or `ecparam`),
  `chmod 600`, `openssl req -x509` with `basicConstraints=critical,CA:TRUE` and
  `keyUsage=critical,keyCertSign,cRLSign` (unless a `config` supplies the
  extensions), `chmod 644`. The key and the certificate are guarded by
  `test -s <cert>`: a root is created once and never overwritten silently.
- Leaf: `openssl genrsa`, `chmod 600`, an optional `chown -- <owner>` (the key
  stays 0600, so a rootless consumer such as Traefik can read it),
  `openssl req -new` with
  `-addext subjectAltName=<san joined>`, then `openssl x509 -req` with
  `-CA <ca>.crt`, `-CAkey <ca>.key`, `-CAcreateserial`, `-days`,
  `-copy_extensions copy` (OpenSSL 3), and `chmod 644`. The generation steps are
  guarded by `openssl x509 -checkend <renew_days * 86400> -noout -in <cert>`:
  a valid leaf is left alone, an expiring one is regenerated.
- `config` is passed to `openssl req`; it supplies advanced extensions/EKU.
  With a root `config`, the config owns the CA extensions.

**3. Trust.** `trust = true` on a root installs the certificate and refreshes
the store, with sudo:

| Distro | Anchor | Refresh |
|--------|--------|---------|
| fedora, rocky | `/etc/pki/ca-trust/source/anchors/<name>.crt` | `update-ca-trust` |
| debian, ubuntu | `/usr/local/share/ca-certificates/<name>.crt` | `update-ca-certificates` |
| arch | `/etc/ca-certificates/trust-source/anchors/<name>.crt` | `trust extract-compat` |

An unsupported distro is a plan error. The install and refresh are idempotent
and run on every apply that declares `trust`.

**4. Placement and identity.** The module runs after `file` (a `config` may be
deployed there) and before `podman`/`quadlet`/`systemd`. It runs as the invoking
identity; the trust steps use sudo. Certificates are host-owned, not target
files; a rootless Traefik mounts them. No key or secret enters the plan, the
argv or the logs: only paths.

**5. Reload.** A certificate write is a `PlanStep::Changed`: it sets the
runner's changed flag only when the step actually ran (a valid leaf skips it).
`restart = ["traefik.service"]` appends an `IfChanged` restart step after the
entry, so the consumer restarts exactly when the certificate was created or
renewed. The restart runs in the target user's session when the manifest targets
one, as the invoking user in rootless mode, and through `sudo` in rootful mode.
The target's user manager is expected to be running (it is, for a rootless
service); the module does not duplicate the systemd prelude.

`restart` requires the consumer unit to exist when the TLS entry runs. The TLS
module is before `quadlet`/`systemd`, so **do not set `restart` in a
first-deploy manifest that also creates the unit**: use
`[systemd] restart-if-changed` in that same manifest instead (the TLS `Changed`
flag is global and systemd runs after TLS), or run a separate TLS-only renewal
manifest after the application. The e2e creates the consumer in an earlier
manifest and exercises the renewal shape.

An intermediate CA, HSM, CRL/OCSP or a non-standard chain stays a
`[[command]]` with explicit argv; the module does not try to model it.

## Consequences

- **Positive**: the CA/wildcard is declarative, validated and reproducible;
  keys are `0600` and certificates `0644`; a leaf renews only when needed; the
  SAN and chain are verified by the probe with the generated CA; the standard
  path is typed while `config` and `[[command]]` keep the advanced cases open.
- **Negative**: the root is create-only (replacing it is a manual removal); a
  leaf `owner` is a host account name the operator must create; a restart runs
  only when the certificate was written in the same apply, requires the unit to
  already exist (first deploy uses `[systemd] restart-if-changed`), and the
  target user manager must already be up;
  a root `config` must define its own CA extensions; the module does not manage
  CRL/OCSP/intermediate chains; trust refreshes on every apply; reloading the
  consumer is explicit; OpenSSL 3 is required for `-copy_extensions copy`.
- **Trade-offs**: a typed module covers the deployment's common case and keeps
  the security-sensitive details in one tested place. The escape hatches are
  the OpenSSL `config` (no shell) and `[[command]]` (explicit argv), not a
  template with a script.

## Rejected alternatives

- **Shell templates per distribution**: duplicated renewal/permission logic,
  quoting risk, and a per-distro trust branch in shell.
- **A universal module with every openssl option**: it becomes a CLI copy and
  still cannot cover HSM/CRL flows.
- **`extra_args = [...]` passthrough**: an unvalidated option hatch; `config`
  is explicit and reviewable.
- **Generating the certificates with `[[command]]` in every manifest**: the
  renewal guard, modes and trust would be rewritten per deployment.
- **Trusting the leaf instead of the root**: a leaf is not a CA; trust belongs
  to the root.
