# Installation

Install `verdict-cel` for the Python library, including `cel.stdlib`. It has no runtime Python dependencies. For the command-line interface and REPL, install `verdict-cel[cli]` instead.

Do not install `common-expression-language` alongside it; both own the same files.

## Requirements

- **CPython 3.12+** (the stable ABI wheels target regular, GIL-enabled CPython)
- **pip** or **uv** package manager

## Install from PyPI

### Library only

=== "uv"

    ```bash
    uv add verdict-cel
    ```

=== "pip"

    ```bash
    python -m pip install verdict-cel
    ```

### Library and CLI

The `cli` extra adds Typer, Rich, prompt-toolkit and Pygments.

=== "uv"

    ```bash
    uv add "verdict-cel[cli]"
    ```

=== "pip"

    ```bash
    python -m pip install "verdict-cel[cli]"
    ```

=== "uv tool (CLI only)"

    Install the command in an isolated environment:

    ```bash
    uv tool install "verdict-cel[cli]"
    ```

## Verify Installation

### Python Library

```python
import cel
result = cel.evaluate("1 + 2")
# → 3
assert result == 3
print("✓ Basic evaluation working correctly")
# → ✓ Basic evaluation working correctly
```

### CLI Tool

With the `cli` extra installed, run these commands in the active environment (or prefix them with `uv run` in a uv project):

```bash
cel --version
cel '1 + 2'
# → 3
```

You can also run `python -m cel` with the interpreter where you installed the extra. Without the extra, both entry points explain how to install it.

## Development Installation

If you want to contribute or build from source:

### Prerequisites

- **Rust** (latest stable)
- **Python 3.12+**
- **maturin** (for building)

### From Source

```bash
# Clone the repository
git clone https://github.com/VerdictM/python-common-expression-language.git
cd python-common-expression-language

# Install the library, CLI, test tools and documentation dependencies
uv sync --locked --dev --group docs

# Or build just the library in an active virtual environment
pip install maturin
maturin develop
```

## Troubleshooting

### Platform Issues

Releases provide one `cp312-abi3` wheel per platform for GIL-enabled CPython:

- **Linux** (glibc): x86_64, aarch64 (glibc 2.28 or newer)
- **macOS**: x86_64, ARM64 (Apple Silicon)
- **Windows**: x64

Free-threaded CPython and platforms without a compatible wheel require a source build with Rust.

## Next Steps

- [**Quick Start**](quick-start.md) - Your first CEL expressions
- [**Your First Integration**](../tutorials/your-first-integration.md) - Using the Python API
- [**Thinking in CEL**](../tutorials/thinking-in-cel.md) - Core concepts and philosophy