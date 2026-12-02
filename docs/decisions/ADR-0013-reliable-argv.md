# ADR-0013 : Reliable argv tokenization for template commands

- **Status** : `accepted`
- **Date** : 2026-12-02

## Validation

| Field        | Value |
|--------------|-------|
| Validated    | yes   |
| Validated by | project owner |
| Validated on | 2026-12-02 |

## Context

A command verb is a single template line. The engine substitutes its
`@{placeholders}`, then splits the result with `str::split_whitespace` to build
`Step.argv`, the argument vector it executes when the command needs no shell.

That split ignores quoting: a value containing a space becomes several
arguments. The known case is firewalld's rich rule:

```toml
[[firewalld]]
add-rich-rule = ["rule family=ipv4 source address=10.0.0.0/8 accept"]
```

with `firewall-cmd --permanent --add-rich-rule=@{value}` renders
`… --add-rich-rule=rule family=ipv4 …`, which `split_whitespace` turns into
`--add-rich-rule=rule`, `family=ipv4`, … — a truncated option and stray
arguments. The module test only asserted `command`, never `argv`, so it passed.

Templates are shell-like by nature, and quoting is the usual way to keep a value
together. The same split also decides whether a command needs a shell: an
operator inside a quoted value currently looks like a pipeline.

## Decision

**1. A small tokenizer for template commands.** `src/template/argv.rs` exposes
`tokenize(command) -> Result<Vec<String>>`:

- whitespace separates words;
- `'…'` groups a word literally; `"…"` groups a word with backslash escapes;
- a backslash outside single quotes escapes the next character;
- quotes are removed, and adjacent quoted and unquoted segments concatenate
  (`foo"bar baz"qux` is one word);
- an empty quoted word (`''`) is a real, empty argument;
- no expansion: `$`, globs, command substitution and arithmetic stay literal;
- an unclosed quote or a trailing backslash is a hard error naming the verb and
  the template, at `check`/`plan` time.

**2. `needs_shell` is quote-aware.** It tokenizes the raw template and looks for
a standalone operator (`|`, `&&`, `||`, `;`, `>`, `<`, `>>`). An operator inside
quotes is literal and no longer forces `sh -c`. The shell path keeps its
existing value whitelist; quoted values are not a new injection surface.

**3. Template convention: quote a placeholder that may contain a space.** The
shipped templates single-quote such placeholders:

```bash
# firewalld/firewalld.sh
firewall-cmd --permanent --add-rich-rule='@{value}'

# file/fs.sh
cp -r '@{source}' '@{dest}'
```

For a non-shell command the tokenizer strips the quotes; for a shell command
the shell does. A list placeholder that must expand to several arguments
(`@{packages}`) stays unquoted, by design.

**4. `Step.argv` is tokenized; `Step.command` keeps the rendered text** for the
plan display and for `sh -c`. The shell decision still comes from the raw
template (ADR-0011), never from the substituted value.

No dependency is added and the manifest format does not change.

## Consequences

- **Positive**: a rich rule or a path containing spaces reaches the program as
  one argument; the `add-rich-rule` bug is fixed; an unclosed quote fails before
  anything runs; an operator inside quotes no longer switches a command to a
  shell; the tokenizer is pure and unit-tested.
- **Negative**: template authors must quote a value with spaces; a custom
  template that leaves it unquoted still splits (it was already broken); a value
  containing a single quote must use double quotes, and a shell command still
  rejects quotes in its values; the plan display now shows the template quotes.
- **Trade-offs**: this is not a full shell parser (no expansion, and `a|b`
  without spaces is still one word); it deliberately covers what templates
  need. The quotes belong to the template, not to the value.

## Rejected alternatives

- **A `# @argv:` directive listing the arguments**: explicit, but it adds a
  second representation of every command and a new template syntax for no
  behaviour the tokenizer cannot express.
- **Adding `shlex` or `shell-words`**: a new dependency for a parser small
  enough to own; the project forbids adding a dependency without validation.
- **Running every command through `sh -c`**: reintroduces shell interpretation
  of values, needs the whitelist everywhere, and makes `check` weaker.
- **Carrying an explicit argv in the manifest for every verb**: that is the
  constrained command module (ADR-0018); template commands stay shell-like.
