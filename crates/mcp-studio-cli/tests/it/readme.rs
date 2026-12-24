//! The README section "Run flows in CI": its files and commands, run as they are written there
//! against the reference server.

use std::{path::Path, process::Output};

use serde_json::Value;

use crate::support::{command, server_binary};

fn section() -> String {
    let readme =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../README.md"))
            .expect("the README");
    // A checkout may have Windows line ends.
    let readme = readme.replace("\r\n", "\n");
    let (_, rest) = readme
        .split_once("\n## Run flows in CI\n")
        .expect("the section");
    rest.split("\n## ").next().unwrap().to_owned()
}

/// The fenced blocks of a language.
fn blocks<'a>(section: &'a str, language: &str) -> Vec<&'a str> {
    section
        .split(&format!("\n```{language}\n"))
        .skip(1)
        .map(|rest| rest.split("\n```").next().unwrap())
        .collect()
}

fn without_durations(mut report: Value) -> Value {
    for step in report["steps"].as_array_mut().expect("steps") {
        assert!(step["durationMs"].is_u64(), "{step}");
        step["durationMs"] = Value::Null;
    }
    report
}

#[test]
fn the_example_of_the_readme_runs_and_prints_what_it_shows() {
    let section = section();
    let json = blocks(&section, "json");
    let (servers, shown) = (json[0], json[1]);
    let dir = tempfile::tempdir().expect("a temporary directory");
    std::fs::write(dir.path().join("servers.json"), servers).expect("write the servers file");
    std::fs::write(dir.path().join("flow.yaml"), blocks(&section, "yaml")[0])
        .expect("write the flow");

    // The servers file names the reference server without a path.
    let binaries = server_binary().parent().unwrap().to_path_buf();
    let path = std::env::join_paths(
        std::iter::once(binaries).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .expect("a PATH");

    let mut variables = Vec::new();
    let mut outputs: Vec<Output> = Vec::new();
    for line in blocks(&section, "sh")[0].lines() {
        if let Some(assignment) = line.strip_prefix("export ") {
            variables.push(assignment.split_once('=').expect("name=value"));
            continue;
        }
        let arguments = line
            .strip_prefix("mcp-studio-cli ")
            .unwrap_or_else(|| panic!("not a command of the program: {line}"));
        let output = command(env!("CARGO_BIN_EXE_mcp-studio-cli"))
            .args(arguments.split_whitespace())
            .current_dir(dir.path())
            .env("PATH", &path)
            .envs(variables.iter().copied())
            .output()
            .expect("run the binary");
        assert!(
            output.status.success(),
            "{line}: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        outputs.push(output);
    }

    assert_eq!(outputs.len(), 2, "a command for each format");
    let text = String::from_utf8_lossy(&outputs[0].stdout);
    assert!(text.contains("output answer: hello"), "{text}");
    let printed: Value = serde_json::from_slice(&outputs[1].stdout).expect("JSON");
    let shown: Value = serde_json::from_str(shown).expect("the shown JSON");
    assert_eq!(without_durations(printed), without_durations(shown));
}
