//! `run`: the built program with the fixture files against the reference server.

use std::{
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

use serde_json::{json, Value};
use tempfile::TempDir;

use crate::support::{command, server_binary};

/// A servers file with a marker on the command line of its server, by which a test can tell whether
/// a process of it is left.
pub(crate) struct Servers {
    pub(crate) dir: TempDir,
    pub(crate) marker: String,
}

impl Servers {
    pub(crate) fn new(template: impl FnOnce(&Path, &str) -> String) -> Self {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let marker = format!(
            "marker-{}",
            dir.path().file_name().unwrap().to_string_lossy()
        );
        let text = template(dir.path(), &marker);
        std::fs::write(dir.path().join("servers.json"), text).expect("write the servers file");
        Self { dir, marker }
    }

    /// The fixture with the reference server.
    pub(crate) fn reference() -> Self {
        Self::new(|_, marker| {
            std::fs::read_to_string(fixture("servers.json.template"))
                .expect("the fixture")
                .replace("@SERVER@", &json!(server_binary()).to_string())
                .replace("@MARKER@", &json!(marker).to_string())
        })
    }

    pub(crate) fn json(definition: serde_json::Value) -> Self {
        Self::new(|_, _| json!({ "mcpServers": { "test": definition } }).to_string())
    }

    pub(crate) fn file(&self) -> PathBuf {
        self.dir.path().join("servers.json")
    }

    fn run_command(&self, flow: &str) -> Command {
        let mut run = command(env!("CARGO_BIN_EXE_mcp-studio-cli"));
        run.arg("run")
            .arg(fixture(flow))
            .arg("--servers")
            .arg(self.file());
        run
    }

    fn run(&self, flow: &str, args: &[&str]) -> Output {
        self.run_command(flow)
            .args(args)
            .output()
            .expect("run the binary")
    }

    #[cfg(unix)]
    fn running(&self) -> bool {
        command("pgrep")
            .args(["-f", &self.marker])
            .output()
            .expect("pgrep")
            .status
            .success()
    }

    pub(crate) fn assert_no_server_left(&self) {
        #[cfg(unix)]
        assert!(!self.running(), "a server process is left: {}", self.marker);
        #[cfg(not(unix))]
        let _ = &self.marker;
    }
}

pub(crate) fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// The exit code, stdout and stderr.
pub(crate) fn parts(output: &Output) -> (Option<i32>, String, String) {
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn an_allowed_tool_step_succeeds_and_prints_the_step_and_the_output() {
    let servers = Servers::reference();

    let (code, stdout, stderr) = parts(&servers.run(
        "echo.yaml",
        &["--allow-tools", "--input", "message=hello = world"],
    ));

    assert_eq!(code, Some(0), "{stdout}{stderr}");
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("step call succeeded (") && l.ends_with(" ms)")),
        "{stdout}"
    );
    assert!(lines.contains(&"output answer: hello = world"), "{stdout}");
    assert_eq!(lines.last(), Some(&"status: succeeded"));
    assert_eq!(stderr, "");
    servers.assert_no_server_left();
}

#[test]
fn without_allow_tools_the_run_fails_and_names_the_flag() {
    let servers = Servers::reference();

    let (code, stdout, stderr) = parts(&servers.run("echo.yaml", &["--input", "message=hello"]));

    assert_eq!(code, Some(1), "{stdout}{stderr}");
    assert!(stdout.contains("step call failed ("), "{stdout}");
    assert!(stdout.contains("status: failed"), "{stdout}");
    assert!(!stdout.contains("output answer"), "{stdout}");
    assert!(stderr.contains("--allow-tools"), "{stderr}");
    servers.assert_no_server_left();
}

#[test]
fn a_failing_step_exits_1_and_the_text_shows_which_one() {
    let servers = Servers::reference();

    let (code, stdout, stderr) = parts(&servers.run("failing.yaml", &["--allow-tools"]));

    assert_eq!(code, Some(1), "{stdout}{stderr}");
    assert!(stdout.contains("step first succeeded"), "{stdout}");
    assert!(stdout.contains("step broken failed"), "{stdout}");
    assert!(stdout.contains("status: failed"), "{stdout}");
    assert!(stderr.contains("step `broken` failed"), "{stderr}");
    servers.assert_no_server_left();
}

/// The exit code, the one JSON object stdout holds, and stderr.
fn json_parts(output: &Output) -> (Option<i32>, Value, String) {
    let (code, stdout, stderr) = parts(output);
    assert_eq!(stdout.lines().count(), 1, "{stdout}{stderr}");
    let report =
        serde_json::from_str(&stdout).unwrap_or_else(|error| panic!("{error}: {stdout}{stderr}"));
    (code, report, stderr)
}

/// The entry of a step in a JSON report.
fn step<'a>(report: &'a Value, id: &str) -> &'a Value {
    report["steps"]
        .as_array()
        .expect("steps")
        .iter()
        .find(|step| step["id"] == id)
        .unwrap_or_else(|| panic!("no step {id} in {report}"))
}

fn step_ids(report: &Value) -> Vec<&str> {
    report["steps"]
        .as_array()
        .expect("steps")
        .iter()
        .map(|step| step["id"].as_str().expect("an id"))
        .collect()
}

#[test]
fn json_output_holds_the_status_the_outputs_and_every_step() {
    let servers = Servers::reference();

    let (code, report, stderr) = json_parts(&servers.run(
        "echo.yaml",
        &[
            "--allow-tools",
            "--input",
            "message=hello",
            "--format",
            "json",
        ],
    ));

    assert_eq!(code, Some(0), "{report}{stderr}");
    assert_eq!(stderr, "");
    assert_eq!(report["version"], 1);
    assert_eq!(report["status"], "succeeded");
    assert_eq!(report["error"], Value::Null);
    assert_eq!(report["outputs"], json!({ "answer": "hello" }));
    // The inputs and the outputs of a flow are steps of its run.
    assert_eq!(step_ids(&report), ["inputs", "call", "outputs"], "{report}");
    let call = step(&report, "call");
    assert_eq!(call["status"], "succeeded");
    assert!(call["durationMs"].is_u64(), "{report}");
    assert_eq!(call["error"], Value::Null);
    assert_eq!(call["output"]["result"], "hello");
    servers.assert_no_server_left();
}

#[test]
fn json_output_of_a_failed_run_holds_the_error_of_the_failing_step() {
    let servers = Servers::reference();

    let (code, report, stderr) =
        json_parts(&servers.run("failing.yaml", &["--allow-tools", "--format", "json"]));

    assert_eq!(code, Some(1), "{report}{stderr}");
    assert_eq!(report["status"], "failed");
    assert!(
        report["error"].as_str().unwrap().contains("step `broken`"),
        "{report}"
    );
    assert_eq!(report["outputs"], Value::Null);
    assert_eq!(step_ids(&report), ["first", "broken"], "{report}");
    assert_eq!(step(&report, "first")["status"], "succeeded");
    let broken = step(&report, "broken");
    assert_eq!(broken["status"], "failed");
    assert!(!broken["error"].as_str().unwrap().is_empty(), "{report}");
    servers.assert_no_server_left();
}

#[test]
fn json_output_of_a_denied_run_keeps_the_hint_off_stdout() {
    let servers = Servers::reference();

    let (code, report, stderr) = json_parts(&servers.run(
        "echo.yaml",
        &["--input", "message=hello", "--format", "json"],
    ));

    assert_eq!(code, Some(1), "{report}{stderr}");
    assert_eq!(report["status"], "failed");
    assert!(report["error"].is_string(), "{report}");
    assert!(stderr.contains("--allow-tools"), "{stderr}");
}

#[test]
fn json_output_masks_secrets_and_keeps_warnings_off_stdout() {
    let servers = Servers::new(|_, _| {
        json!({ "mcpServers": { "test": {
            "command": server_binary(),
            "env": { "API_TOKEN": "keyring:my-token", "API_KEY": "clear-text-value" }
        } } })
        .to_string()
    });

    let output = servers
        .run_command("echo.yaml")
        .args([
            "--allow-tools",
            "--format",
            "json",
            "--input",
            "message=stored\"value clear-text-value model-key-value",
        ])
        .env("MCP_STUDIO_SECRET_MY_TOKEN", "stored\"value")
        .env("ANTHROPIC_API_KEY", "model-key-value")
        .output()
        .expect("run the binary");

    let (code, report, stderr) = json_parts(&output);
    assert_eq!(code, Some(0), "{report}{stderr}");
    assert_eq!(report["outputs"]["answer"], "•••••••• •••••••• ••••••••");
    let text = report.to_string();
    for value in ["stored", "clear-text-value", "model-key-value"] {
        assert!(!text.contains(value), "{value} is in {text}");
        assert!(!stderr.contains(value), "{value} is in {stderr}");
    }
    assert!(stderr.contains("warning:"), "{stderr}");
}

/// Exit code 2, nothing on stdout, and stderr with every one of `named`.
pub(crate) fn assert_config_error(output: &Output, named: &[&str]) {
    let (code, stdout, stderr) = parts(output);
    assert_eq!(code, Some(2), "{stdout}{stderr}");
    assert_eq!(stdout, "");
    for name in named {
        assert!(stderr.contains(name), "{name} is missing in {stderr}");
    }
}

#[test]
fn a_flow_that_names_an_unknown_server_exits_2() {
    let servers = Servers::reference();
    let output = servers.run("unknown-server.yaml", &["--allow-tools"]);
    assert_config_error(&output, &["\"nowhere\""]);
    // Before a run there is no report, also when one was asked for.
    let output = servers.run("unknown-server.yaml", &["--format", "json"]);
    assert_config_error(&output, &["\"nowhere\""]);
}

#[test]
fn an_invalid_yaml_exits_2() {
    let servers = Servers::reference();
    let output = servers.run("invalid-yaml.txt", &[]);
    assert_config_error(&output, &["invalid-yaml.txt", "line"]);
}

#[test]
fn an_unreadable_file_exits_2() {
    let servers = Servers::reference();
    assert_config_error(&servers.run("absent.yaml", &[]), &["absent.yaml"]);

    std::fs::remove_file(servers.file()).expect("remove the servers file");
    let output = servers.run("echo.yaml", &["--input", "message=x"]);
    assert_config_error(&output, &["servers.json"]);
}

#[test]
fn a_wrong_input_exits_2() {
    let servers = Servers::reference();
    assert_config_error(
        &servers.run("echo.yaml", &[]),
        &["message", "--input message="],
    );
    assert_config_error(
        &servers.run("echo.yaml", &["--input", "other=1"]),
        &["`other`"],
    );
    assert_config_error(
        &servers.run(
            "echo.yaml",
            &["--input", "message=a", "--input", "message=b"],
        ),
        &["more than once"],
    );
}

#[test]
fn a_missing_server_secret_exits_2_before_anything_starts() {
    let servers = Servers::json(json!({
        "command": "does-not-exist",
        "env": { "API_TOKEN": "keyring:my-token" }
    }));

    let output = servers.run("echo.yaml", &["--allow-tools", "--input", "message=x"]);

    assert_config_error(&output, &["MCP_STUDIO_SECRET_MY_TOKEN"]);
}

#[test]
fn a_missing_model_key_exits_2() {
    let servers = Servers::reference();
    assert_config_error(
        &servers.run("model.yaml", &[]),
        &["step `ask`", "ANTHROPIC_API_KEY"],
    );
}

#[cfg(unix)]
#[test]
fn secrets_reach_their_server_only_and_are_never_printed() {
    let servers = Servers::new(|dir, _| {
        json!({ "mcpServers": { "test": {
            "command": "sh",
            "args": ["-c", "env > \"$1\"; exec \"$0\"", server_binary(), dir.join("env.txt")],
            "env": { "API_TOKEN": "keyring:my-token", "API_KEY": "clear-text-value" }
        } } })
        .to_string()
    });

    let output = servers
        .run_command("echo.yaml")
        .args([
            "--allow-tools",
            "--input",
            "message=stored-value clear-text-value",
        ])
        .env("MCP_STUDIO_SECRET_MY_TOKEN", "stored-value")
        .env("MCP_STUDIO_SECRET_UNRELATED", "another-value")
        .output()
        .expect("run the binary");

    let (code, stdout, stderr) = parts(&output);
    assert_eq!(code, Some(0), "{stdout}{stderr}");
    assert!(
        stdout.contains("output answer: •••••••• ••••••••"),
        "{stdout}"
    );
    assert!(stderr.contains("warning:"), "{stderr}");
    assert!(stderr.contains("API_KEY"), "{stderr}");
    for value in ["stored-value", "clear-text-value"] {
        assert!(!stdout.contains(value) && !stderr.contains(value));
    }
    let env = std::fs::read_to_string(servers.dir.path().join("env.txt")).expect("the variables");
    assert!(env.contains("API_TOKEN=stored-value"), "{env}");
    assert!(!env.contains("MCP_STUDIO_SECRET_"), "{env}");
}

/// The server is started by a shell which leaves a process of its own behind; disconnecting only
/// ends the server.
#[cfg(unix)]
#[test]
fn what_a_server_started_is_ended_too() {
    use crate::support::wait_until;

    let servers = Servers::new(|dir, marker| {
        json!({ "mcpServers": { "test": {
            "command": "sh",
            "args": [
                "-c",
                "sleep 600 </dev/null >/dev/null 2>&1 & echo $! > \"$1\"; exec \"$0\" \"$2\"",
                server_binary(), dir.join("pid"), marker
            ]
        } } })
        .to_string()
    });

    let (code, stdout, stderr) =
        parts(&servers.run("echo.yaml", &["--allow-tools", "--input", "message=x"]));

    assert_eq!(code, Some(0), "{stdout}{stderr}");
    let pid = std::fs::read_to_string(servers.dir.path().join("pid")).expect("the process id");
    wait_until("the process the shell left to end", || {
        !command("kill")
            .args(["-0", pid.trim()])
            .output()
            .expect("kill")
            .status
            .success()
    });
    servers.assert_no_server_left();
}

#[test]
fn a_run_over_its_timeout_is_cancelled() {
    let servers = Servers::reference();

    let (code, stdout, stderr) =
        parts(&servers.run("slow.yaml", &["--allow-tools", "--timeout", "3"]));

    assert_eq!(code, Some(1), "{stdout}{stderr}");
    assert!(stdout.contains("status: cancelled"), "{stdout}");
    assert!(stderr.contains("--timeout"), "{stderr}");
    servers.assert_no_server_left();
}

#[cfg(unix)]
#[test]
fn ctrl_c_cancels_the_run_and_ends_the_server() {
    use crate::support::wait_until;

    let servers = Servers::reference();
    let run = servers
        .run_command("slow.yaml")
        .arg("--allow-tools")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run the binary");
    wait_until("the server to start", || servers.running());

    // The signal goes to the program only, so ending the server is up to it.
    let sent = command("kill")
        .args(["-INT", &run.id().to_string()])
        .status()
        .expect("kill");
    assert!(sent.success());

    let (code, stdout, stderr) = parts(&run.wait_with_output().expect("the program ends"));
    assert_eq!(code, Some(1), "{stdout}{stderr}");
    assert!(stdout.contains("status: cancelled"), "{stdout}");
    servers.assert_no_server_left();
}

/// The shell never answers `initialize`, so the run is still connecting when it is cancelled.
#[cfg(unix)]
#[test]
fn a_timeout_while_connecting_ends_what_was_started() {
    use crate::support::wait_until;

    let servers = Servers::new(|dir, _| {
        json!({ "mcpServers": { "test": {
            "command": "sh",
            "args": ["-c", "sleep 600 & echo $! > \"$0\"; wait", dir.join("pid")]
        } } })
        .to_string()
    });

    let (code, stdout, stderr) =
        parts(&servers.run("echo.yaml", &["--input", "message=x", "--timeout", "3"]));

    assert_eq!(code, Some(1), "{stdout}{stderr}");
    assert!(stdout.contains("status: cancelled"), "{stdout}");
    let pid = std::fs::read_to_string(servers.dir.path().join("pid")).expect("the process id");
    wait_until("the process the shell started to end", || {
        !command("kill")
            .args(["-0", pid.trim()])
            .output()
            .expect("kill")
            .status
            .success()
    });
}

#[test]
fn a_server_that_wants_a_sign_in_is_rejected_with_a_reason() {
    let mut server = command(server_binary())
        .args(["--oauth", "0"])
        .stdout(Stdio::piped())
        .spawn()
        .expect("start the server");
    let mut line = String::new();
    BufReader::new(server.stdout.take().expect("stdout"))
        .read_line(&mut line)
        .expect("the address");
    let url = line.trim().trim_start_matches("listening on ");
    let servers = Servers::json(json!({ "url": url }));

    let output = servers.run("echo.yaml", &["--input", "message=x"]);
    server.kill().expect("stop the server");
    server.wait().expect("the server ends");

    let (code, stdout, stderr) = parts(&output);
    assert_eq!(code, Some(1), "{stdout}{stderr}");
    assert!(stderr.contains("cannot sign in"), "{stderr}");
}

#[test]
fn a_failing_step_writes_the_junit_report_and_still_exits_1() {
    let servers = Servers::reference();
    let file = servers.dir.path().join("report.xml");

    let (code, stdout, stderr) = parts(&servers.run(
        "failing.yaml",
        &["--allow-tools", "--junit", file.to_str().unwrap()],
    ));

    assert_eq!(code, Some(1), "{stdout}{stderr}");
    assert!(stdout.contains("status: failed"), "{stdout}");
    let xml = std::fs::read_to_string(&file).expect("the report");
    let document = roxmltree::Document::parse(&xml).expect("XML");
    let suite = document.root_element();
    assert_eq!(suite.attribute("name"), Some("a step that fails"));
    assert_eq!(suite.attribute("failures"), Some("1"), "{xml}");
    assert_eq!(suite.attribute("errors"), Some("0"), "{xml}");
    let cases: Vec<_> = suite
        .children()
        .filter(|node| node.has_tag_name("testcase"))
        .collect();
    let failed: Vec<_> = cases
        .iter()
        .filter(|case| case.children().any(|node| node.has_tag_name("failure")))
        .map(|case| case.attribute("name"))
        .collect();
    assert_eq!(failed, [Some("broken")], "{xml}");
    assert!(cases
        .iter()
        .any(|case| case.attribute("name") == Some("first")));
    for case in &cases {
        let time = case.attribute("time").expect("a duration");
        assert!(time.parse::<f64>().is_ok(), "{time}");
    }
    servers.assert_no_server_left();
}

#[test]
fn a_junit_file_that_cannot_be_created_exits_2_and_runs_nothing() {
    let servers = Servers::reference();
    let file = servers.dir.path().join("no-such-directory/report.xml");

    let output = servers.run(
        "failing.yaml",
        &["--allow-tools", "--junit", file.to_str().unwrap()],
    );

    assert_config_error(&output, &["JUnit report", "report.xml"]);
}

/// `/dev/full` can be opened and refuses every write.
#[cfg(target_os = "linux")]
#[test]
fn a_junit_file_that_cannot_be_written_after_the_run_exits_2() {
    let servers = Servers::reference();

    let (code, stdout, stderr) =
        parts(&servers.run("failing.yaml", &["--allow-tools", "--junit", "/dev/full"]));

    assert_eq!(code, Some(2), "{stdout}{stderr}");
    assert!(stdout.contains("status: failed"), "{stdout}");
    assert!(stderr.contains("JUnit report"), "{stderr}");
}
