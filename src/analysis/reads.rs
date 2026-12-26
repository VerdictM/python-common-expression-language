use super::{
    path,
    spans::{SourceSpan, Spans},
    string,
};
use ::cel::common::ast::{
    operators as op, CallExpr, ComprehensionExpr, EntryExpr, Expr, IdedEntryExpr, LiteralValue,
    SourceInfo,
};
use ::cel::{IdedExpr, Program};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Analysis {
    pub(super) reads: Vec<(Vec<String>, Option<SourceSpan>)>,
    pub(super) issues: Vec<AnalysisIssue>,
    pub(super) untracked_namespaces: Vec<String>,
    pub(super) calls: Vec<Call>,
    pub(super) comprehension_depth: usize,
    pub(super) text_literals: Vec<(LiteralValue, SourceSpan)>,
}

#[pyo3::pyclass(frozen, get_all, module = "cel")]
pub(super) struct AnalysisIssue {
    kind: &'static str,
    code: &'static str,
    message: String,
    span: Option<SourceSpan>,
}

pub(super) struct Call {
    pub(super) span: Option<SourceSpan>,
    pub(super) name_span: Option<SourceSpan>,
    pub(super) name: String,
    pub(super) form: &'static str,
    pub(super) arg_count: usize,
    pub(super) target_path: Option<Vec<String>>,
    pub(super) target_is_string_literal: bool,
}

struct Reader<'a> {
    source: &'a SourceInfo,
    namespaces: &'a [String],
    bound: Vec<&'a str>,
    spans: Option<Spans<'a>>,
    literals: BTreeMap<usize, (&'a LiteralValue, SourceSpan)>,
    out: Analysis,
}

pub(super) fn analyze(program: &Program, namespaces: &[String], include_spans: bool) -> Analysis {
    let mut reader = Reader {
        source: program.source_info(),
        namespaces,
        spans: if include_spans {
            Spans::new(program.source_info())
        } else {
            None
        },
        bound: Vec::new(),
        literals: BTreeMap::new(),
        out: Analysis::default(),
    };
    reader.visit(program.expression(), 0);
    reader.out.text_literals = reader
        .literals
        .into_values()
        .map(|(value, span)| (value.clone(), span))
        .collect();
    reader.out
}

impl<'a> Reader<'a> {
    fn span(&self, id: u64) -> Option<SourceSpan> {
        self.spans.as_ref()?.expression(id)
    }

    fn issue(
        &mut self,
        kind: &'static str,
        code: &'static str,
        message: impl Into<String>,
        span: Option<SourceSpan>,
    ) {
        self.out.issues.push(AnalysisIssue {
            kind,
            code,
            message: message.into(),
            span,
        });
    }

    fn namespace(&self, name: &str) -> bool {
        self.namespaces.iter().any(|ns| ns == name)
    }

    fn untracked(&mut self, name: &str) {
        if !self.out.untracked_namespaces.iter().any(|ns| ns == name) {
            self.out.untracked_namespaces.push(name.to_owned());
        }
    }

    fn read(&mut self, parts: Vec<String>, span: Option<SourceSpan>) {
        let root = &parts[0];
        if root.starts_with(['@', '#']) {
            return;
        }
        if let Some(name) = root.strip_prefix('.') {
            if self.namespace(name) {
                self.untracked(name);
            }
            self.issue(
                "unsupported",
                "root_qualified_identifier",
                format!("root-qualified identifier '{root}'"),
                span,
            );
        } else if !self.bound.contains(&root.as_str()) {
            if parts.len() == 1 && self.namespace(root) {
                self.untracked(root);
                self.issue(
                    "open",
                    "bare_namespace",
                    format!("bare namespace '{root}'"),
                    span,
                );
            } else {
                self.out.reads.push((parts, span));
            }
        }
    }

    // Walk a chain once, visiting indexes in source order. A computed key ends
    // the static prefix, but its expression may still read other paths.
    fn access(&mut self, mut node: &'a IdedExpr, depth: usize) {
        let mut steps = Vec::new();
        loop {
            match &node.expr {
                Expr::Select(s) if !s.test || steps.is_empty() => {
                    if s.test {
                        self.record_call(node.id, op::HAS, "global", 1, None);
                    }
                    steps.push((Some(s.field.as_str()), None, node.id));
                    node = &s.operand;
                }
                Expr::Call(c) if is_access(c) => {
                    let operator = c.func_name.as_str();
                    if operator != op::INDEX {
                        self.issue(
                            "unsupported",
                            "optional_access",
                            "optional access",
                            self.span(node.id),
                        );
                    }
                    let key = &c.args[1];
                    // .?field synthesizes its string operand at the dot.
                    steps.push((
                        string(key),
                        (operator != op::OPT_SELECT).then_some(key),
                        node.id,
                    ));
                    node = &c.args[0];
                }
                _ => break,
            }
        }
        steps.reverse();
        let root = ident(node);
        // Absolute identifiers always resolve at the root, even when the parser
        // accepts an identically spelled iterator declaration.
        if !root.is_some_and(|name| !name.starts_with('.') && self.bound.contains(&name)) {
            let mut parts = Vec::new();
            if let Some(name) = root {
                parts.push(name.to_owned());
                parts.extend(steps.iter().map_while(|(key, _, _)| key.map(str::to_owned)));
            }
            let known = parts.len().saturating_sub(1);
            for (_, _, id) in &steps[known..] {
                self.issue(
                    "open",
                    "dynamic_index",
                    "dynamic or unsupported access (requires a static string path)",
                    self.span(*id),
                );
            }
            if parts.is_empty() {
                self.visit(node, depth);
            } else {
                let prefix = steps[..known].last().map_or(node.id, |step| step.2);
                self.read(parts, self.span(prefix));
            }
        }
        for index in steps.into_iter().filter_map(|(_, index, _)| index) {
            self.visit(index, depth);
        }
    }

    fn visit(&mut self, node: &'a IdedExpr, depth: usize) {
        if let Some((name, target, binding)) = optional_map(node) {
            if let Expr::Ident(receiver) = &target.expr {
                // The macro recreates bare identifiers at the call parenthesis.
                let span = self
                    .spans
                    .as_ref()
                    .and_then(|s| s.ident_receiver(node.id, name, receiver));
                self.read(vec![receiver.clone()], span);
            } else {
                self.visit(target, depth);
            }
            self.record_call(node.id, name, "method", 2, Some(target));
            self.bound.push(&binding.accu_var);
            self.visit(&binding.result, depth);
            self.bound.pop();
            return;
        }
        match &node.expr {
            Expr::Comprehension(c) => self.comprehension(node, c, depth),
            Expr::Select(_) => self.access(node, depth),
            Expr::Call(c) if is_access(c) => self.access(node, depth),
            Expr::Ident(name) => self.read(vec![name.clone()], self.span(node.id)),
            Expr::Call(c) => self.call(node.id, c, depth),
            Expr::Literal(v @ (LiteralValue::String(_) | LiteralValue::Bytes(_))) => {
                if let Some(span) = SourceSpan::literal(self.source, node.id) {
                    self.literals.insert(span.start_byte, (v, span));
                }
            }
            Expr::Literal(_) => {}
            Expr::List(list) => {
                if !list.optional_indices.is_empty() {
                    self.issue(
                        "unsupported",
                        "optional_element",
                        "optional list element",
                        self.span(node.id),
                    );
                }
                self.visit_all(&list.elements, depth);
            }
            Expr::Map(map) => self.entries(&map.entries, depth),
            Expr::Struct(s) => {
                self.issue(
                    "unsupported",
                    "struct_literal",
                    format!("struct literal '{}'", s.type_name),
                    self.span(node.id),
                );
                self.entries(&s.entries, depth);
            }
            Expr::Unspecified => self.issue(
                "unsupported",
                "unsupported_structure",
                "unspecified CEL node",
                None,
            ),
        }
    }

    fn entries(&mut self, entries: &'a [IdedEntryExpr], depth: usize) {
        for entry in entries {
            match &entry.expr {
                EntryExpr::StructField(field) => self.visit(&field.value, depth),
                EntryExpr::MapEntry(e) => {
                    if e.optional {
                        self.issue(
                            "unsupported",
                            "optional_entry",
                            "optional map entry",
                            self.spans.as_ref().and_then(|s| s.optional_entry(entry.id)),
                        );
                    }
                    self.visit(&e.key, depth);
                    self.visit(&e.value, depth);
                }
            }
        }
    }

    fn call(&mut self, id: u64, call: &'a CallExpr, depth: usize) {
        let name = call.func_name.as_str();
        let args = call.args.as_slice();
        if let (op::IN, [key, container]) = (name, args) {
            if let Some(ns) =
                ident(container).filter(|ns| self.namespace(ns) && !self.bound.contains(ns))
            {
                if let Some(value) = string(key) {
                    self.out
                        .reads
                        .push((vec![ns.to_owned(), value.to_owned()], self.span(id)));
                } else {
                    self.untracked(ns);
                    self.issue(
                        "open",
                        "dynamic_membership",
                        "dynamic namespace membership key",
                        self.span(id),
                    );
                }
                return self.visit(key, depth);
            }
        }
        if let Some(target) = call.target.as_deref() {
            self.visit(target, depth);
            self.record_call(id, name, "method", args.len(), Some(target));
            return self.visit_all(args, depth);
        }
        // Operator names contain punctuation that cannot occur in a CEL identifier.
        let (name, form) = match name.strip_prefix('.') {
            Some(name) => (name, "root_qualified"),
            None => (name, "global"),
        };
        if name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            self.record_call(id, name, form, args.len(), None);
        }
        self.visit_all(args, depth)
    }

    fn record_call(
        &mut self,
        id: u64,
        name: &str,
        form: &'static str,
        arg_count: usize,
        target: Option<&IdedExpr>,
    ) {
        let (span, name_span) = self.spans.as_ref().and_then(|s| s.call(id, name)).unzip();
        self.out.calls.push(Call {
            span,
            name_span,
            name: name.to_owned(),
            form,
            arg_count,
            target_path: target.and_then(path),
            target_is_string_literal: target.and_then(string).is_some(),
        });
    }

    fn comprehension(&mut self, node: &IdedExpr, c: &'a ComprehensionExpr, depth: usize) {
        let binding = is_binding(c);
        let inner = depth + usize::from(!binding);
        self.out.comprehension_depth = self.out.comprehension_depth.max(inner);
        let collection = collection_call(self.source, node, c);
        if let Some((name, _)) = collection {
            self.binding_issue(node.id, &c.iter_range, name);
        }
        self.visit(&c.iter_range, depth);
        if let Some((name, argc)) = collection {
            self.record_call(node.id, name, "method", argc, Some(&c.iter_range));
        } else if binding
            && !c.accu_var.starts_with('@')
            && self.source.offset_for(node.id) != self.source.offset_for(c.accu_init.id)
        {
            // The bindings extension consumes the namespace, not a free variable.
            let (span, name_span) = self
                .spans
                .as_ref()
                .and_then(|s| s.call(node.id, "bind"))
                .unzip();
            self.out.calls.push(Call {
                span,
                name_span,
                name: "bind".into(),
                form: "method",
                arg_count: 3,
                target_path: Some(vec!["cel".into()]),
                target_is_string_literal: false,
            });
        } else {
            self.issue(
                "unsupported",
                "unsupported_structure",
                "unrecognized CEL comprehension",
                None,
            );
        }
        self.visit(&c.accu_init, depth);
        // Only the accumulator is visible in the result. The iterators
        // additionally scope the condition and step, never the range or seed.
        let outer = self.bound.len();
        self.bound.push(&c.accu_var);
        self.bound.push(&c.iter_var);
        self.bound.extend(c.iter_var2.as_deref());
        self.visit(&c.loop_cond, inner);
        self.visit(&c.loop_step, inner);
        self.bound.truncate(outer + 1);
        self.visit(&c.result, depth);
        self.bound.truncate(outer);
    }

    fn binding_issue(&mut self, id: u64, receiver: &IdedExpr, name: &str) {
        let span = self
            .spans
            .as_ref()
            .and_then(|s| s.call(id, name))
            .map(|(full, _)| full);
        // This diagnostic describes the receiver spelling; read() separately
        // resolves lexical scope before marking any namespace untracked.
        let issue = format!("unsupported binding macro '{name}'");
        if let Some(ns) = ident(receiver).filter(|ns| self.namespace(ns)) {
            self.issue(
                "open",
                "namespace_comprehension",
                format!("{issue} over namespace '{ns}'"),
                span,
            );
        } else {
            self.issue("unsupported", "binding_macro", issue, span);
        }
    }

    fn visit_all(&mut self, nodes: &'a [IdedExpr], depth: usize) {
        for node in nodes {
            self.visit(node, depth);
        }
    }
}

fn is_access(call: &CallExpr) -> bool {
    matches!(
        call.func_name.as_str(),
        op::INDEX | op::OPT_INDEX | op::OPT_SELECT
    )
}

fn ident(node: &IdedExpr) -> Option<&str> {
    match &node.expr {
        Expr::Ident(name) => Some(name),
        _ => None,
    }
}

fn as_call(node: &IdedExpr) -> Option<&CallExpr> {
    match &node.expr {
        Expr::Call(c) => Some(c),
        _ => None,
    }
}

fn is_binding(c: &ComprehensionExpr) -> bool {
    c.iter_var == "#unused"
        && c.iter_var2.is_none()
        && matches!(&c.iter_range.expr, Expr::List(list) if list.elements.is_empty())
        && ident(&c.loop_step) == Some(c.accu_var.as_str())
}

// All nodes built by the macro helper share the opening parenthesis's byte
// offset. Only the two spellings of exists_one have indistinguishable ASTs.
fn collection_call(
    source: &SourceInfo,
    node: &IdedExpr,
    c: &ComprehensionExpr,
) -> Option<(&'static str, usize)> {
    if c.accu_var != "@result" || source.offset_for(c.loop_step.id) != source.offset_for(node.id) {
        return None;
    }
    let step = as_call(&c.loop_step)?;
    let two = c.iter_var2.is_some();
    let arity = 2 + usize::from(two);
    match (&c.accu_init.expr, step.func_name.as_str()) {
        (Expr::Literal(LiteralValue::Boolean(_)), op::LOGICAL_AND) => {
            return Some((op::ALL, arity))
        }
        (Expr::Literal(LiteralValue::Boolean(_)), op::LOGICAL_OR) => {
            return Some((op::EXISTS, arity))
        }
        (Expr::Literal(LiteralValue::Int(_)), op::CONDITIONAL)
            if as_call(&c.result)?.func_name == op::EQUALS =>
        {
            let (open, _) = source.offset_for(node.id)?;
            let before = source.source.get(..open as usize)?;
            let prefix = before.trim_end();
            // A trailing line comment can end in either alias. Do not mistake
            // that text for a name, or try to lex the intervening trivia.
            if before[prefix.len()..].contains('\n') && prefix.rsplit('\n').next()?.contains("//") {
                return None;
            }
            let name = [op::EXISTS_ONE, "existsOne"]
                .into_iter()
                .find(|name| prefix.ends_with(*name))?;
            return Some((name, arity));
        }
        _ => {}
    }
    let (predicate, append) = match (step.func_name.as_str(), step.args.as_slice()) {
        (op::CONDITIONAL, [test, then, _]) => (Some(test), as_call(then)?),
        _ => (None, step),
    };
    let arity = arity + usize::from(predicate.is_some());
    match (
        &c.accu_init.expr,
        append.func_name.as_str(),
        append.args.as_slice(),
    ) {
        (Expr::List(_), op::ADD, [_, item]) => {
            if two {
                return Some(("transformList", arity));
            }
            // filter appends the original iterator declaration, whereas even
            // map(x, predicate, x) appends an expression *after* the predicate.
            if let Some(test) = predicate {
                let Expr::List(list) = &item.expr else {
                    return None;
                };
                let [value] = list.elements.as_slice() else {
                    return None;
                };
                if source.offset_for(value.id)?.0 < source.offset_for(test.id)?.0 {
                    return (ident(value) == Some(c.iter_var.as_str())).then_some((op::FILTER, 2));
                }
            }
            Some((op::MAP, arity))
        }
        (Expr::Map(_), "cel.@mapInsert", [_, _, _]) if two => Some(("transformMap", arity)),
        (Expr::Map(_), "cel.@mapInsert", [_, _]) if two => Some(("transformMapEntry", arity)),
        _ => None,
    }
}

// opt[Flat]Map tests the receiver and binds its value in the true branch.
// Non-ident receivers are additionally bound once to @target. Only the
// original receiver and the inner binding's result are authored expressions.
fn optional_map(node: &IdedExpr) -> Option<(&'static str, &IdedExpr, &ComprehensionExpr)> {
    let (conditional, target) = match &node.expr {
        Expr::Comprehension(c) if c.accu_var == "@target" && is_binding(c) => {
            (as_call(&c.result)?, Some(&c.accu_init))
        }
        Expr::Call(c) => (c, None),
        _ => return None,
    };
    if conditional.func_name != op::CONDITIONAL {
        return None;
    }
    let [test, some, none] = conditional.args.as_slice() else {
        return None;
    };
    // The macro emits dotted global functions; optional.none() in the source
    // would instead be a receiver call named `none`.
    let check = as_call(test)?;
    if check.func_name != "hasValue" || as_call(none)?.func_name != "optional.none" {
        return None;
    }
    let receiver = check.target.as_deref()?;
    let (name, mapped) = match &some.expr {
        Expr::Call(c) if c.func_name == "optional.of" => ("optMap", c.args.first()?),
        _ => ("optFlatMap", some),
    };
    let Expr::Comprehension(binding) = &mapped.expr else {
        return None;
    };
    let value = as_call(&binding.accu_init)?;
    if !is_binding(binding)
        || value.func_name != "value"
        || ident(value.target.as_deref()?)? != ident(receiver)?
    {
        return None;
    }
    Some((name, target.unwrap_or(receiver), binding))
}
