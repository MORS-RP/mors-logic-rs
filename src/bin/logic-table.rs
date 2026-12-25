//! Runner for mors.logic.cases 0.1. Row ids are only labels for failures.
use mors_logic::{
    Check, Diagnostic, Evaluation, Kind, Program, Scope, Value, parse_seed, splitmix64,
};
use serde_json::{Value as Json, json};
use std::{collections::BTreeMap, env, fs, process::ExitCode};

type Result<T> = std::result::Result<T, String>;

fn expand(input: &mut Json) -> Result<()> {
    match input {
        Json::Object(m) if m.len() == 1 && m.contains_key("$range") => {
            let n = m["$range"].as_u64().ok_or("invalid $range")?;
            *input = Json::Array((0..n).map(Json::from).collect())
        }
        Json::Object(m) if m.len() == 1 && m.contains_key("$repeat") => {
            let spec = m["$repeat"]
                .as_array()
                .filter(|a| a.len() == 2)
                .ok_or("invalid $repeat")?;
            let s = spec[0].as_str().ok_or("invalid $repeat text")?;
            let n = spec[1].as_u64().ok_or("invalid $repeat count")?;
            *input = Json::String(s.repeat(n as usize))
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

fn context(c: &Json, expr: bool) -> Result<Check> {
    let kind = match c["kind"]
        .as_str()
        .unwrap_or(if expr { "condition" } else { "template" })
    {
        "template" => Kind::Template,
        "condition" => Kind::Condition,
        "option_when" => Kind::OptionWhen,
        "capture_when" => Kind::CaptureWhen,
        "transform_when" => Kind::TransformWhen,
        "transform" => Kind::Transform,
        other => return Err(format!("unknown check kind {other}")),
    };
    if kind == Kind::Transform && !matches!(c["part"].as_str(), None | Some("find" | "replace")) {
        return Err("unknown transform part".into());
    }
    let list = |name: &str| serde_json::from_value(c[name].clone()).map_err(|e| e.to_string());
    Ok(Check {
        kind,
        wrapper: c["wrapper"].as_bool().unwrap_or(false),
        chat_vars: list("chatVars")?,
        choice_options: list("choiceOptions")?,
    })
}

fn scope(seed: u64, defaults: &Json, inputs: &Json) -> Result<Scope> {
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
                "choices" => scope.choices = v,
                "picks" => match Value::from(v) {
                    Value::Map(ref m) => scope.picks = Some((**m).clone()),
                    _ => return Err("invalid picks".into()),
                },
                "chatTypes" => {
                    scope.chat_types = serde_json::from_value(v).map_err(|e| e.to_string())?
                }
                "turnTypes" => {
                    scope.turn_types = serde_json::from_value(v).map_err(|e| e.to_string())?
                }
                "draws_before" => scope.draws = v.as_u64().ok_or("invalid draws_before")? as usize,
                "loops_before" => scope.loops = v.as_u64().ok_or("invalid loops_before")? as usize,
                _ => scope.set_root(&k, v),
            }
        }
    }
    Ok(scope)
}

fn diagnostic(d: &Diagnostic) -> Json {
    json!({"code":d.code,"pos":{"line":d.pos.line,"col":d.pos.col,"offset":d.pos.offset},"data":{"limit":d.limit}})
}

fn field(key: &str, expect: &Json, e: &Evaluation, s: &Scope) -> Result<Json> {
    Ok(match key {
        "output" => json!(e.output),
        "output_length" => json!(e.output.len()),
        "value" => e.value.as_ref().ok_or("no result value")?.json(),
        "diagnostics" => Json::Array(e.diagnostics.iter().map(diagnostic).collect()),
        "writes" => Json::Array(
            e.writes
                .iter()
                .map(|w| json!({"target":w.target,"value":w.value.json(),"staged":w.staged}))
                .collect(),
        ),
        "draws" if expect.is_number() => json!(e.draws.len()),
        "draws" => Json::Array(
            e.draws
                .iter()
                .map(|d| json!({"index":d.index,"fn":d.function,"result":d.result.json(),"u":d.u}))
                .collect(),
        ),
        "picks" => Json::Array(
            e.picks
                .iter()
                .map(|(k, v)| json!({"key":k,"value":v.json()}))
                .collect(),
        ),
        "reads" => Json::Array(
            e.reads
                .iter()
                .map(|(k, v)| json!({"path":k,"value":v.json()}))
                .collect(),
        ),
        "chat_after" => s.roots["chat"].json(),
        "turn_after" => s.roots["turn"].json(),
        "picks_after" => Json::Object(
            s.picks
                .iter()
                .flatten()
                .map(|(k, v)| (k.clone(), v.json()))
                .collect(),
        ),
        "run_draws" => json!(s.draws),
        "limit" => json!(e.limit),
        _ => return Err(format!("unknown expectation {key}")),
    })
}

// Trace records may specify a subset of fields. Values (including nested maps)
// must still match exactly. JSON has only one numeric type in the language.
fn equal(a: &Json, b: &Json) -> bool {
    match (a, b) {
        (Json::Number(a), Json::Number(b)) => a.as_f64() == b.as_f64(),
        (Json::Array(a), Json::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| equal(x, y))
        }
        (Json::Object(a), Json::Object(b)) => {
            a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|x| equal(v, x)))
        }
        _ => a == b,
    }
}

fn compare(key: &str, want: &Json, got: &Json) -> bool {
    if !matches!(key, "diagnostics" | "draws" | "writes" | "reads" | "picks") || !want.is_array() {
        return equal(want, got);
    }
    let (Some(a), Some(b)) = (want.as_array(), got.as_array()) else {
        return false;
    };
    a.len() == b.len()
        && a.iter().zip(b).all(|(w, g)| {
            let Some(fields) = w.as_object() else {
                return false;
            };
            fields.iter().all(|(k, v)| match (key, k.as_str()) {
                ("diagnostics", "data") => v
                    .get("limit")
                    .is_none_or(|limit| g["data"]["limit"] == *limit),
                ("diagnostics", "pos") => v
                    .as_object()
                    .is_some_and(|pos| pos.iter().all(|(k, v)| g["pos"].get(k) == Some(v))),
                _ => g.get(k).is_some_and(|actual| equal(v, actual)),
            })
        })
}

fn brief(v: &Json) -> String {
    let mut s = v.to_string();
    if s.len() > 500 {
        s.truncate(s.floor_char_boundary(500));
        s.push('…')
    }
    s
}

fn check(row: &Json, defaults: &Json, kind: &str) -> Result<()> {
    let seed = row
        .get("seed")
        .unwrap_or(&defaults["seed"])
        .as_str()
        .and_then(parse_seed)
        .ok_or("invalid seed")?;
    let mut expected = row["expect"].as_object().ok_or("missing expect")?.clone();
    let mut failures = vec![];
    let mut record = |k: &str, w: &Json, g: Json| {
        if !compare(k, w, &g) {
            failures.push(format!("{k} expected {} got {}", brief(w), brief(&g)))
        }
    };
    if kind == "rng" {
        let (x, u) = splitmix64(seed, row["k"].as_u64().ok_or("missing k")?);
        for (k, w) in &expected {
            record(
                k,
                w,
                match k.as_str() {
                    "x" => json!(format!("0x{x:016x}")),
                    "u" => json!(u),
                    _ => return Err(format!("unknown rng field {k}")),
                },
            );
        }
    } else {
        if !matches!(kind, "template" | "expr") {
            return Err(format!("unknown kind {kind}"));
        }
        let mut s = scope(seed, defaults, &row["inputs"])?;
        let c = context(&row["check"], kind == "expr")?;
        let source = row["template"].as_str().ok_or("missing template")?;
        let result = match Program::parse(
            row["id"].as_str().unwrap_or_default(),
            source,
            &c,
            kind == "expr",
        ) {
            Ok(p) => s.run(&p),
            Err(diagnostics) => Evaluation {
                diagnostics,
                ..Evaluation::default()
            },
        };
        expected.entry("diagnostics").or_insert(json!([]));
        for (k, w) in &expected {
            record(k, w, field(k, w, &result, &s)?)
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join(" | "))
    }
}

fn run() -> Result<bool> {
    let path = env::args_os()
        .nth(1)
        .ok_or("usage: logic-table PATH/TO/logic-cases.json")?;
    let table: Json = serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    if table["format"] != "mors.logic.cases" || table["version"] != "0.1" {
        return Err("expected mors.logic.cases 0.1".into());
    }
    let rows = table["rows"]
        .as_array()
        .filter(|r| !r.is_empty())
        .ok_or("no rows")?;
    let mut counts = BTreeMap::new();
    let mut passed = 0;
    for row in rows {
        let kind = row["kind"].as_str().unwrap_or("template");
        let (ok, total) = counts.entry(kind).or_insert((0, 0));
        *total += 1;
        match check(row, &table["defaults"], kind) {
            Ok(()) => {
                *ok += 1;
                passed += 1
            }
            Err(e) => println!("FAIL {} {e}", row["id"].as_str().unwrap_or("<missing id>")),
        }
    }
    for (kind, (ok, total)) in counts {
        println!("{kind} {ok}/{total}")
    }
    println!("total {passed}/{}", rows.len());
    Ok(passed == rows.len())
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_wrong_results_and_unexpected_warnings() {
        let defaults = json!({"seed":"0","roots":{}});
        for row in [
            json!({"template":"{{null}}","expect":{"output":"null"}}),
            json!({"template":"{{1/0}}","expect":{"output":""}}),
            json!({"template":"{{1/0}}","expect":{"diagnostics":[{"code":"logic.type","pos":{"col":3}}]}}),
            json!({"template":"{{#set chat.m.a=1}}","expect":{"chat_after":{"m":{}}}}),
            json!({"template":"{{random(1)}}","expect":{"draws":[{"result":"1"}]}}),
            json!({"template":"{{random(1)}}","inputs":{"draws_before":10000},"expect":{"diagnostics":[{"code":"logic.limit","data":{"limit":"loops"}}]}}),
        ] {
            assert!(check(&row, &defaults, "template").is_err(), "{row}")
        }
    }
    #[test]
    fn compares_only_normative_diagnostic_data() {
        let defaults = json!({"seed":"0","roots":{}});
        let row = json!({"template":"{{foo}}","expect":{"diagnostics":[{"code":"logic.parse","pos":{"col":3},"data":{"check":"unused"}}]}});
        check(&row, &defaults, "template").unwrap();
    }
}
