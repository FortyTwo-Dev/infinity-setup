# infinity-setup

A Rust CLI that automates the setup and configuration of Linux machines
(desktop and server), across distributions, driven by a declarative
`.isetup` manifest.

## Concept

Instead of one large script per machine or per distribution, a manifest
declares *what* a machine should have, and modules translate that intent into
concrete commands for each distribution's package manager.

```toml
# example.isetup
[packages]
update = true
install = ["git", "curl", "htop"]

[packages.distro.arch]
install = ["git", "curl", "htop", "base-devel"]
```

The commands themselves live outside the code, in `templates/`: a
`packages.toml` contract declares the supported distributions and verbs, while
per-package-manager templates (`dnf.sh`, `apt.sh`, `pacman.sh`) carry the
concrete commands.

See `docs/` for conventions, architecture decisions, testing policy, and git
workflow.

## Usage

```
infinity-setup detect                      # print the detected distribution
infinity-setup plan <manifest.isetup>       # print what would run
infinity-setup apply <manifest.isetup>      # actually run it
```

Add `--distro <id>` to `plan`/`apply` to override the detected distribution.

## Development

- `cargo build`
- `cargo test`

Read `AGENTS.md` before contributing.
