use super::{conjunction, reads, unknowns};
use crate::{prepare_environment, PyProgram};
use ::cel::common::ast::LiteralValue;
use pyo3::{
    prelude::*,
    types::{PyBytes, PyTuple},
    IntoPyObjectExt,
};
use std::panic::{catch_unwind, AssertUnwindSafe};

#[pyclass(frozen, get_all, module = "cel")]
struct CallInfo {
    name: String,
    form: &'static str,
    arg_count: usize,
    target_path: Option<Py<PyTuple>>,
    target_is_string_literal: bool,
}

#[pyclass(frozen, get_all, module = "cel")]
struct ProgramAnalysis {
    paths: Py<PyTuple>,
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
    /// Inspect this compiled expression. Namespaces identify maps whose keys should be tracked.
    #[pyo3(signature = (namespaces=Vec::new()))]
    fn analyze(&self, py: Python<'_>, namespaces: Vec<String>) -> PyResult<ProgramAnalysis> {
        let a = py.detach(|| reads::analyze(&self.program, &namespaces));
        let mut calls = Vec::with_capacity(a.calls.len());
        for call in a.calls {
            calls.push(CallInfo {
                name: call.name,
                form: call.form,
                arg_count: call.arg_count,
                target_path: call.target_path.map(|parts| tuple(py, parts)).transpose()?,
                target_is_string_literal: call.target_is_string_literal,
            });
        }
        Ok(ProgramAnalysis {
            paths: paths(py, a.paths)?,
            issues: tuple(py, a.issues)?,
            untracked_namespaces: tuple(py, a.untracked_namespaces)?,
            calls: tuple(py, calls)?,
            comprehension_depth: a.comprehension_depth,
            text_literals: tuple(
                py,
                a.text_literals
                    .iter()
                    .map(|v| literal(py, v))
                    .collect::<PyResult<Vec<_>>>()?,
            )?,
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

    /// Only a definitive CEL false excludes applicability. Unknown keys override supplied values.
    fn can_apply_with_unknowns(
        &self,
        context: &Bound<'_, PyAny>,
        namespace: &str,
        unknown_keys: Vec<String>,
    ) -> PyResult<bool> {
        let env = prepare_environment(Some(context))?;
        Ok(context.py().detach(|| {
            let root = env.root.as_cel();
            let mut scope;
            let ctx = if let Some(resolver) = &env.resolver {
                scope = root.new_inner_scope();
                scope.set_variable_resolver(resolver);
                &scope
            } else {
                root
            };
            catch_unwind(AssertUnwindSafe(|| {
                unknowns::can_apply(&self.program, ctx, namespace, &unknown_keys)
            }))
            .unwrap_or(true)
        }))
    }
}
