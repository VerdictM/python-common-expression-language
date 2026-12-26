use crate::{
    analysis::unknowns, context::Context, execution_diagnostic, prepare_environment,
    run_with_limits, Limits, PyProgram, RustyCelType,
};
use ::cel::common::ast::{EntryExpr, Expr, MapExpr, StructExpr};
use ::cel::{ExecutionError, IdedExpr, Value};
use pyo3::exceptions::{PyRuntimeError, PyTimeoutError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::PyTuple;
use std::sync::Arc;

// Keep failures in Rust until the entry point decides whether to raise or return data.
pub(super) enum Failure {
    Cel(ExecutionError),
    IterationLimit(String),
    Timeout(String),
    Panic,
}

// Normalizing a lazy PyErr just to read its message can release the GIL
// for every failure. Only scalar callers need the exception constructor.
pub(super) type Diagnostic = (fn(String) -> PyErr, String);

impl Failure {
    fn diagnostic(self, src: &str) -> Diagnostic {
        match self {
            Self::Cel(error) => execution_diagnostic(&error),
            Self::IterationLimit(message) => (PyRuntimeError::new_err, message),
            Self::Timeout(message) => (PyTimeoutError::new_err, message),
            Self::Panic => (
                PyValueError::new_err,
                format!("Failed to execute expression '{src}': Internal evaluation error"),
            ),
        }
    }

    pub(super) fn into_pyerr(self, src: &str) -> PyErr {
        let (exception, message) = self.diagnostic(src);
        exception(message)
    }
}

#[pyclass(frozen, get_all, module = "cel")]
pub(super) struct EvaluationResult {
    value: Py<PyAny>,
    error_kind: Option<&'static str>,
    message: Option<String>,
    missing_key: Option<String>,
}

impl EvaluationResult {
    fn from_outcome(py: Python<'_>, src: &str, outcome: Result<Value, Failure>) -> Self {
        let (kind, message, missing_key) = match outcome {
            Ok(value) => match RustyCelType(value).into_pyobject(py) {
                Ok(value) => {
                    return Self {
                        value: value.unbind(),
                        error_kind: None,
                        message: None,
                        missing_key: None,
                    };
                }
                Err(error) => ("evaluation_error", error.value(py).to_string(), None),
            },
            Err(Failure::Cel(ExecutionError::NoSuchKey(key))) => (
                "missing_key",
                format!("No such key: {key}"),
                Some(Arc::unwrap_or_clone(key)),
            ),
            Err(Failure::IterationLimit(message)) => ("iteration_limit", message, None),
            Err(Failure::Timeout(message)) => ("timeout", message, None),
            Err(error) => {
                let (_, message) = error.diagnostic(src);
                ("evaluation_error", message, None)
            }
        };
        Self {
            value: py.None(),
            error_kind: Some(kind),
            message: Some(message),
            missing_key,
        }
    }
}

// A contended GIL handoff can cost more than dozens of small lookups. Count
// roughly a few hundred AST nodes per handoff, but assume a comprehension
// alone can do that much work: its input length is unknown at compile time.
const DETACH_COST: u8 = 255;

pub(super) fn batch_cost(expr: &IdedExpr) -> u8 {
    // Stop at the threshold even for very deep trees or wide literals.
    fn visit(node: &IdedExpr, remaining: &mut u8) -> bool {
        *remaining -= 1;
        if *remaining == 0 {
            return true;
        }
        let mut child = |expr: &IdedExpr| visit(expr, remaining);
        match &node.expr {
            Expr::Comprehension(_) => {
                *remaining = 0;
                true
            }
            Expr::Call(c) => c.target.iter().map(Box::as_ref).chain(&c.args).any(child),
            Expr::Select(s) => child(&s.operand),
            Expr::List(list) => list.elements.iter().any(child),
            Expr::Map(MapExpr { entries }) | Expr::Struct(StructExpr { entries, .. }) => {
                entries.iter().any(|entry| match &entry.expr {
                    EntryExpr::StructField(field) => child(&field.value),
                    EntryExpr::MapEntry(pair) => child(&pair.key) || child(&pair.value),
                })
            }
            Expr::Ident(_) | Expr::Literal(_) | Expr::Unspecified => false,
        }
    }
    let mut remaining = DETACH_COST;
    visit(expr, &mut remaining);
    DETACH_COST - remaining
}

fn should_detach(mut costs: impl Iterator<Item = u8>) -> bool {
    let mut remaining = DETACH_COST;
    costs.any(|cost| {
        remaining = remaining.saturating_sub(cost);
        remaining == 0
    })
}

#[pymethods]
impl Context {
    /// Evaluate in order against one snapshot, restarting the limits for each program.
    #[pyo3(signature = (programs, *, timeout=None, max_iterations=None))]
    fn evaluate_many<'py>(
        slf: &Bound<'py, Self>,
        programs: Vec<Py<PyProgram>>,
        timeout: Option<f64>,
        max_iterations: Option<u64>,
    ) -> PyResult<Bound<'py, PyTuple>> {
        let py = slf.py();
        let limits = Limits::new(timeout, max_iterations)?;
        if programs.is_empty() {
            return Ok(PyTuple::empty(py));
        }
        // No Context borrow may survive into a callback that mutates it.
        let environment = prepare_environment(Some(slf.as_any()))?;
        let execute = || {
            programs
                .iter()
                .map(|program| {
                    run_with_limits(&environment, &limits, |ctx| {
                        program.get().program.execute(ctx)
                    })
                })
                .collect::<Vec<_>>()
        };
        let outcomes = if should_detach(programs.iter().map(|p| p.get().batch_cost)) {
            py.detach(execute)
        } else {
            execute()
        };
        PyTuple::new(
            py,
            outcomes
                .into_iter()
                .zip(programs)
                .map(|(outcome, program)| {
                    EvaluationResult::from_outcome(py, &program.get().source, outcome)
                }),
        )
    }
}

#[pymethods]
impl PyProgram {
    /// Only a definitive CEL false excludes applicability. Exhausted limits raise.
    #[pyo3(signature = (context, namespace, unknown_keys, *, timeout=None, max_iterations=None))]
    fn can_apply_with_unknowns(
        &self,
        context: &Bound<'_, PyAny>,
        namespace: &str,
        unknown_keys: Vec<String>,
        timeout: Option<f64>,
        max_iterations: Option<u64>,
    ) -> PyResult<bool> {
        let limits = Limits::new(timeout, max_iterations)?;
        let environment = prepare_environment(Some(context))?;
        let outcome = context.py().detach(|| {
            run_with_limits(&environment, &limits, |ctx| {
                unknowns::evaluate(&self.program, ctx, namespace, &unknown_keys)
            })
        });
        match outcome {
            Ok(Value::Bool(false)) => Ok(false),
            Ok(_) | Err(Failure::Cel(_) | Failure::Panic) => Ok(true),
            Err(error) => Err(error.into_pyerr(&self.source)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cost(source: &str) -> u8 {
        batch_cost(crate::STDLIB_ENV.compile(source).unwrap().expression())
    }

    #[test]
    fn small_batches_stay_attached_but_costs_accumulate() {
        let lookup = cost("data['key']");
        let arithmetic = cost("x * 2 + 3");
        assert!(!should_detach([lookup; 64].into_iter()));
        assert!(!should_detach([arithmetic; 8].into_iter()));
        assert!(should_detach([arithmetic; 64].into_iter()));
        assert!(should_detach([lookup; 128].into_iter()));
    }

    #[test]
    fn even_a_nested_comprehension_can_justify_detaching() {
        for source in [
            "items.all(i, i > 0)",
            "size(items.map(i, i + 1)) > 0",
            "{'x': [items.exists(i, i < 0)]}.x",
        ] {
            assert!(should_detach([cost(source)].into_iter()), "{source}");
        }
        assert!(!should_detach([cost("'items.map(i, i + 1)'")].into_iter()));
    }
}
