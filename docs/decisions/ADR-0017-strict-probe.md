# ADR-0017 : Strict probe module

- **Status** : `accepted`
- **Date** : 2026-12-02

## Validation

| Field        | Value |
|--------------|-------|
| Validated    | yes   |
| Validated by | project owner |
| Validated on | 2026-12-02 |

## Context

`apply` returns `0` as soon as every step exited successfully. The VM tests
showed the gap: a quadlet service can start and fail, a socket can be inactive,
a published port can be closed, and the run still looks successful. The status
verbs added in the previous step (`is-active`, `query-port`) print the state but
accept the failure codes, because they are informational.

A deployment needs a **verification** phase: after the files and services are in
place, check the real state and fail the run when it is wrong.

## Decision

**1. A typed `[[probe]]` section.** Each entry is tagged by `kind` and carries
its own fields; the manifest parser resolves `@{…}` in them and validates the
shape (a probe with the wrong fields is a parse error):

| `kind` | Fields | Check |
|--------|--------|-------|
| `systemd` | `unit`, optional `enabled` | `systemctl --quiet [--user] is-active <unit>`, then `is-enabled` when `enabled = true` |
| `tcp` | `host`, `port`, optional `timeout` (default 5) | TCP connect with a timeout |
| `http` | `url`, optional `timeout` (default 5) | `curl --fail --silent --show-error --output /dev/null --max-time <n> <url>` |
| `dns` | `name` | name resolution |
| `firewall` | exactly one of `port` or `service` | `firewall-cmd --query-port` / `--query-service` |
| `container` | `name` | `podman healthcheck run <name>` |

`tcp` and `dns` are new `PlanStep::Probe` steps executed in Rust
(`TcpStream::connect_timeout`, `ToSocketAddrs`): no shell, no `nc`/`dig`
dependency, and a bounded timeout. The other kinds are argv commands.

**2. Strict, not informative.** Every probe fails the plan on a non-success. No
`@exit-codes` acceptance is involved: `is-active` returning `3` or `query-port`
returning `1` stops the run with the failing probe named. A probe does not
repair anything; it reports.

**3. The effective target.** The `systemd` and `container` probes use the
manifest's effective target and mode (ADR-0015): a target session is entered
with the same `runuser -u <name> -- env XDG_RUNTIME_DIR=… DBUS…` prefix as the
systemd module (the helper now lives on `TargetUser`), the rootful mode uses the
system manager and `sudo podman`, and the rootless mode the invoking user's
manager. `firewall` runs with `sudo`; `http` and the other checks run as the
invoking identity. The target is resolved only when a `systemd` or `container`
probe needs its session, so a `tcp`/`http`/`dns` probe does not require the
account to exist yet.

**4. Placement.** The probe module sits after the deployment modules
(`firewalld`, then `command`) and before `cleanup`: it verifies the running
state, and an uninstall manifest that removes units would fail a probe if it
carried one. A manifest that removes services therefore does not declare
probes.

**5. TLS.** For now, TLS verification is an `http` probe on an `https://` URL:
`curl` validates the chain and the expiry (an expired certificate fails). A
dedicated certificate-expiry probe (`openssl x509 -checkend`) is a follow-up,
not part of this decision.

## Consequences

- **Positive**: a deployment that looks complete but is not fails the run; the
  failing probe is named; the checks are data, validated at `check`, and a
  target's user manager is verified in the right session; no new dependency.
- **Negative**: `http` depends on `curl`, `container` on `podman` and
  `firewall` on `firewalld`; a probe in an uninstall manifest would check a
  service that is about to disappear (the manifest must omit it); certificate
  expiry is not checked beyond curl's expiry validation.
- **Trade-offs**: a probe is a run-time check, not a convergence step; it does
  not retry, so a service that needs a few seconds to become ready fails. A
  retry/backoff is a possible follow-up. `tcp`/`dns` are native and bounded;
  `http` is delegated to `curl` to avoid an HTTP client dependency.

## Rejected alternatives

- **Shell checks** (`test`, `nc -z`, `dig`, `curl` in `sh -c`): fragile
  quoting, extra tools on the target, and the plan would not be testable as
  argv. The native `tcp`/`dns` steps and argv commands avoid it.
- **A `[probe]` verb map** like `[systemd]`: the checks are heterogeneous
  (unit, host/port, URL, name, container) and a map forces every field into one
  flat shape; a tagged entry types each check.
- **A probe per tool** (`dns`, `http`, `tls`, `container` modules): the probe is
  one concern — verify after apply — and one module keeps the order and the
  report.
- **Accepting the status codes** (`3`, `1`) in a probe: that is the status verb,
  not a verification; it would hide exactly the failure this ADR exists to
  catch.
- **Building it on the future `command` module**: the probe would need a shell
  or a generic argv entry plus conditions; a typed check is clearer and can be
  validated at `check`.
