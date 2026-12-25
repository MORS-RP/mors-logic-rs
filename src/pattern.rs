//! Translate the ES2018 /u subset used by matches() before compiling with
//! Rust's automata engine. Check the original atoms, not the rewritten regex:
//! e.g. "(.)*" is broad but "(.{1})*" is not.
use regex::{Regex, RegexBuilder};
use std::{collections::HashSet, sync::LazyLock};

static IDENTIFIER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[$_\p{ID_Start}][$\x{200c}\x{200d}\p{ID_Continue}]*$").unwrap());

const SPACE: &str =
    r"\x09-\x0d\x20\xa0\x{1680}\x{2000}-\x{200a}\x{2028}\x{2029}\x{202f}\x{205f}\x{3000}\x{feff}";

#[derive(Default)]
struct Group {
    atoms: usize,
    unit: bool,
    unbounded: bool,
    product: u32,
    // Empty groups and delimiters don't interrupt adjacency.
    marks: Vec<bool>,
}

impl Group {
    fn atom(unit: bool) -> Self {
        Self {
            unit,
            marks: vec![false],
            product: 1,
            ..Self::default()
        }
    }
    fn add(&mut self, mut child: Self) {
        self.atoms += 1;
        self.unit = self.atoms == 1 && child.unit;
        self.unbounded |= child.unbounded;
        self.product = self.product.max(child.product);
        self.marks.append(&mut child.marks);
    }
}

struct Parser {
    input: Vec<char>,
    i: usize,
    out: String,
    names: HashSet<String>,
}

pub(crate) fn compile(s: &str) -> Option<Regex> {
    if s.encode_utf16().count() > 1000 {
        return None;
    }
    let mut p = Parser {
        input: s.chars().collect(),
        i: 0,
        out: String::new(),
        names: HashSet::new(),
    };
    let mut groups = vec![];
    let mut g = Group::default();
    while let Some(c) = p.next() {
        let mut assertion = false;
        let mut atom = match c {
            '(' => {
                if p.take('?') && !p.take(':') {
                    if !p.take('<') {
                        return None;
                    }
                    let mut name = String::new();
                    while !p.take('>') {
                        let c = p.next()?;
                        name.push(if c == '\\' {
                            if !p.take('u') {
                                return None;
                            }
                            char::from_u32(p.unicode()?)?
                        } else {
                            c
                        });
                    }
                    if !IDENTIFIER.is_match(&name) || !p.names.insert(name) {
                        return None;
                    }
                }
                p.out.push_str("(?:");
                groups.push(g);
                g = Group::default();
                continue;
            }
            ')' => {
                p.out.push(')');
                std::mem::replace(&mut g, groups.pop()?)
            }
            '|' => {
                p.out.push('|');
                g.add(Group::atom(false));
                continue;
            }
            '^' | '$' => {
                p.out.push(c);
                assertion = true;
                Group::atom(false)
            }
            '.' => {
                p.out.push_str(r"[^\n\r\x{2028}\x{2029}]");
                Group::atom(true)
            }
            '[' => Group::atom(p.class()?),
            '\\' => {
                let escape = p.peek()?;
                assertion = matches!(escape, 'b' | 'B');
                let translated = p.escape(false)?;
                p.out.push_str(&translated);
                Group::atom("sSwWdD".contains(escape))
            }
            '*' | '+' | '?' | '{' | '}' | ']' => return None,
            _ => {
                p.out.push_str(&regex::escape(&c.to_string()));
                Group::atom(false)
            }
        };
        if !assertion {
            p.quantifier(&mut atom)?
        }
        g.add(atom);
    }
    if !groups.is_empty()
        || g.marks.iter().filter(|b| **b).count() > 2
        || g.marks.windows(2).any(|p| p == [true, true])
    {
        return None;
    }
    RegexBuilder::new(&p.out)
        .nest_limit(3000)
        .size_limit(64 << 20)
        .build()
        .ok()
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.input.get(self.i).copied()
    }
    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.i += 1;
        Some(c)
    }
    fn take(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn until(&mut self, end: char) -> Option<String> {
        let i = self.i;
        while self.next()? != end {}
        Some(self.input[i..self.i - 1].iter().collect())
    }
    fn count(&mut self) -> Option<u32> {
        let mut n = self.next()?.to_digit(10)?;
        while let Some(d) = self.peek().and_then(|c| c.to_digit(10)) {
            n = n * 10 + d;
            self.i += 1;
            if n > 1000 {
                return None;
            }
        }
        Some(n)
    }
    fn quantifier(&mut self, atom: &mut Group) -> Option<()> {
        let from = self.i;
        let (unbounded, repeats, factor) = if self.take('{') {
            let min = self.count()?;
            let max = if self.take(',') {
                if self.peek() == Some('}') {
                    None
                } else {
                    Some(self.count()?)
                }
            } else {
                Some(min)
            };
            if !self.take('}') || max.is_some_and(|n| n < min) {
                return None;
            }
            (
                max.is_none(),
                max.is_none_or(|n| n > 1),
                max.unwrap_or(min).max(1),
            )
        } else if self.take('+') || self.take('*') {
            (true, true, 1)
        } else if self.take('?') {
            (false, false, 1)
        } else {
            return Some(());
        };
        if repeats && atom.unbounded {
            return None;
        }
        atom.product = atom.product.max(1) * factor;
        if atom.product > 1000 {
            return None;
        }
        if unbounded && atom.unit {
            atom.marks = vec![true]
        }
        atom.unbounded |= unbounded;
        atom.unit = false;
        self.take('?');
        self.out.extend(&self.input[from..self.i]);
        Some(())
    }
    fn hex(&mut self, len: usize) -> Option<u32> {
        let mut n = 0;
        for _ in 0..len {
            n = n * 16 + self.next()?.to_digit(16)?
        }
        Some(n)
    }
    fn unicode(&mut self) -> Option<u32> {
        if self.take('{') {
            let value = self.until('}')?;
            if !value.chars().all(|c| c.is_ascii_hexdigit()) {
                return None;
            }
            return u32::from_str_radix(&value, 16)
                .ok()
                .filter(|v| *v <= 0x10ffff);
        }
        let hi = self.hex(4)?;
        if (0xd800..=0xdbff).contains(&hi) && self.input[self.i..].starts_with(&['\\', 'u']) {
            let save = self.i;
            self.i += 2;
            if let Some(lo @ 0xdc00..=0xdfff) = self.hex(4) {
                return Some(0x10000 + ((hi - 0xd800) << 10) + lo - 0xdc00);
            }
            self.i = save;
        }
        Some(hi)
    }
    fn escape(&mut self, class: bool) -> Option<String> {
        let e = self.next()?;
        let n = match e {
            'b' | 'B' if !class => return Some(format!(r"(?-u:\{e})")),
            's' | 'S' | 'w' | 'W' | 'd' | 'D' => {
                let content = match e.to_ascii_lowercase() {
                    'w' => "A-Za-z0-9_",
                    'd' => "0-9",
                    _ => SPACE,
                };
                let inv = if e.is_ascii_uppercase() { "^" } else { "" };
                return Some(format!("[{inv}{content}]"));
            }
            'p' | 'P' if self.take('{') => {
                let property = self.until('}')?;
                if !property
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '='))
                {
                    return None;
                }
                if let Some((key, _)) = property.split_once('=') {
                    if !matches!(
                        key,
                        "Script" | "Script_Extensions" | "General_Category" | "sc" | "scx" | "gc"
                    ) {
                        return None;
                    }
                } else if !property.starts_with(|c: char| c.is_ascii_uppercase()) {
                    return None;
                }
                return Some(format!(r"\{e}{{{property}}}"));
            }
            'u' => self.unicode()?,
            'x' => self.hex(2)?,
            'c' => {
                let c = self.next()?;
                if !c.is_ascii_alphabetic() {
                    return None;
                }
                c as u32 % 32
            }
            '0' if !self.peek().is_some_and(|c| c.is_ascii_digit()) => 0,
            'b' => 8,
            't' => 9,
            'n' => 10,
            'v' => 11,
            'f' => 12,
            'r' => 13,
            '-' if class => 45,
            _ if r"^$\.*+?()[]{}|/".contains(e) => e as u32,
            _ => return None,
        };
        // Isolated UTF-16 surrogates cannot occur in a Rust string.
        if (0xd800..=0xdfff).contains(&n) {
            return Some(r"[^\s\S]".into());
        }
        Some(format!(r"\x{{{n:x}}}"))
    }
    fn class(&mut self) -> Option<bool> {
        let inv = self.take('^');
        if self.take(']') {
            self.out.push_str(if inv { r"[\s\S]" } else { r"[^\s\S]" });
            return Some(inv);
        }
        let mut elements = vec![];
        while !self.take(']') {
            let start = self.i;
            let part = match self.next()? {
                '\\' => self.escape(true)?,
                '-' => "-".into(),
                c => format!(r"\x{{{:x}}}", c as u32),
            };
            let original: String = self.input[start..self.i].iter().collect();
            elements.push((part, original));
        }
        let broad = if !inv && elements.len() == 2 {
            let (a, b) = (&elements[0].1, &elements[1].1);
            a.starts_with('\\')
                && b.starts_with('\\')
                && "sSwWdDpP".contains(a.chars().nth(1)?)
                && a[2..] == b[2..]
                && a.as_bytes()[1] ^ b.as_bytes()[1] == 32
        } else {
            false
        };
        self.out.push_str(if inv { "[^" } else { "[" });
        let mut i = 0;
        while i < elements.len() {
            let (part, _) = &elements[i];
            if i + 2 < elements.len() && elements[i + 1].0 == "-" {
                let end = &elements[i + 2].0;
                let scalar = |s: &str| s == "-" || s.starts_with(r"\x");
                if !scalar(part) || !scalar(end) {
                    return None;
                }
                self.out.push_str(part);
                self.out.push('-');
                self.out.push_str(end);
                i += 3;
            } else {
                self.out.push_str(if part == "-" { r"\x2d" } else { part });
                i += 1;
            }
        }
        self.out.push(']');
        Some(broad)
    }
}
