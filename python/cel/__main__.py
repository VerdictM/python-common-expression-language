#!/usr/bin/env python3
"""Entry point for both the cel command and python -m cel."""


def main() -> None:
    try:
        from .cli import cli_entry
    except ModuleNotFoundError as exc:
        dependency, separator, _ = (exc.name or "").partition(".")
        if dependency not in {"typer", "rich", "prompt_toolkit", "pygments"}:
            raise
        if separator:
            raise SystemExit(
                f"The CEL CLI installation is broken (missing {exc.name}). "
                'Run: pip install --force-reinstall "verdict-cel[cli]"'
            ) from None
        raise SystemExit(
            'The CEL CLI requires optional dependencies. Run: pip install "verdict-cel[cli]"'
        ) from None

    cli_entry()


if __name__ == "__main__":
    main()
