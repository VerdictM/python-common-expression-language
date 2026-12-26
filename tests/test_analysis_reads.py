import cel
import pytest


def analyze(source: str) -> cel.ProgramAnalysis:
    return cel.compile(source).analyze(namespaces=("data", "event"))


def read_paths(result: cel.ProgramAnalysis) -> tuple[tuple[str, ...], ...]:
    return tuple(read.path for read in result.reads)


def literal_values(result: cel.ProgramAnalysis) -> tuple[str | bytes, ...]:
    return tuple(literal.value for literal in result.text_literals)


def issue_details(result: cel.ProgramAnalysis) -> tuple[tuple[str, str], ...]:
    return tuple((issue.kind, issue.message) for issue in result.issues)


def test_static_paths_preserve_keys_and_repeated_reads():
    result = analyze(r"""[data["a\u002eb"].c, "a.b" in data, has(event.user), other.id, x, x]""")
    assert read_paths(result) == (
        ("data", "a.b", "c"),
        ("data", "a.b"),
        ("event", "user"),
        ("other", "id"),
        ("x",),
        ("x",),
    )
    assert result.issues == result.untracked_namespaces == ()
    assert literal_values(result) == ("a.b", "a.b")
    assert [(c.name, c.form, c.arg_count) for c in result.calls] == [("has", "global", 1)]


def test_namespace_selection_is_per_analysis():
    program = cel.compile("size(data) + size(event) + size(data) + size(other)")
    result = program.analyze(namespaces=("data",))
    assert read_paths(result) == (("event",), ("other",))
    assert result.untracked_namespaces == ("data",)
    assert issue_details(result) == (("open", "bare namespace 'data'"),) * 2
    assert program.analyze(namespaces=("other",)).untracked_namespaces == ("other",)


@pytest.mark.parametrize(
    "source",
    [
        'data["a" + "b"]',
        "data[event.key]",
        "event.key in data",
        '"x" in (flag ? data : {})',
        "[data].exists(item, item.enabled)",
        "data.exists(data, data.active)",
        "[1].exists(k, data[k])",
        "[1].exists(k, k in data)",
    ],
)
def test_open_namespace_reads(source):
    result = analyze(source)
    assert result.untracked_namespaces == ("data",)
    assert any(issue.kind == "open" for issue in result.issues)


def test_membership_visits_the_computed_key_and_tracks_both_namespaces():
    result = analyze("event.key in data && data.key in event")
    assert read_paths(result) == (("event", "key"), ("data", "key"))
    assert set(result.untracked_namespaces) == {"data", "event"}
    assert issue_details(result) == (("open", "dynamic namespace membership key"),) * 2


def test_indexing_a_known_value_is_open_but_tracked():
    result = analyze('data["a.b"][event.index]')
    assert read_paths(result) == (("data", "a.b"), ("event", "index"))
    assert result.untracked_namespaces == ()
    assert issue_details(result) == (
        ("open", "dynamic or unsupported access (requires a static string path)"),
    )


def test_bindings_shadow_only_in_the_body():
    result = analyze(
        'data.rows.exists(data, data[event.key] && "x" in data && has(data.name)) && data.ok'
    )
    assert read_paths(result) == (("data", "rows"), ("event", "key"), ("data", "ok"))
    assert result.untracked_namespaces == ()
    assert issue_details(result) == (("unsupported", "unsupported binding macro 'exists'"),)


@pytest.mark.parametrize("read", [".data", "has(.data.x)", '"x" in .data', '.data["x"]'])
@pytest.mark.parametrize("binding", ["data", ".data"])
def test_absolute_reads_bypass_local_bindings(read, binding):
    result = analyze(f"[1].exists({binding}, {read})")
    assert result.untracked_namespaces == ("data",)
    assert result.reads == ()
    assert any(issue.kind == "unsupported" for issue in result.issues)


def test_initializers_and_two_variable_bindings():
    result = analyze(
        "[cel.bind(data, data.seed, data.x), rows.transformMap(event, data, data[event] + extra)]"
    )
    assert read_paths(result) == (("data", "seed"), ("rows",), ("extra",))
    assert result.untracked_namespaces == ()
    assert [(c.name, c.target_path, c.arg_count) for c in result.calls] == [
        ("bind", ("cel",), 3),
        ("transformMap", ("rows",), 3),
    ]
    assert result.comprehension_depth == 1


def test_reduce_and_min_are_ordinary_methods():
    result = analyze("[rows.reduce(acc, data, data.start, acc + data.x), rows.min(x, x.y)]")
    assert read_paths(result) == (
        ("rows",),
        ("acc",),
        ("data", "start"),
        ("acc",),
        ("data", "x"),
        ("rows",),
        ("x",),
        ("x", "y"),
    )
    assert result.untracked_namespaces == ("data",)
    assert issue_details(result) == (("open", "bare namespace 'data'"),)
    assert [c.name for c in result.calls] == ["reduce", "min"]
    assert result.comprehension_depth == 0


def test_has_preserves_the_access_chain_and_its_index_reads():
    result = analyze('has(data["a.b"].field) && has(rows[event.key].active)')
    assert read_paths(result) == (("data", "a.b", "field"), ("rows",), ("event", "key"))
    assert literal_values(result) == ("a.b",)
    assert [c.name for c in result.calls] == ["has", "has"]


def test_authored_calls_not_operators_or_an_allow_list():
    result = analyze('custom(data["a.b"].test(1), "x".test(), .f(x + y))')
    assert result.issues == ()
    assert [
        (c.name, c.form, c.arg_count, c.target_path, c.target_is_string_literal)
        for c in result.calls
    ] == [
        ("custom", "global", 3, None, False),
        ("test", "method", 1, ("data", "a.b"), False),
        ("test", "method", 0, None, True),
        ("f", "root_qualified", 1, None, False),
    ]


def test_chained_and_nested_comprehensions():
    source = 'rows.filter(x, x != "\u00e9").map(x, x.ok, x.items)'
    assert analyze(source).comprehension_depth == 1
    result = analyze(source + ".all // comment\n (xs, xs.existsOne(i, x, check(x)))")
    assert result.comprehension_depth == 2
    assert read_paths(result) == (("rows",),)
    assert [(c.name, c.arg_count) for c in result.calls] == [
        ("filter", 2),
        ("map", 3),
        ("all", 2),
        ("existsOne", 3),
        ("check", 1),
    ]


def test_text_literals_are_authored_decoded_and_in_source_order():
    result = analyze(
        r'''[{"\u00e9": data[r"a\n"]["a\n"]}, b"\xff", """text""", 1, true,
             ["x"].map(v, v == "x", "y"), data.?field.optMap(data, data[?"key"])]'''
    )
    assert literal_values(result) == (
        "\u00e9",
        r"a\n",
        "a\n",
        b"\xff",
        "text",
        "x",
        "x",
        "y",
        "key",
    )
    assert [c.name for c in result.calls] == ["map", "optMap"]
    assert result.comprehension_depth == 1


def test_optional_access_keeps_static_keys_and_visits_dynamic_keys():
    result = analyze('[data.?user[?"id"], event[?other.key], other[data.name]]')
    assert read_paths(result) == (
        ("data", "user", "id"),
        ("other", "key"),
        ("other",),
        ("data", "name"),
    )
    assert result.untracked_namespaces == ("event",)
    assert literal_values(result) == ("id",)
    assert result.calls == ()


def test_unsupported_nodes_still_expose_their_inputs():
    result = analyze('Point{x: data.x, y: f(event.y, "z")}')
    assert read_paths(result) == (("data", "x"), ("event", "y"))
    assert result.issues[0].kind == "unsupported"
    assert literal_values(result) == ("z",)
    assert [c.name for c in result.calls] == ["f"]


def test_similar_expansions_keep_their_own_spelling_and_arity():
    result = analyze(
        "[xs.filter(x, x.ok), xs.map(x, x.ok, x), xs.exists_one(x, x.ok), "
        "xs.transformList(i, x, x.ok, x), xs.transformMapEntry(i, x, x.ok, {i: f(x)})]"
    )
    assert read_paths(result) == (("xs",),) * 5
    assert [(c.name, c.arg_count) for c in result.calls] == [
        ("filter", 2),
        ("map", 3),
        ("exists_one", 2),
        ("transformList", 4),
        ("transformMapEntry", 4),
        ("f", 1),
    ]


def test_optional_bindings_neither_duplicate_targets_nor_hide_authored_methods():
    result = analyze(
        '[item.optFlatMap(data, data.?field), get("x").optMap(event, event.value()), '
        'data.?field.optMap(v, v[?"x"]).hasValue()]'
    )
    assert read_paths(result) == (("item",), ("data", "field"))
    assert [c.name for c in result.calls] == [
        "optFlatMap",
        "get",
        "optMap",
        "value",
        "optMap",
        "hasValue",
    ]
    assert literal_values(result) == ("x", "x")
    assert result.comprehension_depth == 0


def test_ambiguous_macro_spelling_keeps_scope_and_reads():
    result = analyze('rows.existsOne // not exists_one\n(data, check(data.name, event.id, "x"))')
    assert read_paths(result) == (("rows",), ("event", "id"))
    assert result.untracked_namespaces == ()
    assert literal_values(result) == ("x",)
    assert result.comprehension_depth == 1
    assert result.issues[0].kind == "unsupported"
    assert [c.name for c in result.calls] == ["check"]
