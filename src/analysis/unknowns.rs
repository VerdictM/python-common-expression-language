use ::cel::common::ast::{operators, EntryExpr, Expr, MapExpr, SelectExpr, StructExpr};
use ::cel::{Context, IdedExpr, Program, Value};
use std::collections::HashSet;

pub(super) fn can_apply(
    program: &Program,
    ctx: &Context<'_, '_>,
    namespace: &str,
    keys: &[String],
) -> bool {
    let result = if keys.is_empty() {
        program.execute(ctx)
    } else {
        let unknowns = Unknowns {
            namespace: namespace.strip_prefix('.').unwrap_or(namespace),
            keys: keys.iter().map(String::as_str).collect(),
        };
        let mut expr = program.expression().clone();
        unknowns.mask(&mut expr, false);
        ctx.resolve(&expr)
    };
    !matches!(result, Ok(Value::Bool(false)))
}

struct Unknowns<'a> {
    namespace: &'a str,
    keys: HashSet<&'a str>,
}

// Only a literal first hop can safely bypass masking. This includes has(),
// which compiles to a test select. For longer paths we visit the base first.
fn direct_key(expr: &Expr) -> Option<&str> {
    let (base, key) = match expr {
        Expr::Select(s) => (s.operand.as_ref(), s.field.as_str()),
        Expr::Call(c) if c.target.is_none() => match (c.func_name.as_str(), c.args.as_slice()) {
            (operators::IN, [key, base])
            | (operators::INDEX | operators::OPT_INDEX | operators::OPT_SELECT, [base, key]) => {
                (base, super::string(key)?)
            }
            _ => return None,
        },
        _ => return None,
    };
    matches!(base.expr, Expr::Ident(_)).then_some(key)
}

impl Unknowns<'_> {
    fn mask(&self, node: &mut IdedExpr, shadowed: bool) {
        if direct_key(&node.expr).is_some_and(|key| !self.keys.contains(key)) {
            return;
        }

        let visit = |child: &mut IdedExpr| self.mask(child, shadowed);
        match &mut node.expr {
            Expr::Ident(name) => {
                if (!shadowed && name.as_str() == self.namespace)
                    || name.strip_prefix('.') == Some(self.namespace)
                {
                    // A field on an empty map raises a nonfatal error without any
                    // lookup a local or resolver could capture. CEL handles absorption
                    // in &&, ||, all and exists, including a decisive later operand.
                    node.expr = Expr::Select(SelectExpr {
                        operand: Box::new(IdedExpr {
                            id: 0,
                            expr: Expr::Map(MapExpr::default()),
                        }),
                        field: std::mem::take(name),
                        test: false,
                    });
                }
            }
            Expr::Select(s) => visit(&mut s.operand),
            Expr::Call(call) => {
                if let Some(target) = &mut call.target {
                    visit(target);
                }
                call.args.iter_mut().for_each(visit);
            }
            Expr::Comprehension(c) => {
                visit(&mut c.iter_range);
                visit(&mut c.accu_init);
                let in_result = shadowed || c.accu_var == self.namespace;
                self.mask(&mut c.result, in_result);
                let in_loop = in_result
                    || c.iter_var == self.namespace
                    || c.iter_var2.as_deref() == Some(self.namespace);
                self.mask(&mut c.loop_cond, in_loop);
                self.mask(&mut c.loop_step, in_loop);
            }
            Expr::List(list) => list.elements.iter_mut().for_each(visit),
            Expr::Map(MapExpr { entries }) | Expr::Struct(StructExpr { entries, .. }) => {
                for entry in entries {
                    match &mut entry.expr {
                        EntryExpr::StructField(field) => visit(&mut field.value),
                        EntryExpr::MapEntry(pair) => {
                            visit(&mut pair.key);
                            visit(&mut pair.value);
                        }
                    }
                }
            }
            Expr::Literal(_) | Expr::Unspecified => {}
        }
    }
}
