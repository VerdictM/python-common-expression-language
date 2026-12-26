import cel
import pytest


def test_ordered_frozen_results_preserve_cel_values() -> None:
    context = cel.Context({"x": 7})
    number = cel.compile("x + 1")
    programs = (
        number,
        cel.compile("false"),
        cel.compile("null"),
        cel.compile("{'a': [x]}"),
        number,
    )
    results = context.evaluate_many(programs)

    assert isinstance(results, tuple)
    assert [r.value for r in results] == [8, False, None, {"a": [7]}, 8]
    for result in results:
        assert isinstance(result, cel.EvaluationResult)
        assert result.error_kind is result.message is result.missing_key is None
    with pytest.raises(AttributeError):
        results[0].value = 0
    assert context.evaluate_many([]) == ()


def test_failures_are_local_and_only_missing_map_keys_carry_a_key() -> None:
    context = cel.Context({"data": {}})
    missing = cel.compile("data['a.b']")
    results = context.evaluate_many(
        [
            missing,
            cel.compile("1 / 0"),
            cel.compile("absent"),
            cel.compile("data.other"),
            cel.compile("42"),
        ]
    )
    assert [r.error_kind for r in results] == [
        "missing_key",
        "evaluation_error",
        "evaluation_error",
        "missing_key",
        None,
    ]
    assert [r.missing_key for r in results] == ["a.b", None, None, "other", None]
    assert [r.value for r in results] == [None, None, None, None, 42]
    assert all(isinstance(r.message, str) and r.message for r in results[:-1])
    with pytest.raises(KeyError) as exc:
        missing.execute(context)
    assert exc.value.args == ("a.b",)


def test_batch_snapshots_variables_functions_and_resolver_before_callbacks() -> None:
    context = cel.Context({"n": 1})
    calls = []

    def original() -> int:
        calls.append("original")
        return 100

    def replace() -> int:
        calls.append("replace")
        context.add_variable("n", 2)
        context.add_function("offset", lambda: 200)
        context.set_variable_resolver(lambda name: 20 if name == "lazy" else None)
        return 0

    context.add_function("offset", original)
    context.add_function("replace_all", replace)
    context.set_variable_resolver(lambda name: 10 if name == "lazy" else None)
    read = cel.compile("n + lazy + offset()")
    results = context.evaluate_many([read, cel.compile("replace_all()"), read])
    assert calls == ["original", "replace", "original"]
    assert [r.value for r in results] == [111, 0, 111]
    assert context.evaluate_many([read])[0].value == 222


def test_iteration_budget_is_shared_by_nested_macros_but_not_by_programs() -> None:
    context = cel.Context()
    two = cel.compile("[1, 2].map(x, x + 1)")
    three = cel.compile("[1].all(x, [2, 3].all(y, y > x)) || true")
    first, stopped, last = context.evaluate_many([two, three, two], max_iterations=2)
    assert first.value == last.value == [2, 3]
    assert stopped.error_kind == "iteration_limit"
    assert stopped.value is stopped.missing_key is None
    assert "max_iterations=2" in stopped.message
    assert three.execute(context, max_iterations=3) is True


def test_timeout_is_checked_at_macro_iterations_and_does_not_end_batch() -> None:
    loop = cel.compile("[1].all(x, x > 0) && false")
    stopped, scalar = cel.Context().evaluate_many([loop, cel.compile("2 + 3")], timeout=0)
    assert stopped.error_kind == "timeout"
    assert stopped.value is stopped.missing_key is None
    assert "timeout=0" in stopped.message
    assert scalar.value == 5


@pytest.mark.parametrize("unknown_keys", [[], ["flag"]])
def test_applicability_only_excludes_after_finishing(unknown_keys: list[str]) -> None:
    context = {"data": {"flag": False}}
    program = cel.compile("[1, 2].all(i, data.flag || i > 0) && false")
    with pytest.raises(RuntimeError, match="max_iterations=1"):
        program.can_apply_with_unknowns(context, "data", unknown_keys, max_iterations=1)
    with pytest.raises(TimeoutError, match="timeout=0"):
        program.can_apply_with_unknowns(context, "data", unknown_keys, timeout=0)
    assert program.can_apply_with_unknowns(context, "data", unknown_keys, max_iterations=2) is False


def test_mask_and_resolver_still_apply_with_limits() -> None:
    context = cel.Context()
    context.set_variable_resolver(lambda name: {"flag": False} if name == "data" else None)
    program = cel.compile("[1].all(i, data.flag)")
    assert program.can_apply_with_unknowns(context, "data", ["flag"], max_iterations=1) is True
    assert program.can_apply_with_unknowns(context, "data", [], max_iterations=1) is False


def test_arguments_are_validated_before_execution() -> None:
    calls = []
    context = cel.Context(functions={"record": lambda: calls.append(1)})
    program = cel.compile("record()")
    with pytest.raises(TypeError):
        context.evaluate_many([program, "1"])
    with pytest.raises(TypeError):
        context.evaluate_many([program], 1.0)
    with pytest.raises(TypeError):
        program.can_apply_with_unknowns(context, "data", [], 1.0)
    with pytest.raises(ValueError, match="timeout must be"):
        context.evaluate_many([], timeout=-1)
    with pytest.raises(ValueError, match="timeout must be"):
        program.can_apply_with_unknowns(context, "data", [], timeout=float("nan"))
    assert not calls


@pytest.mark.parametrize(
    ("source", "error"),
    [
        ("1 / 0", ZeroDivisionError),
        ("1 % 0", ZeroDivisionError),
        ("absent", RuntimeError),
        ("true + 3", TypeError),
        ("[1][3]", IndexError),
        ("9223372036854775807 + 1", OverflowError),
    ],
)
def test_batch_preserves_scalar_diagnostics(source: str, error: type[Exception]) -> None:
    context = cel.Context()
    program = cel.compile(source)
    with pytest.raises(error) as exc:
        program.execute(context)
    (result,) = context.evaluate_many([program])
    assert result.error_kind == "evaluation_error"
    assert result.message == str(exc.value)


@pytest.mark.parametrize("copies", [1, 100])
def test_mixed_batch_preserves_results_across_execution_paths(copies: int) -> None:
    ctx = cel.Context({"data": {"n": 1}})
    programs = [cel.compile(s) for s in ("data.n", "data.missing", "1 / 0", "false")]
    results = ctx.evaluate_many(programs * copies)
    assert [(r.value, r.error_kind, r.missing_key) for r in results] == [
        (1, None, None),
        (None, "missing_key", "missing"),
        (None, "evaluation_error", None),
        (False, None, None),
    ] * copies
