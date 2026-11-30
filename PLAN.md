# Plan — v1

Roadmap and notes for the first stable version. This is a living document; it
complements the ADRs in `docs/decisions/` (which record *why* decisions were
made) by recording *what* remains to be built.

## Vision

A Rust CLI that automates the installation and configuration of Linux machines
(desktop and server) across distributions, by orchestrating many small,
single-purpose bash scripts instead of one large setup script.

Each script carries prefixed annotations (`# @key: value`) that tell the
program what to display, which module handles it, and which distribution it
targets. Over time, modules become a reusable engine driven by a declarative
file of our own, rather than raw scripts.

## Current state (PoC)

- CLI with two commands: `list` and `run <script>`.
- Annotation parser (`src/annotation.rs`) for `# @key: value`.
- Catalog discovery (`src/catalog.rs`) over `scripts/*.sh`.
- One module (`packages`) behind the `Module` trait, sharing execution via
  `modules::execute()`.
- Approach A: scripts are executed as-is; annotations are metadata only.
- Multi-distro is "accepted" per distro (`supports()`), with one script per
  distribution.

## v1 goals

1. **Solidify the annotation format** — freeze the key set, document edge cases,
   and add the keys we will actually need (see below).
2. **Grow the module set** — at least `packages`, `download`, and `config`.
3. **Introduce the declarative file (approach B)** — a project manifest that
   drives modules in the background, the "surcouche" discussed early on.
4. **Robust CLI** — proper argument parsing, help, error messages, and a
   sensible UX (prompts/confirmation before destructive steps).
5. **Release workflow** — first `develop` → `main` stable cut, tagged `v1.0.0`.

## Detailed work items

### 1. Annotation format

- Freeze the recognized keys and their semantics (see ADR-0001).
- Candidate new keys:
  - `@id` — stable identifier, decoupled from the file name.
  - `@depends` — ordering/dependency between scripts.
  - `@interactive` — flag for prompts.
  - `@arch` — architecture constraint (optional, later).
- Decide how multiple values and lists are represented consistently.
- Add validation with clear, actionable error messages (a script with a missing
  `@module` or `@description` should fail loudly, not silently).

### 2. Modules

Each module implements the `Module` trait. Candidates for v1:

- **packages** — install/update/remove via the distro package manager. Move
  toward translating a generic action (e.g. `install: git curl`) into the right
  manager (`dnf`, `apt`, `pacman`) once approach B lands.
- **download** — fetch files (`curl`/`wget`), checksums, extract archives.
- **config** — write/copy configuration files, manage dotfiles, symlinks.
- (later) **systemd**, **git**, **shell**, **user** — grouped by responsibility.

Suggestion: keep one module = one responsibility (see `docs/conventions.md`),
and put shared helpers in the module layer, not duplicated per module.

### 3. Declarative file (approach B)

- A project manifest (e.g. `setup.toml`) that references modules and their
  parameters, replacing raw per-distro scripts.
- The module translates declarations into concrete commands per distribution.
- This is the real payoff of the module engine; schedule it after the module
  set is stable.

### 4. CLI

- Migrate from `std::env::args` to `clap` (derive) once commands multiply —
  validate the dependency with the user first (see `AGENTS.md`).
- Commands to consider:
  - `list` — with filtering by distro/module.
  - `run <script|target>` — script name first, then declarative targets.
  - `init` — scaffold a new annotated script or manifest.
  - `check` — validate annotations without running.
- Confirmation/prompt before potentially destructive operations.

### 5. Release

- Follow `docs/git-workflow.md`: merge `develop` into `main`, tag `v1.0.0`.
- Ensure CI (build, fmt, clippy, test) is green before release.

## Suggestions (open questions)

- **Script ordering**: introduce an execution order / dependency concept
  (`@depends` or manifest order) so a full machine setup can run top-to-bottom.
- **Output style**: add color/status markers (`colored`) for a friendlier UX —
  validate dependency before adding.
- **Dry-run mode**: `--dry-run` that prints what would run without executing.
- **Config layering**: allow `requires` (sudo, network, reboot) to gate or warn
  before running a script.
- **Testing strategy**: keep modules thin and testable; extract process
  execution so the core can be tested without a real system (see
  `docs/testing.md`).
- **Distribution coverage**: start with `fedora`, then `debian`/`ubuntu`, then
  `arch`; add `opensuse`/`alpine` as the module engine matures.
- **Idempotency**: prefer scripts that are safe to re-run.

## Definition of done for v1

- A manifest-driven setup can run a multi-step, multi-module configuration on
  at least one distribution end to end.
- `list`, `run`, and `init` (or `check`) are usable with helpful errors.
- Docs, ADRs, and tests reflect the final behavior.
- `develop` → `main` tagged `v1.0.0` with CI green.
