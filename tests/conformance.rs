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
