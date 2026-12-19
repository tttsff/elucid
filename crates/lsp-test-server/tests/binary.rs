#[test]
fn help_prints_usage() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_engine-lsp-test-server"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("Usage:"), "{text}");
}
