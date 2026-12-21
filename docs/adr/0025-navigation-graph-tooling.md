# 0025: Navigation graph tooling

Status: accepted (2026-12-21)

## Context
[navigation.md](../design/navigation.md) is normative, and [navigation.toml](../design/navigation.toml) is its machine-readable graph. The graph is a design artefact: it changes with the design documents, before any shell code implements it, and a drift between the two is a defect. Something has to generate the file and check its invariants, and the shell's tests will later need the same graph.

## Decision
- **Python standard library for the generator and the static checker.** `tools/navigation/gen.py` declares the graph and writes the file; `tools/navigation/check.py` reads the file and the tables of `navigation.md` and checks the schema and the invariants. CI runs both without a Rust build, so a change to the design is checked within seconds and by anyone who edits the documents. Python 3.11 provides `tomllib`; no dependency is installed.
- **The shell's tests check conformance, not the invariants.** When the shell implements the model, its tests read `navigation.toml` from Rust and check that the shell's state ids and transitions match the graph. They do not re-implement the static invariants (reachability, back chains, hints, exceptions), which the checker owns and which do not depend on the shell.

## Alternatives rejected
- **Generator and checker in Rust, in `xtask` or a crate**: the graph would be checked only after a Rust build, and a documentation change would wait for it. The checker also reads Markdown tables, which no Rust crate of the project does.
- **Writing the TOML by hand**: the file repeats conditions and shared actions across eighty nodes; a generator states each once.
- **Re-implementing the invariants in the shell's tests**: two implementations of one rule drift; [AGENTS.md](../../AGENTS.md) principle 7 treats a duplicate as a defect.

## Consequences
- CI runs `check.py`, and `gen.py` followed by `diff` to prove the file is up to date ([AGENTS.md](../../AGENTS.md#verification)).
- The repository gains a Python tool, with no dependency and no bytecode cache in the tree (`-B`).
- The checker reads the conditions and the values of `back`, `entry.fresh` and `entry.return` from the tables of `navigation.md`, and compares the list families and the exception tables with it. The other schema sets (keys, the remaining enums, the version, the implications between conditions, the hint labels) are hand copies of `navigation.md`, so a change to one is a change to both.
- The shell's conformance tests (`crates/hearth-shell/src/state/conformance.rs`) parse the file with the `toml` crate, a test dependency, and walk the states the shell reaches; the nodes the shell does not implement yet are not walked. The walk's stack semantics (`close_layers`, `clears_stack`, the layers that stay over a node's event, a deferred HOME) and the meaning it gives each condition are hand copies of `navigation.md` too: a change to one is a change to both. Events the graph does not have yet are listed in the test as known gaps, held to the design's written rule until the graph's next revision covers them.

## What would change this
- A Rust consumer that needs the invariants at runtime, or a Rust toolchain in the documentation workflow: the checker moves to Rust and `check.py` is removed.
