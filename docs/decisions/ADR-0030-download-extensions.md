# ADR-0030 : Download auth, headers, retries and SHA512

- **Status** : `proposed`
- **Date** : 2026-12-02

## Validation

| Field        | Value |
|--------------|-------|
| Validated    | no    |
| Validated by | -     |
| Validated on | -     |

## Context

`[[download]]` could fetch a URL to a destination and verify a SHA256. Real
artifacts need an authenticated endpoint, extra headers, a retry on a transient
failure, and sometimes a SHA512. A secret must not enter the plan, the argv or
the logs.

## Decision

**1. New optional fields on `[[download]]`.**

| Field | Meaning |
|-------|---------|
| `headers` | non-secret HTTP headers, one `Name: value` per entry |
| `config_file` | absolute curl `--config` file; holds credentials/options, its content never enters the plan |
| `retries` | curl `--retry` count (0 by default) |
| `retry_delay` | curl `--retry-delay` seconds (default 2) |
| `sha512` | optional SHA512 in addition to `sha256` |

Headers with a newline, an empty header, a relative/empty `config_file` and an
empty `sha512` are parse errors. Strings resolve `@{...}`.

**2. The curl flags are pre-rendered per entry.** The download module builds a
`curl_args` field (`--retry N --retry-delay S --retry-connrefused`, `-H "..."`,
`--config "..."`) and the `fetch` template becomes:

```
curl -fSL <curl_args> -o '<dest>' '<url>'
```

The values are quoted once by the module; the template tokenizer keeps them
whole. A header is data and is visible in the plan: a credential belongs in
`config_file` (a curl config with `user = "..."`, `header = "Authorization:
..."`), whose path is visible but whose content never is.

**3. Checksums are grouped per verb.** Downloads with `sha256` produce a
`verify` step, downloads with `sha512` a `verify-sha512` step
(`echo '<hash>' '<dest>' | sha512sum -c -`), and a download with both runs
both. A download without a checksum only fetches.

**4. Retries are curl's.** `--retry-connrefused` covers a service that is not up
yet; `--retry` covers the transient HTTP statuses. The fetch remains guarded by
`@creates: <dest>`, so a second apply does not re-download.

## Consequences

- **Positive**: an authenticated mirror, a header-gated artifact and a flaky
  endpoint are usable; a SHA512 is available; the secret file stays out of the
  plan; the e2e covers a 503 then a 200, a header, basic auth, both checksums
  and a connection-refused retry.
- **Negative**: `headers` are visible and must not carry a secret; a
  `config_file` is opaque to `check` (curl validates it at run time); retries
  are curl semantics, not a generic policy; both checksums are computed when
  both are declared.
- **Trade-offs**: reusing curl avoids a Rust HTTP client and its TLS/auth
  stack. The config file is the escape hatch for a credential or an option the
  typed fields do not model.

## Rejected alternatives

- **`user = "user:pass"` in the manifest**: visible in the plan and the process
  list.
- **A secret header in `headers`**: visible in the plan and the logs; use a
  config file.
- **A Rust `reqwest`/`ureq` dependency**: a new TLS and HTTP stack for a
  download the installed curl already performs.
- **A shell command with the flags in the manifest**: the flags are generated
  from typed fields and quoted by the module.
