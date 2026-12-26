use super::path;
use ::cel::common::ast::{operators as op, EntryExpr, Expr, IdedEntryExpr, LiteralValue};
use ::cel::IdedExpr;

#[derive(Default)]
pub(super) struct Constraints<'a> {
    pub(super) bare_paths: Vec<Vec<String>>,
    pub(super) equalities: Vec<(Vec<String>, &'a LiteralValue, bool)>,
    pub(super) memberships: Vec<(Vec<String>, Vec<&'a LiteralValue>)>,
}

fn binary<'a>(node: &'a IdedExpr, operator: &'static str) -> Option<(&'a IdedExpr, &'a IdedExpr)> {
    let Expr::Call(call) = &node.expr else {
        return None;
    };
    let [left, right] = call.args.as_slice() else {
        return None;
    };
    (call.target.is_none() && call.func_name == operator).then_some((left, right))
}

fn scalar(node: &IdedExpr) -> Option<&LiteralValue> {
    use LiteralValue::*;
    match &node.expr {
        Expr::Literal(value @ (Boolean(_) | Int(_) | UInt(_) | String(_))) => Some(value),
        _ => None,
    }
}

/// A disjunction, conditional or negation is opaque even when it contains a comparison.
fn operands<'a>(node: &'a IdedExpr, next: Option<u64>, out: &mut Vec<(&'a IdedExpr, Option<u64>)>) {
    if let Some((left, right)) = binary(node, op::LOGICAL_AND) {
        operands(left, Some(node.id), out);
        operands(right, next, out);
    } else {
        out.push((node, next));
    }
}

pub(super) fn constraints(root: &IdedExpr) -> Constraints<'_> {
    let mut out = Constraints::default();
    let mut terms = Vec::new();
    operands(root, None, &mut terms);
    for (term, _) in terms {
        if let Some((lhs, rhs)) = binary(term, op::EQUALS) {
            for (attr, value, first) in [(lhs, rhs, true), (rhs, lhs, false)] {
                if let (Some(value), Some(key)) = (scalar(value), path(attr)) {
                    out.equalities.push((key, value, first));
                    break;
                }
            }
        } else if let Some((lhs, rhs)) = binary(term, op::IN) {
            let (Some(key), Expr::List(list)) = (path(lhs), &rhs.expr) else {
                continue;
            };
            if list.optional_indices.is_empty() {
                if let Some(values) = list.elements.iter().map(scalar).collect::<Option<Vec<_>>>() {
                    out.memberships.push((key, values));
                }
            }
        } else if let Some(key) = path(term) {
            out.bare_paths.push(key);
        }
    }
    out
}

/// The parser balances long AND chains. Compare a proper, ordered prefix, never
/// search for the guard somewhere inside another operator or reorder terms.
pub(super) fn prefix_separator(root: &IdedExpr, guard: &IdedExpr) -> Option<u64> {
    let (left, _) = binary(root, op::LOGICAL_AND)?;
    if equal(left, guard) {
        return Some(root.id);
    }
    let (mut terms, mut prefix) = (Vec::new(), Vec::new());
    operands(root, None, &mut terms);
    operands(guard, None, &mut prefix);
    let separator = terms.get(prefix.len() - 1)?.1?;
    terms
        .iter()
        .zip(prefix)
        .all(|((a, _), (b, _))| equal(a, b))
        .then_some(separator)
}

fn same_entries(a: &[IdedEntryExpr], b: &[IdedEntryExpr]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(l, r)| match (&l.expr, &r.expr) {
            (EntryExpr::MapEntry(x), EntryExpr::MapEntry(y)) => {
                x.optional == y.optional && equal(&x.key, &y.key) && equal(&x.value, &y.value)
            }
            (EntryExpr::StructField(x), EntryExpr::StructField(y)) => {
                x.optional == y.optional && x.field == y.field && equal(&x.value, &y.value)
            }
            _ => false,
        })
}

fn same_nodes(a: &[IdedExpr], b: &[IdedExpr]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| equal(x, y))
}

/// IdedExpr and IdedEntryExpr derive PartialEq including source-local node IDs.
pub(super) fn equal(left: &IdedExpr, right: &IdedExpr) -> bool {
    match (&left.expr, &right.expr) {
        (Expr::Ident(a), Expr::Ident(b)) => a == b,
        (Expr::Literal(a), Expr::Literal(b)) => a == b,
        (Expr::Select(a), Expr::Select(b)) => {
            a.test == b.test && a.field == b.field && equal(&a.operand, &b.operand)
        }
        (Expr::Call(a), Expr::Call(b)) => {
            a.func_name == b.func_name
                && same_nodes(&a.args, &b.args)
                && match (&a.target, &b.target) {
                    (Some(x), Some(y)) => equal(x, y),
                    (None, None) => true,
                    _ => false,
                }
        }
        (Expr::List(a), Expr::List(b)) => {
            a.optional_indices == b.optional_indices && same_nodes(&a.elements, &b.elements)
        }
        (Expr::Map(a), Expr::Map(b)) => same_entries(&a.entries, &b.entries),
        (Expr::Struct(a), Expr::Struct(b)) => {
            a.type_name == b.type_name && same_entries(&a.entries, &b.entries)
        }
        (Expr::Comprehension(a), Expr::Comprehension(b)) => {
            a.iter_var == b.iter_var
                && a.iter_var2 == b.iter_var2
                && a.accu_var == b.accu_var
                && equal(&a.iter_range, &b.iter_range)
                && equal(&a.accu_init, &b.accu_init)
                && equal(&a.loop_cond, &b.loop_cond)
                && equal(&a.loop_step, &b.loop_step)
                && equal(&a.result, &b.result)
        }
        _ => false,
    }
}
