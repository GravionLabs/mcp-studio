use std::process::Command;

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_mcp-studio-cli"))
}

#[test]
fn version_prints_the_workspace_version() {
    let output = cli().arg("--version").output().expect("run the binary");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("utf-8 stdout");
    assert_eq!(stdout, "mcp-studio-cli 0.1.0\n");
}

#[test]
fn help_lists_the_program_name() {
    let output = cli().arg("--help").output().expect("run the binary");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("utf-8 stdout");
    assert!(stdout.contains("Usage: mcp-studio-cli"));
}
