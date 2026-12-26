"""Smoke-test the installed distribution, not the checkout, with python -I -X utf8."""

import argparse
import subprocess
import sys
import tomllib
from importlib.metadata import distribution, distributions
from pathlib import Path

import cel

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--check", choices=("bare", "cli"), help="Also check a clean installation")
args = parser.parse_args()

package = distribution("verdict-cel")
version = tomllib.loads(Path("Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
assert package.version == version
assert "cel.cli" not in sys.modules
assert cel.stdlib.substring("hello", 1) == "ello"
assert package.metadata["License-Expression"] == "Apache-2.0"
assert {"cel/cel.pyi", "cel/py.typed"} <= {str(p.as_posix()) for p in package.files or ()}
assert any(p.as_posix().endswith(".dist-info/licenses/LICENSE") for p in package.files or ())

expr = cel.compile("event.ready && data.flag == true")
guard = cel.compile("event.ready")
reads = expr.analyze(("data",), include_spans=True).reads
assert [(read.path, expr.source_slice(read.span)) for read in reads] == [
    (("event", "ready"), "event.ready"),
    (("data", "flag"), "data.flag"),
]
assert expr.outer_conjunction().bare_paths == (("event", "ready"),)
assert expr.has_conjunction_prefix(guard)
assert expr.conjunction_prefix_end(guard) == len(b"event.ready &&")
assert guard.structurally_equals(cel.compile("(event.ready)"))
context = cel.Context({"event": {"ready": True}, "data": {"flag": False}})
assert expr.execute(context) is False
first, second = context.evaluate_many([expr, cel.compile("data.absent")])
assert first.error_kind is None and first.value is False
assert second.error_kind == "missing_key" and second.missing_key == "absent"
assert expr.can_apply_with_unknowns(context, "data", ["flag"]) is True
assert expr.can_apply_with_unknowns(context, "data", []) is False

context.update_map("data", {"flag": True}, remove=("flag",))
assert expr.execute(context) is True
context.update_map("data", {}, remove=("flag",))
assert context.evaluate_many([expr])[0].missing_key == "flag"

if args.check == "bare":
    installed = {dist.name for dist in distributions()}
    assert installed == {package.name}, installed
    script = Path(sys.executable).with_name("cel.exe" if sys.platform == "win32" else "cel")
    for command in ([script], [sys.executable, "-I", "-X", "utf8", "-m", "cel"]):
        result = subprocess.run([*command, "--version"], capture_output=True, text=True, timeout=30)
        assert result.returncode == 1, result
        assert 'pip install "verdict-cel[cli]"' in result.stderr, result
        assert "Traceback" not in result.stderr, result
elif args.check == "cli":
    assert cel.cli.get_version() == version
