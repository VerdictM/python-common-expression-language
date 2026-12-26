# verdict-cel — Common Expression Language for Python

VerdictM maintains this Apache-2.0 fork of [Brian Thorne’s Python CEL bindings](https://github.com/hardbyte/python-common-expression-language).
It adds [static analysis, structural comparison and unknown-aware evaluation](https://github.com/VerdictM/python-common-expression-language/blob/main/docs/reference/introspection.md#static-analysis-and-partial-evaluation-fork-extensions) on compiled programs.
See [what changed from upstream and why](https://github.com/VerdictM/python-common-expression-language/blob/main/FORK_CHANGES.md).

Install **only one** of `verdict-cel` and upstream `common-expression-language` in an environment. Both provide `import cel` and the `cel` CLI.

[![Upstream documentation](https://img.shields.io/badge/docs-readthedocs-blue)](https://python-common-expression-language.readthedocs.io/)
[![PyPI version](https://badge.fury.io/py/verdict-cel.svg)](https://pypi.org/project/verdict-cel/)
[![Python 3.12+](https://img.shields.io/badge/python-3.12+-blue.svg)](https://www.python.org/downloads/)

**Fast, Safe, and Expressive evaluation of Google's Common Expression Language (CEL) in Python, powered by Rust.**

The Common Expression Language (CEL) is a non-Turing complete language designed for simplicity, speed, and safety. This Python package wraps the Rust implementation [cel](https://github.com/cel-rust/cel-rust) at the revision pinned in Cargo.toml, providing microsecond-level expression evaluation with seamless Python integration.

## 🚀 Use Cases

- 🛡️ **Policy Enforcement**: Define access control rules that can be updated without code changes
- ⚙️ **Configuration Validation**: Validate complex settings with declarative rules  
- 🔄 **Data Transformation**: Transform and filter data with safe, portable expressions
- 📋 **Business Rules**: Implement decision logic that business users can understand
- 🔍 **Query Filtering**: Build dynamic filters for databases and APIs
- 🎯 **Feature Flags**: Create sophisticated feature toggle conditions

## Installation

```bash
pip install verdict-cel
```

Or using uv:
```bash
uv add verdict-cel
```

The base package has no runtime Python dependencies. For the `cel` command and REPL, run `pip install "verdict-cel[cli]"`.

The examples below describe this checkout. See the [changelog](https://github.com/VerdictM/python-common-expression-language/blob/main/CHANGELOG.md) for released versions.

> 📖 **Upstream documentation**: https://python-common-expression-language.readthedocs.io/

## Quick Start

### Python API

```python
from cel import evaluate

# Simple expressions
result = evaluate("1 + 2")  # 3
result = evaluate("'Hello ' + 'World'")  # "Hello World"
result = evaluate("age >= 18", {"age": 25})  # True

# Complex expressions with context
result = evaluate(
    'user.role == "admin" && "write" in permissions',
    {
        "user": {"role": "admin"},
        "permissions": ["read", "write", "delete"]
    }
)  # True

# Default for a missing field
result = evaluate('user.?email.orValue("none")', {"user": {}})  # "none"
```

### Command Line Interface

```bash
# Simple evaluation
cel '1 + 2'  # 3

# With context
cel 'age >= 18' --context '{"age": 25}'  # True

# Interactive REPL
cel --interactive
```

### Pre-compilation for Performance

When evaluating the same expression multiple times with different contexts, use `compile()` for better performance:

```python
import cel

# Compile once
program = cel.compile("price * quantity > threshold")

# Execute many times - much faster than repeated evaluate() calls
result1 = program.execute({"price": 10, "quantity": 5, "threshold": 40})  # True
result2 = program.execute({"price": 5, "quantity": 3, "threshold": 20})   # False
```

### Custom Functions

```python
from cel import Context, evaluate

def calculate_discount(price, rate):
    return price * rate

context = Context()
context.add_function("calculate_discount", calculate_discount)
context.add_variable("price", 100.0)

result = evaluate("price - calculate_discount(price, 0.1)", context)  # 90.0
```

### Real-World Example

```python
from cel import evaluate, Context

# Access control policy
policy = """
user.role == "admin" || 
(resource.owner == user.id && current_hour >= 9 && current_hour <= 17)
"""

context = Context()
context.update({
    "user": {"id": "alice", "role": "user"},
    "resource": {"owner": "alice"},
    "current_hour": 14  # 2 PM
})

access_granted = evaluate(policy, context)  # True
```

## Features

- ✅ **Fast Evaluation**: Microsecond-level expression evaluation via Rust
- ✅ **Rich Type System**: Integers, floats, strings, lists, maps, timestamps, durations, bytes, optionals
- ✅ **Current CEL Syntax**: Optional access (`user.?email.orValue("none")`), `cel.bind()` and two-variable macros such as `items.transformList(i, v, ...)`
- ✅ **Python Integration**: Seamless type conversion and custom function support (callable as `f(x)` or `x.f()`)
- ✅ **Extended Standard Library**: Optional `strings`, `math`, `sets`, `encoders` and `lists` extensions that mirror [cel-go](https://github.com/google/cel-go) (see `cel.stdlib`)
- ✅ **Static Analysis**: Inspect the variables and functions an expression references before running it (`Program.references()`)
- ✅ **Optional CLI**: Interactive REPL and batch processing capabilities
- ✅ **Safety First**: Non-Turing complete, no side effects, bounded nesting ([running untrusted expressions](https://python-common-expression-language.readthedocs.io/en/latest/how-to-guides/error-handling/#untrusted-expressions))

### Expression introspection

```python
import cel

program = cel.compile("resource.owner == user.id && size(roles) > 0")
program.variables()  # ['resource', 'roles', 'user']
program.functions()  # ['_&&_', '_==_', '_>_', 'size']
```

### Source locations and ordered evaluation (0.2.0)

```python
import cel

p = cel.compile('size(record["a.b"]) > 0')
report = p.analyze(("record",), include_spans=True)
read = report.reads[0]
assert read.path == ("record", "a.b")
assert read.span is not None and p.source_slice(read.span) == 'record["a.b"]'

context = cel.Context({"record": {"a.b": [1]}})
first, second = context.evaluate_many([p, cel.compile("record.color")])
assert first.value is True
assert second.error_kind == "missing_key" and second.missing_key == "color"

context.update_map("record", {"color": "blue"}, remove=("a.b",))
assert cel.evaluate("record.color", context) == "blue"
```

Map updates affect future evaluations, not a batch already in progress. Small
batches avoid a GIL handoff; larger workloads and comprehensions can release
it. See the [Python API](https://github.com/VerdictM/python-common-expression-language/blob/main/docs/reference/python-api.md)
for snapshot semantics and execution limits.

### Extended standard library

```python
import cel
from cel.stdlib import add_stdlib_to_context

ctx = cel.Context()
add_stdlib_to_context(ctx)  # adds strings, math, sets, encoders, lists

cel.evaluate('"Hello World".lowerAscii()', ctx)   # 'hello world'
cel.evaluate("math.greatest([3, 1, 2])", ctx)     # 3
cel.evaluate("[1, 2, 3].contains(2)", ctx)        # True
cel.evaluate('base64.encode(b"hi")', ctx)         # 'aGk='
```

> **Portability note:** CEL has no portable "bytecode". Cross-implementation
> interchange in the CEL ecosystem uses the protobuf AST (`cel.expr.Expr` /
> `CheckedExpr`), which the upstream `cel` Rust crate does not yet produce or
> consume. The portable artifact for this library is the CEL **source string**;
> use `Program.references()` for static analysis. See the docs for details.

## Documentation

📚 **Upstream documentation available at**: https://python-common-expression-language.readthedocs.io/


### Building Documentation Locally

To build and serve the documentation locally:

```bash
# Install documentation dependencies
uv sync --group docs

# Build the documentation
uv run --group docs mkdocs build

# Serve locally with live reload
uv run --group docs mkdocs serve
```

The documentation will be available at http://localhost:8000

## Development

### Testing

```bash
# Run all tests
uv run --group docs pytest

# Run with coverage
uv run --group docs pytest --cov=cel

# Test the Python examples in docs/
uv run --group docs pytest tests/test_docs.py -v
```

### Building from Source

```bash
# Install development dependencies
uv sync --locked --dev --group docs

# Build the package
uv run --no-sync maturin develop --release --locked

# Run tests
uv run --group docs pytest
```

## Contributing

Contributions are welcome! Please see our [documentation](https://python-common-expression-language.readthedocs.io/) for:
- [CHANGELOG](https://github.com/VerdictM/python-common-expression-language/blob/main/CHANGELOG.md) — release notes and behaviour changes
- Development setup and guidelines
- Areas where help is needed

## License

This project is licensed under the [Apache License 2.0](https://github.com/VerdictM/python-common-expression-language/blob/main/LICENSE).

## Resources

- [📖 **Documentation**](https://python-common-expression-language.readthedocs.io/)
- [🌐 **CEL Homepage**](https://cel.dev/)
- [📋 **CEL Specification**](https://github.com/google/cel-spec)
- [⚙️ **cel Rust crate**](https://crates.io/crates/cel)
