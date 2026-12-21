# atto-code.rs architecture

Status: design notes for the current prototype. The README remains the
authority on scope.

## Role in the workspace

`atto-code` is the smallest end-to-end slice of the stack: a library entry
point (`preview`) and a CLI binary that talks to a shell. It composes the
harness, models and protocol crates behind one call.

## The library

```rust
pub fn preview(text: String) -> Result<String, atto_harness::Stop>
```

`preview` wraps the input in `Scripted(Some(text))`, gives the harness a
budget of exactly 1 and a 4096-byte ceiling, and returns the patch's
replacement. The interesting properties:

- Empty input is a success (`Ok("")`) — the model yields one real item.
- 4096 bytes is accepted; 4097 is `Stop::TooLarge`.
- The function is total: every failure mode is a `Stop` variant.

## The CLI

```
atto-code <sample-text>
```

| Situation | stdout | stderr | Exit |
|---|---|---|---|
| No argument | — | `usage: atto-code <sample-text>` | 2 |
| Success | `Preview {result:?}` | — | 0 |
| `Stop` error | — | `{error:?}` (Debug) | 1 |

Extra arguments are ignored; only `args().nth(1)` is read. The process
contract is pinned in `tests/contract.rs` via
`env!("CARGO_BIN_EXE_atto-code")`, so a change to exit codes or output shape
must update a test.

## Design rules

- **Debug formatting on both channels.** `Preview {result:?}` and
  `{error:?}` are stable, unambiguous for scripting (quoted strings, visible
  escapes) — at the cost of not being pretty-printed.
- **Exit codes carry the failure class.** 2 = usage (the caller is wrong),
  1 = domain failure (the input was too large), 0 = success. No exit code
  means "something went wrong" generically.
- **No dependencies beyond the workspace crates.** The binary is a thin
  shell over `preview`; all logic lives in the library so tests can reach it
  without spawning a process.

## Consumers

- Shell users and scripts (the CLI).
- `atto-studio-integration.rs` exercises the same crates at library level.