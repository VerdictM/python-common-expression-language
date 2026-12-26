"""Smoke-test the installed distribution, not the checkout, with python -I."""

import tomllib
from importlib.metadata import distribution
from pathlib import Path

import cel

package = distribution("verdict-cel")
version = tomllib.loads(Path("Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
assert package.version == cel.cli.get_version() == version
assert package.metadata["License-Expression"] == "Apache-2.0"
assert {"cel/cel.pyi", "cel/py.typed"} <= {str(p.as_posix()) for p in package.files or ()}
assert any(p.as_posix().endswith(".dist-info/licenses/LICENSE") for p in package.files or ())

expr = cel.compile("event.ready && data.flag == true")
guard = cel.compile("event.ready")
assert expr.analyze(("data",)).paths == (("event", "ready"), ("data", "flag"))
assert expr.outer_conjunction().bare_paths == (("event", "ready"),)
assert expr.has_conjunction_prefix(guard)
assert expr.conjunction_prefix_end(guard) == len(b"event.ready &&")
assert guard.structurally_equals(cel.compile("(event.ready)"))
context = cel.Context({"event": {"ready": True}, "data": {"flag": False}})
assert expr.execute(context) is False
assert expr.can_apply_with_unknowns(context, "data", ["flag"]) is True
assert expr.can_apply_with_unknowns(context, "data", []) is False
