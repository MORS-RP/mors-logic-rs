//! Runner for mors.logic.cases 0.1. Row ids are only labels for failures.
use mors_logic::{
    Check, Diagnostic, Evaluation, Kind, Program, Scope, Value, parse_seed, splitmix64,
};
use serde_json::{Value as Json, json};
use std::{collections::BTreeMap, env, fs, process::ExitCode};

type Result<T> = std::result::Result<T, String>;

mod compare;
mod fixture;
use compare::compare;
use fixture::{context, scope, validate};

// The fixture distinguishes pick keys from root paths. Keep first-read
// order and count repeated snapshots until the value at a path changes.
fn reads(e: &Evaluation) -> Json {
    let mut records: Vec<Json> = Vec::new();
    let mut latest: BTreeMap<&str, (usize, &Value)> = BTreeMap::new();
    for (path, v) in &e.reads {
        if let Some(&(i, last)) = latest.get(path.as_str())
            && last == v
        {
            let count = records[i]["count"].as_u64().unwrap();
            records[i]["count"] = json!(count + 1);
            continue;
        }
        let mut r = json!({"value":v.json(),"count":1});
        if let Some(key) = path
            .strip_prefix("picks[")
            .and_then(|p| p.strip_suffix(']'))
        {
            r["pick"] = serde_json::from_str(key).expect("held pick keys are JSON strings");
        } else {
            r["path"] = json!(path)
        }
        latest.insert(path, (records.len(), v));
        records.push(r);
    }
    Json::Array(records)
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
        "reads" => reads(e),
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

fn brief(v: &Json) -> String {
    let mut s = v.to_string();
    if s.len() > 500 {
        s.truncate(s.floor_char_boundary(500));
        s.push('…')
    }
    s
}

#[derive(Debug)]
enum Outcome {
    Passed,
    Failed(String),
}

fn check(row: &Json, defaults: &Json, kind: &str) -> Result<Outcome> {
    validate(row, kind)?;
    let seed = row
        .get("seed")
        .unwrap_or(&defaults["seed"])
        .as_str()
        .and_then(parse_seed)
        .ok_or("invalid seed")?;
    let mut expected = row["expect"].as_object().ok_or("missing expect")?.clone();
    let mut failures = vec![];
    let record = |failures: &mut Vec<String>, k: &str, w: &Json, g: Json| {
        if !compare(k, w, &g) {
            failures.push(format!("{k} expected {} got {}", brief(w), brief(&g)))
        }
    };
    if kind == "rng" {
        let (x, u) = splitmix64(seed, row["k"].as_u64().ok_or("missing k")?);
        for (k, w) in &expected {
            record(
                &mut failures,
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
        let result = match Program::parse("", source, &c, kind == "expr") {
            Ok(p) => s.run(&p),
            Err(diagnostics) => Evaluation {
                diagnostics,
                ..Evaluation::default()
            },
        };
        if let Some(id) = result.missing_choices.first() {
            return Err(format!(
                "missing inputs.choices for evaluated option {id:?}"
            ));
        }
        expected.entry("diagnostics").or_insert(json!([]));
        for (k, w) in &expected {
            if k == "value" && result.value.is_none() {
                failures.push("expected expression value, got no result".into());
            } else {
                record(&mut failures, k, w, field(k, w, &result, &s)?)
            }
        }
    }
    if failures.is_empty() {
        Ok(Outcome::Passed)
    } else {
        Ok(Outcome::Failed(failures.join(" | ")))
    }
}

fn run() -> Result<ExitCode> {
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
    let mut ids = std::collections::BTreeSet::new();
    let (mut passed, mut invalid) = (0, 0);
    for (index, row) in rows.iter().enumerate() {
        let kind = row["kind"].as_str().unwrap_or("template");
        let id = row["id"].as_str().unwrap_or("<missing>");
        let outcome = if !row["id"].is_string() {
            Err("missing or non-string id".into())
        } else if !ids.insert(id) {
            Err("duplicate id".into())
        } else if row.get("kind").is_some() && !matches!(kind, "rng" | "expr") {
            Err("kind must be expr, rng or omitted".into())
        } else {
            check(row, &table["defaults"], kind)
        };
        let result = match outcome {
            Ok(valid) => valid,
            Err(reason) => {
                invalid += 1;
                println!("CASE ERROR row {} {id} {reason}", index + 1);
                continue;
            }
        };
        let (ok, total) = counts.entry(kind).or_insert((0, 0));
        *total += 1;
        match result {
            Outcome::Passed => {
                *ok += 1;
                passed += 1
            }
            Outcome::Failed(reason) => println!("FAIL {id} {reason}"),
        }
    }
    for (kind, (ok, total)) in counts {
        println!("{kind} {ok}/{total}")
    }
    let valid = rows.len() - invalid;
    println!("total {passed}/{valid}");
    if invalid > 0 {
        println!("case errors {invalid}");
        Ok(ExitCode::from(2))
    } else if passed == valid {
        Ok(ExitCode::SUCCESS)
    } else {
        Ok(ExitCode::FAILURE)
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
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
            assert!(
                matches!(check(&row, &defaults, "template"), Ok(Outcome::Failed(_))),
                "{row}"
            )
        }
    }
    #[test]
    fn compares_only_normative_diagnostic_data() {
        let defaults = json!({"seed":"0","roots":{}});
        let row = json!({"template":"{{foo}}","expect":{"diagnostics":[{"code":"logic.parse","pos":{"col":3},"data":{"check":"unused"}}]}});
        assert!(matches!(
            check(&row, &defaults, "template"),
            Ok(Outcome::Passed)
        ));
    }
}
