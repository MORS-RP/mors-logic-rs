#[test]
fn reference_table() {
    let status = std::process::Command::new(env!("CARGO_BIN_EXE_logic-table"))
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/logic-cases.json"
        ))
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn format_errors_do_not_count_as_engine_failures_or_passes() {
    let path = std::env::temp_dir().join(format!("mors-cases-{}.json", std::process::id()));
    let table = serde_json::json!({
        "format":"mors.logic.cases","version":"0.1","defaults":{"seed":"1","roots":{"char":"C","user":"U"}},
        "rows":[
            {"id":"ok","template":"{{1}}","expect":{"output":"1"}},
            {"id":"ok","template":"{{2}}","expect":{"output":"2"}},
            {"id":"bad-seed","template":"","seed":"-1","expect":{}},
            {"id":"bad-root","template":"","inputs":{"turn":[]},"expect":{}},
            {"id":"bad-type","template":"","inputs":{"chatTypes":{"x":"invalid"}},"expect":{}},
            {"id":"unknown-choice","template":"{{choice_text('s')}}","expect":{}},
            {"id":"mismatch","template":"{{1}}","expect":{"output":"2"}},
            {"id":"trace","template":"{{user}}{{pick([1], 'x')}}{{user}}{{pick([1], 'x')}}",
                "inputs":{"picks":{"x":1}},
                "expect":{"reads":[{"path":"user","value":"U","count":2},{"pick":"x","value":1,"count":2}]}}
        ]
    });
    std::fs::write(&path, table.to_string()).unwrap();
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_logic-table"))
        .arg(&path)
        .output()
        .unwrap();
    std::fs::remove_file(path).unwrap();
    let out = String::from_utf8(run.stdout).unwrap();
    assert_eq!(run.status.code(), Some(2), "{out}");
    assert_eq!(out.matches("CASE ERROR").count(), 5, "{out}");
    assert_eq!(out.matches("FAIL ").count(), 1, "{out}");
    assert!(
        out.contains("FAIL mismatch output") && out.contains("total 2/3"),
        "{out}"
    );
}
