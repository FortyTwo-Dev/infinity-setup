# ADR-0023 : Resilient probes: retries, internal CA and TLS expiry

- **Status** : `proposed`
- **Date** : 2026-12-02

## Validation

| Field        | Value |
|--------------|-------|
| Validated    | no    |
| Validated by | -     |
| Validated on | -     |

## Context

The probes from ADR-0017 run once, immediately. A service that becomes ready
two or three seconds after `systemctl start` fails the apply even though the
deployment is correct. The HTTP probe trusts only the system store, so an
internal CA cannot be used. There is no certificate-expiry check, and a
container probe needs a healthcheck declared in the quadlet unit (ADR-0022).

## Decision

**1. Retries and delay on every probe.** `retries` (default `5`) and `delay`
(in seconds, default `1`) apply to every kind, native or command. `retries` is
the number of attempts *after* the first; a probe has `retries + 1` attempts
and waits `delay` seconds between them. A failing attempt prints its error and
the next attempt number; the last error is the one that stops the apply. The
plan shows `retries N delay Ns` when `N > 0`.

**2. The HTTP probe accepts an internal CA.** `cacert = "<path>"` adds
`--cacert <path>` to the curl argv. The path is not a secret; it points to a CA
bundle the deployment installed.

**3. A native `tls` probe.**

| Field | Meaning |
|-------|---------|
| `host`, `port` | the endpoint to connect to |
| `servername` | optional SNI and hostname to verify (defaults to `host`) |
| `cacert` | optional CA bundle; the system store when absent |
| `timeout` | optional seconds for the handshake (default 5) |
| `min_days` | fail when the leaf expires within this many days (default 30) |

The probe runs `timeout <n> openssl s_client -connect <host>:<port>
-servername <name> -verify_hostname <name> -verify_return_error -showcerts`
(with `-CAfile` when `cacert` is set), extracts the leaf PEM, then runs
`openssl x509 -noout -checkend <min_days * 86400>` with that PEM on stdin.
The chain, the hostname and the remaining validity are checked; no Rust TLS
dependency is added. `timeout` prevents a handshake against an unresponsive
endpoint from hanging the apply.

**4. Command probes are retried through a wrapper.** The systemd, HTTP,
firewall and container probes build a command `Step`; a new `PlanStep::Retry`
wraps it with the retry policy. Native `tcp`/`dns`/`tls` probes carry the policy
on `ProbeStep`. The runner reuses the same execution, guard and privilege code;
a retry is a repeated attempt, not a new plan step.

**5. The container healthcheck is a quadlet field.** ADR-0022 adds
`HealthCmd`/`HealthInterval`/`HealthRetries`; `[[probe]] kind = "container"`
runs `podman healthcheck run`, so the unit must declare one. The probe does not
invent a healthcheck.

## Consequences

- **Positive**: a service that needs a few seconds passes; an internal CA is
  usable; an expiring certificate fails before it breaks the service; a hung
  TLS handshake is bounded; the retry policy is data, visible in the plan.
- **Negative**: `openssl` and coreutils `timeout` must be installed (the
  packages module can do it); the delay is fixed, with no backoff or jitter;
  the TLS probe checks the leaf expiry, not revocation; a failing probe with
  the default five retries waits up to five seconds; a container probe is only
  as good as the unit's healthcheck.
- **Trade-offs**: two openssl processes and a PEM extraction rather than a
  shell pipeline or a TLS crate; the extraction is small and tested, and the
  argv stays shell-free. The retry defaults favour a real deployment over the
  old immediate failure; a probe that must fail fast sets `retries = 0`.

## Rejected alternatives

- **`sleep` before the probe in a template**: it always waits, even when the
  service is ready, and makes the plan lie about its steps.
- **`curl --retry` for HTTP only**: it does not cover systemd, TCP, firewall or
  container probes, and it hides the retry policy in the argv.
- **A TLS crate (`rustls`, `native-tls`)**: a new dependency for a check the
  installed openssl performs; the project forbids an unvalidated dependency.
- **`--insecure` on curl**: it would hide the certificate failure the probe
  exists to catch.
- **A shell pipeline `openssl s_client | openssl x509`**: quoting, a shell, and
  a pipeline; two `Command`s with a PEM passed on stdin avoid all three.
- **Trusting the system store only**: an internal CA would be unusable without
  installing it machine-wide, which the deployment may not own.
