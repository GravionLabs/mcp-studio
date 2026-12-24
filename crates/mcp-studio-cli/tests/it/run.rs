//! `run`: the built program with the fixture files against the reference server.

use std::{
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

use serde_json::json;
use tempfile::TempDir;

use crate::support::{command, server_binary};

/// A servers file with a marker on the command line of its server, by which a test can tell whether
/// a process of it is left.
pub(crate) struct Servers {
    pub(crate) dir: TempDir,
    marker: String,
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
