use super::{
    MAX_BYTES,
    Value::{self, *},
    eval::{
        Effect, Engine,
        Fault::{Limit, Type},
    },
    pattern, value, whitespace,
};
use std::sync::Arc;

fn bound(v: &Value, len: usize) -> Effect<usize> {
    let n = v.integer().ok_or(Type)?;
    let relative = if n < 0. { n + len as f64 } else { n };
    Ok((relative as usize).min(len))
}

impl Engine<'_> {
    pub fn call(
        &mut self,
        func: &str,
        args: &[Value],
        literal: Option<&pattern::Pattern>,
    ) -> Effect<Value> {
        if super::expr::arity(func).is_none() {
            let host = self.host.ok_or(Type)?;
            let response = host(
                serde_json::json!({"call":func,"args":args.iter().map(Value::json).collect::<Vec<_>>()}),
            );
            return response.get("result").cloned().map(Value::from).ok_or(Type);
        }
        Ok(match (func, args) {
            ("len", [x]) => Num(match x {
                Null => 0,
                Str(s) => s.chars().count(),
                List(l) => l.len(),
                Map(m) => m.len(),
                _ => return Err(Type),
            } as f64),
            ("has", [x]) => Bool(x.truthy()),
            ("number", [x]) => x.number().map(Num).unwrap_or_default(),
            ("text", [x]) => Str(x.output().into()),
            ("lower", [Str(s)]) => Str(s.to_lowercase().into()),
            ("upper", [Str(s)]) => Str(s.to_uppercase().into()),
            ("trim", [Str(s)]) => Str(s.trim_matches(whitespace).into()),
            ("contains", [Str(s), Str(t)]) => Bool(s.contains(t.as_ref())),
            ("starts_with", [Str(s), Str(t)]) => Bool(s.starts_with(t.as_ref())),
            ("ends_with", [Str(s), Str(t)]) => Bool(s.ends_with(t.as_ref())),
            ("replace", [Str(s), Str(a), Str(b)]) => {
                if a.is_empty() {
                    return Ok(Str(s.clone()));
                }
                if b.len() > a.len() {
                    let count = s.matches(a.as_ref()).count();
                    let growth = count.saturating_mul(b.len() - a.len());
                    if s.len().saturating_add(growth) > MAX_BYTES {
                        return Err(Limit("size"));
                    }
                }
                Str(s.replace(a.as_ref(), b).into())
            }
            ("matches", [Str(s), Str(p)]) => {
                if let Some(re) = literal {
                    Bool(re.is_match(s))
                } else if let Some(re) = pattern::compile(p) {
                    Bool(re.is_match(s))
                } else {
                    self.warn();
                    Bool(false)
                }
            }
            ("split", [Str(s), Str(sep)]) => {
                if sep.is_empty() {
                    if s.len() + s.chars().count().saturating_sub(1) * 2 > MAX_BYTES {
                        return Err(Limit("size"));
                    }
                    Value::list(s.chars().map(|c| Str(c.to_string().into())))
                } else {
                    let count = s.matches(sep.as_ref()).count();
                    if s.len() - count * sep.len() + 2 * count > MAX_BYTES {
                        return Err(Limit("size"));
                    }
                    Value::list(s.split(sep.as_ref()).map(|x| Str(x.into())))
                }
            }
            ("join", [List(l), Str(sep)]) => {
                let mut out = String::new();
                for (i, item) in l.iter().enumerate() {
                    if i > 0 {
                        if sep.len() > MAX_BYTES - out.len() {
                            return Err(Limit("size"));
                        }
                        out.push_str(sep);
                    }
                    item.render(&mut out, false, MAX_BYTES)
                        .map_err(|_| Limit("size"))?;
                }
                Str(out.into())
            }
            ("round", [x, ..]) => {
                let d = match args.get(1) {
                    None => 0.,
                    Some(d) => d.integer().ok_or(Type)?,
                };
                let n = value::round(x.number().ok_or(Type)?, d);
                if !n.is_finite() {
                    return Err(Type);
                }
                Num(n)
            }
            ("abs", [x]) => Num(x.number().ok_or(Type)?.abs()),
            ("min" | "max", a) => {
                let list = if let [List(l)] = a { l.as_slice() } else { a };
                if list.is_empty() {
                    return Ok(Null);
                }
                let mut n = list[0].number().ok_or(Type)?;
                for x in &list[1..] {
                    let x = x.number().ok_or(Type)?;
                    n = if func == "min" { n.min(x) } else { n.max(x) }
                }
                Num(n)
            }
            ("push", [List(l), v]) => {
                let mut items = l.as_ref().clone();
                items.push(v.clone());
                List(Arc::new(items))
            }
            ("remove", [List(l), v]) => Value::list(l.iter().filter(|x| !x.equals(v)).cloned()),
            ("slice", [List(l), start, ..]) => {
                let a = bound(start, l.len())?;
                let b = match args.get(2) {
                    None | Some(Null) => l.len(),
                    Some(v) => bound(v, l.len())?,
                };
                Value::list(l[a..b.max(a)].iter().cloned())
            }
            ("keys", [Map(m)]) => {
                Value::list(value::keys(m).into_iter().map(|k| Str(k.as_str().into())))
            }
            ("get", [Map(m), Str(key), ..]) => m
                .get(key.as_ref())
                .or_else(|| args.get(2))
                .cloned()
                .unwrap_or_default(),
            ("choice_label" | "choice_text", [Str(id), ..]) => self.choice(id, args.get(1))?,
            ("random" | "weighted" | "randint" | "pick" | "roll", _) => self.random(func, args)?,
            _ => return Err(Type),
        })
    }

    fn choice(&mut self, id: &str, label: Option<&Value>) -> Effect<Value> {
        let Some(option) = self.scope.choices.get(id) else {
            self.trace.missing_choices.push(id.to_owned());
            return Err(Type);
        };
        let choices = option["choices"].as_array().ok_or(Type)?;
        if let Some(value) = label {
            let item = choices
                .iter()
                .find(|c| Value::from(c["value"].clone()).equals(value))
                .ok_or(Type)?;
            return Ok(Str(item["label"].as_str().ok_or(Type)?.into()));
        }
        let selected = match self.scope.roots.get("opt") {
            Some(Map(opts)) => opts.get(id).cloned().unwrap_or_default(),
            _ => Null,
        };
        let sep = option["separator"].as_str().unwrap_or("\n\n");
        let mut out = String::new();
        let mut first = true;
        for c in choices {
            let v = Value::from(c["value"].clone());
            let active = match &selected {
                Null => false,
                List(a) => a.iter().any(|e| e.equals(&v)),
                s => s.equals(&v),
            };
            if active && let Some(s) = c["text"].as_str() {
                if !first {
                    out.push_str(sep)
                }
                first = false;
                out.push_str(s);
                if out.len() > MAX_BYTES {
                    return Err(Limit("size"));
                }
            }
        }
        Ok(Str(out.into()))
    }
}
