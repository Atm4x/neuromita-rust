# Core dependency direction

The production library (`src/lib.rs`) must have an acyclic graph of top-level
module dependencies. Composition happens in `app`; internal owners do not
call the public API or recover their own dependencies from a global runtime.
The following invariants govern new functionality and changes to existing owners:

- A request is admitted with a concrete settings/preset snapshot. Execution
  consumes that snapshot rather than reconstructing it from mutable settings.
- Persistent settings own settings data, not preset activation/import,
  generation, retrieval, prompt catalog or reminder scheduler operations.
  Preset transfer coordinates the existing storage and generation contracts.
- Domain value contracts are independent of their service implementations.
  In particular `generation_contract`, `prompt_contract`, `retrieval_contract`,
  `reminder_contract`, `character_state`, `memory` and `identity` are below the
  corresponding stateful owners. Reexports of the same type do not introduce
  another representation or another owner.
- Game rules do not depend on transport, admission or Timeline. The API
  adapter admits turns; the character owner applies the game admission gate.
- Timeline owns durable event projections and reminder fact construction;
  it does not depend on character handlers or the reminder scheduler. The
  scheduler and character owners use those projections without creating a
  second history.
- A presentation adapter may use a read model but must not duplicate business
  validation or authoritative mutable state.

## Regression gate

Run from the repository root:

```sh
cargo run --offline --locked --manifest-path tools/core-architecture-audit/Cargo.toml -- src/lib.rs
```

This standalone tool is not linked into NeuroMita. It recursively parses the
library module declarations, excluding explicit test-only items, scans qualified
Rust paths and use trees (including `super`, `self` and explicit root reexports),
and emits the edges with source locations and a dependency-first topological
order. It fails on parsing/module-resolution errors, unattributable root glob
imports, or a cycle. It conservatively includes non-test cfg alternatives.

It is a structural source gate, not compiler name resolution: paths introduced
by macro expansion, generated `include!` files, arbitrary local root aliases and
fully resolved indirect name bindings are not covered. The production build and
behavioral regression tests remain separate requirements. Do not combine owners
or add proxy modules solely to evade this gate.

The historical 1 November dependency audit in `future/` describes its original
snapshot, not the current module inventory.

The same AST check also covers the shared desktop module root (`src/bin/desktop-common/mod.rs`). Its `contracts` module is a leaf of the desktop dependency graph; the execution modules must not import their composition root `runtime`. The architecture audit test suite checks this on the live repository. This is a source-level check, not compiler-resolved dependency analysis (in particular, unexpanded macro bodies are not exhaustively inspected).
