# Architecture Decision Records

Decisions taken in this repository, newest last. Each record follows
`TEMPLATE.md`.

| ADR | Title | Status |
| --- | --- | --- |
| [ADR-0001](./ADR-0001-format-annotations.md) | Annotation format for bash scripts | Deprecated (superseded by ADR-0004) |
| [ADR-0002](./ADR-0002-architecture-modules.md) | Module architecture and script execution | Deprecated (superseded by ADR-0004) |
| [ADR-0003](./ADR-0003-format-isetup-toml.md) | Declarative `.isetup` manifest (TOML) | Deprecated (superseded by ADR-0008 for the placeholder syntax) |
| [ADR-0004](./ADR-0004-template-translation.md) | Template-driven command translation (approach B) | Deprecated (superseded by ADR-0008 for the placeholder syntax) |
| [ADR-0005](./ADR-0005-quadlet-template-verbs.md) | Quadlet units generated from template verbs | Deprecated (superseded by ADR-0008 for the placeholder syntax) |
| [ADR-0006](./ADR-0006-cli-config-file.md) | CLI configuration file | Proposed |
| [ADR-0007](./ADR-0007-systemd-firewalld-modules.md) | systemd and firewalld modules | Deprecated (superseded by ADR-0009 for the `[systemd]` section shape and ADR-0010 for the `[firewalld]` section shape) |
| [ADR-0008](./ADR-0008-at-placeholder-syntax.md) | `@{name}` placeholder syntax and `[[file]]` `content` field | Proposed |
| [ADR-0009](./ADR-0009-generic-verb-sections.md) | Generic verb sections: `[systemd]` as a verb map | Proposed |
| [ADR-0010](./ADR-0010-generic-verb-sections-firewalld.md) | Generic verb sections: `[firewalld]` as a verb map | Proposed |
| [ADR-0011](./ADR-0011-generic-verb-sections-users.md) | Generic verb sections: `[users]` user management | Proposed |
| [ADR-0012](./ADR-0012-target-user-rootless-units.md) | Target user for rootless quadlet and systemd units | Proposed |
| [ADR-0013](./ADR-0013-reliable-argv.md) | Reliable argv tokenization for template commands | Accepted |
| [ADR-0014](./ADR-0014-step-guards.md) | Step guards, idempotent writes and explicit unit modes | Accepted |
| [ADR-0015](./ADR-0015-target-overrides.md) | Per-manifest target and user-mode overrides | Accepted |
| [ADR-0016](./ADR-0016-file-lifecycle.md) | File lifecycle and unit cleanup | Accepted |
| [ADR-0017](./ADR-0017-strict-probe.md) | Strict probe module | Accepted |
| [ADR-0018](./ADR-0018-command-module.md) | Constrained command module | Accepted |
| [ADR-0019](./ADR-0019-git-module.md) | Git module | Accepted |
| [ADR-0020](./ADR-0020-two-pass-preflight.md) | Two-pass preflight for multiple manifests | Proposed |
| [ADR-0021](./ADR-0021-podman-module.md) | Podman storage and registry operations | Proposed |
| [ADR-0022](./ADR-0022-quadlet-fields.md) | Per-entry quadlet container fields | Proposed |
| [ADR-0023](./ADR-0023-resilient-probes.md) | Resilient probes: retries, internal CA and TLS expiry | Proposed |
| [ADR-0024](./ADR-0024-firewalld-zones.md) | Explicit firewalld zones | Proposed |
| [ADR-0025](./ADR-0025-restart-if-changed.md) | Restart units only when something changed | Proposed |
| [ADR-0026](./ADR-0026-tls-module.md) | Typed TLS/CA module | Proposed |
| [ADR-0027](./ADR-0027-restic-module.md) | Typed restic module | Proposed |
| [ADR-0028](./ADR-0028-package-repositories.md) | Package repositories | Proposed |
| [ADR-0029](./ADR-0029-7z-extract.md) | 7z extraction | Proposed |
| [ADR-0030](./ADR-0030-download-extensions.md) | Download auth, headers, retries and SHA512 | Proposed |
