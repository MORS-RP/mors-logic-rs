use serde_json::Value as Json;

// JSON number equality here is deliberately distinct from Logic's coercion.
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

fn diagnostic(w: &Json, g: &Json) -> bool {
    w["code"] == g["code"]
        && w["data"]["limit"] == g["data"]["limit"]
        && w["pos"].as_object().is_none_or(|pos| {
            pos.iter()
                .all(|(k, v)| g["pos"].get(k).is_some_and(|actual| equal(v, actual)))
        })
}

// A row can specify only part of each position. Greedily matching a code-only
// record first can steal the only match for a later, more specific record.
// Find a one-to-one assignment by augmenting paths, keeping duplicates.
fn multiset(want: &[Json], got: &[Json]) -> bool {
    if want.iter().zip(got).all(|(w, g)| diagnostic(w, g)) {
        return true;
    }
    let mut owner = vec![None::<usize>; got.len()];
    for start in 0..want.len() {
        let mut via = vec![None; want.len()];
        let mut queue = std::collections::VecDeque::from([start]);
        let mut found = false;
        'search: while let Some(w) = queue.pop_front() {
            for (g, actual) in got.iter().enumerate() {
                if !diagnostic(&want[w], actual) {
                    continue;
                }
                if let Some(other) = owner[g] {
                    if via[other].is_none() {
                        via[other] = Some((w, g));
                        queue.push_back(other);
                    }
                } else {
                    let (mut current, mut slot) = (w, g);
                    loop {
                        owner[slot] = Some(current);
                        if current == start {
                            break;
                        }
                        (current, slot) = via[current].unwrap();
                    }
                    found = true;
                    break 'search;
                }
            }
        }
        if !found {
            return false;
        }
    }
    true
}

pub(super) fn compare(key: &str, want: &Json, got: &Json) -> bool {
    if key == "x" {
        return want
            .as_str()
            .and_then(mors_logic::parse_seed)
            .is_some_and(|word| got.as_str().and_then(mors_logic::parse_seed) == Some(word));
    }
    if !matches!(key, "diagnostics" | "draws" | "writes" | "reads" | "picks") || !want.is_array() {
        return equal(want, got);
    }
    let (Some(a), Some(b)) = (want.as_array(), got.as_array()) else {
        return false;
    };
    if a.len() != b.len() {
        return false;
    }
    if key == "diagnostics" {
        return multiset(a, b);
    }
    a.iter().zip(b).all(|(w, g)| {
        w.as_object().is_some_and(|fields| {
            fields.iter().all(|(k, v)| match g.get(k) {
                Some(actual) => equal(v, actual),
                None => key == "reads" && k == "count" && v.as_f64() == Some(1.0),
            })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn diagnostic_matching_is_unordered_with_partial_positions_and_duplicates() {
        let a = json!({"code":"logic.type","pos":{"line":1,"col":3,"offset":2}});
        let b = json!({"code":"logic.type","pos":{"line":1,"col":5,"offset":4}});
        let any = json!({"code":"logic.type","level":"annotation","message":"annotation"});
        let first = json!({"code":"logic.type","pos":{"col":3}});
        assert!(compare("diagnostics", &json!([any, first]), &json!([a, b])));
        assert!(compare(
            "diagnostics",
            &json!([first, first]),
            &json!([a, a])
        ));
        assert!(!compare(
            "diagnostics",
            &json!([first, first]),
            &json!([a, b])
        ));
        assert!(!compare("diagnostics", &json!([any]), &json!([a, b])));
        assert!(!compare(
            "diagnostics",
            &json!([{"code":"logic.limit","data":{"limit":"size"}}]),
            &json!([{"code":"logic.limit","data":{"limit":"depth"}}])
        ));
    }

    #[test]
    fn trace_records_are_ordered_and_values_are_exact() {
        let a = json!([{"value":1},{"value":{"x":2}}]);
        assert!(compare(
            "writes",
            &a,
            &json!([{"target":"chat.a","value":1.0},{"value":{"x":2}}])
        ));
        assert!(!compare(
            "writes",
            &a,
            &json!([{"value":{"x":2}},{"value":1}])
        ));
        assert!(!compare(
            "writes",
            &a,
            &json!([{"value":1},{"value":{"x":2,"extra":null}}])
        ));
    }
}
