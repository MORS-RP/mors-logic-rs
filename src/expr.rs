//! Iterative precedence parser. Delimiters, pending operators and syntax nodes
//! live on the heap: valid but unreachable deep branches still get validated.
use super::{Check, Compiler, Kind, Value, pattern, whitespace};

pub(crate) const ROOTS: &[&str] = &[
    "opt", "turn", "chat", "global", "char", "user", "card", "persona", "gen", "model", "history",
    "time", "group", "source",
];
pub(crate) const RESERVED: &[&str] = &["and", "or", "not", "in", "true", "false", "null"];

pub(crate) fn name(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic())
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

pub(crate) struct Node {
    pub at: usize,
    pub form: Form,
}
pub(crate) type Id = usize;

pub(crate) enum Form {
    Literal(Value),
    Root(String),
    Member(Id, String),
    Index(Id, Id),
    Group(Id),
    List(Vec<Id>),
    Call(String, Vec<Id>, Option<pattern::Pattern>),
    Unary(Op, Id),
    Binary(Op, Id, Id),
    Branch(Id, Id, Id),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Op {
    Or,
    And,
    Not,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    In,
    NotIn,
    Concat,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Neg,
}
use Op::*;

impl Op {
    fn precedence(self) -> u8 {
        match self {
            Or => 1,
            And => 2,
            Not => 3,
            Eq | Ne | Lt | Le | Gt | Ge | In | NotIn => 4,
            Concat => 5,
            Add | Sub => 6,
            Mul | Div | Rem => 7,
            Neg => 8,
        }
    }
}

pub(crate) fn arity(s: &str) -> Option<std::ops::RangeInclusive<usize>> {
    Some(match s {
        "len" | "has" | "lower" | "upper" | "trim" | "number" | "text" | "abs" | "keys"
        | "roll" | "choice_text" => 1..=1,
        "default" | "contains" | "starts_with" | "ends_with" | "matches" | "split" | "join"
        | "push" | "remove" | "weighted" | "randint" | "pick" | "choice_label" => 2..=2,
        "replace" => 3..=3,
        "round" => 1..=2,
        "get" | "slice" => 2..=3,
        "min" | "max" => 1..=usize::MAX,
        "random" => 0..=usize::MAX,
        _ => return None,
    })
}

#[derive(Clone, Copy)]
struct Token<'a> {
    at: usize,
    s: &'a str,
}

fn tokens(mut input: &str, base: usize) -> Vec<Token<'_>> {
    let end = base + input.len();
    let mut ts = vec![];
    while !input.is_empty() {
        let c = input.chars().next().unwrap();
        let at = end - input.len();
        let mut len = c.len_utf8();
        if c.is_ascii_alphabetic() {
            len = input
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                .count();
        } else if c.is_ascii_digit() {
            len = input.bytes().take_while(u8::is_ascii_digit).count();
            if input[len..].starts_with('.')
                && input
                    .as_bytes()
                    .get(len + 1)
                    .is_some_and(u8::is_ascii_digit)
            {
                len += 1;
                len += input[len..].bytes().take_while(u8::is_ascii_digit).count();
            }
        } else if matches!(c, '\'' | '"') {
            let mut escaped = false;
            for x in input[1..].chars() {
                len += x.len_utf8();
                if escaped {
                    escaped = false
                } else if x == '\\' {
                    escaped = true
                } else if x == c {
                    break;
                }
            }
        } else if matches!(c, '=' | '!' | '<' | '>') && input[1..].starts_with('=') {
            len = 2
        }
        if !whitespace(c) {
            ts.push(Token {
                at,
                s: &input[..len],
            })
        }
        input = &input[len..];
    }
    ts.push(Token { at: end, s: "" });
    ts
}

fn decode(t: Token) -> Result<Value, usize> {
    let mut out = String::new();
    let quote = t.s.as_bytes()[0] as char;
    let mut it = t.s.char_indices().skip(1);
    while let Some((i, c)) = it.next() {
        if c == quote {
            return Ok(Value::Str(out.into()));
        }
        if c != '\\' {
            out.push(c);
            continue;
        }
        let at = t.at + i;
        out.push(match it.next().ok_or(at)?.1 {
            x @ ('\\' | '\'' | '"') => x,
            'n' => '\n',
            't' => '\t',
            'u' => {
                if it.next().ok_or(at)?.1 != '{' {
                    return Err(at);
                }
                let mut n = 0;
                let mut len = 0;
                loop {
                    let c = it.next().ok_or(at)?.1;
                    if c == '}' && len > 0 {
                        break;
                    }
                    len += 1;
                    if len > 6 {
                        return Err(at);
                    }
                    n = n * 16 + c.to_digit(16).ok_or(at)?;
                }
                char::from_u32(n).ok_or(at)?
            }
            _ => return Err(at),
        });
    }
    Err(t.at + t.s.len())
}

enum Pending {
    Unary(Op),
    Binary(Op, Id),
    Question(Id),
    Else(Id, Id),
}

enum Delimiter<'a> {
    Root,
    Group,
    Index(Id),
    List,
    Call(&'a str),
}
struct Frame<'a> {
    at: usize,
    delim: Delimiter<'a>,
    pending: Vec<(usize, Pending)>,
    args: Vec<Id>,
    starts: Vec<usize>,
}
impl<'a> Frame<'a> {
    fn new(at: usize, delim: Delimiter<'a>) -> Self {
        Self {
            at,
            delim,
            pending: vec![],
            args: vec![],
            starts: vec![],
        }
    }
    fn sequence(&self) -> bool {
        matches!(self.delim, Delimiter::Call(_) | Delimiter::List)
    }
    fn close(&self) -> &'static str {
        match self.delim {
            Delimiter::Root => "",
            Delimiter::Index(_) | Delimiter::List => "]",
            _ => ")",
        }
    }
    fn reduce(&mut self, c: &mut Compiler, mut rhs: Id, min: u8, at: usize) -> Result<Id, usize> {
        while let Some((_, top)) = self.pending.last() {
            match top {
                Pending::Question(_) => break,
                Pending::Else(..) if min > 0 => break,
                Pending::Unary(op) | Pending::Binary(op, _) if op.precedence() < min => break,
                Pending::Binary(op, _) if min == 4 && op.precedence() == 4 => return Err(at),
                _ => {}
            }
            let (pos, op) = self.pending.pop().unwrap();
            rhs = c.node(
                pos,
                match op {
                    Pending::Unary(o) => Form::Unary(o, rhs),
                    Pending::Binary(o, lhs) => Form::Binary(o, lhs, rhs),
                    Pending::Else(test, yes) => Form::Branch(test, yes, rhs),
                    Pending::Question(_) => unreachable!(),
                },
            );
        }
        Ok(rhs)
    }
}

impl Compiler {
    fn node(&mut self, at: usize, form: Form) -> Id {
        let id = self.nodes.len();
        self.nodes.push(Node { at, form });
        id
    }
    pub fn expression(&mut self, s: &str, base: usize, check: &Check) -> Id {
        match self.parse_expr(s.trim_end_matches(whitespace), base, check) {
            Ok(id) => id,
            Err(at) => {
                self.errors.push(at);
                self.node(at, Form::Literal(Value::Null))
            }
        }
    }

    fn call(
        &mut self,
        check: &Check,
        at: usize,
        func: &str,
        args: Vec<Id>,
        starts: &[usize],
    ) -> Id {
        let mut regex = None;
        if arity(func).map_or_else(
            || check.functions.get(func).is_some_and(|&n| n != args.len()),
            |range| !range.contains(&args.len()),
        ) {
            self.errors.push(at);
        } else if matches!(func, "choice_label" | "choice_text") {
            match &self.nodes[args[0]].form {
                Form::Literal(Value::Str(s))
                    if check
                        .choice_options
                        .as_ref()
                        .is_none_or(|a| a.iter().any(|k| k == s.as_ref())) => {}
                _ => self.errors.push(starts[0]),
            }
        } else if func == "matches"
            && let Form::Literal(Value::Str(s)) = &self.nodes[args[1]].form
        {
            regex = pattern::compile(s);
            if regex.is_none() {
                self.errors.push(starts[1])
            }
        }
        self.node(at, Form::Call(func.into(), args, regex))
    }

    fn parse_expr(&mut self, s: &str, base: usize, check: &Check) -> Result<Id, usize> {
        let ts = tokens(s, base);
        let mut stack = vec![];
        let mut f = Frame::new(base, Delimiter::Root);
        let mut value = None;
        let mut i = 0;
        loop {
            let t = ts[i];
            let Token { at, s } = t;
            i += 1;
            let empty = value.is_none()
                && f.sequence()
                && f.args.is_empty()
                && f.pending.is_empty()
                && s == f.close();
            if value.is_none() && !empty {
                if f.pending.is_empty() {
                    f.starts.push(at)
                }
                let form = match s {
                    "not" | "-" => {
                        // "not" takes a comparison, so it cannot start the
                        // right operand of a tighter operator.
                        if s == "not"
                            && matches!(f.pending.last(),
                            Some((_,Pending::Unary(op)|Pending::Binary(op,_))) if op.precedence()>Not.precedence())
                        {
                            return Err(at);
                        }
                        f.pending
                            .push((at, Pending::Unary(if s == "not" { Not } else { Neg })));
                        continue;
                    }
                    "(" | "[" => {
                        stack.push(f);
                        f = Frame::new(
                            at,
                            if s == "(" {
                                Delimiter::Group
                            } else {
                                Delimiter::List
                            },
                        );
                        continue;
                    }
                    "true" | "false" => Form::Literal(Value::Bool(s == "true")),
                    "null" => Form::Literal(Value::Null),
                    _ if s.starts_with(['\'', '"']) => Form::Literal(decode(t)?),
                    _ if s.starts_with(|x: char| x.is_ascii_digit()) => {
                        let n = s.parse::<f64>().map_err(|_| at)?;
                        if !n.is_finite() {
                            return Err(at);
                        }
                        Form::Literal(Value::Num(n))
                    }
                    _ if name(s) && !RESERVED.contains(&s) => {
                        if ts[i].s == "(" {
                            // The callee precedes argument syntax errors. Diagnose it
                            // now, even when recovery never reaches a closing paren.
                            if (arity(s).is_none() && !check.functions.contains_key(s))
                                || (!check
                                    .policy
                                    .as_ref()
                                    .map_or(check.kind == Kind::Template, |p| p.random)
                                    && matches!(
                                        s,
                                        "roll" | "random" | "pick" | "randint" | "weighted"
                                    ))
                            {
                                self.errors.push(at);
                            }
                            i += 1;
                            stack.push(f);
                            f = Frame::new(at, Delimiter::Call(s));
                            continue;
                        }
                        let local = (!self.locals.is_empty() && s == "loop")
                            || self.locals.iter().any(|l| l == s);
                        if !local && !check.allows(s) {
                            self.errors.push(at);
                        } else if check.kind == Kind::OptionWhen && s == "opt" && ts[i].s != "." {
                            self.errors.push(ts[i].at);
                        }
                        Form::Root(s.into())
                    }
                    _ => return Err(at),
                };
                value = Some(self.node(at, form));
                continue;
            }
            if matches!(s, "" | ")" | "]" | ",") {
                if !empty {
                    let id = f.reduce(self, value.take().ok_or(at)?, 0, at)?;
                    if !f.pending.is_empty() {
                        return Err(at);
                    }
                    f.args.push(id);
                }
                if s == "," && f.sequence() {
                    continue;
                }
                if s != f.close() {
                    return Err(at);
                }
                let id = match f.delim {
                    Delimiter::Root => return Ok(f.args[0]),
                    Delimiter::Group => self.node(f.at, Form::Group(f.args[0])),
                    Delimiter::Index(obj) => self.node(f.at, Form::Index(obj, f.args[0])),
                    Delimiter::List => self.node(f.at, Form::List(f.args)),
                    Delimiter::Call(func) => self.call(check, f.at, func, f.args, &f.starts),
                };
                f = stack.pop().unwrap();
                value = Some(id);
                continue;
            }
            let lhs = value.take().ok_or(at)?;
            match s {
                "." | "[" => {
                    if matches!(self.nodes[lhs].form, Form::Literal(_)) {
                        // A terminal decimal point still needs a digit.
                        if s == "."
                            && ts[i].s.is_empty()
                            && matches!(self.nodes[lhs].form, Form::Literal(Value::Num(_)))
                            && ts[i - 2].at + ts[i - 2].s.len() == at
                        {
                            return Err(ts[i].at);
                        }
                        return Err(at);
                    }
                    if s == "." {
                        let key = ts[i];
                        i += 1;
                        if !name(key.s) {
                            return Err(key.at);
                        }
                        value = Some(self.node(at, Form::Member(lhs, key.s.into())));
                    } else {
                        stack.push(f);
                        f = Frame::new(at, Delimiter::Index(lhs))
                    }
                }
                "?" => {
                    let test = f.reduce(self, lhs, 1, at)?;
                    f.pending.push((at, Pending::Question(test)));
                }
                ":" => {
                    let yes = f.reduce(self, lhs, 0, at)?;
                    let Some((pos, Pending::Question(test))) = f.pending.pop() else {
                        return Err(at);
                    };
                    f.pending.push((pos, Pending::Else(test, yes)));
                }
                _ => {
                    let op = match s {
                        "or" => Or,
                        "and" => And,
                        "==" => Eq,
                        "!=" => Ne,
                        "<" => Lt,
                        "<=" => Le,
                        ">" => Gt,
                        ">=" => Ge,
                        "in" => In,
                        "not" => {
                            if ts[i].s != "in" {
                                return Err(ts[i].at);
                            }
                            i += 1;
                            NotIn
                        }
                        "~" => Concat,
                        "+" => Add,
                        "-" => Sub,
                        "*" => Mul,
                        "/" => Div,
                        "%" => Rem,
                        _ => return Err(at),
                    };
                    let left = f.reduce(self, lhs, op.precedence(), at)?;
                    f.pending.push((at, Pending::Binary(op, left)));
                }
            }
        }
    }
}
