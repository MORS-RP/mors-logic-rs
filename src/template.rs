//! Keep byte positions in the original source through both whitespace passes.
//! Blocks compile to jumps, so even skipped blocks are checked for load errors.
use super::{
    Check, Compiler, Kind,
    expr::{Id, RESERVED, ROOTS, name},
    whitespace,
};

pub(crate) struct Instruction {
    pub at: usize,
    pub depth: usize,
    pub op: Tag,
}
pub(crate) enum Tag {
    Text(String),
    Emit(Id),
    Test(Id, usize),
    Jump(usize),
    Each(String, Id, usize),
    Next(usize),
    Assign(String, Id),
    Begin,
    End(String),
}
use Tag::*;

struct Token<'a> {
    at: usize,
    end: usize,
    head: &'a str,
    base: usize,
    left: bool,
    right: bool,
    raw: Option<&'a str>,
}

// Targets have no quoting syntax. Even a stray quote is part of the one
// invalid target and must not hide this tag's closing braces or the next tag.
fn target_end(args: &str) -> usize {
    args.char_indices()
        .find(|&(i, c)| whitespace(c) || c == '=' || args[i..].starts_with("}}"))
        .map_or(args.len(), |(i, _)| i)
}

fn tag(text: &str, at: usize) -> Option<Token<'_>> {
    let left = text[at + 2..].starts_with('~');
    let body = &text[at + 2 + usize::from(left)..];
    let start = body.trim_start_matches(whitespace);
    let base = text.len() - start.len();
    let close = if start.starts_with("//") {
        start.find("}}")?
    } else {
        let scan_from = head_rest(start, "#set").map_or(0, |rest| {
            let args = rest.trim_start_matches(whitespace);
            start.len() - args.len() + target_end(args)
        });
        let mut quote = None;
        let mut chars = start[scan_from..].char_indices();
        loop {
            let (i, c) = chars.next()?;
            let i = scan_from + i;
            if let Some(q) = quote {
                if c == '\\' {
                    chars.next();
                } else if c == q {
                    quote = None
                }
            } else if c == '\'' || c == '"' {
                quote = Some(c)
            } else if c == '}' && start[i..].starts_with("}}") {
                break i;
            }
        }
    };
    let body = &start[..close];
    let right = body.ends_with('~');
    let head = body
        .strip_suffix('~')
        .unwrap_or(body)
        .trim_end_matches(whitespace);
    Some(Token {
        at,
        left,
        right,
        head,
        base,
        end: base + close + 2,
        raw: None,
    })
}

fn raw_end(text: &str, from: usize) -> Option<(usize, usize, bool)> {
    for (i, _) in text[from..].match_indices("{{") {
        let at = from + i;
        let s = &text[at + 2..];
        let s = s
            .strip_prefix('~')
            .unwrap_or(s)
            .trim_start_matches(whitespace);
        if let Some(rest) = s.strip_prefix("/raw") {
            let rest = rest.trim_start_matches(whitespace);
            if rest.starts_with("}}") || rest.starts_with("~}}") {
                let right = rest.starts_with('~');
                return Some((at, text.len() - rest.len() + 2 + usize::from(right), right));
            }
        }
    }
    None
}

// Treat each tag as an indivisible token, even if its expression spans lines.
fn standalone(tags: &[Token], gaps: &mut [&str]) {
    let mut i = 0;
    while i < tags.len() {
        let mut j = i + 1;
        while j < tags.len() && !gaps[j].contains(['\r', '\n']) {
            j += 1
        }
        let a = gaps[i].rfind(['\r', '\n']).map_or(0, |p| p + 1);
        let b = gaps[j].find(['\r', '\n']).unwrap_or(gaps[j].len());
        if tags[i..j]
            .iter()
            .all(|t| t.raw.is_none() && t.head.starts_with(['#', '/']))
            && gaps[i][a..].chars().all(whitespace)
            && gaps[j][..b].chars().all(whitespace)
            && gaps[i + 1..j].iter().all(|s| s.chars().all(whitespace))
        {
            gaps[i] = &gaps[i][..a];
            gaps[i + 1..j].fill("");
            let tail = &gaps[j][b..];
            gaps[j] = tail
                .strip_prefix("\r\n")
                .or_else(|| tail.strip_prefix(['\r', '\n']))
                .unwrap_or(tail);
        }
        i = j;
    }
    for (i, t) in tags.iter().enumerate() {
        if t.left {
            gaps[i] = gaps[i].trim_end_matches(whitespace)
        }
        if t.right {
            gaps[i + 1] = gaps[i + 1].trim_start_matches(whitespace)
        }
    }
}

enum Block {
    If {
        test: Option<usize>,
        exits: Vec<usize>,
    },
    Each(usize),
    Set(String, usize),
}

fn valid_target(s: &str, check: &Check) -> bool {
    let mut parts = s.split('.');
    let Some(root) = parts.next() else {
        return false;
    };
    let Some(var) = parts.next() else {
        return false;
    };
    let allowed = match &check.policy {
        Some(p) => p
            .write
            .get(root)
            .is_some_and(|w| !w.strict || w.types.contains_key(var)),
        None => matches!(root, "chat" | "turn"),
    };
    allowed
        && name(var)
        && var.len() <= 64
        && !(root == "chat"
            && check
                .chat_vars
                .as_ref()
                .is_some_and(|vars| !vars.iter().any(|v| v == var)))
        && parts.all(|k| {
            (1..=64).contains(&k.len()) && k.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        })
}

fn head_rest<'a>(head: &'a str, op: &str) -> Option<&'a str> {
    head.strip_prefix(op)
        .filter(|s| !s.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
}

impl Compiler {
    fn emit(&mut self, at: usize, depth: usize, op: Tag) -> usize {
        let pc = self.instructions.len();
        self.instructions.push(Instruction { at, depth, op });
        pc
    }
    fn patch(&mut self, pc: usize) {
        let end = self.instructions.len();
        match &mut self.instructions[pc].op {
            Jump(to) | Test(_, to) | Each(_, _, to) => *to = end,
            _ => unreachable!(),
        }
    }

    pub fn template(&mut self, text: &str, check: &Check) {
        let transform = check.kind == Kind::Transform;
        let mut tags = vec![];
        let mut gaps = vec![];
        let mut start = 0;
        while let Some(p) = text[start..].find("{{") {
            let at = start + p;
            let Some(mut t) = tag(text, at) else {
                self.errors.push(at);
                break;
            };
            if !transform && t.head == "#raw" {
                let Some((close, end, right)) = raw_end(text, t.end) else {
                    self.errors.push(at);
                    break;
                };
                t.raw = Some(&text[t.end..close]);
                t.end = end;
                t.right = right;
            }
            gaps.push(&text[start..at]);
            start = t.end;
            tags.push(t);
        }
        gaps.push(&text[start..]);
        // Transform replacements keep the surrounding text verbatim. Tildes
        // are accepted by the scanner but have no effect in this context.
        if !transform {
            standalone(&tags, &mut gaps);
        }
        let mut stack: Vec<(usize, Block)> = vec![];
        for (i, gap) in gaps.into_iter().enumerate() {
            let depth = stack.len();
            if !gap.is_empty() {
                // Both ends may have been trimmed. The surviving nonempty
                // slice still points into the original UTF-8 source.
                let at = gap.as_ptr() as usize - text.as_ptr() as usize;
                self.emit(at, depth, Text(gap.into()));
            }
            let Some(t) = tags.get(i) else { break };
            let Token { at, head, base, .. } = *t;
            if let Some(raw) = t.raw {
                self.emit(at, depth, Text(raw.into()));
                continue;
            }
            if head.starts_with("//") {
                continue;
            }
            if transform && head.starts_with(['#', '/']) {
                self.errors.push(at);
                continue;
            }
            if let Some(rest) = head_rest(head, "#if") {
                let id = self.expression(rest, base + 3, check);
                let pc = self.emit(at, depth + 1, Test(id, 0));
                stack.push((
                    at,
                    Block::If {
                        test: Some(pc),
                        exits: vec![],
                    },
                ));
            } else if head == "#else" || head_rest(head, "#elif").is_some() {
                let cond = head
                    .strip_prefix("#elif")
                    .map(|s| self.expression(s, base + 5, check));
                if let Some((_, Block::If { test, exits })) = stack.last_mut()
                    && let Some(prev) = test.take()
                {
                    exits.push(self.emit(at, depth, Jump(0)));
                    self.patch(prev);
                    *test = cond.map(|id| self.emit(at, depth, Test(id, 0)));
                } else {
                    self.errors.push(at)
                }
            } else if head == "/if" && matches!(stack.last(), Some((_, Block::If { .. }))) {
                if let Some((_, Block::If { test, exits })) = stack.pop() {
                    for pc in exits.into_iter().chain(test) {
                        self.patch(pc)
                    }
                }
            } else if let Some(rest) = head_rest(head, "#each") {
                let args = rest.trim_start_matches(whitespace);
                let end = args
                    .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .unwrap_or(args.len());
                let (var, tail) = args.split_at(end);
                let list =
                    head_rest(tail.trim_start_matches(whitespace), "in").filter(|_| name(var));
                let bind = name(var)
                    && var != "loop"
                    && !check.policy.as_ref().map_or_else(
                        || ROOTS.contains(&var),
                        |p| p.read.iter().any(|r| r == var) || p.write.contains_key(var),
                    )
                    && !RESERVED.contains(&var);
                let id = if let Some(list) = list {
                    if !bind {
                        self.errors.push(base + head.len() - args.len());
                    }
                    self.expression(list, base + head.len() - list.len(), check)
                } else {
                    self.errors.push(base + 5);
                    0
                };
                // Keep the frame, and its valid first name, during recovery.
                self.locals
                    .push(if bind { var.into() } else { String::new() });
                let pc = self.emit(at, depth + 1, Each(var.into(), id, 0));
                stack.push((at, Block::Each(pc)));
            } else if head == "/each" && matches!(stack.last(), Some((_, Block::Each(_)))) {
                if let Some((_, Block::Each(pc))) = stack.pop() {
                    self.locals.pop();
                    self.emit(at, depth, Next(pc + 1));
                    self.patch(pc);
                }
            } else if let Some(rest) = head_rest(head, "#set") {
                let args = rest.trim_start_matches(whitespace);
                let pos = base + head.len() - args.len();
                let end = target_end(args);
                let target = &args[..end];
                let tail = args[end..].trim_start_matches(whitespace);
                if !valid_target(target, check) {
                    self.errors.push(pos)
                }
                if let Some(rhs) = tail.strip_prefix('=')
                    && !rhs.starts_with('=')
                {
                    let id = self.expression(rhs, base + head.len() - rhs.len(), check);
                    self.emit(pos, depth, Assign(target.into(), id));
                } else {
                    if !tail.is_empty() {
                        self.errors.push(base + head.len() - tail.len())
                    }
                    self.emit(at, depth + 1, Begin);
                    stack.push((at, Block::Set(target.into(), pos)));
                }
            } else if head == "/set" && matches!(stack.last(), Some((_, Block::Set(..)))) {
                if let Some((_, Block::Set(target, pos))) = stack.pop() {
                    self.emit(pos, depth, End(target));
                }
            } else if head.is_empty() || head.starts_with(['#', '/']) {
                self.errors.push(at)
            } else {
                let id = self.expression(head, base, check);
                self.emit(at, depth, Emit(id));
            }
        }
        self.errors.extend(stack.into_iter().map(|(at, _)| at));
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn tag_end(text: &str) -> Option<usize> {
    tag(text, 0).map(|t| text[..t.end].encode_utf16().count())
}
