import cel
import pytest


def test_outer_operands_keep_direction_and_scalar_types():
    result = cel.compile(
        'flags.ready && (event.id == 1 && ("run" == data["task.name"])) && '
        'flags.extra == true && event.n in [0u, false, "x"] && event.kind in []'
    ).outer_conjunction()
    assert result.bare_paths == (("flags", "ready"),)
    assert result.equalities == (
        (("event", "id"), 1, True),
        (("data", "task.name"), "run", False),
        (("flags", "extra"), True, True),
    )
    assert result.equalities[-1][1] is True
    assert result.memberships == (
        (("event", "n"), (0, False, "x")),
        (("event", "kind"), ()),
    )
    assert result.memberships[0][1][1] is False


@pytest.mark.parametrize(
    "source",
    [
        "x == 1 || y",
        "x == 1 ? true : false",
        "!(x == 1)",
        "has(x.flag)",
        "x in [1, f()]",
        "x in [1, 2.0]",
        "x in [?y]",
        "x[other] == 1",
        "y == x",
        "1 == 2",
        "xs.exists(x, x.flag == true)",
    ],
)
def test_no_inferred_constraints(source):
    result = cel.compile(source).outer_conjunction()
    assert result.equalities == result.memberships == result.bare_paths == ()


def test_does_not_descend_into_disjunction():
    result = cel.compile("enabled && (x == 1 || x == 2)").outer_conjunction()
    assert result.bare_paths == (("enabled",),)
    assert result.equalities == ()


@pytest.mark.parametrize(
    ("source", "expected"),
    [
        ("(x == 1 && y) && (a || b)", True),
        ("x == 1 && y && a && b && c", True),
        ("(x == 1 && y) && (flag ? a : b)", True),
        ("x == 1 && y", False),
        ("x == 1 && y && a || true", False),
        ("x == 1 && y && a ? true : true", False),
        ("true || (x == 1 && y && a)", False),
        ("y && x == 1 && a", False),
        ("x == 2 && y && a", False),
        ("x == 1 && (y || a) && b", False),
        ("x == 1 && y && ('&&' == s)", True),
    ],
)
def test_guard_must_be_an_ordered_proper_prefix(source, expected):
    assert cel.compile(source).has_conjunction_prefix(cel.compile("x == 1 && y")) is expected


@pytest.mark.parametrize(
    ("left", "right", "same"),
    [
        ("((x))", "x", True),
        ("[1].all(i, i > 0)", " [1].all(i, (i > 0))", True),
        ("{'k': [x.y]}", "{ 'k': [(x).y] }", True),
        ("x.y", "has(x.y)", False),
        ("x.y", ".x.y", False),
        ("x.y", "x['y']", False),
        ("x == 1", "x == 1u", False),
        ("x.f()", "f(x)", False),
        ("[?x]", "[x]", False),
        ("{'a': 1}", "{'b': 1}", False),
    ],
)
def test_structural_equality(left, right, same):
    assert cel.compile(left).structurally_equals(cel.compile(right)) is same


def test_immutable_results_and_program_reuse():
    p = cel.compile("x.flag && f(x)")
    result = p.analyze()
    assert tuple(read.path for read in result.reads) == (("x", "flag"), ("x",))
    with pytest.raises(AttributeError):
        result.reads = ()
    with pytest.raises(AttributeError):
        result.calls[0].name = "other"
    with pytest.raises(AttributeError):
        p.outer_conjunction().bare_paths = ()
    assert p.execute({"x": {"flag": False}}) is False


@pytest.mark.parametrize("body", [" (x || y)", " x && y && z", " // &&\n true"])
def test_prefix_end_uses_the_actual_operator_in_utf8(body):
    guard = 'key == "é && 😀" && enabled'
    source = guard + " // fake && x\n  &&" + body
    g = cel.compile(guard)
    program = cel.compile(source)
    end = program.conjunction_prefix_end(g)
    assert end is not None
    assert program.source_slice(cel.SourceSpan(end, len(source.encode()))) == body
    assert cel.compile(source + " || true").conjunction_prefix_end(g) is None
    assert g.conjunction_prefix_end(g) is None
