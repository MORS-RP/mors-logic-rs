#![doc = include_str!("../README.md")]
//! Parser and deterministic evaluator for MORS Logic 0.1, with the Preset §7 host.
//! A program can be reused. A scope shares state, draws and budgets across items.
mod eval;
mod expr;
mod functions;
mod pattern;
mod random;
mod template;
mod value;

use serde_json::Value as Json;
use std::collections::BTreeMap;

use expr::Node;
pub use random::{parse_seed, splitmix64};
use template::Instruction;
pub use value::Value;

const MAX_BYTES: usize = 1 << 20;
const MAX_WORK: usize = 64 << 20;
const MAX_COUNT: usize = 10_000;
const MAX_DEPTH: usize = 64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Template,
    Condition,
    OptionWhen,
    CaptureWhen,
    TransformWhen,
    Transform,
}

/// Optional declaration lists distinguish absent metadata from an empty whitelist.
#[derive(Default, Debug)]
pub struct Check {
    pub kind: Kind,
    pub wrapper: bool,
    pub chat_vars: Option<Vec<String>>,
    pub choice_options: Option<Vec<String>>,
}

impl Check {
    fn allows(&self, root: &str) -> bool {
        match self.kind {
            Kind::Template => root != "source" || self.wrapper,
            Kind::Condition => !matches!(root, "turn" | "source"),
            Kind::OptionWhen => root == "opt",
            Kind::CaptureWhen | Kind::TransformWhen => matches!(root, "opt" | "chat"),
            Kind::Transform => matches!(root, "opt" | "chat" | "global" | "char" | "user"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub line: usize,
    pub col: usize,
    pub offset: usize,
}

#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub code: &'static str,
    pub pos: Position,
    pub item: String,
    /// The normative data.limit, present only for logic.limit.
    pub limit: Option<&'static str>,
}

struct Source {
    text: String,
    // Source byte index and UTF-16 offset at the start of each line.
    lines: Vec<(usize, usize)>,
}

impl Source {
    fn new(text: &str) -> Self {
        let mut lines = vec![(0, 0)];
        let mut offset = 0;
        for (i, c) in text.char_indices() {
            offset += c.len_utf16();
            if c == '\n' || (c == '\r' && !text[i + 1..].starts_with('\n')) {
                lines.push((i + 1, offset));
            }
        }
        Self {
            text: text.to_owned(),
            lines,
        }
    }
    fn position(&self, at: usize) -> Position {
        let line = self.lines.partition_point(|&(start, _)| start <= at);
        let (start, offset) = self.lines[line - 1];
        let count = self.text[start..at].encode_utf16().count();
        Position {
            line,
            col: count + 1,
            offset: offset + count,
        }
    }
}

#[derive(Default)]
struct Compiler {
    nodes: Vec<Node>,
    instructions: Vec<Instruction>,
    locals: Vec<String>,
    errors: Vec<usize>,
}

/// Parsed, validated source. No part of a rejected item is executed.
pub struct Program {
    source: Source,
    nodes: Vec<Node>,
    instructions: Vec<Instruction>,
    expr: Option<usize>,
    kind: Kind,
    item: String,
}

impl Program {
    pub fn template(text: &str, check: &Check) -> Result<Self, Vec<Diagnostic>> {
        Self::parse("", text, check, false)
    }
    pub fn expression(text: &str, check: &Check) -> Result<Self, Vec<Diagnostic>> {
        Self::parse("", text, check, true)
    }
    /// Use the same item id for load and runtime diagnostics.
    pub fn parse(
        item: &str,
        text: &str,
        check: &Check,
        expression: bool,
    ) -> Result<Self, Vec<Diagnostic>> {
        let (program, errors) = Self::compile(item, text, check, expression);
        if errors.is_empty() {
            Ok(program)
        } else {
            Err(errors)
        }
    }

    // Keep an invalid item private. A host with declarations may still run
    // the static type pass on the recovered instructions.
    fn compile(item: &str, text: &str, check: &Check, expression: bool) -> (Self, Vec<Diagnostic>) {
        let source = Source::new(text);
        let mut compiler = Compiler::default();
        let expr = if expression {
            Some(compiler.expression(text, 0, check))
        } else {
            compiler.template(text, check);
            None
        };
        compiler.errors.sort_unstable();
        let errors = compiler
            .errors
            .into_iter()
            .map(|at| Diagnostic {
                code: "logic.parse",
                pos: source.position(at),
                item: item.into(),
                limit: None,
            })
            .collect();
        (
            Self {
                source,
                nodes: compiler.nodes,
                instructions: compiler.instructions,
                kind: check.kind,
                expr,
                item: item.into(),
            },
            errors,
        )
    }
}

pub type Store = BTreeMap<String, Value>;

/// One generation. The three counters include earlier items in this scope.
pub struct Scope {
    pub roots: Store,
    pub picks: Option<Store>,
    pub choices: Json,
    pub chat_types: BTreeMap<String, String>,
    pub turn_types: BTreeMap<String, String>,
    pub seed: u64,
    pub draws: usize,
    pub loops: usize,
    pub work: usize,
}

impl Scope {
    pub fn new(seed: u64) -> Self {
        let roots = [
            "opt", "turn", "chat", "global", "card", "persona", "gen", "model", "history", "time",
            "group",
        ]
        .into_iter()
        .map(|k| (k.into(), Value::empty_map()))
        .collect();
        Self {
            roots,
            seed,
            draws: 0,
            loops: 0,
            work: 0,
            picks: Some(Store::new()),
            chat_types: BTreeMap::new(),
            turn_types: BTreeMap::new(),
            choices: Json::Null,
        }
    }
    pub fn set_root(&mut self, root: &str, data: Json) {
        self.roots.insert(root.into(), data.into());
    }
}

#[derive(Debug)]
pub struct Draw {
    pub index: usize,
    pub function: &'static str,
    pub u: f64,
    pub result: Value,
}
#[derive(Debug)]
pub struct Write {
    pub target: String,
    pub staged: bool,
    pub value: Value,
}
#[derive(Debug, Default)]
pub struct Evaluation {
    pub output: String,
    pub value: Option<Value>,
    pub diagnostics: Vec<Diagnostic>,
    pub draws: Vec<Draw>,
    pub reads: Vec<(String, Value)>,
    /// Evaluated host lookups for which the fixture supplied no metadata.
    pub missing_choices: Vec<String>,
    pub writes: Vec<Write>,
    pub picks: Vec<(String, Value)>,
    pub limit: Option<&'static str>,
}

fn whitespace(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}
