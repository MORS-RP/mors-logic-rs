//! JSON is the boundary for host data. Programs and scopes stay in Rust.
use super::*;
use serde_json::json;
use wasm_bindgen::prelude::*;

fn parse(s: &str) -> Result<Json, String> {
    serde_json::from_str(s).map_err(|e| e.to_string())
}
fn seed(s: &str) -> Result<u64, String> {
    parse_seed(s).ok_or("invalid unsigned 64-bit seed".into())
}
fn decode<T: serde::de::DeserializeOwned>(v: &Json) -> Result<T, String> {
    serde_json::from_value(v.clone()).map_err(|e| e.to_string())
}
fn pos(p: Position) -> Json {
    json!({"line":p.line,"col":p.col,"offset":p.offset})
}
fn diagnostic(d: &Diagnostic) -> Json {
    let mut result = json!({"code":d.code,"item":d.item,"pos":{"line":d.pos.line,"col":d.pos.col,"offset":d.pos.offset}});
    if let Some(limit) = d.limit {
        result["data"] = json!({"limit":limit});
    }
    result
}
fn store(data: &Json) -> Store {
    data.as_object()
        .into_iter()
        .flatten()
        .map(|(k, v)| (k.clone(), v.clone().into()))
        .collect()
}
fn snapshot(s: &Store) -> Json {
    Json::Object(s.iter().map(|(k, v)| (k.clone(), v.json())).collect())
}

#[wasm_bindgen]
pub struct Compiled(Program, Vec<Diagnostic>);

#[wasm_bindgen]
impl Compiled {
    #[wasm_bindgen(constructor)]
    pub fn new(source: &str, options: &str) -> Result<Compiled, String> {
        let c = parse(options)?;
        let kind = match c["kind"].as_str().unwrap_or("template") {
            "template" => Kind::Template,
            "condition" => Kind::Condition,
            "option_when" => Kind::OptionWhen,
            "capture_when" => Kind::CaptureWhen,
            "transform_when" => Kind::TransformWhen,
            "transform" => Kind::Transform,
            _ => return Err("unknown item kind".into()),
        };
        let mut check = Check {
            kind,
            wrapper: c["wrapper"] == true,
            chat_vars: decode(&c["chatVars"])?,
            choice_options: decode(&c["choiceOptions"])?,
            policy: None,
        };
        if let Some(p) = c.get("policy") {
            let mut policy = Policy {
                read: decode(&p["read"])?,
                random: p["random"] == true,
                ..Default::default()
            };
            for (root, w) in p["write"].as_object().into_iter().flatten() {
                policy.write.insert(
                    root.clone(),
                    Writable {
                        staged: w["staged"] == true,
                        strict: w["strict"] == true,
                        types: decode::<Option<_>>(&w["types"])?.unwrap_or_default(),
                    },
                );
            }
            check.policy = Some(policy);
        }
        let expression = c["expression"]
            .as_bool()
            .unwrap_or(!matches!(kind, Kind::Template | Kind::Transform));
        let (program, errors) =
            Program::compile(c["item"].as_str().unwrap_or(""), source, &check, expression);
        Ok(Compiled(program, errors))
    }
    pub fn info(&self) -> String {
        let mut options = vec![];
        let mut comparisons = vec![];
        let mut logic = false;
        let mut state = false;
        for i in &self.0.instructions {
            match &i.op {
                template::Tag::Each(..) => logic = true,
                template::Tag::Assign(t, _) | template::Tag::End(t) => {
                    if t.starts_with("chat.") {
                        state = true
                    } else {
                        logic = true
                    }
                }
                _ => (),
            }
        }
        let nodes = &self.0.nodes;
        let ungroup = |mut i: usize| {
            while let expr::Form::Group(next) = nodes[i].form {
                i = next;
            }
            &nodes[i].form
        };
        for n in nodes {
            use expr::{Form::*, Op};
            match &n.form {
                Root(r) if r == "chat" => state = true,
                Call(f, _, _) if f == "pick" => state = true,
                Call(f, _, _)
                    if matches!(f.as_str(), "random" | "weighted" | "roll" | "randint") =>
                {
                    logic = true
                }
                Binary(Op::Eq | Op::Ne, a, b) => {
                    for (x, y) in [(*a, *b), (*b, *a)] {
                        if let Member(base, key) = ungroup(x)
                            && matches!(ungroup(*base), Root(r) if r=="opt")
                            && matches!(ungroup(y), Literal(Value::Str(_)))
                        {
                            comparisons
                                .push(json!({"key":key,"pos":pos(self.0.source.position(n.at))}));
                        }
                    }
                }
                _ => (),
            }
        }
        for node in &self.0.nodes {
            match &node.form {
                expr::Form::Member(id, k) if matches!(&self.0.nodes[*id].form,expr::Form::Root(r) if r=="opt") => {
                    options.push(k.to_string())
                }
                expr::Form::Call(name, args, _)
                    if matches!(name.as_str(), "choice_text" | "choice_label") =>
                {
                    if let Some(id) = args.first()
                        && let expr::Form::Literal(v) = &self.0.nodes[*id].form
                    {
                        options.push(v.output());
                    }
                }
                _ => (),
            }
        }
        json!({"state":state,"logic":logic,"comparisons":comparisons,"options":options,"diagnostics":self.1.iter().map(diagnostic).collect::<Vec<_>>()})
            .to_string()
    }
}
#[wasm_bindgen]
pub struct Generation(Scope);
#[wasm_bindgen]
impl Generation {
    #[wasm_bindgen(constructor)]
    pub fn new(config: &str) -> Result<Generation, String> {
        let c = parse(config)?;
        let mut s = Scope::new(seed(c["seed"].as_str().unwrap_or("0"))?);
        s.roots.extend(store(&c["roots"]));
        if let Some(p) = c.get("picks") {
            s.picks = (!p.is_null()).then(|| store(p));
        }
        s.ignore_chat = c["ignoreChat"] == true;
        s.choices = c["choices"].clone();
        s.chat_types = decode::<Option<_>>(&c["chatTypes"])?.unwrap_or_default();
        s.turn_types = decode::<Option<_>>(&c["turnTypes"])?.unwrap_or_default();
        s.draws = decode::<Option<_>>(&c["draws"])?.unwrap_or_default();
        s.loops = decode::<Option<_>>(&c["loops"])?.unwrap_or_default();
        s.work = decode::<Option<_>>(&c["work"])?.unwrap_or_default();
        Ok(Generation(s))
    }
    pub fn set(&mut self, root: &str, data: &str) -> Result<(), String> {
        self.0.set_root(root, parse(data)?);
        Ok(())
    }
    pub fn state(&self) -> String {
        let s = &self.0;
        json!({"roots":snapshot(&s.roots),"picks":s.picks.as_ref().map(snapshot),"draws":s.draws,"work":s.work,"loops":s.loops}).to_string()
    }
    pub fn lints(&self, p: &Compiled) -> String {
        json!(
            self.0
                .lints(&p.0)
                .iter()
                .map(diagnostic)
                .collect::<Vec<_>>()
        )
        .to_string()
    }
    pub fn run(&mut self, p: &Compiled, lint: bool) -> String {
        let e = if p.1.is_empty() {
            self.0.run_item(&p.0, lint)
        } else {
            let mut diagnostics = p.1.clone();
            if lint {
                diagnostics.extend(self.0.lints(&p.0));
            }
            Evaluation {
                diagnostics,
                ..Default::default()
            }
        };
        let mut out = json!({"output":e.output,"reads":e.read_records(),"unsupported":e.unsupported,"missingChoices":e.missing_choices,
            "diagnostics":e.diagnostics.iter().map(diagnostic).collect::<Vec<_>>(),
            "draws":e.draws.iter().map(|d|json!({"pos":pos(d.pos),"index":d.index,"fn":d.function,"result":d.result.json(),"u":d.u})).collect::<Vec<_>>(),
            "writes":e.writes.iter().map(|w|json!({"pos":pos(w.pos),"target":w.target,"value":w.value.json(),"staged":w.staged})).collect::<Vec<_>>(),
            "picks":e.picks.iter().map(|(k,v)|json!({"key":k,"value":v.json()})).collect::<Vec<_>>()});
        if let Some(value) = e.value {
            out["value"] = value.json();
            out["truthy"] = json!(value.truthy());
        }
        if let Some(limit) = e.limit {
            out["limit"] = json!(limit);
        }
        out.to_string()
    }
}
#[wasm_bindgen]
pub fn draw(s: &str, k: u64) -> Result<String, String> {
    let (x, u) = splitmix64(seed(s)?, k);
    Ok(json!({"x":format!("0x{x:016x}"),"u":u}).to_string())
}
#[wasm_bindgen]
pub fn portable(pattern: &str) -> bool {
    pattern::compile(pattern).is_some()
}
#[wasm_bindgen]
pub fn tag_length(text: &str) -> Option<usize> {
    if !text.starts_with("{{") {
        return None;
    }
    template::tag_end(text)
}
#[wasm_bindgen]
pub fn equal(a: &str, b: &str) -> Result<bool, String> {
    Ok(Value::from(parse(a)?).equals(&parse(b)?.into()))
}
#[wasm_bindgen]
pub fn numeric(a: &str) -> Result<Option<f64>, String> {
    Ok(Value::from(parse(a)?).number())
}
