"""The hand-written type stubs must describe the extension as it really is.

``python/cel/cel.pyi`` is maintained by hand, so it can drift from the PyO3
signatures. The consequence is nasty: a keyword call that satisfies the type
checker fails at runtime, or the working spelling fails to type-check. This
test parses the stub and compares every function and method signature it
declares against the runtime object, and checks that every public runtime
attribute is declared in the stub.
"""

import ast
import inspect
from pathlib import Path

import cel
import pytest

STUB_PATH = Path(cel.__file__).with_name("cel.pyi")


def _stub_module() -> ast.Module:
    return ast.parse(STUB_PATH.read_text(encoding="utf-8"), filename=str(STUB_PATH))


def _assert_parameters_match(stub: ast.FunctionDef, runtime) -> None:
    args = stub.args
    parameters = list(inspect.signature(runtime).parameters.values())
    for kind, declared in (
        (inspect.Parameter.POSITIONAL_ONLY, args.posonlyargs),
        (inspect.Parameter.POSITIONAL_OR_KEYWORD, args.args),
        (inspect.Parameter.KEYWORD_ONLY, args.kwonlyargs),
    ):
        expected = [arg.arg for arg in declared if arg.arg not in ("self", "cls")]
        actual = [p.name for p in parameters if p.kind == kind and p.name not in ("self", "cls")]
        assert expected == actual

    positional = args.posonlyargs + args.args
    first_default = len(positional) - len(args.defaults)
    optional = {arg.arg for arg in positional[first_default:]}
    optional.update(
        arg.arg
        for arg, default in zip(args.kwonlyargs, args.kw_defaults, strict=True)
        if default is not None
    )
    assert optional == {p.name for p in parameters if p.default is not inspect.Parameter.empty}


def _stub_functions(module: ast.Module) -> dict[str, ast.FunctionDef]:
    return {n.name: n for n in module.body if isinstance(n, ast.FunctionDef)}


def _stub_classes(module: ast.Module) -> dict[str, ast.ClassDef]:
    return {n.name: n for n in module.body if isinstance(n, ast.ClassDef)}


def _is_property(node: ast.FunctionDef) -> bool:
    return any(isinstance(d, ast.Name) and d.id == "property" for d in node.decorator_list)


def _is_classmethod(node: ast.FunctionDef) -> bool:
    return any(isinstance(d, ast.Name) and d.id == "classmethod" for d in node.decorator_list)


@pytest.mark.parametrize("name", ["evaluate", "compile"])
def test_module_function_parameters_match_runtime(name):
    stub = _stub_functions(_stub_module())[name]
    _assert_parameters_match(stub, getattr(cel, name))


@pytest.mark.parametrize(
    ("class_name", "method"),
    [
        ("Context", "__init__"),
        ("Context", "add_variable"),
        ("Context", "add_function"),
        ("Context", "set_variable_resolver"),
        ("Context", "update"),
        ("Context", "update_map"),
        ("Context", "evaluate_many"),
        ("SourceSpan", "__init__"),
        ("Program", "source_slice"),
        ("Program", "analyze"),
        ("Program", "outer_conjunction"),
        ("Program", "structurally_equals"),
        ("Program", "has_conjunction_prefix"),
        ("Program", "conjunction_prefix_end"),
        ("Program", "can_apply_with_unknowns"),
        ("Program", "execute"),
        ("Program", "variables"),
        ("Program", "functions"),
        ("Program", "references"),
        ("OptionalValue", "of"),
        ("OptionalValue", "none"),
        ("OptionalValue", "has_value"),
        ("OptionalValue", "value"),
        ("OptionalValue", "or_value"),
        ("OptionalValue", "or_optional"),
    ],
)
def test_method_parameters_match_runtime(class_name, method):
    class_node = _stub_classes(_stub_module())[class_name]
    stub_methods = {n.name: n for n in class_node.body if isinstance(n, ast.FunctionDef)}
    stub = stub_methods[method]
    runtime_cls = getattr(cel, class_name)
    # PyO3 puts the constructor signature on the class itself; ``__init__`` is
    # the generic object slot wrapper.
    runtime = runtime_cls if method == "__init__" else getattr(runtime_cls, method)
    _assert_parameters_match(stub, runtime)


@pytest.mark.parametrize(
    "class_name",
    [
        "Context",
        "Program",
        "OptionalValue",
        "EvaluationResult",
        "SourceSpan",
        "ReadInfo",
        "AnalysisIssue",
        "TextLiteral",
        "CallInfo",
        "ProgramAnalysis",
        "OuterConjunction",
    ],
)
def test_public_runtime_attributes_are_declared(class_name):
    """Methods and read-only properties must agree in both directions."""
    class_node = _stub_classes(_stub_module())[class_name]
    declared = {
        n.name: _is_property(n)
        for n in class_node.body
        if isinstance(n, ast.FunctionDef) and not n.name.startswith("_")
    }
    runtime = {
        name: inspect.isdatadescriptor(member)
        for name, member in vars(getattr(cel, class_name)).items()
        if not name.startswith("_")
        and (inspect.isroutine(member) or inspect.isdatadescriptor(member))
    }
    assert declared == runtime


def test_optional_value_constructors_are_classmethods():
    class_node = _stub_classes(_stub_module())["OptionalValue"]
    stub = {n.name: n for n in class_node.body if isinstance(n, ast.FunctionDef)}
    assert _is_classmethod(stub["of"]) and _is_classmethod(stub["none"])
    # A PyO3 classmethod is a builtin bound to the class rather than a Python
    # ``method`` object, so check what it is bound to.
    assert cel.OptionalValue.of.__self__ is cel.OptionalValue
    assert cel.OptionalValue.none.__self__ is cel.OptionalValue
