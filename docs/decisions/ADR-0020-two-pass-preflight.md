# ADR-0020 : Two-pass preflight for multiple manifests

- **Status** : `proposed`
- **Date** : 2026-12-02

## Validation

| Field        | Value |
|--------------|-------|
| Validated    | no    |
| Validated by | -     |
| Validated on | -     |

## Context

`apply a.isetup b.isetup` used to parse and check the target of both manifests,
then plan and apply `a`, then plan and apply `b`. A template error in `b` was
therefore discovered only after `a` had already changed the machine: a failed
run left the host half-applied, exactly what the deploy must avoid.

A later manifest may also target an account that an earlier manifest creates.
Planning it before `b` runs cannot resolve that account with `getent`, yet its
templates still need to be validated.

## Decision

**1. Every plan is built before the first effect.** For `plan` and `apply`, a
new `validate_plans` pass loads every manifest, validates the target, and asks
every module for its plan. The first error aborts the run before any command or
write. The apply pass then rebuilds each plan with the real target and applies
it, as before. The plan is intentionally built twice: the first pass buys the
all-or-nothing start, the second sees the state the earlier manifests created.

**2. Synthetic target for validation.** When a manifest names a target and
`getent` does not know it, validation uses a synthetic `TargetUser` with
`uid = 0` and `home = /home/<name>`. Modules render their templates and paths
against it; nothing is executed or written. At apply time the target is
resolved again, after the earlier manifest had a chance to create it. A target
error other than "unknown user" — an invalid name, or a target in rootful mode —
still fails validation.

**3. `check` uses the same synthetic target.** `check a b` validates the
templates of `b` even when its account is created by `a`; it remains a
no-side-effect command.

**4. `plan` display keeps the real target.** `plan a b` prints `a`, then needs
`b`'s real account to show accurate paths; on a fresh machine where `a` would
create that account, `b`'s plan fails after `a` was printed. Use `check a b` to
validate the pair, or apply and plan again. This limitation is documented rather
than hiding the real uid behind a synthetic plan.

## Consequences

- **Positive**: an invalid later template no longer leaves an earlier manifest
  applied; the safety rule of the deploy holds; a target created by an earlier
  manifest can be validated in the same invocation; `check` works on the pair.
- **Negative**: planning runs twice for `apply` (cheap: no side effects, and the
  modules do not read the machine beyond the target lookup); the synthetic uid 0
  means a validation plan is not a faithful display; `plan a b` on a fresh
  machine still needs `check` or a second invocation.
- **Trade-offs**: a synthetic target is a deliberate approximation. It is only
  used to validate that templates render; the real target is always resolved
  before a write.

## Rejected alternatives

- **Only documenting `check a b` before `apply`**: it relies on the operator
  remembering a step; the failure mode is a half-applied host.
- **Applying `a` before validating `b`**: the current behavior, and the defect
  this ADR fixes.
- **Requiring every target account to exist before the run**: incompatible with
  a bootstrap manifest that creates the account.
- **Making `plan` use the synthetic target for display**: it would print paths
  with uid 0 as if they were real; `check` is the honest validation command.
