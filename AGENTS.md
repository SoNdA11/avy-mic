# avy-mic Engineering Rules

Read `docs/PROJECT_CONTEXT.md`, `docs/ROADMAP.md` and the ADRs in
`docs/decisions/` before changing code. Inspect the repository before proposing
changes.

## Language

- Source code, identifiers, comments, documentation, ADRs, configuration
  descriptions and commit messages: English.
- Conversation with the user: Brazilian Portuguese.
- Comments explain intent, constraints or non-obvious decisions only. Do not
  explain obvious code.

## Architecture constraints

- Software name: `avy-mic`. Crate namespace: `avy-mic-*`.
- Targets: Linux desktop (first implementation platform), Windows desktop,
  Android. The core engine stays independent of UI and platform code.
- Desktop stack: Tauri 2, React, TypeScript and a native Rust backend. Android:
  Kotlin, Jetpack Compose and native Android audio APIs.
- Keep the workspace minimal: add a crate only when a real responsibility
  requires it. No placeholder crates or speculative abstractions.
- Evaluate dependencies before adopting them; keep the set small. Async
  (`tokio`) is only for non-real-time work.
- Real-time audio callbacks must not allocate, block, take locks, perform
  network or disk I/O, log heavily, update UI, wait on async work or run
  unbounded loops. Use preallocated buffers, bounded queues and non-blocking
  configuration updates.
- Typed errors at library boundaries. No `unwrap`/`expect` in production paths
  unless the invariant is documented. Never crash the audio engine because of
  recoverable input.
- `unsafe` is denied workspace-wide. Isolate FFI behind dedicated crates or
  modules with a documented local allowance.
- Never expose an unauthenticated remote microphone endpoint by default. No
  hardcoded credentials or secrets.
- Never claim a feature works, or cite performance numbers, without executed
  evidence.

## Workflow

`Inspect -> Decide -> Implement -> Test -> Update context`.

For non-trivial changes, define acceptance criteria before editing and implement
one cohesive milestone at a time. State objective, affected components and risks
briefly before implementing.

## Verification

Run before reporting completion:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
```

Dependency audit: `cargo audit` (also run in the `audit` CI job). Report the
exact commands and actual results.

## Context maintenance

- `docs/PROJECT_CONTEXT.md`: current architecture, confirmed decisions,
  implementation status, limitations, important commands and immediate next
  task. Keep it short; update instead of appending duplicates.
- `docs/ROADMAP.md`: milestones, current milestone, completed and pending
  tasks, blockers and acceptance criteria.
- `docs/decisions/NNNN-*.md`: ADRs only for consequential decisions (audio
  backend, codec, transport, virtual microphone, noise suppression, IPC, ...).
- Update `PROJECT_CONTEXT.md` and `ROADMAP.md` when a milestone closes or a
  decision changes.

## Git

- Never commit, push, create releases, delete branches or force push without
  explicit user approval.
- Never reset or discard unrelated changes; preserve user work.
- Draft commit messages as Conventional Commits; do not run the commit.

## Reporting

Reply in Brazilian Portuguese with: objective, implemented changes, verification
commands and real results, changed files, limitations and one recommended next
step. Distinguish implemented, tested, partially tested, not tested, blocked and
planned work.
