import cel
import pytest


def possible(source: str) -> bool:
    context = {
        "data": {"flag": False, "fixed": False, "items": [{"active": False}], "a.b": False},
        "key": "flag",
    }
    return cel.compile(source).can_apply_with_unknowns(
        context, "data", ["flag", "pending", "items", "a.b"]
    )


@pytest.mark.parametrize(
    "presence",
    ["has(data.key)", '"key" in data', "data.?key.hasValue()", 'data[?"key"].hasValue()'],
)
@pytest.mark.parametrize("values", [{}, {"key": False}])
def test_unknown_presence_in_both_directions(presence: str, values: dict[str, bool]) -> None:
    context = {"data": values}
    for source, expected in ((presence, "key" in values), (f"!({presence})", "key" not in values)):
        program = cel.compile(source)
        assert program.can_apply_with_unknowns(context, "data", ["key"]) is True
        assert program.can_apply_with_unknowns(context, "data", ["other"]) is expected


@pytest.mark.parametrize(
    "source",
    [
        "data.flag",
        "data['flag']",
        "data.items[0].active",
        "data['items'][0]['active']",
        "has(data['items'][0].extra)",
        r"'p\x65nding' in (data)",
        r"data['a\u002eb']",
        "data[r'a.b']",
        "'''pending''' in data",
        "data.?flag.orValue(false)",
        "data[key]",
        "!(key in data)",
        "size(data) > 4",
        "data.exists(k, k == 'pending')",
        "cel.bind(alias, data, alias.flag)",
        "{'value': data.flag}.value",
        "true in {data.flag: 1}",
    ],
)
def test_unknown_reads_do_not_observe_presence_or_value(source: str) -> None:
    assert possible(source) is True


@pytest.mark.parametrize(
    ("source", "expected"),
    [
        ("false", False),
        ("true", True),
        ("0", True),
        ("null", True),
        ("missing", True),
        ("data.absent", True),
        ("int('invalid') == 0", True),
        ("has(data.absent)", False),
        ("'absent' in data", False),
        ("data.fixed", False),
        ("data['fixed']", False),
        ("data.flag && false", False),
        ("false && data.flag", False),
        ("!(has(data.pending) || true)", False),
        ("!(true || has(data.pending))", False),
        ("data[key] && data.fixed", False),
        ("!has(data.pending) && data.flag", True),
        ("data.flag != false", True),
        ("(data.flag || true) != true", False),
        ("data.flag ? true : false", True),
        ("data.fixed ? data.flag : false", False),
        ("!data.fixed ? false : data.flag", False),
        ("[1, 2].all(i, i == 1 ? data.flag : false)", False),
        ("![1, 2].exists(i, i == 1 ? data.flag : true)", False),
        ("[1, 2].all(i, i == 1 ? data.flag : true)", True),
        ("[1].exists(i, data.flag)", True),
        ("[1].exists_one(i, data.flag)", True),
        ("[1].exists_one(i, data.flag && false)", False),
        ("[1].filter(i, data.flag).size() > 0", True),
        ("[1].map(i, data.flag)[0]", True),
        ("[1].map(i, data.flag && false)[0]", False),
        ("[1].filter(i, data.flag && false).size() > 0", False),
    ],
)
def test_only_definitive_false_excludes(source: str, expected: bool) -> None:
    assert possible(source) is expected


@pytest.mark.parametrize(
    ("source", "expected"),
    [
        ("[{}].exists(data, has(data.flag))", False),
        ("[{}].exists(i, data, 'flag' in data)", False),
        ("[{}].exists(data, [1].exists(i, has(data.flag)))", False),
        ("[{'flag': false}].all(data, data.flag)", False),
        ("[data.flag].exists(data, data)", True),
        ("[{}].exists(data, .data.flag)", True),
        ("[{}].exists(data, has(.data.pending))", True),
        ("[{}].exists(data, !has(.data.flag))", True),
        ("[{}].exists(data, 'pending' in .data)", True),
        ("[{}].exists(data, !('flag' in .data))", True),
        ("[{}].exists(data, has(data.flag)) || data.flag", True),
        ("cel.bind(data, {}, has(data.flag))", False),
        ("cel.bind(data, data.flag, data)", True),
    ],
)
def test_macro_scope(source: str, expected: bool) -> None:
    assert possible(source) is expected


def test_mask_is_local_to_one_call() -> None:
    context = cel.Context({"options": {"quiet": False}})
    program = cel.compile("options.quiet")
    assert program.can_apply_with_unknowns(context, "options", ["quiet", "quiet"]) is True
    assert program.can_apply_with_unknowns(context, "options", []) is False
    assert program.can_apply_with_unknowns(context, "other", ["quiet"]) is False
    assert program.execute(context) is False


def test_resolver_cannot_capture_an_unknown() -> None:
    context = cel.Context()
    context.set_variable_resolver(lambda name: {"flag": False} if name == "data" else False)
    program = cel.compile("data['flag']")
    assert program.can_apply_with_unknowns(context, "data", ["flag"]) is True
    assert program.can_apply_with_unknowns(context, "data", ["other"]) is False
