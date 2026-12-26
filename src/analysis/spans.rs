//! The compiler records the creating token, not the extent of a node. Index
//! significant tokens only on request; the compiled AST still determines
//! which reads/calls exist. Keep the upstream experimental lexer local here.
use ::cel::common::ast::SourceInfo;
use ::cel::parser::pratt_parser::{Lexer, Token, TokenKind::*};
use pyo3::prelude::*;

/// A half-open UTF-8 byte range relative to Program.source.
#[pyclass(frozen, get_all, eq, hash, module = "cel")]
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct SourceSpan {
    pub(super) start_byte: usize,
    pub(super) end_byte: usize,
}

#[pymethods]
impl SourceSpan {
    #[new]
    fn new(start_byte: usize, end_byte: usize) -> Self {
        Self {
            start_byte,
            end_byte,
        }
    }
}

impl SourceSpan {
    pub(super) fn literal(info: &SourceInfo, id: u64) -> Option<Self> {
        // The default parser uses inclusive stops. A generated string (e.g.
        // an optional field name) points at a single punctuation token.
        let (start, stop) = info.offset_for(id)?;
        let span = Self::new(start as usize, stop as usize + 1);
        let text = info.source.get(span.start_byte..span.end_byte)?;
        (start < stop && text.ends_with(['"', '\''])).then_some(span)
    }
}

struct Entry {
    token: Token,
    // Start of a postfix chain, or of the current entry for a colon inside braces.
    first: usize,
    // Matching close for an opener.
    last: usize,
}

impl Entry {
    fn ends_primary(&self) -> bool {
        matches!(
            self.token.kind,
            TokIdent
                | TokString
                | TokBytes
                | TokInt
                | TokUint
                | TokFloat
                | TokTrue
                | TokFalse
                | TokNull
                | TokRightParen
                | TokRightBracket
                | TokRightBrace
        )
    }
}

pub(super) struct Spans<'a> {
    info: &'a SourceInfo,
    entries: Vec<Entry>,
}

impl<'a> Spans<'a> {
    pub(super) fn new(info: &'a SourceInfo) -> Option<Self> {
        let mut lexer = Lexer::new(&info.source);
        let mut entries: Vec<Entry> = Vec::new();
        let mut stack = Vec::new();
        loop {
            let token = lexer.lex();
            let i = entries.len();
            let previous = entries.last();
            let first = match token.kind {
                TokEnd => break,
                TokError => return None,
                TokWhitespace | TokComment => continue,
                TokLeftParen | TokLeftBracket | TokLeftBrace => {
                    // Track the next entry at each nesting level so commas in keys
                    // (e.g. function arguments) cannot split the enclosing entry.
                    stack.push((i, i + 1));
                    previous.filter(|e| e.ends_primary()).map_or(i, |e| e.first)
                }
                TokRightParen | TokRightBracket | TokRightBrace => {
                    let (open, _) = stack.pop()?;
                    let open = entries.get_mut(open)?;
                    if !matches!(
                        (open.token.kind, token.kind),
                        (TokLeftParen, TokRightParen)
                            | (TokLeftBracket, TokRightBracket)
                            | (TokLeftBrace, TokRightBrace)
                    ) {
                        return None;
                    }
                    open.last = i;
                    open.first
                }
                TokComma => {
                    if let Some((_, first)) = stack.last_mut() {
                        *first = i + 1;
                    }
                    i
                }
                TokColon => match stack.last() {
                    Some(&(open, first)) if entries[open].token.kind == TokLeftBrace => first,
                    _ => i,
                },
                TokDot => previous.filter(|e| e.ends_primary()).map_or(i, |e| e.first),
                TokQuestion if previous.is_some_and(|e| e.token.kind == TokDot) => {
                    entries[i - 1].first
                }
                TokIdent
                    if previous.is_some_and(|e| {
                        e.token.kind == TokDot || (e.token.kind == TokQuestion && e.first < i - 1)
                    }) =>
                {
                    entries[i - 1].first
                }
                _ => i,
            };
            entries.push(Entry {
                token,
                first,
                last: i,
            });
        }
        stack.is_empty().then_some(Self { info, entries })
    }

    fn anchor(&self, id: u64) -> Option<usize> {
        let (offset, _) = self.info.offset_for(id)?;
        self.entries
            .binary_search_by_key(&(offset as usize), |e| e.token.start)
            .ok()
    }

    fn span(&self, first: usize, last: usize) -> Option<SourceSpan> {
        let start = self.entries.get(first)?.token.start;
        let end = self.entries.get(last)?.token.end;
        self.info.source.get(start..end)?;
        Some(SourceSpan::new(start, end))
    }

    pub(super) fn optional_entry(&self, id: u64) -> Option<SourceSpan> {
        // The entry ID selects the separator colon, even for a conditional key.
        let colon = self.anchor(id)?;
        let first = self.entries[colon].first;
        if self.entries[colon].token.kind != TokColon
            || first + 1 >= colon
            || self.entries[first].token.kind != TokQuestion
        {
            return None;
        }
        self.span(first, colon - 1)
    }

    fn ident_is(&self, i: usize, name: &str) -> bool {
        let token = self.entries[i].token;
        token.kind == TokIdent && self.info.source.get(token.start..token.end) == Some(name)
    }

    fn call_name(&self, id: u64, name: &str) -> Option<usize> {
        let open = self.anchor(id)?;
        let ident = open.checked_sub(1)?;
        (self.entries[open].token.kind == TokLeftParen && self.ident_is(ident, name))
            .then_some(ident)
    }

    pub(super) fn call(&self, id: u64, name: &str) -> Option<(SourceSpan, SourceSpan)> {
        let ident = self.call_name(id, name)?;
        let open = &self.entries[ident + 1];
        Some((self.span(open.first, open.last)?, self.span(ident, ident)?))
    }

    pub(super) fn ident_receiver(&self, id: u64, method: &str, name: &str) -> Option<SourceSpan> {
        let dot = self.call_name(id, method)?.checked_sub(1)?;
        if self.entries[dot].token.kind != TokDot {
            return None;
        }
        let mut first = self.entries[dot].first;
        let mut last = dot.checked_sub(1)?;
        // Strip only matched parentheses enclosing the entire receiver.
        while self.entries[first].token.kind == TokLeftParen && self.entries[first].last == last {
            first += 1;
            last -= 1;
        }
        let expected = match self.entries.get(first..=last)? {
            [_] => name,
            [root, _] if root.token.kind == TokDot => name.strip_prefix('.')?,
            _ => return None,
        };
        if !self.ident_is(last, expected) {
            return None;
        }
        self.span(first, last)
    }

    pub(super) fn expression(&self, id: u64) -> Option<SourceSpan> {
        let i = self.anchor(id)?;
        let e = &self.entries[i];
        match e.token.kind {
            TokIdent | TokLeftBracket | TokLeftBrace => self.span(e.first, e.last),
            TokDot => {
                let field = i + 1 + usize::from(self.entries.get(i + 1)?.token.kind == TokQuestion);
                if self.entries.get(field)?.token.kind != TokIdent {
                    return None;
                }
                self.span(e.first, field)
            }
            TokLeftParen => {
                // The has() macro replaces a field selection, losing its dot ID.
                // Its sole argument is the authored read, not the entire call.
                self.call(id, "has")?;
                self.span(i + 1, e.last.checked_sub(1)?)
            }
            TokIn => {
                let left = self.entries.get(i.checked_sub(1)?)?;
                let right = self.entries.get(i + 1)?;
                // Do not attribute just the final operand of a computed key.
                if left.first > 0
                    && !matches!(
                        self.entries[left.first - 1].token.kind,
                        TokLeftParen
                            | TokLeftBracket
                            | TokLeftBrace
                            | TokComma
                            | TokColon
                            | TokLogicalAnd
                            | TokLogicalOr
                            | TokQuestion
                    )
                {
                    return None;
                }
                self.span(left.first, right.last)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::cel::Program;

    #[test]
    fn compiler_anchors_are_not_expression_extents() {
        let source = r#"("雪" + label).trim // )
            (nested(")"))"#;
        let program = Program::compile(source).unwrap();
        let id = program.expression().id;
        let spans = Spans::new(program.source_info()).unwrap();
        let (call, name) = spans.call(id, "trim").unwrap();
        assert_eq!(&source[call.start_byte..call.end_byte], source);
        assert_eq!(&source[name.start_byte..name.end_byte], "trim");
        assert!(spans.call(id, "nested").is_none());
    }

    #[test]
    fn uncertain_ranges_are_not_guessed() {
        let mut info = SourceInfo::default();
        info.source = "a[1)".into();
        assert!(Spans::new(&info).is_none());
        let program = Program::compile("a + b in items").unwrap();
        let spans = Spans::new(program.source_info()).unwrap();
        assert!(spans.expression(program.expression().id).is_none());
    }
}
