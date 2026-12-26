import cel
import pytest


def source_text(program: cel.Program, span: cel.SourceSpan | None) -> str:
    assert isinstance(span, cel.SourceSpan)
    return program.source_slice(span)


def test_source_slice_uses_half_open_utf8_byte_offsets() -> None:
    program = cel.compile('"é😀"')
    span = cel.SourceSpan(start_byte=1, end_byte=7)
    assert (span.start_byte, span.end_byte) == (1, 7)
    assert program.source_slice(span=span) == "é😀"
    assert program.source_slice(cel.SourceSpan(0, 8)) == program.source
    assert program.source_slice(cel.SourceSpan(8, 8)) == ""


@pytest.mark.parametrize("start,end", [(2, 7), (1, 5), (7, 3), (0, 9), (9, 9)])
def test_source_slice_rejects_split_characters_and_invalid_ranges(start: int, end: int) -> None:
    program = cel.compile('"é😀"')
    span = cel.SourceSpan(start, end)
    with pytest.raises(ValueError):
        program.source_slice(span)


def test_only_literal_spans_are_included_by_default() -> None:
    program = cel.compile('format(data.?name, "é")')
    result = program.analyze()
    (read,) = result.reads
    (issue,) = result.issues
    (call,) = result.calls
    (literal,) = result.text_literals
    assert isinstance(read, cel.ReadInfo) and read.path == ("data", "name")
    assert isinstance(issue, cel.AnalysisIssue) and issue.kind == "unsupported"
    assert isinstance(call, cel.CallInfo) and call.name == "format"
    assert read.span is issue.span is call.span is call.name_span is None
    assert isinstance(literal, cel.TextLiteral) and literal.value == "é"
    assert source_text(program, literal.span) == '"é"'
    with pytest.raises(TypeError):
        program.analyze((), True)


def test_repeated_reads_ignore_comments_and_keep_distinct_byte_offsets() -> None:
    prefix = '// 😀 data["café"]\n["é", '
    access = 'data["café"]'
    separator = ', // data["café"]\n  '
    program = cel.compile(prefix + access + separator + access + "]")
    result = program.analyze(include_spans=True)
    starts = (len(prefix.encode()), len((prefix + access + separator).encode()))
    for read, start in zip(result.reads, starts, strict=True):
        assert read.path == ("data", "café")
        assert read.span is not None
        assert program.source_slice(read.span) == access
        assert read.span.start_byte == start
        assert read.span.end_byte == start + len(access.encode())


def test_presence_read_excludes_has_but_membership_includes_the_operator() -> None:
    program = cel.compile('[has( data.key ), "key" in data]')
    result = program.analyze(("data",), include_spans=True)
    assert [(read.path, source_text(program, read.span)) for read in result.reads] == [
        (("data", "key"), "data.key"),
        (("data", "key"), '"key" in data'),
    ]
    (call,) = result.calls
    assert source_text(program, call.span) == "has( data.key )"
    assert source_text(program, call.name_span) == "has"


def test_dynamic_and_optional_access_issues_locate_the_access() -> None:
    program = cel.compile('[data.items[event.index], data.?name, data[?"id"]]')
    result = program.analyze(("data",), include_spans=True)
    assert [(issue.kind, source_text(program, issue.span)) for issue in result.issues] == [
        ("open", "data.items[event.index]"),
        ("unsupported", "data.?name"),
        ("unsupported", 'data[?"id"]'),
    ]
    for issue in result.issues:
        assert isinstance(issue.code, str) and issue.code
        assert isinstance(issue.message, str) and issue.message
    assert [issue.code for issue in result.issues] == [
        issue.code for issue in program.analyze(("data",)).issues
    ]


def test_optional_entry_spans_cover_the_marker_and_entire_key() -> None:
    entries = (
        "?-12",
        "? -1.5",
        '? "雪,?:}"',
        "?((data.key))",
        '? // ?, : 😀\n  left + pick("a,b", {"x": 1, "y": 2})',
        '?flag ? "yes" : "no"',
    )
    body = ",\n".join(f"{entry} // : ignored\n : value" for entry in entries)
    program = cel.compile("{" + body + "}")
    assert all(issue.span is None for issue in program.analyze().issues)
    result = program.analyze(include_spans=True)
    assert [(i.code, source_text(program, i.span)) for i in result.issues] == [
        ("optional_entry", entry) for entry in entries
    ]


def test_optional_entry_and_macro_keep_dynamic_index_spans_separate() -> None:
    program = cel.compile("{?data[slot]: items[key].optFlatMap(x, x)}")
    result = program.analyze(include_spans=True)
    assert [(i.code, source_text(program, i.span)) for i in result.issues] == [
        ("optional_entry", "?data[slot]"),
        ("dynamic_index", "data[slot]"),
        ("dynamic_index", "items[key]"),
    ]
    assert [source_text(program, r.span) for r in result.reads] == ["data", "slot", "items", "key"]


@pytest.mark.parametrize("method", ["optMap", "optFlatMap"])
def test_optional_macro_receivers_use_the_authored_identifier(method: str) -> None:
    first = f"item.{method}(item, item)"
    prefix = f'[{first}, "雪", '
    group = f"(( // item.{method}(x, x)\n "
    second = group + f"item // item )\n )) // .{method}(\n . // item\n {method} // (\n (x, x)"
    program = cel.compile(prefix + second + "]")
    assert all(read.span is None for read in program.analyze().reads)
    result = program.analyze(include_spans=True)
    starts = (1, len((prefix + group).encode()))
    for read, start in zip(result.reads, starts, strict=True):
        assert read.path == ("item",)
        assert read.span is not None and read.span.start_byte == start
        assert program.source_slice(read.span) == "item"
    assert [source_text(program, call.span) for call in result.calls] == [first, second]


def test_optional_macro_receivers_respect_shadowing_and_root_qualification() -> None:
    root = ". // item\n item"
    program = cel.compile(f"item.optMap(item, [item.optMap(x, x), ({root}).optFlatMap(x, x)])")
    result = program.analyze(("item",), include_spans=True)
    assert result.reads == ()
    assert [(i.code, source_text(program, i.span)) for i in result.issues] == [
        ("bare_namespace", "item"),
        ("root_qualified_identifier", root),
    ]


def test_optional_macro_does_not_guess_a_simplified_receiver_span() -> None:
    program = cel.compile("(!!item).optMap(x, x)")
    (read,) = program.analyze(include_spans=True).reads
    assert read.path == ("item",)
    assert read.span is None


def test_literal_spans_preserve_spelling_independently_of_decoding() -> None:
    program = cel.compile(r'[r"a\n", "a\n", b"\xff", "\u00e9", "é"]')
    result = program.analyze(include_spans=True)
    assert [(lit.value, source_text(program, lit.span)) for lit in result.text_literals] == [
        (r"a\n", r'r"a\n"'),
        ("a\n", r'"a\n"'),
        (b"\xff", r'b"\xff"'),
        ("é", r'"\u00e9"'),
        ("é", '"é"'),
    ]


def test_shadowed_reads_do_not_take_the_span_of_a_free_read() -> None:
    macro = "data.rows.exists(data, data.key == event.key)"
    program = cel.compile(f"{macro} && data.key")
    result = program.analyze(("data",), include_spans=True)
    assert [source_text(program, read.span) for read in result.reads] == [
        "data.rows",
        "event.key",
        "data.key",
    ]
    assert result.reads[-1].span is not None
    assert result.reads[-1].span.end_byte == len(program.source.encode())
    (call,) = result.calls
    assert source_text(program, call.span) == macro
    assert source_text(program, call.name_span) == "exists"


def test_nested_calls_distinguish_names_from_receivers_and_arguments() -> None:
    root = ".lookup(data.key)"
    method = f"{root}.trim()"
    outer = f'wrap // 😀 wrap(fake)\n ({method}, wrap("é"))'
    program = cel.compile(f"[{outer}]")
    result = program.analyze(include_spans=True)
    assert result.calls[0].name_span is not None
    assert result.calls[0].name_span.start_byte == 1
    assert [
        (call.form, source_text(program, call.name_span), source_text(program, call.span))
        for call in result.calls
    ] == [
        ("global", "wrap", outer),
        ("root_qualified", "lookup", root),
        ("method", "trim", method),
        ("global", "wrap", 'wrap("é")'),
    ]


def test_spanned_records_are_immutable() -> None:
    result = cel.compile('format(data.?name, "é")').analyze(include_spans=True)
    with pytest.raises(AttributeError):
        result.text_literals[0].span.start_byte = 0
    with pytest.raises(AttributeError):
        result.text_literals[0].value = "other"
    with pytest.raises(AttributeError):
        result.reads[0].path = ()
    with pytest.raises(AttributeError):
        result.issues[0].code = "other"
    with pytest.raises(AttributeError):
        result.calls[0].name_span = None


def test_grouped_receivers_and_chains_do_not_start_at_an_inner_call() -> None:
    receiver = '(flag ? get("foo") : [1, 2])'
    method = receiver + ".map(x, f(x))"
    program = cel.compile(method + ".size()")
    result = program.analyze(include_spans=True)
    assert [source_text(program, c.span) for c in result.calls] == [
        'get("foo")',
        method,
        "f(x)",
        program.source,
    ]
    assert source_text(program, result.issues[0].span) == method


def test_multiline_literals_do_not_contribute_delimiters() -> None:
    literal = '"""first )\n// ,](\n雪"""'
    program = cel.compile(f"f({literal}, data.id)")
    result = program.analyze(include_spans=True)
    assert source_text(program, result.text_literals[0].span) == literal
    assert source_text(program, result.calls[0].span) == program.source
    assert source_text(program, result.reads[0].span) == "data.id"


def test_shadowed_collection_does_not_mark_the_namespace_untracked() -> None:
    program = cel.compile("[{}].exists(data, data.exists(k, true))")
    result = program.analyze(("data",), include_spans=True)
    assert result.untracked_namespaces == ()
    assert result.reads == ()
    assert [(i.kind, i.code) for i in result.issues] == [
        ("unsupported", "binding_macro"),
        ("open", "namespace_comprehension"),
    ]


def test_dynamic_index_preserves_prefix_and_nested_provenance() -> None:
    program = cel.compile('data["a.b"][event.key]')
    result = program.analyze(("data",), include_spans=True)
    assert [source_text(program, r.span) for r in result.reads] == ['data["a.b"]', "event.key"]
    (issue,) = result.issues
    assert issue.code == "dynamic_index"
    assert source_text(program, issue.span) == program.source


def test_issue_codes_are_independent_of_display_messages() -> None:
    program = cel.compile("[data, .data.key, event.key in data, data.?field, a + b in data]")
    issues = program.analyze(("data",), include_spans=True).issues
    assert [(i.code, program.source_slice(i.span) if i.span else None) for i in issues] == [
        ("bare_namespace", "data"),
        ("root_qualified_identifier", ".data.key"),
        ("dynamic_membership", "event.key in data"),
        ("optional_access", "data.?field"),
        ("dynamic_membership", None),
    ]
