use super::{
    expr::{
        Form, Id,
        Op::{self, *},
    },
    template::Tag,
    value::keys,
    *,
};
use Value::*;
use std::sync::Arc;

pub(crate) enum Fault {
    Type,
    Limit(&'static str),
}
pub(crate) type Effect<T> = Result<T, Fault>;

pub(crate) struct Engine<'a> {
    pub scope: &'a mut Scope,
    pub host: Option<&'a dyn Fn(Json) -> Json>,
    pub trace: Evaluation,
    program: &'a Program,
    locals: Vec<Loop>,
    at: usize,
}

struct Loop {
    name: String,
    items: Arc<Vec<Value>>,
    index: usize,
}

impl Scope {
    /// Preset §7.1 warns about key segments on scalar declarations even in
    /// untaken branches. This pass needs only declaration metadata.
    pub fn lints(&self, program: &Program) -> Vec<Diagnostic> {
        let mut diagnostics = Vec::new();
        for instruction in &program.instructions {
            let (Tag::Assign(target, _) | Tag::End(target)) = &instruction.op else {
                continue;
            };
            let mut keys = target.split('.');
            let root = keys.next().unwrap();
            // Recovered instructions can refer to an unknown or read-only root.
            let types = match &program.policy {
                Some(policy) => {
                    let Some(grant) = policy.write.get(root) else {
                        continue;
                    };
                    &grant.types
                }
                None if root == "chat" => &self.chat_types,
                None if root == "turn" => &self.turn_types,
                None => continue,
            };
            let Some(name) = keys.next() else { continue };
            let ty = types.get(name);
            if keys.next().is_some() && ty.is_some_and(|t| !matches!(t.as_str(), "map" | "any")) {
                diagnostics.push(Diagnostic {
                    code: "logic.type",
                    pos: program.source.position(instruction.at),
                    item: program.item.clone(),
                    limit: None,
                });
            }
        }
        diagnostics.sort_by_key(|d| d.pos.offset);
        diagnostics
    }

    /// Check and evaluate an item with host declarations. An invalid item
    /// reports independent load-time lints and never executes.
    pub fn evaluate(
        &mut self,
        item: &str,
        text: &str,
        check: &Check,
        expression: bool,
    ) -> Evaluation {
        let (program, mut diagnostics) = Program::compile(item, text, check, expression);
        if diagnostics.is_empty() {
            return self.run(&program);
        }
        diagnostics.extend(self.lints(&program));
        diagnostics.sort_by_key(|d| d.pos.offset);
        Evaluation {
            diagnostics,
            ..Evaluation::default()
        }
    }

    /// Evaluate one item. On a limit, restore the staged state only. The trace
    /// keeps reads, warnings and consumed draws. Scope counters never roll back.
    pub fn run(&mut self, program: &Program) -> Evaluation {
        self.run_item(program, true)
    }
    /// Run with static warnings suppressed when the host already reported them at load.
    pub fn run_item(&mut self, program: &Program, include_lints: bool) -> Evaluation {
        self.run_hosted(program, include_lints, None)
    }

    /// Synchronous host calls receive values only. A host must be pure: item
    /// rollback restores interpreter state, not side effects outside this scope.
    pub fn run_hosted(
        &mut self,
        program: &Program,
        include_lints: bool,
        host: Option<&dyn Fn(Json) -> Json>,
    ) -> Evaluation {
        let saved = (self.roots.clone(), self.picks.clone());
        let diagnostics = if include_lints {
            self.lints(program)
        } else {
            vec![]
        };
        let mut engine = Engine {
            host,
            scope: self,
            trace: Evaluation {
                diagnostics,
                ..Evaluation::default()
            },
            locals: vec![],
            program,
            at: 0,
        };
        if let Err(fault) = engine.execute() {
            let Fault::Limit(limit) = fault else {
                unreachable!("unhandled type error")
            };
            (engine.scope.roots, engine.scope.picks) = saved;
            engine.trace.output.clear();
            engine.trace.writes.clear();
            engine.trace.picks.clear();
            if program.expr.is_some() {
                engine.trace.value = Some(Bool(false))
            }
            engine.trace.limit = Some(limit);
            engine.diagnostic("logic.limit", Some(limit));
        }
        engine.trace
    }
}

// Delay recording a root read until the last member/index is known.
#[derive(Default)]
struct Slot {
    value: Value,
    path: Option<String>,
    at: usize,
    failed: bool,
}
impl From<Value> for Slot {
    fn from(value: Value) -> Self {
        Self {
            value,
            ..Self::default()
        }
    }
}

enum Task {
    Visit(Id, usize),
    Base(Id, usize),
    Record,
    Apply(Id),
    Lazy(Id, usize),
    Truth,
    Fallback(Id),
    BranchValue,
}

impl Engine<'_> {
    pub(crate) fn position(&self) -> Position {
        self.program.source.position(self.at)
    }
    fn diagnostic(&mut self, code: &'static str, limit: Option<&'static str>) {
        self.trace.diagnostics.push(Diagnostic {
            code,
            limit,
            item: self.program.item.clone(),
            pos: self.program.source.position(self.at),
        });
    }
    pub fn warn(&mut self) {
        self.diagnostic("logic.type", None)
    }
    fn charge(&mut self, units: usize) -> Effect<()> {
        self.scope.work = self.scope.work.saturating_add(units);
        if self.scope.work > MAX_WORK {
            return Err(Fault::Limit("work"));
        }
        Ok(())
    }
    fn built(&self, v: Value) -> Effect<Value> {
        if !v.fits_depth(MAX_DEPTH) {
            return Err(Fault::Limit("depth"));
        }
        match &v {
            Str(s) if s.len() > MAX_BYTES => return Err(Fault::Limit("size")),
            List(_) | Map(_) => v
                .render(&mut String::new(), false, MAX_BYTES)
                .map_err(|_| Fault::Limit("size"))?,
            _ => {}
        }
        Ok(v)
    }
    fn root(&self, name: &str) -> Slot {
        if let Some(l) = self.locals.last()
            && name == "loop"
        {
            return Value::from(serde_json::json!({"index":l.index,"length":l.items.len(),"first":l.index==0,"last":l.index+1==l.items.len()})).into();
        }
        if let Some(l) = self.locals.iter().rev().find(|l| l.name == name) {
            return l.items[l.index].clone().into();
        }
        Slot {
            value: self.scope.roots.get(name).cloned().unwrap_or_default(),
            path: Some(name.into()),
            at: self.at,
            failed: false,
        }
    }
    fn consume(&mut self, mut slot: Slot) -> Slot {
        if let Some(path) = slot.path.take() {
            self.trace
                .read_positions
                .push(self.program.source.position(slot.at));
            self.trace.reads.push((path, slot.value.clone()))
        }
        slot
    }
    fn access(&mut self, mut obj: Slot, key: &Value, member: bool) -> Slot {
        if let Some(path) = &mut obj.path {
            if member {
                path.push('.');
                path.push_str(key.string().unwrap())
            } else {
                path.push('[');
                key.render(path, true, usize::MAX).unwrap();
                path.push(']');
            }
        }
        // Only a warning issued by this access propagates into arithmetic.
        obj.failed = false;
        obj.value = match (&obj.value, key) {
            (Null, _) => Null,
            (Map(m), Str(s)) => m.get(s.as_ref()).cloned().unwrap_or_default(),
            (List(a), _) if !member && key.integer().is_some() => {
                let mut i = key.integer().unwrap();
                if i < 0. {
                    i += a.len() as f64
                }
                if i < 0. {
                    Null
                } else {
                    a.get(i as usize).cloned().unwrap_or_default()
                }
            }
            _ => {
                self.warn();
                obj.failed = true;
                Null
            }
        };
        obj
    }
    fn binary(&mut self, op: Op, a: &Value, b: &Value) -> Effect<Value> {
        match op {
            Eq | Ne => Ok(Bool(a.equals(b) == (op == Eq))),
            In | NotIn => {
                let found = match (a, b) {
                    (_, List(l)) => l.iter().any(|e| e.equals(a)),
                    (Null, Map(_) | Str(_)) => false,
                    (Str(_) | Num(_), Map(m)) => m.contains_key(&a.output()),
                    (Str(_) | Num(_), Str(s)) => s.contains(&a.output()),
                    _ => {
                        self.warn();
                        return Ok(Bool(false));
                    }
                };
                Ok(Bool(found == (op == In)))
            }
            Concat => {
                let mut s = String::new();
                for v in [a, b] {
                    v.render(&mut s, false, MAX_BYTES)
                        .map_err(|_| Fault::Limit("size"))?
                }
                self.charge(s.encode_utf16().count())?;
                Ok(Str(s.into()))
            }
            Lt | Le | Gt | Ge => {
                let Some((x, y)) = a.number().zip(b.number()) else {
                    self.warn();
                    return Ok(Bool(false));
                };
                Ok(Bool(match op {
                    Lt => x < y,
                    Le => x <= y,
                    Gt => x > y,
                    _ => x >= y,
                }))
            }
            _ => {
                let (x, y) = a.number().zip(b.number()).ok_or(Fault::Type)?;
                let n = match op {
                    Add => x + y,
                    Sub => x - y,
                    Mul => x * y,
                    Div => x / y,
                    Rem => x % y,
                    _ => unreachable!(),
                };
                if !n.is_finite() {
                    return Err(Fault::Type);
                }
                Ok(Num(n))
            }
        }
    }

    fn result(&mut self, r: Effect<Value>) -> Effect<Slot> {
        match r {
            Ok(v) => Ok(v.into()),
            Err(Fault::Type) => {
                self.warn();
                Ok(Slot {
                    failed: true,
                    ..Slot::default()
                })
            }
            Err(e) => Err(e),
        }
    }

    fn eval(&mut self, id: Id) -> Effect<Value> {
        use Task::*;
        let nodes = &self.program.nodes;
        let mut tasks = vec![Visit(id, 0)];
        let mut values: Vec<Slot> = vec![];
        while let Some(task) = tasks.pop() {
            match task {
                Record => {
                    let slot = self.consume(values.pop().unwrap());
                    values.push(slot);
                }
                Visit(id, d) | Base(id, d) => {
                    let node = &nodes[id];
                    // Record a completed path before visiting the next sibling.
                    if matches!(task, Visit(..))
                        && matches!(
                            node.form,
                            Form::Root(_) | Form::Member(..) | Form::Index(..)
                        )
                    {
                        tasks.push(Record);
                    }
                    self.at = node.at;
                    if d > MAX_DEPTH {
                        return Err(Fault::Limit("depth"));
                    }
                    match &node.form {
                        Form::Root(name) => values.push(self.root(name)),
                        Form::Literal(v) => values.push(self.built(v.clone())?.into()),
                        // A closing parenthesis completes the inner access chain,
                        // even when a member or index follows the group.
                        Form::Group(inner) => tasks.push(Visit(*inner, d + 1)),
                        Form::Member(base, _) => tasks.extend([Apply(id), Base(*base, d)]),
                        Form::Index(base, key) => {
                            tasks.extend([Apply(id), Visit(*key, d + 1), Base(*base, d)])
                        }
                        Form::Unary(_, rhs) => tasks.extend([Apply(id), Visit(*rhs, d + 1)]),
                        Form::Branch(lhs, ..) | Form::Binary(Or | And, lhs, _) => {
                            tasks.extend([Lazy(id, d), Visit(*lhs, d)])
                        }
                        Form::Binary(_, lhs, rhs) => {
                            tasks.extend([Apply(id), Visit(*rhs, d), Visit(*lhs, d)])
                        }
                        Form::Call(name, args, _) if name == "default" => {
                            tasks.extend([Lazy(id, d), Visit(args[0], d + 1)])
                        }
                        Form::Call(_, args, _) | Form::List(args) => {
                            if d >= MAX_DEPTH {
                                return Err(Fault::Limit("depth"));
                            }
                            tasks.push(Apply(id));
                            tasks.extend(args.iter().rev().map(|&a| Visit(a, d + 1)));
                        }
                    }
                }
                Lazy(id, d) => {
                    self.at = nodes[id].at;
                    let first = values.pop().unwrap();
                    let b = first.value.truthy();
                    match &nodes[id].form {
                        Form::Binary(op, _, rhs) => {
                            if b == (*op == Or) {
                                values.push(Bool(b).into())
                            } else {
                                tasks.extend([Truth, Visit(*rhs, d)])
                            }
                        }
                        Form::Branch(_, yes, no) => {
                            tasks.extend([BranchValue, Visit(if b { *yes } else { *no }, d + 1)])
                        }
                        Form::Call(_, args, _) => {
                            self.charge(first.value.work())?;
                            if first.value == Null || first.value.string() == Some("") {
                                tasks.extend([Fallback(id), Visit(args[1], d + 1)])
                            } else {
                                values.push(self.built(first.value)?.into())
                            }
                        }
                        _ => unreachable!(),
                    }
                }
                Fallback(_) | Truth | BranchValue => {
                    let value = values.pop().unwrap().value;
                    let result = match task {
                        Fallback(id) => {
                            self.at = nodes[id].at;
                            self.charge(value.work())?;
                            self.built(value)?
                        }
                        Truth => Bool(value.truthy()),
                        BranchValue => value,
                        _ => unreachable!(),
                    };
                    // Only parentheses and arithmetic carry a failed null.
                    values.push(result.into())
                }
                Apply(id) => {
                    self.at = nodes[id].at;
                    let result = match &nodes[id].form {
                        Form::Member(_, key) => {
                            self.access(values.pop().unwrap(), &Str(key.as_str().into()), true)
                        }
                        Form::Index(..) => {
                            let k = values.pop().unwrap();
                            self.access(values.pop().unwrap(), &k.value, false)
                        }
                        Form::Unary(op, _) => {
                            let a = values.pop().unwrap();
                            if *op == Not {
                                Bool(!a.value.truthy()).into()
                            } else if a.failed {
                                a
                            } else {
                                self.result(a.value.number().map(|n| Num(-n)).ok_or(Fault::Type))?
                            }
                        }
                        Form::Binary(op, ..) => {
                            let b = values.pop().unwrap();
                            let a = values.pop().unwrap();
                            if (a.failed || b.failed) && matches!(op, Add | Sub | Mul | Div | Rem) {
                                Slot {
                                    failed: true,
                                    ..Slot::default()
                                }
                            } else {
                                let v = self.binary(*op, &a.value, &b.value);
                                self.result(v)?
                            }
                        }
                        Form::Call(_, args, _) | Form::List(args) => {
                            let a: Vec<_> = values
                                .drain(values.len() - args.len()..)
                                .map(|s| s.value)
                                .collect();
                            let v = if let Form::Call(name, _, re) = &nodes[id].form {
                                self.charge(a.iter().map(Value::work).sum())?;
                                self.call(name, &a, re.as_ref())
                            } else {
                                Ok(List(Arc::new(a)))
                            };
                            self.result(v.and_then(|v| self.built(v)))?
                        }
                        _ => unreachable!(),
                    };
                    values.push(result);
                }
            }
        }
        debug_assert_eq!(values.len(), 1);
        Ok(values.pop().unwrap().value)
    }

    fn write(&mut self, target: &str, value: Value) -> Effect<()> {
        let mut parts = target.split('.');
        let root = parts.next().unwrap();
        let var = parts.next().unwrap();
        if matches!(root, "chat" | "state")
            && self.scope.ignore_chat
            && (root == "chat"
                || self
                    .program
                    .policy
                    .as_ref()
                    .is_some_and(|p| p.write[root].staged))
        {
            self.trace.unsupported = true;
            return Ok(());
        }
        let custom = self.program.policy.as_ref().map(|p| &p.write[root]);
        let staged = custom.map_or(root == "chat", |r| r.staged);
        // The host may conform the top-level variable (including a nested
        // change), reject the write, or record it without changing the store.
        // Keep the requested value for replay, separate from the visible one.
        if let Some(host) = self.host {
            let current = match self.scope.roots.get(root) {
                Some(Map(m)) => m.get(var).map(Value::json),
                _ => None,
            };
            let answer = host(
                serde_json::json!({"target":target,"value":value.json(),"current":current,
                "pos":self.position()}),
            );
            if !answer.is_null() {
                if answer["error"] == "size" {
                    return Err(Fault::Limit("size"));
                }
                if answer["reject"] == true {
                    return Ok(());
                }
                if let Some(stored) = answer.get("stored") {
                    let v = Value::from(stored.clone());
                    if root != "state" {
                        self.built(v.clone())?;
                    }
                    let entry = self
                        .scope
                        .roots
                        .entry(root.into())
                        .or_insert_with(Value::empty_map);
                    if let Map(map) = entry {
                        Arc::make_mut(map).insert(var.into(), v);
                    } else {
                        self.warn();
                        return Ok(());
                    }
                } else if answer["skip"] != true {
                    self.warn();
                    return Ok(());
                }
                self.trace.writes.push(Write {
                    pos: self.position(),
                    target: target.into(),
                    value,
                    staged,
                });
                return Ok(());
            }
        }
        let ty = if let Some(w) = custom {
            &w.types
        } else if staged {
            &self.scope.chat_types
        } else {
            &self.scope.turn_types
        };
        if let Some(ty) = ty.get(var)
            && parts.clone().next().is_none()
        {
            let fits = matches!(
                (ty.as_str(), &value),
                ("any", _)
                    | (_, Null)
                    | ("text" | "string", Str(_))
                    | ("number", Num(_))
                    | ("boolean" | "bool", Bool(_))
                    | ("list", List(_))
                    | ("map", Map(_))
            );
            if !fits {
                self.warn()
            }
        }
        let mut current = self
            .scope
            .roots
            .entry(root.into())
            .or_insert_with(Value::empty_map);
        for key in std::iter::once(var).chain(parts) {
            if current == &Null {
                *current = Value::empty_map()
            }
            let Map(map) = current else {
                self.warn();
                return Ok(());
            };
            current = Arc::make_mut(map).entry(key.into()).or_default();
        }
        *current = value.clone();
        if let Map(m) = &self.scope.roots[root] {
            self.built(m[var].clone())?;
        }
        self.trace.writes.push(Write {
            pos: self.position(),
            target: target.into(),
            value,
            staged,
        });
        Ok(())
    }
    fn iteration(&mut self) -> Effect<()> {
        if self.scope.loops >= MAX_COUNT {
            return Err(Fault::Limit("loops"));
        }
        self.scope.loops += 1;
        Ok(())
    }
    fn execute(&mut self) -> Effect<()> {
        if let Some(id) = self.program.expr {
            self.trace.value = Some(self.eval(id)?);
            return Ok(());
        }
        let mut pc = 0;
        let mut out = String::new();
        let mut buffers = vec![];
        while let Some(inst) = self.program.instructions.get(pc) {
            self.at = inst.at;
            if inst.depth > MAX_DEPTH {
                return Err(Fault::Limit("depth"));
            }
            pc += 1;
            let limit = if buffers.is_empty() { "output" } else { "size" };
            match &inst.op {
                Tag::Text(s) => {
                    if s.len() > MAX_BYTES - out.len() {
                        return Err(Fault::Limit(limit));
                    }
                    out.push_str(s);
                }
                Tag::Emit(id) => {
                    let v = self.eval(*id)?;
                    if self.program.kind == Kind::Transform {
                        // Only the rendered tag text is built here. A host value
                        // can be arbitrarily deep and still produce little text.
                        let mut text = String::new();
                        v.render(&mut text, false, MAX_BYTES)
                            .map_err(|_| Fault::Limit("size"))?;
                        if text.len() > MAX_BYTES - out.len() {
                            return Err(Fault::Limit(limit));
                        }
                        out.push_str(&text);
                    } else {
                        v.render(&mut out, false, MAX_BYTES)
                            .map_err(|_| Fault::Limit(limit))?;
                    }
                }
                Tag::Test(id, to) => {
                    if !self.eval(*id)?.truthy() {
                        pc = *to
                    }
                }
                Tag::Jump(to) => pc = *to,
                Tag::Each(name, id, to) => {
                    let items = match &self.eval(*id)? {
                        List(v) => v.clone(),
                        Map(m) => Arc::new(keys(m).into_iter().map(|k| m[k].clone()).collect()),
                        _ => {
                            self.at = inst.at;
                            self.warn();
                            pc = *to;
                            continue;
                        }
                    };
                    if items.is_empty() {
                        pc = *to;
                        continue;
                    }
                    self.iteration()?;
                    self.locals.push(Loop {
                        name: name.clone(),
                        items,
                        index: 0,
                    });
                }
                Tag::Next(body) => {
                    let l = self.locals.last_mut().unwrap();
                    l.index += 1;
                    if l.index < l.items.len() {
                        self.iteration()?;
                        pc = *body
                    } else {
                        self.locals.pop();
                    }
                }
                Tag::Assign(target, id) => {
                    let v = self.eval(*id)?;
                    self.at = inst.at;
                    self.write(target, v)?;
                }
                Tag::Begin => buffers.push(std::mem::take(&mut out)),
                Tag::End(target) => {
                    self.write(target, Str(out.trim_matches(whitespace).into()))?;
                    out = buffers.pop().unwrap();
                }
            }
        }
        self.trace.output = out;
        Ok(())
    }
}
