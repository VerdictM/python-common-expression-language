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

These queries use the compiled Rust expression, not a second parser. Results are
immutable. No query changes the program, the supplied context or future executions.

```python
import cel

p = cel.compile('event.ready && record["a.b"] == 1')
report = p.analyze(namespaces=("record",))
assert report.paths == (("event", "ready"), ("record", "a.b"))
assert report.text_literals == ("a.b",)
assert p.outer_conjunction().equalities == ((("record", "a.b"), 1, True),)
assert p.has_conjunction_prefix(cel.compile("event.ready"))
assert p.can_apply_with_unknowns({"event": {"ready": True}}, "record", ["a.b"])
```

- **analyze(namespaces=())** reports all free paths, including unrequested roots.
  For the specified maps a literal membership test reads that key; a whole-map,
  computed-key or root-qualified read is untracked. An open subpath does not
  lose a known first key. Issues describe open reads or unsupported structure,
  not a function allowlist or a type check. Calls include their form, argument
  count, static receiver path and whether the receiver is a string literal.
  Comprehension depth counts nested bodies, not chained receivers. String and
  byte literals are decoded and ordered by source position.
- **outer_conjunction()** reports bare paths, equalities (path, scalar, path on
  left) and memberships (path, literal tuple). Only strings, integers and booleans
  qualify. No constraints are inferred through disjunctions or conditionals.
- **structurally_equals(other)** compares expanded trees ignoring positions and IDs.
  **has_conjunction_prefix(guard)** requires the exact ordered leading outer AND
  terms and at least one remaining term. **conjunction_prefix_end(guard)** gives
  the UTF-8 byte offset just after the separating operator, or None. A cut inside
  enclosing parentheses need not yield a standalone expression.
- **can_apply_with_unknowns(context, namespace, unknown_keys)** treats listed
  first-level keys as unknown even when present. It conservatively masks dynamic
  or whole-map reads when any key is unknown. Only a definitive boolean false
  excludes the expression; errors and non-booleans remain possible.
