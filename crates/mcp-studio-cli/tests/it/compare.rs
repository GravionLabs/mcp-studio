//! `compare`: the built program with baseline files against the reference server.

use std::{path::PathBuf, process::Output};

use serde_json::{json, Value};

use crate::{
    run::{parts, Servers},
    support::{command, server_binary},
};

fn baseline_file(servers: &Servers) -> PathBuf {
    servers.dir.path().join("baseline.json")
}

fn compare_with(servers: &Servers, args: &[&str], env: &[(&str, &str)]) -> Output {
    command(env!("CARGO_BIN_EXE_mcp-studio-cli"))
        .arg("compare")
        .arg(baseline_file(servers))
        .arg("--servers")
        .arg(servers.file())
        .args(args)
        .envs(env.iter().copied())
        .output()
        .expect("run the binary")
}

fn compare(servers: &Servers, args: &[&str]) -> (Option<i32>, String, String) {
    parts(&compare_with(servers, args, &[]))
}

fn read(servers: &Servers) -> Value {
    let text = std::fs::read_to_string(baseline_file(servers)).expect("the baseline");
    serde_json::from_str(&text).expect("JSON")
}

fn save(servers: &Servers, baseline: &Value) {
    std::fs::write(baseline_file(servers), baseline.to_string()).expect("write the baseline");
}

/// The reference server with the baseline `--write` saved of it.
fn written() -> Servers {
    let servers = Servers::reference();
    let (code, stdout, stderr) = compare(&servers, &["--write"]);
    assert_eq!(code, Some(0), "{stdout}{stderr}");
    assert!(stdout.contains("wrote "), "{stdout}");
    servers.assert_no_server_left();
    servers
}

fn edit(servers: &Servers, change: impl FnOnce(&mut Value)) {
    let mut baseline = read(servers);
    change(&mut baseline);
    save(servers, &baseline);
}

/// A tool the server does not have: comparing finds it removed, which breaks clients.
fn add_gone_tool(baseline: &mut Value) {
    baseline["tools"]
        .as_array_mut()
        .expect("tools")
        .push(json!({
            "name": "gone", "title": null, "description": null,
            "inputSchema": { "type": "object" }, "outputSchema": null, "annotations": null
        }));
}

fn echo_call(message: &str) -> Value {
    json!({
        "name": "say hello", "tool": "echo", "arguments": { "message": message },
        "exact": true, "response": null
    })
}

/// A baseline with one call of `echo`, whose stored response is then made wrong.
fn with_a_changed_call() -> Servers {
    let servers = written();
    edit(&servers, |b| b["calls"] = json!([echo_call("hello")]));
    let (code, stdout, stderr) = compare(&servers, &["--write", "--allow-tools"]);
    assert_eq!(code, Some(0), "{stdout}{stderr}");
    edit(&servers, |b| {
        b["calls"][0]["response"]["content"][0]["text"] = json!("something else");
    });
    servers
}

#[test]
fn an_unchanged_server_exits_0_and_is_written_with_the_same_bytes_again() {
    let servers = written();
    let first = std::fs::read(baseline_file(&servers)).unwrap();

    let (code, stdout, stderr) = compare(&servers, &[]);

    assert_eq!(code, Some(0), "{stdout}{stderr}");
    assert_eq!(stdout, "changes: 0 breaking, 0 unknown, 0 compatible\n");
    assert_eq!(compare(&servers, &["--write"]).0, Some(0));
    assert_eq!(std::fs::read(baseline_file(&servers)).unwrap(), first);
    servers.assert_no_server_left();
}

#[test]
fn a_breaking_change_exits_1_and_is_named() {
    let servers = written();
    edit(&servers, add_gone_tool);

    let (code, stdout, stderr) = compare(&servers, &[]);

    assert_eq!(code, Some(1), "{stdout}{stderr}");
    assert!(stdout.contains("breaking tool gone: removed"), "{stdout}");
    assert!(stdout.contains("changes: 1 breaking"), "{stdout}");
    servers.assert_no_server_left();
}

#[test]
fn a_comparison_that_cannot_be_made_exits_2_and_prints_nothing() {
    let servers = written();
    let baseline = read(&servers);
    let fails = |args: &[&str], reason: &str| {
        let (code, stdout, stderr) = compare(&servers, args);
        assert_eq!(code, Some(2), "{args:?}: {stdout}{stderr}");
        assert_eq!(stdout, "", "{args:?}");
        assert!(stderr.contains(reason), "{args:?}: {stderr}");
        servers.assert_no_server_left();
    };

    fails(&["--server", "other"], "\"other\"");
    fails(&["--junit", "/no/such/dir/report.xml"], "JUnit report");
    fails(&["--write", "--fail-on", "any"], "cannot be used with");
    fails(&["--write", "--format", "json"], "cannot be used with");
    fails(&["--write", "--junit", "x.xml"], "cannot be used with");

    // A call whose variable has no value here.
    let mut with_variable = baseline.clone();
    with_variable["calls"] = json!([echo_call("{{who}}")]);
    save(&servers, &with_variable);
    fails(&["--allow-tools"], "who");

    std::fs::write(baseline_file(&servers), "not a baseline").unwrap();
    fails(&[], "not a baseline file");
    // Nor is it overwritten.
    fails(&["--write"], "not a baseline file");

    std::fs::remove_file(baseline_file(&servers)).unwrap();
    fails(&[], "could not read");

    save(&servers, &baseline);
    std::fs::write(
        servers.file(),
        json!({ "mcpServers": {
            "a": { "command": server_binary() },
            "b": { "command": "/no/such/program" }
        } })
        .to_string(),
    )
    .unwrap();
    fails(&[], "name one with --server (a, b)");
    fails(&["--server", "b"], "error:");
    assert_eq!(compare(&servers, &["--server", "a"]).0, Some(0));
}

#[test]
fn fail_on_says_which_changes_count() {
    let servers = written();
    let exit_codes = |servers: &Servers| {
        [
            vec![],
            vec!["--fail-on", "breaking"],
            vec!["--fail-on", "unknown"],
            vec!["--fail-on", "any"],
        ]
        .map(|args| compare(servers, &args).0.expect("an exit code"))
    };
    let original = read(&servers);

    edit(&servers, |b| b["server"]["version"] = json!("0.0.0-old"));
    assert_eq!(exit_codes(&servers), [0, 0, 0, 1], "a compatible change");

    save(&servers, &original);
    edit(&servers, |b| b["protocolVersion"] = json!("2000-01-01"));
    assert_eq!(exit_codes(&servers), [0, 0, 1, 1], "an unknown change");

    save(&servers, &original);
    edit(&servers, add_gone_tool);
    assert_eq!(exit_codes(&servers), [1, 1, 1, 1], "a breaking change");
}

#[test]
fn calls_run_only_with_allow_tools_and_the_skipped_ones_are_counted() {
    let servers = with_a_changed_call();

    let (code, stdout, stderr) = compare(&servers, &[]);
    assert_eq!(code, Some(0), "{stdout}{stderr}");
    assert!(stdout.contains("calls skipped: 1"), "{stdout}");

    let (code, stdout, stderr) = compare(&servers, &["--allow-tools"]);
    assert_eq!(code, Some(1), "{stdout}{stderr}");
    assert!(stdout.contains("breaking call say hello"), "{stdout}");
    assert!(stdout.contains("value changed"), "{stdout}");
    assert!(!stdout.contains("skipped"), "{stdout}");
    servers.assert_no_server_left();
}

#[test]
fn write_keeps_the_calls_and_renews_their_responses_only_with_allow_tools() {
    let servers = with_a_changed_call();
    edit(&servers, |b| b["ignore"] = json!(["/nothing"]));
    let stale = read(&servers)["calls"].clone();

    let (code, stdout, stderr) = compare(&servers, &["--write"]);
    assert_eq!(code, Some(0), "{stdout}{stderr}");
    assert!(stdout.contains("calls skipped: 1"), "{stdout}");
    assert_eq!(read(&servers)["calls"], stale);

    let (code, stdout, stderr) = compare(&servers, &["--write", "--allow-tools"]);
    assert_eq!(code, Some(0), "{stdout}{stderr}");
    assert!(
        stdout.contains("calls run: 1, of them failing: 0"),
        "{stdout}"
    );
    assert_eq!(
        read(&servers)["calls"][0]["response"]["content"][0]["text"],
        "hello"
    );
    assert_eq!(read(&servers)["ignore"], json!(["/nothing"]));
    assert_eq!(compare(&servers, &["--allow-tools"]).0, Some(0));
    servers.assert_no_server_left();
}

#[test]
fn json_output_is_one_object_with_version_1() {
    let servers = with_a_changed_call();
    edit(&servers, add_gone_tool);

    let (code, stdout, stderr) = compare(&servers, &["--format", "json"]);

    assert_eq!(code, Some(1), "{stdout}{stderr}");
    assert_eq!(stdout.lines().count(), 1, "{stdout}");
    let report: Value = serde_json::from_str(&stdout).expect("JSON");
    assert_eq!(report["version"], 1);
    assert_eq!(report["server"], "test");
    assert_eq!(report["failOn"], "breaking");
    assert_eq!(report["failed"], true);
    assert_eq!(report["callsSkipped"], 1);
    assert_eq!(report["changes"][0]["name"], "gone");
    assert_eq!(report["changes"][0]["impact"], "breaking");
}

/// The test cases of a JUnit report: their names, and whether they have a failure or an error.
fn junit_cases(path: &std::path::Path) -> Vec<(String, Option<String>)> {
    let xml = std::fs::read_to_string(path).expect("the report");
    let document = roxmltree::Document::parse(&xml).expect("XML");
    document
        .descendants()
        .filter(|node| node.has_tag_name("testcase"))
        .map(|case| {
            let inside = case.children().find(roxmltree::Node::is_element);
            (
                case.attribute("name").expect("a name").to_owned(),
                inside.map(|node| node.tag_name().name().to_owned()),
            )
        })
        .collect()
}

#[test]
fn junit_has_one_case_per_tool_and_fails_those_with_a_change_that_counts() {
    let servers = with_a_changed_call();
    edit(&servers, |b| {
        add_gone_tool(b);
        b["server"]["version"] = json!("0.0.0-old");
    });
    let mut tools: Vec<String> = read(&servers)["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect();
    tools.sort();
    let report = servers.dir.path().join("report.xml");
    let path = report.to_str().unwrap();

    let (code, stdout, stderr) = compare(&servers, &["--allow-tools", "--junit", path]);

    assert_eq!(code, Some(1), "{stdout}{stderr}");
    let cases = junit_cases(&report);
    let names: Vec<&String> = cases.iter().map(|(name, _)| name).collect();
    assert_eq!(names, tools.iter().collect::<Vec<_>>());
    let failed: Vec<&str> = cases
        .iter()
        .filter(|(_, tag)| tag.as_deref() == Some("failure"))
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(failed, ["echo", "gone"]);

    // A change that is not of a tool has its own case when it counts.
    compare(&servers, &["--fail-on", "any", "--junit", path]);
    assert!(
        junit_cases(&report)
            .iter()
            .any(|(name, tag)| name.starts_with("server ") && tag.is_some()),
        "{:?}",
        junit_cases(&report)
    );
}

#[test]
fn junit_has_an_errored_case_when_the_comparison_cannot_be_made() {
    let servers = written();
    std::fs::write(
        servers.file(),
        json!({ "mcpServers": { "test": { "command": "/no/such/program" } } }).to_string(),
    )
    .unwrap();
    let report = servers.dir.path().join("report.xml");

    let (code, _, stderr) = compare(&servers, &["--junit", report.to_str().unwrap()]);

    assert_eq!(code, Some(2), "{stderr}");
    assert_eq!(
        junit_cases(&report),
        [("run".to_owned(), Some("error".to_owned()))]
    );
}

#[test]
fn a_model_key_a_server_answers_with_is_neither_written_nor_printed() {
    const KEY: &str = "sk-test-0123456789";
    let env = [("ANTHROPIC_API_KEY", KEY)];
    let servers = written();
    edit(&servers, |b| b["calls"] = json!([echo_call(KEY)]));

    let output = compare_with(&servers, &["--write", "--allow-tools"], &env);
    assert!(output.status.success(), "{:?}", parts(&output));
    let response = read(&servers)["calls"][0]["response"].to_string();
    assert!(!response.contains(KEY), "{response}");
    let output = compare_with(&servers, &["--allow-tools"], &env);
    assert!(output.status.success(), "{:?}", parts(&output));

    edit(&servers, |b| {
        b["calls"][0]["response"]["content"][0]["text"] = json!("something else");
    });
    for format in ["text", "json"] {
        let output = compare_with(&servers, &["--allow-tools", "--format", format], &env);
        let (code, stdout, stderr) = parts(&output);
        assert_eq!(code, Some(1), "{stdout}{stderr}");
        assert!(!stdout.contains(KEY) && !stderr.contains(KEY), "{stdout}");
    }
}

/// A shell passes the requests on to the reference server and ends it at the first tool call.
#[cfg(unix)]
fn die_at_the_first_tool_call(servers: &Servers) {
    std::fs::write(
        servers.file(),
        json!({ "mcpServers": { "test": {
            "command": "sh",
            "args": [
                "-c",
                "while IFS= read -r line; do case $line in *tools/call*) exit;; esac; \
                 printf '%s\\n' \"$line\"; done | \"$0\" \"$1\"",
                server_binary(), servers.marker
            ]
        } } })
        .to_string(),
    )
    .unwrap();
}

#[cfg(unix)]
#[test]
fn a_server_that_dies_during_a_call_exits_2() {
    let servers = written();
    edit(&servers, |b| b["calls"] = json!([echo_call("hello")]));
    die_at_the_first_tool_call(&servers);

    let (code, stdout, stderr) = compare(&servers, &["--allow-tools"]);

    assert_eq!(code, Some(2), "{stdout}{stderr}");
    assert_eq!(stdout, "");
    servers.assert_no_server_left();
}

#[cfg(unix)]
#[test]
fn a_server_that_dies_while_the_baseline_is_written_exits_2_and_keeps_the_file() {
    let servers = written();
    edit(&servers, |b| b["calls"] = json!([echo_call("hello")]));
    die_at_the_first_tool_call(&servers);
    let before = read(&servers);

    let (code, stdout, stderr) = compare(&servers, &["--write", "--allow-tools"]);

    assert_eq!(code, Some(2), "{stdout}{stderr}");
    assert_eq!(read(&servers), before);
    servers.assert_no_server_left();
}

/// The server is started by a shell which leaves a process of its own behind.
#[cfg(unix)]
#[test]
fn no_process_of_the_server_is_left() {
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
    let ended = |servers: &Servers| {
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
    };

    assert_eq!(compare(&servers, &["--write"]).0, Some(0));
    ended(&servers);
    assert_eq!(compare(&servers, &[]).0, Some(0));
    ended(&servers);
}

/// The shell never answers `initialize`, so the program is still connecting when time is up.
#[cfg(unix)]
#[test]
fn a_timeout_exits_2_and_ends_what_was_started() {
    use crate::support::wait_until;

    let servers = written();
    let pid_file = servers.dir.path().join("pid");
    std::fs::write(
        servers.file(),
        json!({ "mcpServers": { "test": {
            "command": "sh",
            "args": ["-c", "sleep 600 & echo $! > \"$0\"; wait", pid_file]
        } } })
        .to_string(),
    )
    .unwrap();

    let (code, stdout, stderr) = compare(&servers, &["--timeout", "3"]);

    assert_eq!(code, Some(2), "{stdout}{stderr}");
    assert!(stderr.contains("--timeout"), "{stderr}");
    let pid = std::fs::read_to_string(&pid_file).expect("the process id");
    wait_until("the process the shell started to end", || {
        !command("kill")
            .args(["-0", pid.trim()])
            .output()
            .expect("kill")
            .status
            .success()
    });
}
