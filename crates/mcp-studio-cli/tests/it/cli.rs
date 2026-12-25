use std::process::Command;

use crate::support::command;

fn cli() -> Command {
    command(env!("CARGO_BIN_EXE_mcp-studio-cli"))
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

#[test]
fn run_help_documents_every_option_and_the_exit_codes() {
    let output = cli()
        .args(["run", "--help"])
        .output()
        .expect("run the binary");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("utf-8 stdout");
    for text in [
        "<FLOW.YAML>",
        "--servers <FILE>",
        "--input <KEY=VALUE>",
        "--allow-tools",
        "--timeout <SECONDS>",
        "--format <FORMAT>",
        "[possible values: text, json]",
        "JSON output:",
        "Exit codes:",
        "0  the run succeeded",
        "1  the run failed or was cancelled",
        "2  usage or configuration error",
    ] {
        assert!(stdout.contains(text), "{text} is missing in {stdout}");
    }
}

#[test]
fn test_help_documents_every_option_and_the_exit_codes() {
    let output = cli()
        .args(["test", "--help"])
        .output()
        .expect("run the binary");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("utf-8 stdout");
    for text in [
        "<SUITE.YAML>",
        "--servers <FILE>",
        "--model <PROVIDER:MODEL>",
        "--format <FORMAT>",
        "text, json",
        "--timeout <SECONDS>",
        "--ollama-url <URL>",
        "--openai-url <URL>",
        "Exit codes:",
        "0  every case passed",
        "1  a case failed",
        "2  usage or configuration error",
    ] {
        assert!(stdout.contains(text), "{text} is missing in {stdout}");
    }
}

#[test]
fn a_wrong_call_is_a_usage_error() {
    for args in [
        vec![],
        vec!["run"],
        vec!["run", "flow.yaml"],
        vec!["run", "f", "--servers", "s", "--input", "novalue"],
        vec!["run", "f", "--servers", "s", "--timeout", "0"],
        vec!["test", "suite.yaml", "--servers", "s"],
        vec![
            "test",
            "s",
            "--servers",
            "s",
            "--model",
            "m",
            "--format",
            "xml",
        ],
        vec![
            "test",
            "s",
            "--servers",
            "s",
            "--model",
            "m",
            "--timeout",
            "0",
        ],
    ] {
        let output = cli().args(&args).output().expect("run the binary");
        assert_eq!(output.status.code(), Some(2), "{args:?}");
    }
}

#[test]
fn compare_help_documents_every_option_and_the_exit_codes() {
    let output = cli()
        .args(["compare", "--help"])
        .output()
        .expect("run the binary");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("utf-8 stdout");
    for text in [
        "<BASELINE>",
        "--servers <FILE>",
        "--server <NAME>",
        "--fail-on <FAIL_ON>",
        "breaking, unknown, any",
        "--allow-tools",
        "--format <FORMAT>",
        "text, json",
        "--junit <FILE>",
        "--write",
        "--timeout <SECONDS>",
        "Exit codes:",
        "0  no change that counts",
        "1  at least one change that counts",
        "2  the comparison could not be made",
    ] {
        assert!(stdout.contains(text), "{text} is missing in {stdout}");
    }
}
