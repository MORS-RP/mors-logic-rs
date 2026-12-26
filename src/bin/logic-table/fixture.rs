//! Format errors describe a broken fixture, independently of whether a
//! particular interpreter would have produced the requested result.
use super::{Check, Json, Kind, Result, Scope, Value};

fn expand(input: &mut Json) -> Result<()> {
    match input {
        Json::Object(m) if m.len() == 1 && m.contains_key("$range") => {
            let n = m["$range"]
                .as_u64()
                .ok_or("$range must be a nonnegative integer")?;
            let mut list = Vec::new();
            list.try_reserve_exact(usize::try_from(n).map_err(|_| "$range too large")?)
                .map_err(|_| "$range too large")?;
            list.extend((0..n).map(Json::from));
            *input = Json::Array(list);
        }
        Json::Object(m) if m.len() == 1 && m.contains_key("$repeat") => {
            let a = m["$repeat"]
                .as_array()
                .filter(|v| v.len() == 2)
                .ok_or("$repeat needs [string, count]")?;
            let s = a[0].as_str().ok_or("$repeat requires a string")?;
            let n = a[1]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or("invalid $repeat count")?;
            let size = s.len().checked_mul(n).ok_or("$repeat too large")?;
            if size > isize::MAX as usize {
                return Err("$repeat too large".into());
            }
            *input = Json::String(s.repeat(n));
        }
        Json::Object(m) => {
            for v in m.values_mut() {
                expand(v)?
            }
        }
        Json::Array(a) => {
            for v in a {
                expand(v)?
            }
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn context(c: &Json, expr: bool) -> Result<Check> {
    let kind = match c.get("kind").map_or(
        Some(if expr { "condition" } else { "template" }),
        Json::as_str,
    ) {
        Some("template") => Kind::Template,
        Some("condition") => Kind::Condition,
        Some("option_when") => Kind::OptionWhen,
        Some("capture_when") => Kind::CaptureWhen,
        Some("transform_when") => Kind::TransformWhen,
        Some("transform") => Kind::Transform,
        _ => return Err("unknown check.kind".into()),
    };
    if expr == matches!(kind, Kind::Template | Kind::Transform) {
        return Err("check.kind does not match the source kind".into());
    }
    if c.get("wrapper").is_some_and(|v| !v.is_boolean()) {
        return Err("check.wrapper must be boolean".into());
    }
    let list = |name: &str| {
        c.get(name)
            .map(|v| {
                serde_json::from_value::<Vec<String>>(v.clone())
                    .map_err(|_| format!("check.{name} must be a list of strings"))
            })
            .transpose()
    };
    Ok(Check {
        functions: Default::default(),
        kind,
        policy: None,
        wrapper: c["wrapper"].as_bool().unwrap_or(false),
        chat_vars: list("chatVars")?,
        choice_options: list("choiceOptions")?,
    })
}

fn choices(options: &Json) -> Result<()> {
    for (id, option) in options.as_object().ok_or("choices must be a map")? {
        let list = option["choices"]
            .as_array()
            .ok_or_else(|| format!("choices.{id}.choices must be a list"))?;
        if option.get("separator").is_some_and(|s| !s.is_string())
            || list.iter().any(|c| {
                c.get("value").is_none()
                    || !c["label"].is_string()
                    || c.get("text").is_some_and(|v| !v.is_string())
            })
        {
            return Err(format!("invalid choice metadata for {id}"));
        }
    }
    Ok(())
}

pub(super) fn scope(seed: u64, defaults: &Json, inputs: &Json) -> Result<Scope> {
    let mut scope = Scope::new(seed);
    for (name, data) in defaults["roots"]
        .as_object()
        .ok_or("missing default roots")?
    {
        scope.set_root(name, data.clone());
    }
    let mut input = inputs.clone();
    expand(&mut input)?;
    if let Json::Object(inputs) = input {
        for (k, v) in inputs {
            match k.as_str() {
                "choices" => {
                    choices(&v)?;
                    scope.choices = v
                }
                "picks" => match Value::from(v) {
                    Value::Map(ref m) => scope.picks = Some((**m).clone()),
                    _ => return Err("picks must be a map".into()),
                },
                "chatTypes" | "turnTypes" => {
                    let fields = v.as_object().ok_or_else(|| format!("{k} must be a map"))?;
                    let target = if k == "chatTypes" {
                        &mut scope.chat_types
                    } else {
                        &mut scope.turn_types
                    };
                    for (id, ty) in fields {
                        let Some(t @ ("text" | "number" | "bool" | "list" | "map" | "any")) =
                            ty.as_str()
                        else {
                            return Err(format!("invalid type for {k}.{id}"));
                        };
                        target.insert(id.clone(), t.to_owned());
                    }
                }
                "draws_before" | "loops_before" => {
                    let n = v
                        .as_u64()
                        .and_then(|n| usize::try_from(n).ok())
                        .ok_or_else(|| format!("invalid {k}"))?;
                    if k == "draws_before" {
                        scope.draws = n
                    } else {
                        scope.loops = n
                    }
                }
                "chat" | "turn" if !v.is_object() => return Err(format!("{k} must be a map")),
                "char" | "user" | "source" => scope.set_root(&k, v),
                _ if scope.roots.contains_key(&k) => scope.set_root(&k, v),
                _ => return Err(format!("unknown input {k}")),
            }
        }
    }
    Ok(scope)
}

fn valid_limit(v: &Json) -> bool {
    matches!(
        v.as_str(),
        Some("loops" | "draws" | "depth" | "size" | "output" | "work")
    )
}
fn valid_diagnostic(d: &Json) -> bool {
    let code = match d["code"].as_str() {
        Some("logic.parse" | "logic.type") => d["data"].get("limit").is_none(),
        Some("logic.limit") => valid_limit(&d["data"]["limit"]),
        _ => false,
    };
    code && d.get("pos").is_none_or(|p| {
        p.as_object().is_some_and(|pos| {
            pos.iter().all(|(k, v)| match k.as_str() {
                "offset" => v.is_u64(),
                "line" | "col" => v.as_u64().is_some_and(|n| n > 0),
                _ => false,
            })
        })
    })
}

fn members(object: &Json, name: &str, allowed: &[&str]) -> Result<()> {
    let fields = object
        .as_object()
        .ok_or_else(|| format!("{name} must be an object"))?;
    for key in fields.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(format!("unknown {name} member {key}"));
        }
    }
    Ok(())
}

pub(super) fn validate(row: &Json, kind: &str) -> Result<()> {
    members(
        row,
        "row",
        &[
            "id", "kind", "seed", "k", "template", "inputs", "check", "note", "reading", "expect",
        ],
    )?;
    if let Some(inputs) = row.get("inputs") {
        members(
            inputs,
            "inputs",
            &[
                "opt",
                "turn",
                "chat",
                "global",
                "char",
                "user",
                "card",
                "persona",
                "gen",
                "model",
                "history",
                "time",
                "group",
                "source",
                "draws_before",
                "loops_before",
                "picks",
                "choices",
                "chatTypes",
                "turnTypes",
            ],
        )?;
    }
    if let Some(check) = row.get("check") {
        let allowed: &[&str] = if kind == "template" {
            &["kind", "wrapper", "chatVars", "choiceOptions"]
        } else {
            &["kind"]
        };
        members(check, "check", allowed)?;
    }
    if kind == "rng" {
        if row.get("seed").is_none() || !row["k"].is_u64() || row.get("template").is_some() {
            return Err("rng requires seed and k instead of template".into());
        }
    } else if row.get("k").is_some() || !row["template"].is_string() {
        return Err("template and expr rows require a string template and no k".into());
    }
    let expected = row["expect"]
        .as_object()
        .ok_or("expect must be an object")?;
    for (key, v) in expected {
        let valid = match key.as_str() {
            "x" if kind == "rng" => {
                v.as_str()
                    .and_then(|s| s.strip_prefix("0x"))
                    .is_some_and(|h| {
                        h.len() == 16
                            && h.bytes()
                                .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
                    })
            }
            "u" if kind == "rng" => v.as_f64().is_some_and(|u| (0.0..1.0).contains(&u)),
            _ if kind == "rng" => false,
            "output" => kind == "template" && v.is_string(),
            "output_length" => kind == "template" && v.is_u64(),
            "value" => kind == "expr",
            "diagnostics" => v
                .as_array()
                .is_some_and(|ds| ds.iter().all(valid_diagnostic)),
            "limit" => {
                valid_limit(v)
                    && row["expect"]["diagnostics"].as_array().is_some_and(|ds| {
                        ds.iter()
                            .any(|d| d["code"] == "logic.limit" && d["data"]["limit"] == *v)
                    })
            }
            "draws" if v.is_u64() => true,
            "draws" | "writes" | "reads" | "picks" => {
                v.as_array().is_some_and(|a| a.iter().all(Json::is_object))
            }
            "chat_after" | "turn_after" | "picks_after" => v.is_object(),
            "run_draws" => v.is_u64(),
            _ => false,
        };
        if !valid {
            return Err(format!("invalid expect.{key} for {kind}"));
        }
    }
    Ok(())
}
