//! Local blacklist language. No provider query syntax is interpreted here.
use crate::{PostTag, SiteId};
use std::collections::{HashMap, HashSet};
use thiserror::Error;

const MAX_ELEMENTS: usize = 256;

#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
#[error("{reason} at column {column}")]
pub struct SyntaxError {
    /// One-based Unicode scalar position within the line.
    pub column: usize,
    pub reason: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Op {
    Tag(String),
    Mask(String),
    Not,
    And,
    Or,
}

/// Postfix form normalizes whitespace, redundant grouping and implicit AND.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Expression(Vec<Op>);

impl Expression {
    pub fn parse(line: &str) -> Result<Option<Self>, SyntaxError> {
        if line.len() > 4096 {
            return Err(SyntaxError {
                column: 1,
                reason: "line exceeds 4096 bytes",
            });
        }
        if line.contains(['\n', '\r']) {
            return Err(SyntaxError {
                column: 1,
                reason: "expected a single line",
            });
        }
        let mut parser = Parser {
            line,
            rest: line,
            elements: 0,
            ops: Vec::new(),
        };
        parser.space();
        if parser.end() {
            return Ok(None);
        }
        parser.group(0)?;
        Ok(Some(Self(parser.ops)))
    }
    pub fn matches(&self, tags: &[PostTag]) -> bool {
        self.evaluate(
            |name| tags.iter().any(|tag| tag.as_str() == name),
            |mask| tags.iter().any(|tag| glob(mask, tag.as_str())),
        )
    }

    fn evaluate<'a>(
        &'a self,
        exact: impl Fn(&str) -> bool,
        mut masked: impl FnMut(&'a str) -> bool,
    ) -> bool {
        let mut stack = [false; MAX_ELEMENTS];
        let mut len = 0;
        for op in &self.0 {
            match op {
                Op::Not => stack[len - 1] = !stack[len - 1],
                Op::And | Op::Or => {
                    len -= 1;
                    if *op == Op::And {
                        stack[len - 1] &= stack[len]
                    } else {
                        stack[len - 1] |= stack[len]
                    }
                }
                Op::Tag(name) => {
                    stack[len] = exact(name);
                    len += 1;
                }
                Op::Mask(mask) => {
                    stack[len] = masked(mask);
                    len += 1;
                }
            }
        }
        stack[0]
    }
}

// Match whole tag names. Only the most recent star needs a retry position.
fn glob(pattern: &str, text: &str) -> bool {
    let (p, t) = (pattern.as_bytes(), text.as_bytes());
    let (mut i, mut j) = (0, 0);
    let mut star = None;
    while j < t.len() {
        if p.get(i) == Some(&b'*') {
            i += 1;
            star = Some((i, j))
        } else if p.get(i) == Some(&t[j]) {
            i += 1;
            j += 1
        } else if let Some((resume, offset)) = star {
            i = resume;
            j = offset + 1;
            star = Some((i, j))
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == b'*')
}

struct Parser<'a> {
    line: &'a str,
    rest: &'a str,
    elements: usize,
    ops: Vec<Op>,
}
impl Parser<'_> {
    fn error(&self, reason: &'static str) -> SyntaxError {
        SyntaxError {
            column: self.line[..self.line.len() - self.rest.len()]
                .chars()
                .count()
                + 1,
            reason,
        }
    }
    fn space(&mut self) -> bool {
        let old = self.rest;
        self.rest = self.rest.trim_start();
        old != self.rest
    }
    fn end(&self) -> bool {
        self.rest.is_empty() || self.rest.starts_with('#')
    }
    fn take(&mut self, token: &str) -> bool {
        if let Some(after) = self.rest.strip_prefix(token) {
            self.rest = after;
            true
        } else {
            false
        }
    }
    fn count(&mut self) -> Result<(), SyntaxError> {
        self.elements += 1;
        if self.elements > MAX_ELEMENTS {
            Err(self.error("too many elements"))
        } else {
            Ok(())
        }
    }
    fn operator(&self) -> Option<Op> {
        for (word, op) in [("AND", Op::And), ("OR", Op::Or)] {
            if let Some(after) = self.rest.strip_prefix(word)
                && (after.is_empty()
                    || after.starts_with(char::is_whitespace)
                    || after.starts_with(['(', ')', '#']))
            {
                return Some(op);
            }
        }
        None
    }
    fn group(&mut self, depth: usize) -> Result<(), SyntaxError> {
        if depth > 32 {
            return Err(self.error("nesting exceeds 32 groups"));
        }
        self.operand(depth)?;
        loop {
            let separated = self.space();
            if self.end() {
                return if depth == 0 {
                    Ok(())
                } else {
                    Err(self.error("missing closing parenthesis"))
                };
            }
            if self.rest.starts_with(')') {
                if depth == 0 {
                    return Err(self.error("unexpected closing parenthesis"));
                }
                self.take(")");
                return Ok(());
            }
            if !separated {
                return Err(self.error("expected a separator"));
            }
            self.count()?;
            let op = if let Some(op) = self.operator() {
                self.take(if op == Op::And { "AND" } else { "OR" });
                self.space();
                op
            } else {
                Op::And
            };
            self.operand(depth)?;
            self.ops.push(op);
        }
    }
    fn operand(&mut self, depth: usize) -> Result<(), SyntaxError> {
        let negative = self.take("-");
        if negative {
            self.count()?;
            self.space();
        }
        if self.end() || self.rest.starts_with([')', '-']) || self.operator().is_some() {
            return Err(self.error("expected a tag or group"));
        }
        if self.take("(") {
            self.space();
            self.group(depth + 1)?;
        } else if self.take("\"") {
            self.count()?;
            let mut name = String::new();
            loop {
                let Some((part, tail)) = self.rest.split_once('"') else {
                    return Err(self.error("missing closing quote"));
                };
                name.push_str(part);
                self.rest = tail;
                if !self.take("\"") {
                    break;
                }
                name.push('"');
            }
            if name.is_empty() || name.contains(char::is_whitespace) {
                return Err(self.error("invalid tag"));
            }
            self.ops.push(Op::Tag(name));
        } else {
            self.count()?;
            // Parentheses after the first character are part of a balanced tag.
            let mut nested = 0;
            let mut bytes = 0;
            for c in self.rest.chars() {
                match c {
                    '#' | '"' => break,
                    '(' => nested += 1,
                    ')' if nested == 0 => break,
                    ')' => nested -= 1,
                    c if c.is_whitespace() => break,
                    _ => (),
                }
                bytes += c.len_utf8();
            }
            if nested != 0 {
                return Err(self.error("unbalanced tag parentheses"));
            }
            let (name, after) = self.rest.split_at(bytes);
            self.rest = after;
            self.ops.push(if name.contains('*') {
                Op::Mask(name.into())
            } else {
                Op::Tag(name.into())
            });
        }
        if negative {
            self.ops.push(Op::Not)
        }
        Ok(())
    }
}

/// Stable across reordering and scoped text edits. Unique across a document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RuleId(pub u64);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    Global,
    Site(SiteId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub id: RuleId,
    pub scope: Scope,
    pub enabled: bool,
    /// Site exclusions on global rules.
    pub except: HashSet<SiteId>,
    pub expression: Expression,
}

pub const MAX_RULES: usize = 10_000;

/// Return (first, duplicate) IDs. Keep both switches independent.
pub fn duplicates(rules: &[Rule]) -> Vec<(RuleId, RuleId)> {
    let mut first = HashMap::new();
    let mut pairs = Vec::new();
    for r in rules {
        let id = first.entry((&r.scope, &r.expression)).or_insert(r.id);
        if *id != r.id {
            pairs.push((*id, r.id))
        }
    }
    pairs
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActiveRules {
    site: SiteId,
    rules: Vec<(RuleId, Expression)>,
}

impl ActiveRules {
    /// Compile one site's view of a validated document in document order.
    pub fn new(site: SiteId, globals: bool, rules: &[Rule]) -> Self {
        let rules = rules
            .iter()
            .filter(|r| {
                r.enabled
                    && match &r.scope {
                        Scope::Global => globals && !r.except.contains(&site),
                        Scope::Site(key) => key == &site,
                    }
            })
            .map(|r| (r.id, r.expression.clone()))
            .collect();
        Self { site, rules }
    }
    pub fn site(&self) -> &SiteId {
        &self.site
    }
    pub fn matches(&self, tags: &[PostTag]) -> Vec<RuleId> {
        if self.rules.len() <= 1 {
            return self
                .rules
                .iter()
                .filter_map(|(id, expr)| expr.matches(tags).then_some(*id))
                .collect();
        }
        let names: HashSet<_> = tags.iter().map(PostTag::as_str).collect();
        let mut masks = HashMap::new();
        self.rules
            .iter()
            .filter_map(|(id, expr)| {
                expr.evaluate(
                    |name| names.contains(name),
                    |mask| {
                        *masks
                            .entry(mask)
                            .or_insert_with(|| names.iter().any(|name| glob(mask, name)))
                    },
                )
                .then_some(*id)
            })
            .collect()
    }
}
