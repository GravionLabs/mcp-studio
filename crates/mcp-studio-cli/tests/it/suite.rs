//! `test`: the built program with the fixture suites against the reference server and a stub of an
//! OpenAI-compatible model endpoint.

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    process::{Command, Output},
    sync::{Arc, Mutex},
};

use serde_json::{json, Value};

use crate::{
    run::{assert_config_error, fixture, parts, Servers},
    support::command,
};

/// What the stub answers to every request.
#[derive(Clone)]
enum Stub {
    /// Calls `echo` when the input asks for an echo and says hello otherwise.
    Model,
    /// Answers with this text.
    Says(String),
    /// Refuses every request.
    Fails,
    /// Takes the request and never answers.
    Silent,
}

/// A model endpoint on a local port, which keeps what it was asked.
struct Endpoint {
    url: String,
    requests: Arc<Mutex<Vec<(String, Value)>>>,
}

impl Endpoint {
    fn new(stub: Stub) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a local port");
        let url = format!("http://{}", listener.local_addr().expect("its address"));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let kept = requests.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (stub, kept) = (stub.clone(), kept.clone());
                std::thread::spawn(move || serve(stream, &stub, &kept));
            }
        });
        Self { url, requests }
    }

    fn requests(&self) -> Vec<(String, Value)> {
        self.requests.lock().unwrap().clone()
    }
}

/// Reads one request and answers it.
fn serve(stream: TcpStream, stub: &Stub, kept: &Mutex<Vec<(String, Value)>>) {
    let mut reader = BufReader::new(stream.try_clone().expect("the stream"));
    let mut head = String::new();
    let mut length = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        if line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().expect("a length");
            }
        }
        head.push_str(&line);
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).expect("the body");
    let request: Value = serde_json::from_slice(&body).expect("JSON");
    let input = request["messages"]
        .as_array()
        .and_then(|messages| messages.last())
        .and_then(|message| message["content"].as_str())
        .unwrap_or_default()
        .to_owned();
    kept.lock().unwrap().push((head, request));

    let says = |text: &str| json!({ "content": text });
    let (status, answer) = match stub {
        Stub::Silent => {
            std::thread::sleep(std::time::Duration::from_secs(600));
            return;
        }
        Stub::Fails => (
            "500 Internal Server Error",
            json!({ "error": { "message": "the stub is broken" } }),
        ),
        Stub::Says(text) => ("200 OK", completion(says(text))),
        Stub::Model if input.contains("echo") => (
            "200 OK",
            completion(json!({ "tool_calls": [{
                "id": "call_1",
                "type": "function",
                "function": { "name": "echo", "arguments": "{\"message\":\"hi\"}" }
            }] })),
        ),
        Stub::Model => ("200 OK", completion(says("Hello there."))),
    };
    let text = answer.to_string();
    let _ = write!(
        &stream,
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
         connection: close\r\n\r\n{text}",
        text.len()
    );
}

fn completion(message: Value) -> Value {
    json!({
        "model": "stub",
        "choices": [{ "message": message, "finish_reason": "stop" }],
        "usage": { "prompt_tokens": 10, "completion_tokens": 3 }
    })
}

fn test_command(servers: &Servers, suite: &str, model: &str) -> Command {
    let mut test = command(env!("CARGO_BIN_EXE_mcp-studio-cli"));
    test.arg("test")
        .arg(fixture(suite))
        .arg("--servers")
        .arg(servers.file())
        .args(["--model", model])
        .env("NO_PROXY", "127.0.0.1");
    test
}

/// Runs a suite with the stub as the OpenAI-compatible endpoint.
fn test_with(servers: &Servers, endpoint: &Endpoint, suite: &str, args: &[&str]) -> Output {
    test_command(servers, suite, "openai:stub")
        .args(["--openai-url", &endpoint.url])
        .args(args)
        .output()
        .expect("run the binary")
}

#[test]
fn a_failing_case_exits_1_and_the_text_names_it_and_why() {
    let servers = Servers::reference();
    let endpoint = Endpoint::new(Stub::Model);

    let (code, stdout, stderr) = parts(&test_with(&servers, &endpoint, "suite-failing.yaml", &[]));

    assert_eq!(code, Some(1), "{stdout}{stderr}");
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        [
            "pass 1 \"Please echo hi\": expected that the model calls the tool echo; \
             the model called the tool echo",
            "fail 2 \"Add 1 and 2\": expected that the model calls the tool add; \
             the model called no tool and answered \"Hello there.\"",
            "1/2 passed",
            "tokens: 20 input, 6 output",
        ],
        "{stderr}"
    );
    assert_eq!(stderr, "");
    servers.assert_no_server_left();

    // One request per case, with the system prompt and the tools of the server, and no key.
    let requests = endpoint.requests();
    assert_eq!(requests.len(), 2);
    for (head, request) in requests {
        assert!(!head.to_lowercase().contains("authorization"), "{head}");
        assert_eq!(request["messages"][0]["content"], "Be brief.");
        let tools = request["tools"].as_array().expect("tools");
        assert!(tools.iter().any(|t| t["function"]["name"] == "add"));
    }
}

#[test]
fn every_case_passing_exits_0_and_json_lists_every_case() {
    let servers = Servers::reference();
    let endpoint = Endpoint::new(Stub::Model);

    let output = test_with(
        &servers,
        &endpoint,
        "suite-passing.yaml",
        &["--format", "json"],
    );

    let (code, stdout, stderr) = parts(&output);
    assert_eq!(code, Some(0), "{stdout}{stderr}");
    assert_eq!(stderr, "");
    let report: Value = serde_json::from_str(&stdout).expect("JSON");
    assert_eq!(report["version"], 1);
    assert_eq!(report["suite"], "passing");
    assert_eq!(report["server"], "test");
    assert_eq!(report["model"], "openai:stub");
    assert_eq!(report["passed"], 3);
    assert_eq!(report["total"], 3);
    assert_eq!(report["inputTokens"], 30);
    assert_eq!(report["outputTokens"], 9);
    let cases = report["cases"].as_array().expect("cases");
    let inputs: Vec<&Value> = cases.iter().map(|case| &case["input"]).collect();
    assert_eq!(inputs, ["Please echo hi", "Say hello", "Greet the reader"]);
    assert_eq!(
        cases[0],
        json!({
            "number": 1,
            "input": "Please echo hi",
            "expectation": { "kind": "tool", "name": "echo" },
            "passed": true,
            "calledTool": "echo",
            "answer": "",
            "inputTokens": 10,
            "outputTokens": 3,
            "error": null
        })
    );
    servers.assert_no_server_left();
}

#[test]
fn the_openai_key_is_sent_to_the_endpoint() {
    let servers = Servers::reference();
    let endpoint = Endpoint::new(Stub::Model);

    let output = test_command(&servers, "suite-passing.yaml", "openai:stub")
        .args(["--openai-url", &endpoint.url])
        .env("OPENAI_API_KEY", "key-from-env")
        .output()
        .expect("run the binary");

    let (code, stdout, stderr) = parts(&output);
    assert_eq!(code, Some(0), "{stdout}{stderr}");
    let (head, _) = endpoint.requests().remove(0);
    assert!(head.contains("Bearer key-from-env"), "{head}");
    assert!(!stdout.contains("key-from-env"), "{stdout}");
}

#[test]
fn an_ollama_model_is_asked_at_its_address() {
    let servers = Servers::reference();
    let endpoint = Endpoint::new(Stub::Model);

    let output = test_command(&servers, "suite-passing.yaml", "ollama:llama3.1:8b")
        .args(["--ollama-url", &endpoint.url])
        .output()
        .expect("run the binary");

    let (code, stdout, stderr) = parts(&output);
    assert_eq!(code, Some(0), "{stdout}{stderr}");
    assert_eq!(endpoint.requests()[0].1["model"], "llama3.1:8b");
}

#[test]
fn a_missing_model_key_exits_2_and_names_the_variable() {
    let servers = Servers::reference();
    for (model, variable) in [
        ("claude-sonnet-5-5", "ANTHROPIC_API_KEY"),
        ("openai:gpt-4o", "OPENAI_API_KEY"),
    ] {
        let output = test_command(&servers, "suite-passing.yaml", model)
            .output()
            .expect("run the binary");
        assert_config_error(&output, &[model, variable]);
    }
}

#[test]
fn a_suite_for_an_unknown_server_exits_2_and_names_it() {
    let servers = Servers::reference();
    let endpoint = Endpoint::new(Stub::Model);

    let output = test_with(&servers, &endpoint, "suite-unknown-server.yaml", &[]);

    assert_config_error(&output, &["\"nowhere\"", "the suite"]);
    assert!(endpoint.requests().is_empty());
}

#[test]
fn an_invalid_file_or_address_exits_2() {
    let servers = Servers::reference();
    let endpoint = Endpoint::new(Stub::Model);
    let run = |suite: &str| test_with(&servers, &endpoint, suite, &[]);

    assert_config_error(&run("absent.yaml"), &["absent.yaml"]);
    assert_config_error(&run("invalid-yaml.txt"), &["invalid-yaml.txt", "line"]);
    assert_config_error(&run("echo.yaml"), &["echo.yaml", "not a test suite file"]);
    assert_config_error(&run("suite-empty.yaml"), &["no cases"]);
    let output = test_command(&servers, "suite-passing.yaml", "openai:stub")
        .args(["--openai-url", "nonsense"])
        .output()
        .expect("run the binary");
    assert_config_error(&output, &["must be a URL"]);
    assert!(endpoint.requests().is_empty());
}

#[test]
fn a_model_call_that_fails_exits_1_and_the_case_says_why() {
    let servers = Servers::reference();
    let endpoint = Endpoint::new(Stub::Fails);

    let (code, stdout, stderr) = parts(&test_with(&servers, &endpoint, "suite-failing.yaml", &[]));

    assert_eq!(code, Some(1), "{stdout}{stderr}");
    let first = stdout.lines().next().expect("a line");
    assert!(first.starts_with("fail 1 "), "{stdout}");
    assert!(first.contains("error: "), "{stdout}");
    assert!(first.contains("the stub is broken"), "{stdout}");
    assert!(stdout.contains("0/2 passed"), "{stdout}");
}

#[test]
fn secrets_are_masked_in_both_formats() {
    let servers = Servers::json(json!({
        "command": crate::support::server_binary(),
        "env": { "API_TOKEN": "keyring:my-token" }
    }));
    // A quote in the secret would hide it from a mask that ran after escaping.
    let endpoint = Endpoint::new(Stub::Says("hello se\"cret\nagain".into()));

    for format in ["text", "json"] {
        let output = test_command(&servers, "suite-passing.yaml", "openai:stub")
            .args(["--openai-url", &endpoint.url, "--format", format])
            .env("MCP_STUDIO_SECRET_MY_TOKEN", "se\"cret")
            .output()
            .expect("run the binary");

        let (code, stdout, stderr) = parts(&output);
        assert_eq!(code, Some(1), "{stdout}{stderr}");
        assert!(!stdout.contains("cret"), "{stdout}");
        assert!(stdout.contains("hello ••••••••"), "{stdout}");
    }
}

#[test]
fn a_server_that_cannot_be_connected_exits_1() {
    let servers = Servers::json(json!({ "command": "does-not-exist" }));
    let endpoint = Endpoint::new(Stub::Model);

    let (code, stdout, stderr) = parts(&test_with(&servers, &endpoint, "suite-passing.yaml", &[]));

    assert_eq!(code, Some(1), "{stdout}{stderr}");
    assert_eq!(stdout, "");
    assert!(stderr.contains("could not connect to \"test\""), "{stderr}");
    assert!(endpoint.requests().is_empty());
}

#[test]
fn a_timeout_ends_the_model_calls_and_reports_the_cases() {
    let servers = Servers::reference();
    let endpoint = Endpoint::new(Stub::Silent);

    let output = test_with(
        &servers,
        &endpoint,
        "suite-passing.yaml",
        &["--timeout", "3"],
    );

    let (code, stdout, stderr) = parts(&output);
    assert_eq!(code, Some(1), "{stdout}{stderr}");
    assert_eq!(stdout.matches("error: cancelled").count(), 3, "{stdout}");
    assert!(stdout.contains("0/3 passed"), "{stdout}");
    assert!(stderr.contains("--timeout"), "{stderr}");
    servers.assert_no_server_left();
}

/// The shell never answers `initialize`, so the run is still connecting when it is cancelled.
#[cfg(unix)]
#[test]
fn a_timeout_while_connecting_reports_every_case_as_cancelled() {
    use crate::support::wait_until;

    let servers = Servers::new(|dir, _| {
        json!({ "mcpServers": { "test": {
            "command": "sh",
            "args": ["-c", "sleep 600 & echo $! > \"$0\"; wait", dir.join("pid")]
        } } })
        .to_string()
    });
    let endpoint = Endpoint::new(Stub::Model);

    let output = test_with(
        &servers,
        &endpoint,
        "suite-passing.yaml",
        &["--timeout", "2"],
    );

    let (code, stdout, stderr) = parts(&output);
    assert_eq!(code, Some(1), "{stdout}{stderr}");
    assert_eq!(stdout.matches("error: cancelled").count(), 3, "{stdout}");
    assert!(stderr.contains("--timeout"), "{stderr}");
    assert!(endpoint.requests().is_empty());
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
