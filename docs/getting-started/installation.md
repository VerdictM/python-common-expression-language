# Installation

The `verdict-cel` distribution provides `import cel` and the `cel` command. Do not install `common-expression-language` alongside it; both own the same files.

## Requirements

- **CPython 3.12+** (the stable ABI wheels target regular, GIL-enabled CPython)
- **pip** or **uv** package manager

## Install from PyPI

=== "uv"

    ```bash
    uv add verdict-cel
    ```

=== "uv tool (CLI only)"

    Install the CLI tool globally:

    ```bash
    uv tool install verdict-cel
    ```

=== "pip"

    ```bash
    pip install verdict-cel
    ```


## Verify Installation

After installation, you should have both the Python library and CLI tool available:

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

```bash
cel --version
cel '1 + 2'
# → 3
```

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

# Install in development mode
pip install maturin
maturin develop

# Or with uv
uv run maturin develop
```

## Troubleshooting


### Platform Issues

Release wheel targets (one `cp312-abi3` wheel per platform):

- **Linux** (glibc): x86_64, aarch64 (glibc 2.28 or newer)
- **macOS**: x86_64, ARM64 (Apple Silicon)
- **Windows**: x64

If your platform isn't supported, the package will try to build from source, which requires Rust to be installed.


## What's Installed

After installation, you get:

- **`cel` module**: Python library for embedding in your applications
- **`cel` command**: CLI tool for interactive use and scripting
- **Dependencies of the CLI**: Typer, Rich, prompt-toolkit and Pygments

## Next Steps

- [**Quick Start**](quick-start.md) - Your first CEL expressions
- [**Your First Integration**](../tutorials/your-first-integration.md) - Using the Python API
- [**Thinking in CEL**](../tutorials/thinking-in-cel.md) - Core concepts and philosophy