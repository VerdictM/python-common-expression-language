# How verdict-cel differs from upstream

This is a cumulative changelist, not a release log. The comparison starts at
[hardbyte/python-common-expression-language 7c38722](https://github.com/hardbyte/python-common-expression-language/tree/7c3872240c34ea7c23622fdc37bb24e2f288a6e5).
The original Python bindings are by Brian Thorne and contributors. This fork
retains the upstream notices and [Apache-2.0 license](LICENSE). See the
[release notes](CHANGELOG.md) for version boundaries. **0.2.0 is unreleased.**

## Compiled expressions

| Change | Why |
| --- | --- |
| Pin [cel-rust](https://github.com/cel-rust/cel-rust/tree/bf9d201c4d80292872830b5e57a5c0544d9850d9) by revision in `Cargo.toml`. Keep the default compiler and interpreter. | Analysis relies on the expanded macro shapes and source offsets of the interpreter that actually runs the expression. An explicit revision makes those assumptions reproducible and reviewable on updates. |
| Extend `Program` in [src/analysis](src/analysis) using separate PyO3 method blocks. Return Python records rather than an exported AST. | Reuse the compiled tree without another parser or an AST conversion layer. Keep upstream code changes small and let the internal AST evolve. |
| Report free access paths, calls, decoded text literals, nesting depth and untracked namespaces. Distinguish a literal key containing a dot from a field chain. | Variable names alone cannot tell a caller which fields are read, which names are local to a macro, or when the keys are computed at runtime. |
| Extract top-level conjunction constraints and compare expanded trees without IDs or positions. Locate the separator after an ordered, proper conjunction prefix. | Consumers can compare independently compiled expressions and work with original source without matching substrings or treating nested alternatives as required terms. |
| Add `Program.can_apply_with_unknowns` for selected keys of one map. Mask reads in a temporary expression and run it with the existing interpreter. | A missing input is not necessarily false. Only a definitive false rules out the expression; the compiled program and context stay reusable. |
| **0.2.0:** Replace anonymous paths, issue pairs and literal values with frozen records. Add diagnostic codes and optional half-open UTF-8 spans, including call names, optional map entries and the receivers of `optMap` and `optFlatMap`. | Tools can highlight the right occurrence and act on a code instead of parsing messages. Literal tokens already have offsets. For other ranges an opt-in pass uses the upstream lexer to pair delimiters; it does not reparse CEL. Uncertain ranges are omitted. |

The `parser_pratt` feature exposes the upstream `#[doc(hidden)]` lexer used by
[src/analysis/spans.rs](src/analysis/spans.rs). It does not switch the default
compiler or interpreter. Recheck token kinds and offsets on dependency upgrades.

See [introspection](docs/reference/introspection.md) for examples and limitations.

## Evaluation (0.2.0)

- **`Context.update_map`** validates a patch before applying removals and then
  updates. Only changed Python inputs need conversion. An exclusive cached
  environment refreshes just that map, avoiding a rebuild of unrelated variables
  and functions. Active evaluations keep their original snapshot; the next call
  rebuilds it if needed.
- **`Context.evaluate_many`** evaluates programs in order against one snapshot.
  Empty batches skip the snapshot after validating limits. A bounded estimate
  stored at compile time keeps simple batches from paying for a contended GIL
  handoff. Larger workloads and comprehensions release the GIL once per batch;
  Python callbacks can reacquire it. Scalar execution stays unchanged.
- **`EvaluationResult`** separates a successful CEL `null` from an error and
  carries a missing key directly. Scalar and batch calls share Rust diagnostic
  messages. A batch can report CEL failures without creating and normalizing a
  Python exception for each one, avoiding extra GIL handoffs.
- **Shared execution limits** extend upstream `timeout` and `max_iterations` to
  batches and unknown-aware evaluation. Each program starts with its own budget,
  so an earlier item cannot consume the next item’s allowance. These are
  cooperative checks, not a hard wall-clock deadline.
- **Internal diagnostics** emit one generic warning per caught parser or
  interpreter panic, including during unknown-aware evaluation. This makes
  internal failures visible without putting source or input values in warnings.

See the [Python API](docs/reference/python-api.md) and the
[comparison script](examples/performance/batch_benchmark.py). Batching is not
necessarily faster for small expressions.

## Distribution

- Publish as **`verdict-cel`** with an independent version sequence, retaining
  **`import cel`** so Python code can use the same module name. Install only
  one distribution per environment. The wrapper is not published to crates.io.
- Ship updated `.pyi` declarations and the `py.typed` marker. Signature tests
  check the Python contract against the native module so keyword calls and
  result fields work as documented.
- Target the CPython 3.12+ stable ABI. Build wheels for Linux and macOS on
  x86-64 and ARM64, Windows on x86-64, plus a source distribution. This avoids
  rebuilding per regular CPython minor version. Free-threaded builds use source.
  Thin LTO and a single codegen unit favor optimized, portable release builds.
- **0.2.0:** Move terminal libraries behind `verdict-cel[cli]` and load the CLI
  lazily. Library-only installs need no runtime Python dependencies.
- Check the bare install of every platform wheel and the source distribution
  in empty environments. Test both command entry points without the extra and
  exercise the CLI extra separately in CI. This catches accidental dependencies
  and packaging differences that a development environment can hide.
- Check release metadata and ABI tags. Use a dedicated [release workflow](.github/workflows/release.yml)
  with PyPI Trusted Publishing so builds can be verified without publishing.

## Keeping this list current

When changing fork behavior, update the relevant **what and why** above, the
reference examples, and the unreleased section of `CHANGELOG.md` together.
When syncing upstream, compare against the recorded baseline, check macro and
source-location assumptions, and run Rust, Python and installed-wheel tests.
Note the new sync revision and remove or qualify differences upstream has
adopted. Preserve the original baseline and upstream attribution.
