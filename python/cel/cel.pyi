"""
Type stubs for the CEL Rust extension module.

Parameter names match the runtime signatures exposed by PyO3 (see
``cel.evaluate.__text_signature__``), so keyword calls that type-check also
run, and vice versa.
"""

from collections.abc import Sequence
from typing import Any, Callable, Dict, Literal, Optional, TypeVar, Union

_MapKey = TypeVar("_MapKey", bound=str | int)
_EvaluationErrorKind = Literal["missing_key", "evaluation_error", "iteration_limit", "timeout"]

class EvaluationResult:
    @property
    def value(self) -> Any: ...
    @property
    def error_kind(self) -> _EvaluationErrorKind | None: ...
    @property
    def message(self) -> str | None: ...
    @property
    def missing_key(self) -> str | None: ...

class Context:
    """CEL evaluation context for variables and functions."""

    def __init__(
        self,
        variables: Optional[Dict[str, Any]] = None,
        functions: Optional[Dict[str, Callable[..., Any]]] = None,
    ) -> None: ...
    @property
    def variables(self) -> Dict[str, Any]:
        """The registered variables, as a new dict of Python values.

        Values come back through the same CEL-to-Python conversion evaluation
        results use, so a variable added as a tuple reads back as a list.
        Mutating the returned dict does not change the context; use
        ``add_variable()``, ``update()`` or ``update_map()``.
        """
        ...

    @property
    def functions(self) -> Dict[str, Callable[..., Any]]:
        """The registered functions, as a new dict of name to callable.

        Mutating the returned dict does not change the context; use
        ``add_function()`` or ``update()``.
        """
        ...

    def add_variable(self, name: str, value: Any) -> None:
        """Add a variable to the context."""
        ...

    def add_function(self, name: str, function: Callable[..., Any]) -> None:
        """Add a function to the context."""
        ...

    def _add_stdlib_function(self, name: str, function: Callable[..., Any]) -> None:
        """Add a function of cel.stdlib, which calls the native version where there is one."""
        ...

    def set_variable_resolver(self, resolver: Callable[[str], Any]) -> None:
        """Register a callback for lazy variable resolution.

        The callback receives a variable name and returns the value, or None
        to fall through to variables added via add_variable().
        """
        ...

    def update(self, variables: Dict[str, Any]) -> None:
        """Update context with variables (and callables, as functions) from a dictionary."""
        ...

    def update_map(
        self, name: str, updates: dict[_MapKey, Any], *, remove: Sequence[str | int] = ()
    ) -> None:
        """Patch an existing map atomically. Removals precede updates; None stores null."""
        ...

    def evaluate_many(
        self,
        programs: Sequence[Program],
        *,
        timeout: float | None = None,
        max_iterations: int | None = None,
    ) -> tuple[EvaluationResult, ...]:
        """Evaluate in order against one context snapshot, restarting limits for each program."""
        ...

_Path = tuple[str, ...]
_Scalar = str | int | bool

class SourceSpan:
    """A half-open range of UTF-8 byte offsets in the original source."""

    def __init__(self, start_byte: int, end_byte: int) -> None: ...
    @property
    def start_byte(self) -> int: ...
    @property
    def end_byte(self) -> int: ...

class ReadInfo:
    @property
    def path(self) -> _Path: ...
    @property
    def span(self) -> SourceSpan | None: ...

class AnalysisIssue:
    @property
    def kind(self) -> Literal["open", "unsupported"]: ...
    @property
    def code(self) -> str: ...
    @property
    def message(self) -> str: ...
    @property
    def span(self) -> SourceSpan | None: ...

class TextLiteral:
    @property
    def value(self) -> str | bytes: ...
    @property
    def span(self) -> SourceSpan: ...

class CallInfo:
    @property
    def name(self) -> str: ...
    @property
    def form(self) -> Literal["global", "method", "root_qualified"]: ...
    @property
    def arg_count(self) -> int: ...
    @property
    def target_path(self) -> _Path | None: ...
    @property
    def target_is_string_literal(self) -> bool: ...
    @property
    def span(self) -> SourceSpan | None: ...
    @property
    def name_span(self) -> SourceSpan | None: ...

class ProgramAnalysis:
    @property
    def reads(self) -> tuple[ReadInfo, ...]: ...
    @property
    def issues(self) -> tuple[AnalysisIssue, ...]: ...
    @property
    def untracked_namespaces(self) -> tuple[str, ...]: ...
    @property
    def calls(self) -> tuple[CallInfo, ...]: ...
    @property
    def comprehension_depth(self) -> int: ...
    @property
    def text_literals(self) -> tuple[TextLiteral, ...]: ...

class OuterConjunction:
    @property
    def bare_paths(self) -> tuple[_Path, ...]: ...
    @property
    def equalities(self) -> tuple[tuple[_Path, _Scalar, bool], ...]: ...
    @property
    def memberships(self) -> tuple[tuple[_Path, tuple[_Scalar, ...]], ...]: ...

class Program:
    """Compiled CEL program that can be executed multiple times."""

    @property
    def source(self) -> str:
        """The original CEL source this program was compiled from."""
        ...

    def source_slice(self, span: SourceSpan) -> str:
        """Return the source text or raise ValueError for invalid ranges or UTF-8 boundaries."""
        ...

    def analyze(
        self, namespaces: Sequence[str] = (), *, include_spans: bool = False
    ) -> ProgramAnalysis:
        """Optionally locate reads, issues and calls. Text literals always include spans."""
        ...

    def outer_conjunction(self) -> OuterConjunction: ...
    def structurally_equals(self, other: Program) -> bool: ...
    def has_conjunction_prefix(self, guard: Program) -> bool: ...
    def conjunction_prefix_end(self, guard: Program) -> int | None: ...
    def can_apply_with_unknowns(
        self,
        context: Context | dict[str, Any],
        namespace: str,
        unknown_keys: Sequence[str],
        *,
        timeout: float | None = None,
        max_iterations: int | None = None,
    ) -> bool: ...
    def execute(
        self,
        context: Optional[Union[Dict[str, Any], Context]] = None,
        *,
        timeout: Optional[float] = None,
        max_iterations: Optional[int] = None,
    ) -> Any:
        """Execute the compiled program with an optional context.

        ``timeout`` is in seconds and raises TimeoutError. ``max_iterations`` bounds
        the macro iterations of the whole expression and raises RuntimeError.
        """
        ...

    def variables(self) -> list[str]:
        """Return the sorted variable names this expression references.

        Performs static analysis without evaluating the expression. Names bound
        by comprehension macros (e.g. the ``x`` in ``[1, 2].map(x, x * 2)``) or by
        ``cel.bind`` are left out, since the context does not supply them.
        """
        ...

    def functions(self) -> list[str]:
        """Return the sorted function/operator names this expression references.

        Includes named functions (``size``) and CEL operator overload
        identifiers for operators used in the expression (e.g. ``_+_``).
        """
        ...

    def references(self) -> Dict[str, list[str]]:
        """Return ``{"variables": [...], "functions": [...]}`` for this expression."""
        ...

def compile(expression: str) -> Program:
    """Compile a CEL expression into a reusable Program object."""
    ...

class OptionalValue:
    """Wrapper for CEL optional values."""

    @classmethod
    def of(cls, value: Any) -> OptionalValue: ...
    @classmethod
    def none(cls) -> OptionalValue: ...
    def has_value(self) -> bool: ...
    def value(self) -> Any: ...
    def or_value(self, default: Any) -> Any: ...
    def or_optional(self, other: OptionalValue) -> OptionalValue: ...

def evaluate(
    src: str,
    evaluation_context: Optional[Union[Dict[str, Any], Context]] = None,
    *,
    timeout: Optional[float] = None,
    max_iterations: Optional[int] = None,
) -> Any:
    """
    Evaluate a CEL expression.

    Args:
        src: The CEL expression to evaluate
        evaluation_context: Optional context with variables and functions
        timeout: Longest time to evaluate for, in seconds. Raises TimeoutError
        max_iterations: Most macro iterations to run, over the whole expression.
            Raises RuntimeError

    Returns:
        The result of evaluating the expression
    """
    ...
