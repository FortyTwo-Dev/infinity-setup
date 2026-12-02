# ADR-0029 : 7z extraction

- **Status** : `proposed`
- **Date** : 2026-12-02

## Validation

| Field        | Value |
|--------------|-------|
| Validated    | no    |
| Validated by | -     |
| Validated on | -     |

## Context

The extract module handles tar and zip. A deployment may fetch a `.7z`
archive; rejecting it would force a `[[command]]` with the same
`mkdir`/extract/guard logic.

## Decision

**1. A `SevenZ` archive format.** `ArchiveFormat` gains `SevenZ`, detected from
an explicit `format = "7z"` / `"sevenz"` or from a `.7z` source, and mapped to
the `sevenz` contract verb.

**2. The `auto.sh` template gains a `sevenz` block.**

```
mkdir -p '<dest>' && 7z x -y -o'<dest>' '<source>'
```

It keeps the `@creates: <dest>` guard, so a second apply skips the extraction.

**3. The binary is external.** `7z` comes from `7zip` (Rocky/Fedora EPEL) or
`p7zip-full` (Debian/Ubuntu); the packages module can enable EPEL and install
it. No Rust 7z dependency is added.

## Consequences

- **Positive**: a `.7z` archive is a first-class extract entry with the same
  guard and destination semantics as tar/zip; no new module; the e2e covers it.
- **Negative**: `7z` must be installed (a separate package); the command runs
  through the shell because of `mkdir -p && 7z`, as the existing tar/zip blocks
  already do; `7z` options are fixed (`x -y -o`).

## Rejected alternatives

- **A new `7z` module**: the extraction is one verb next to tar/zip.
- **A Rust crate**: a new dependency for an external format that the `7z`
  binary already handles.
- **A `[[command]]` per archive**: duplicated `mkdir`/guard logic and no format
  detection.
