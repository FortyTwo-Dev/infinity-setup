# ADR-0008 : `@{name}` placeholder syntax and `[[file]]` `content` field

- **Status** : `proposed`
- **Date** : 2026-12-01

## Validation

| Field        | Value |
|--------------|-------|
| Validated    | no |
| Validated by | - |
| Validated on | - |

## Context

Since ADR-0005, template verbs render **verbatim multi-line bodies** (unit
files, and soon file contents), not just one-line commands. Those bodies
routinely contain literal braces: JSON and YAML snippets, Go templates,
`systemd` specifier-style text, shell parameter expansions. With the old
`{name}` placeholder syntax, every literal `{` in a rendered file collided
with the substitution engine: in strict template verbs it was a hard error
("unknown placeholder" / "unclosed `{`"), so a quadlet unit or a config file
containing `{...}` could not be rendered at all. Command verbs were worse in
a different way: an unclosed `{` was silently kept, so a typo could silently
skip a step.

The manifest side (`Manifest::resolve`, ADR-0003) has the same collision:
a `[[file]]` entry could not carry raw JSON/YAML text in a string field.

Separately, `[[file]]` entries could only *move* existing files (`source` +
`dest`); there was no way to *author* a small config file declaratively from
the manifest.

## Decision

**Part 1 — the placeholder syntax becomes `@{name}` everywhere.**

- Manifest references: `@{variable.<key>}`, `@{download.<name>.dest}`,
  `@{download[<i>].dest}` (`Manifest::resolve`).
- Template placeholders: `@{key}` in command verbs (`substitute`) and in
  strict template verbs — body, `@dest`, `@description`
  (`substitute_text`).
- A literal `{` or `}` is now an **ordinary character** and is never
  interpreted. A literal `@{` sequence keeps the old `{` semantics: a hard
  error in strict contexts (unknown placeholder `@{key}` / unclosed `@{`)
  and a silent skip in command verbs (the step is dropped, an unclosed
  `@{` is kept literally).
- Error messages name the new syntax: `unknown placeholder @{key}`,
  `unclosed '@{'`.

Why `@`: `#` was rejected because it is a comment marker in sh, YAML and
unit files — `#{name}` would be swallowed as a comment before substitution
ever saw it. `@{` is rare in real text: emails (`user@host`) and image
digests (`image@sha256:...`) have no brace after the `@`. The known edge is
accepted: a template **body line starting with `# @{`** parses as a directive
(`# @key: value`) and errors at load time; template authors must not start a
body line with `# @{`.

This supersedes the `{name}` syntax of ADR-0003 (manifest references),
ADR-0004 (command placeholders) and ADR-0005 (strict template placeholders).

**Part 2 — `[[file]]` entries gain an optional `content` field.**

```toml
[[file]]
dest = "/etc/myapp/config.json"
content = """
{"name": "myapp", "dir": "@{variable.apps_dir}"}
"""
mode = "640"
```

- `content` and `source` are **mutually exclusive** (parse error if both).
- When `content` is present, `op` must be the default `copy` (parse error
  otherwise, with a clear message) — a content entry is a *write*, not a
  copy/move/symlink/mkdir.
- `content` is resolved at parse time like every other field: `@{variable.*}`
  and `@{download.*.dest}` references inside it are substituted then, while
  literal `{`/`}` pass through untouched (this is the acceptance case: a
  JSON/YAML snippet with braces).
- `manifest.file_items()` routes content entries to a new group keyed
  `"write"` with item `{dest, content}`; `mode`/`owner` on the same entry
  still produce the existing `mode`/`owner` groups.
- `templates/file/contract.toml` order becomes
  `["write", "mkdir", "copy", "move", "symlink", "mode", "owner"]` with a
  new `[verbs.write] kind = "template"`, and `templates/file/fs.sh` gains a
  template verb that renders a `PlanStep::Write`:

  ```bash
  # @verb: write
  # @dest: @{dest}
  # @description: Write file content
  @{content}
  ```

  Because `write` is first in the contract order and `mode`/`owner` are
  last, a content entry with `mode`/`owner` is written first and then
  chmod'ed/chown'ed (the runner's `WriteStep` path already applies mode/owner,
  and the `mode`/`owner` command verbs run after it).

## Consequences

- **Positive**: rendered configs (JSON/YAML/Go/unit files) can contain
  literal braces; the acceptance case — a `[[file]]` content with raw JSON
  braces plus an `@{variable.*}` ref — works end to end. Manifests can
  author small config files without a source file on disk. Template errors
  name the actual syntax (`@{...}`).
- **Negative**: `@{` can no longer appear literally in a manifest string or
  a strict template body (hard error / skipped step); there is no escape
  sequence. A template body line starting with `# @{` is a directive, not
  text (documented edge).
- **Trade-offs**: one syntax change touches every template, example and test;
  the migration is mechanical (`{name}` -> `@{name}`) and greppable.

## Rejected alternatives

- **Keeping `{name}` and adding an escape (`\{`)**: rejected — escapes leak
  into rendered files (the engine would have to unescape), and every JSON
  snippet would need `\{`/`\}`; error-prone and ugly in the common case.
- **`#{name}`**: rejected — `#` starts a comment in sh/YAML/unit files, so
  placeholders would be commented out before substitution.
- **`%{name}` or `${name}`**: rejected — `$` collides with shell variable
  expansion in command verbs (the runner executes some commands through
  `sh -c`), `%` is used by systemd specifiers and date formats.
- **Authoring files only via quadlet-style template verbs**: rejected for
  `[[file]]` — a one-off config file does not deserve a whole `.unit`
  template file; the inline `content` field covers it, while `[[quadlet]]`
  keeps its template-file model.
