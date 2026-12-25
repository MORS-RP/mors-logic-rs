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
            {"id":"repeat","template":"{{1}}","expect":{"output":"1"}},
            {"id":"repeat","template":"{{2}}","expect":{"output":"2"}},
            {"id":"overflow","template":"","inputs":{"opt":{"n":"OUT_OF_RANGE"}},"expect":{}},
            {"id":"unknown-row","template":"","extra":true,"expect":{}},
            {"id":"unknown-input","template":"","inputs":{"custom":{}},"expect":{}},
            {"id":"unknown-check","template":"","check":{"custom":true},"expect":{}},
            {"id":"unknown-expect","template":"","expect":{"extra":0}},
            {"id":"no-template","expect":{}},
            {"id":"no-expect","template":""},
            {"template":"","expect":{}},
            {"id":"no-k","kind":"rng","seed":"1","expect":{}},
            {"id":"no-seed","kind":"rng","k":0,"expect":{}},
            {"id":"bad-seed","template":"","seed":"-1","expect":{}},
            {"id":"bad-root","template":"","inputs":{"turn":[]},"expect":{}},
            {"id":"bad-type","template":"","inputs":{"chatTypes":{"x":"invalid"}},"expect":{}},
            {"id":"unknown-choice","template":"{{choice_text('s')}}","expect":{}},
            {"id":"mismatch","template":"{{1}}","expect":{"output":"2"}},
            {"id":"positions","template":"{{user}}{{user}}","expect":{"reads":[
                {"path":"user","pos":{"line":1,"col":3,"offset":2},"count":1},
                {"path":"user","pos":{"line":1,"col":11,"offset":10}}
            ]}},
            {"id":"trace","template":"{{#each i in [1,2]}}{{user}}{{pick([1], 'x')}}{{/each}}",
                "inputs":{"picks":{"x":1}},
                "expect":{"reads":[{"path":"user","value":"U","count":2},{"pick":"x","value":1,"count":2}]}}
        ]
    });
    // Construct the raw JSON number without first converting it to an f64.
    std::fs::write(
        &path,
        table.to_string().replace("\"OUT_OF_RANGE\"", "1e400"),
    )
    .unwrap();
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_logic-table"))
        .arg(&path)
        .output()
        .unwrap();
    std::fs::remove_file(path).unwrap();
    let out = String::from_utf8(run.stdout).unwrap();
    assert_eq!(run.status.code(), Some(2), "{out}");
    assert_eq!(out.matches("CASE ERROR").count(), 16, "{out}");
    assert_eq!(out.matches("repeat duplicate id").count(), 2, "{out}");
    assert!(out.contains("overflow number out of range"), "{out}");
    assert_eq!(out.matches("FAIL ").count(), 1, "{out}");
    assert!(
        out.contains("FAIL mismatch output") && out.contains("total 2/3"),
        "{out}"
    );
}
