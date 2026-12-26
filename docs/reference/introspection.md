# Expression Introspection

`compile()` returns a `Program` that can report which variables and functions
an expression references, without evaluating it. This is useful for validating
that a context supplies everything an expression needs, building autocomplete,
or rejecting expressions that touch disallowed identifiers.

## `Program.variables()`

Returns the sorted list of variable names the expression reads:

```python
import cel

program = cel.compile("user.age >= min_age && size(roles) > 0")
assert program.variables() == ["min_age", "roles", "user"]
```

Only the *root* identifier of a field access is a variable — `user.age`
references `user`, not `age`. Names bound by comprehension macros or `cel.bind()` are
left out, because the context does not supply them:

```python
import cel

program = cel.compile("items.map(x, x * 2)")
assert program.variables() == ["items"]
```

## `Program.functions()`

Returns the sorted list of function and operator names. Operators are reported
using their canonical CEL overload identifiers (e.g. `_>_`, `_&&_`):

```python
import cel

program = cel.compile("size(items) > 0")
functions = program.functions()
assert "size" in functions
assert "_>_" in functions
```

## `Program.references()`

Returns both lists together:

```python
import cel

program = cel.compile("price * quantity > threshold")
refs = program.references()
assert refs == {
    "variables": ["price", "quantity", "threshold"],
    "functions": ["_*_", "_>_"],
}
```

## Validating a context

```python
import cel

program = cel.compile("price * quantity")
context = {"price": 10, "quantity": 3}

missing = [name for name in program.variables() if name not in context]
assert missing == []
assert program.execute(context) == 30
```

## Portability

CEL has no portable "bytecode". Cross-implementation interchange in the CEL
ecosystem is done with the protobuf AST (`cel.expr.Expr` and the type-checked
`CheckedExpr`), which the upstream `cel` Rust crate does not currently produce
or consume — it has no protobuf support and no separate type-checking phase.

As a result, a compiled `Program` cannot be serialized and shipped to another
CEL implementation. The portable artifact for this library is the CEL **source
string**, which is standardized and trivially cross-language. Use
`Program.references()` when you need static analysis of an expression.

## Static analysis and partial evaluation (fork extensions)

`Program.analyze(namespaces=(), *, include_spans=False)` inspects the compiled
expression without evaluating it. `ProgramAnalysis` and its records are immutable.

```python
import cel

p = cel.compile('event.ready && size(record["a.b"]) > 0')
report = p.analyze(namespaces=("record",), include_spans=True)
assert [r.path for r in report.reads] == [("event", "ready"), ("record", "a.b")]
assert report.text_literals[0].value == "a.b"
assert p.source_slice(report.text_literals[0].span) == '"a.b"'
call = report.calls[0]
assert call.name_span is not None and p.source_slice(call.name_span) == "size"
assert call.span is not None and p.source_slice(call.span) == 'size(record["a.b"])'
assert p.has_conjunction_prefix(cel.compile("event.ready"))
assert p.can_apply_with_unknowns({"event": {"ready": True}}, "record", ["a.b"])
```

### Reading the report

- `reads` contains `ReadInfo` records with a `path` and `span` for free paths,
  including repeated occurrences and roots not in `namespaces`. Iterator bindings
  are scoped to their bodies. A computed index keeps any known path prefix.
  For requested maps, `"key" in record` reads that literal key; a whole-map,
  computed-key or root-qualified read can put the map in `untracked_namespaces`.
- `calls` contains `CallInfo` records with `name`, `form` (`global`, `method` or
  `root_qualified`), `arg_count`, `target_path`, `target_is_string_literal`,
  `span` and `name_span`. Operators are not reported as authored functions.
  `comprehension_depth` counts nested bodies, not chained receivers.
- `text_literals` contains `TextLiteral` records in source order. `value` is
  the decoded `str` or `bytes`; the span preserves the original token spelling.
- `issues` contains `AnalysisIssue` records. `kind` is `open` for potentially
  indirect reads or `unsupported` for structures the analysis cannot fully
  describe. These observations are not type errors or a function allowlist.
  Use `code` for branching and `message` for display.

| Codes | Meaning |
| --- | --- |
| `bare_namespace`, `dynamic_index`, `dynamic_membership` | A key or path cannot be fully enumerated. |
| `root_qualified_identifier` | The identifier explicitly starts at the root. |
| `namespace_comprehension`, `binding_macro` | A collection macro binds local names. The former reports a receiver spelled like a requested namespace; use `untracked_namespaces` for free-map reads. |
| `optional_access`, `optional_element`, `optional_entry` | An optional access or initializer was encountered. |
| `struct_literal`, `unsupported_structure` | A struct or other unclassified expression was encountered. |

### Source ranges

`SourceSpan(start_byte, end_byte)` uses zero-based UTF-8 byte offsets into
`program.source`, excluding the end. These are **not** Python character
indices. `program.source_slice(span)` raises `ValueError` for reversed ranges,
out-of-bounds offsets or split UTF-8 characters. Always use the same program:
a span does not carry a reference to its source.

Literal spans are always available. Other spans default to `None`. Requesting
them adds a token-only pass to recover ranges around compiler anchor tokens,
without reparsing CEL. A range stays `None` if it cannot be established
reliably. A method span includes the receiver; its name span excludes the dot
and arguments. `has(record.key)` has a call span for the whole call and a read
span for `record.key`. A static membership read covers the membership test.

In `(item).optMap(x, x.name)`, the receiver read covers only `item`, without
the grouping parentheses. The same rule applies to `optFlatMap`. For an
`optional_entry` issue, the span runs from `?` through the last token of the
map key, including any grouping or intervening comments but not the colon
or value. For example, `{?(-1): value}` highlights `?(-1)`.

### Constraints and comparisons

- `outer_conjunction()` reports bare paths, equalities (path, scalar, path on
  left) and memberships (path, literal tuple). Only strings, integers and booleans
  qualify. No constraints are inferred through disjunctions or conditionals.
- `structurally_equals(other)` compares expanded trees ignoring positions and IDs.
  `has_conjunction_prefix(guard)` requires the exact ordered leading outer AND
  terms and at least one remaining term. `conjunction_prefix_end(guard)` gives
  the UTF-8 byte offset just after the separating operator, or `None`. A cut inside
  enclosing parentheses need not yield a standalone expression.
- `can_apply_with_unknowns(context, namespace, unknown_keys, *, timeout=None, max_iterations=None)`
  treats listed first-level keys as unknown even when present. It conservatively
  masks dynamic or whole-map reads when any key is unknown. Only a definitive
  boolean false excludes the expression; ordinary errors and non-booleans remain
  possible. An exhausted explicit limit raises `TimeoutError` or `RuntimeError`,
  as for `execute()`.
