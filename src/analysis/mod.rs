//! Queries over the same, already expanded expression used by execute().
mod bindings;
mod conjunction;
mod reads;
mod spans;
pub(crate) mod unknowns;

use ::cel::common::ast::{operators as op, Expr, LiteralValue};
use ::cel::IdedExpr;
pub(crate) use bindings::register;

fn string(node: &IdedExpr) -> Option<&str> {
    match &node.expr {
        Expr::Literal(LiteralValue::String(s)) => Some(s.inner()),
        _ => None,
    }
}

/// Dots in a literal key are data, not field separators.
fn path(node: &IdedExpr) -> Option<Vec<String>> {
    let (base, key) = match &node.expr {
        Expr::Ident(name) => return Some(vec![name.clone()]),
        Expr::Select(s) if !s.test => (&*s.operand, s.field.as_str()),
        Expr::Call(c) if c.func_name == op::INDEX => {
            let [base, key] = c.args.as_slice() else {
                return None;
            };
            (base, string(key)?)
        }
        _ => return None,
    };
    let mut parts = path(base)?;
    parts.push(key.to_owned());
    Some(parts)
}
