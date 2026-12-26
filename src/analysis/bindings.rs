use super::{conjunction, reads, spans::SourceSpan};
use crate::PyProgram;
use ::cel::common::ast::LiteralValue;
use pyo3::{
    prelude::*,
    types::{PyBytes, PyTuple},
    IntoPyObjectExt,
};

#[pyclass(frozen, get_all, module = "cel")]
struct ReadInfo {
    path: Py<PyTuple>,
    span: Option<SourceSpan>,
}

#[pyclass(frozen, get_all, module = "cel")]
struct TextLiteral {
    value: Py<PyAny>,
    span: SourceSpan,
}

#[pyclass(frozen, get_all, module = "cel")]
struct CallInfo {
    name: String,
    form: &'static str,
    arg_count: usize,
    target_path: Option<Py<PyTuple>>,
    target_is_string_literal: bool,
    span: Option<SourceSpan>,
    name_span: Option<SourceSpan>,
}

#[pyclass(frozen, get_all, module = "cel")]
struct ProgramAnalysis {
    reads: Py<PyTuple>,
    issues: Py<PyTuple>,
    untracked_namespaces: Py<PyTuple>,
    calls: Py<PyTuple>,
    comprehension_depth: usize,
    text_literals: Py<PyTuple>,
}

#[pyclass(frozen, get_all, module = "cel")]
struct OuterConjunction {
    bare_paths: Py<PyTuple>,
    equalities: Py<PyTuple>,
    memberships: Py<PyTuple>,
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<SourceSpan>()?;
    m.add_class::<ReadInfo>()?;
    m.add_class::<TextLiteral>()?;
    m.add_class::<reads::AnalysisIssue>()?;
    m.add_class::<CallInfo>()?;
    m.add_class::<ProgramAnalysis>()?;
    m.add_class::<OuterConjunction>()
}

fn tuple<'py, T: IntoPyObject<'py>>(py: Python<'py>, values: Vec<T>) -> PyResult<Py<PyTuple>> {
    Ok(PyTuple::new(py, values)?.unbind())
}

fn paths(py: Python<'_>, values: Vec<Vec<String>>) -> PyResult<Py<PyTuple>> {
    tuple(
        py,
        values
            .into_iter()
            .map(|v| tuple(py, v))
            .collect::<PyResult<Vec<_>>>()?,
    )
}

fn literal(py: Python<'_>, value: &LiteralValue) -> PyResult<Py<PyAny>> {
    match value {
        LiteralValue::Boolean(b) => b.inner().into_py_any(py),
        LiteralValue::Int(n) => n.inner().into_py_any(py),
        LiteralValue::UInt(n) => n.inner().into_py_any(py),
        LiteralValue::String(s) => s.inner().into_py_any(py),
        LiteralValue::Bytes(b) => Ok(PyBytes::new(py, b.inner()).into_any().unbind()),
        LiteralValue::Double(n) => n.inner().into_py_any(py),
        LiteralValue::Null => Ok(py.None()),
    }
}

#[pymethods]
impl PyProgram {
    /// Return a slice using half-open UTF-8 offsets, rejecting invalid boundaries.
    fn source_slice(&self, span: &SourceSpan) -> PyResult<&str> {
        self.source
            .get(span.start_byte..span.end_byte)
            .ok_or_else(|| {
                pyo3::exceptions::PyValueError::new_err("invalid UTF-8 byte range for this program")
            })
    }

    /// Inspect this compiled expression. Namespaces identify maps whose keys should be tracked.
    #[pyo3(signature = (namespaces=Vec::new(), *, include_spans=false))]
    fn analyze(
        &self,
        py: Python<'_>,
        namespaces: Vec<String>,
        include_spans: bool,
    ) -> PyResult<ProgramAnalysis> {
        let a = py.detach(|| reads::analyze(&self.program, &namespaces, include_spans));
        let mut reads = Vec::with_capacity(a.reads.len());
        for (parts, span) in a.reads {
            reads.push(ReadInfo {
                path: tuple(py, parts)?,
                span,
            });
        }
        let mut text_literals = Vec::with_capacity(a.text_literals.len());
        for (value, span) in a.text_literals {
            text_literals.push(TextLiteral {
                value: literal(py, &value)?,
                span,
            });
        }
        let mut calls = Vec::with_capacity(a.calls.len());
        for call in a.calls {
            calls.push(CallInfo {
                span: call.span,
                name_span: call.name_span,
                name: call.name,
                form: call.form,
                arg_count: call.arg_count,
                target_path: call.target_path.map(|parts| tuple(py, parts)).transpose()?,
                target_is_string_literal: call.target_is_string_literal,
            });
        }
        Ok(ProgramAnalysis {
            reads: tuple(py, reads)?,
            issues: tuple(py, a.issues)?,
            untracked_namespaces: tuple(py, a.untracked_namespaces)?,
            calls: tuple(py, calls)?,
            comprehension_depth: a.comprehension_depth,
            text_literals: tuple(py, text_literals)?,
        })
    }

    /// Return constraints required by the top-level conjunction, without evaluating it.
    fn outer_conjunction(&self, py: Python<'_>) -> PyResult<OuterConjunction> {
        let c = conjunction::constraints(self.program.expression());
        let mut equalities = Vec::with_capacity(c.equalities.len());
        for (key, value, first) in c.equalities {
            equalities.push((tuple(py, key)?, literal(py, value)?, first));
        }
        let mut memberships = Vec::with_capacity(c.memberships.len());
        for (key, values) in c.memberships {
            let items = values
                .into_iter()
                .map(|v| literal(py, v))
                .collect::<PyResult<Vec<_>>>()?;
            memberships.push((tuple(py, key)?, tuple(py, items)?));
        }
        Ok(OuterConjunction {
            bare_paths: paths(py, c.bare_paths)?,
            equalities: tuple(py, equalities)?,
            memberships: tuple(py, memberships)?,
        })
    }

    /// Check an ordered, proper prefix of the outer AND operands.
    fn has_conjunction_prefix(&self, guard: &PyProgram) -> bool {
        conjunction::prefix_separator(self.program.expression(), guard.program.expression())
            .is_some()
    }

    /// UTF-8 byte offset immediately after the real AND token following the guard.
    /// Parentheses spanning the split remain in the original text.
    fn conjunction_prefix_end(&self, guard: &PyProgram) -> Option<usize> {
        let id =
            conjunction::prefix_separator(self.program.expression(), guard.program.expression())?;
        let info = self.program.source_info();
        let (start, _) = info.offset_for(id)?;
        let start = start as usize;
        (info.source.get(start..start + 2) == Some("&&")).then_some(start + 2)
    }

    /// Compare expression trees, ignoring node IDs and source locations.
    fn structurally_equals(&self, other: &PyProgram) -> bool {
        conjunction::equal(self.program.expression(), other.program.expression())
    }
}
