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
| [ADR-0007](./ADR-0007-systemd-firewalld-modules.md) | systemd and firewalld modules | Deprecated (superseded by ADR-0009 for the `[systemd]` section shape; the firewalld part stays relevant) |
| [ADR-0008](./ADR-0008-at-placeholder-syntax.md) | `@{name}` placeholder syntax and `[[file]]` `content` field | Proposed |
| [ADR-0009](./ADR-0009-generic-verb-sections.md) | Generic verb sections: `[systemd]` as a verb map | Proposed |
