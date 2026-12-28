//! Compatibility tests against the official `@modelcontextprotocol/server-everything` reference
//! server. They need Node.js and network access to npm, so they only run when
//! `MCP_STUDIO_EVERYTHING=1` is set (CI does that).

use crate::support::{command, wait_until};
use std::{
    collections::BTreeMap,
    process::Stdio,
    sync::Arc,
    time::{Duration, Instant},
};

use mcp_studio_core::{
    db::Db,
    environments::Environments,
    events::{CollectingSink, ConnectionState},
    explorer,
    model::JsonValue,
    registry::{Registry, ServerInput, TransportKind},
    secrets::{MemoryStore, SecretStore},
    session::{SessionManager, ToolCallRequest},
};
use process_wrap::tokio::{ChildWrapper, CommandWrap};

fn enabled() -> bool {
    std::env::var_os("MCP_STUDIO_EVERYTHING").is_some()
}

/// A process together with all it starts (`npx` starts a shell, which starts `node`). Dropping it,
/// also while a failed assertion unwinds, ends the whole tree and waits until it is gone. When the
/// test process is killed or interrupted, nothing is dropped: on Unix a watchdog ends the tree then,
/// on Windows the system does, which closes the job with its last handle.
struct ProcessTree {
    child: Box<dyn ChildWrapper>,
    /// The process group, named after its leader. Read before the leader is reaped.
    #[cfg(unix)]
    group: nix::unistd::Pid,
    #[cfg(unix)]
    watchdog: Option<std::process::Child>,
}

impl ProcessTree {
    fn spawn(command: tokio::process::Command) -> std::io::Result<Self> {
        let mut command = CommandWrap::from(command);
        #[cfg(unix)]
        command.wrap(process_wrap::tokio::ProcessGroup::leader());
        // `JobObject` kills the job on close only next to `KillOnDrop`.
        #[cfg(windows)]
        command
            .wrap(process_wrap::tokio::KillOnDrop)
            .wrap(process_wrap::tokio::JobObject);
        let child = command.spawn()?;
        #[cfg(unix)]
        let group = nix::unistd::Pid::from_raw(child.id().expect("a running child") as i32);
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut tree = Self {
            child,
            #[cfg(unix)]
            group,
            #[cfg(unix)]
            watchdog: None,
        };
        // Set afterwards: if it cannot start, dropping the tree still ends it.
        #[cfg(unix)]
        {
            tree.watchdog = Some(watchdog(group)?);
        }
        Ok(tree)
    }

    fn ended(&mut self) -> bool {
        // Reaps the leader; on Windows it reports an exit only once the whole job is empty.
        let exited = matches!(self.child.try_wait(), Ok(Some(_)));
        // The other processes of the group are not our children: ask whether any is left.
        #[cfg(unix)]
        let exited =
            exited && nix::sys::signal::killpg(self.group, None) == Err(nix::errno::Errno::ESRCH);
        exited
    }
}

impl Drop for ProcessTree {
    fn drop(&mut self) {
        // An error means there is nothing left to end; the loop below checks that.
        let _ = self.child.start_kill();
        // Blocks instead of awaiting: the test runtime may be about to end.
        let started = Instant::now();
        while !self.ended() {
            if started.elapsed() > Duration::from_secs(30) {
                // A second panic while unwinding would abort the whole test binary.
                assert!(std::thread::panicking(), "the process tree did not end");
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        // The group is gone, so its number is free to be used again: the watchdog must not fire.
        #[cfg(unix)]
        if let Some(mut watchdog) = self.watchdog.take() {
            let _ = watchdog.kill();
            let _ = watchdog.wait();
        }
    }
}

/// A shell that kills the process group once its input ends. Only the test process holds the other
/// end of that pipe, so this happens however the test process ends. The shell has a group of its
/// own: what stops the tests, such as Ctrl+C in the terminal, does not stop it.
#[cfg(unix)]
fn watchdog(group: nix::unistd::Pid) -> std::io::Result<std::process::Child> {
    use std::os::unix::process::CommandExt;

    std::process::Command::new("sh")
        .args(["-c", r#"read -r _; kill -s KILL -- "-$1""#, "watchdog"])
        .arg(group.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
}

struct Harness {
    db: Db,
    registry: Registry,
    manager: Arc<SessionManager>,
    sink: Arc<CollectingSink>,
}

async fn harness() -> Harness {
    let db = Db::open_in_memory().await.unwrap();
    let registry = Registry::new(db.clone());
    let sink = Arc::new(CollectingSink::default());
    let manager = SessionManager::new(
        db.clone(),
        registry.clone(),
        Environments::new(db.clone()),
        Arc::new(MemoryStore::default()) as Arc<dyn SecretStore>,
        sink.clone(),
    );
    // npx may have to download the package on first use.
    manager.set_connect_timeout(Duration::from_secs(120));
    Harness {
        db,
        registry,
        manager,
        sink,
    }
}

fn call(server_id: &str, tool: &str, arguments: serde_json::Value) -> ToolCallRequest {
    ToolCallRequest {
        server_id: server_id.to_owned(),
        tool_name: tool.to_owned(),
        arguments: JsonValue(arguments),
        environment_id: None,
        call_id: mcp_studio_core::db::new_id(),
    }
}

async fn exercise(h: &Harness, server_id: &str) {
    let session = h
        .manager
        .connect(server_id, None)
        .await
        .expect("connect to server-everything");
    let details = explorer::details(&session.peer).unwrap();
    assert!(details.has_tools);

    let tools = explorer::list_tools(&session.peer).await.unwrap();
    assert!(
        tools.len() >= 5,
        "the reference server offers many tools: {}",
        tools.len()
    );
    let echo = tools.iter().find(|t| t.name == "echo").expect("echo tool");
    assert_eq!(
        echo.input_schema.0["properties"]["message"]["type"],
        "string"
    );

    let echoed = h
        .manager
        .call_tool(call(
            server_id,
            "echo",
            serde_json::json!({"message": "hi from MCP Studio"}),
        ))
        .await
        .unwrap();
    assert!(!echoed.is_error);
    assert!(echoed.result.0["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("hi from MCP Studio"));

    if details.has_resources {
        assert!(!explorer::list_resources(&session.peer)
            .await
            .unwrap()
            .is_empty());
    }
    if details.has_prompts {
        assert!(!explorer::list_prompts(&session.peer)
            .await
            .unwrap()
            .is_empty());
    }

    h.manager.disconnect(server_id).await.unwrap();
    assert_eq!(
        h.sink.statuses.lock().unwrap().last().map(|s| s.state),
        Some(ConnectionState::Disconnected)
    );

    wait_until("the messages of the session to be recorded", async || {
        sqlx::query_scalar::<_, bool>("SELECT COUNT(*) >= 6 FROM messages WHERE session_id = ?")
            .bind(&session.session_id)
            .fetch_one(h.db.pool())
            .await
            .unwrap_or(false)
    })
    .await;
    let recorded: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE session_id = ?")
        .bind(&session.session_id)
        .fetch_one(h.db.pool())
        .await
        .unwrap();
    assert!(recorded >= 6, "messages recorded: {recorded}");
}

#[tokio::test]
async fn server_everything_over_stdio() {
    if !enabled() {
        eprintln!("skipped: set MCP_STUDIO_EVERYTHING=1 to run");
        return;
    }
    let h = harness().await;
    let server = h
        .registry
        .create(ServerInput {
            name: "everything-stdio".into(),
            transport: TransportKind::Stdio,
            command: Some("npx".into()),
            args: vec![
                "-y".into(),
                "@modelcontextprotocol/server-everything".into(),
                "stdio".into(),
            ],
            env: BTreeMap::new(),
            cwd: None,
            url: None,
            headers: BTreeMap::new(),
            tags: vec![],
            oauth: false,
            oauth_client_id: None,
            oauth_scopes: None,
            oauth_callback_port: None,
            azure_credentials: false,
            roots: vec![],
            protocol_version: None,
        })
        .await
        .unwrap();
    exercise(&h, &server.id).await;
}

#[tokio::test]
async fn server_everything_over_streamable_http() {
    if !enabled() {
        eprintln!("skipped: set MCP_STUDIO_EVERYTHING=1 to run");
        return;
    }
    // Find a free port and hand it to the server.
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let mut npx = command("npx");
    npx.args([
        "-y",
        "@modelcontextprotocol/server-everything",
        "streamableHttp",
    ])
    .env("PORT", port.to_string())
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    let _server = ProcessTree::spawn(npx).expect("npx");
    // Wait until the port accepts connections (the first start may download the package).
    tokio::time::timeout(Duration::from_secs(120), async {
        while tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .is_err()
        {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    })
    .await
    .expect("server-everything starts in time");

    let h = harness().await;
    let server = h
        .registry
        .create(ServerInput {
            name: "everything-http".into(),
            transport: TransportKind::Http,
            command: None,
            args: vec![],
            env: BTreeMap::new(),
            cwd: None,
            url: Some(format!("http://127.0.0.1:{port}/mcp")),
            headers: BTreeMap::new(),
            tags: vec![],
            oauth: false,
            oauth_client_id: None,
            oauth_scopes: None,
            oauth_callback_port: None,
            azure_credentials: false,
            roots: vec![],
            protocol_version: None,
        })
        .await
        .unwrap();
    exercise(&h, &server.id).await;
}

/// Needs no npm, so it always runs: a shell that starts a process of its own stands in for `npx`.
#[cfg(unix)]
#[tokio::test]
async fn a_process_tree_ends_when_the_test_panics() {
    use tokio::io::{AsyncBufReadExt, BufReader};

    let mut shell = command("sh");
    shell
        .args(["-c", "sleep 300 & echo $!; wait"])
        .stdout(Stdio::piped());
    let mut tree = ProcessTree::spawn(shell).expect("sh");
    let stdout = tree.child.stdout().take().expect("piped");
    let line = BufReader::new(stdout).lines().next_line().await.unwrap();
    let grandchild = nix::unistd::Pid::from_raw(line.expect("a pid").parse().unwrap());
    assert_eq!(nix::sys::signal::kill(grandchild, None), Ok(()));

    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let _tree = tree;
        panic!("a deliberate failure");
    }));

    assert!(failed.is_err());
    assert_eq!(
        nix::sys::signal::kill(grandchild, None),
        Err(nix::errno::Errno::ESRCH)
    );
}

/// Set for the run of this test binary that `a_process_tree_ends_when_the_test_process_is_killed`
/// kills.
#[cfg(unix)]
const HOLD_A_TREE: &str = "MCP_STUDIO_TEST_HOLD_A_TREE";

/// Printed in front of the process ID that the held tree reports.
#[cfg(unix)]
const HELD: &str = "held process ";

/// Not a test of its own: does nothing unless `HOLD_A_TREE` is set.
#[cfg(unix)]
#[tokio::test]
async fn hold_a_process_tree() {
    use tokio::io::{AsyncBufReadExt, BufReader};

    if std::env::var_os(HOLD_A_TREE).is_none() {
        return;
    }
    let mut shell = command("sh");
    shell
        .args(["-c", "sleep 300 & echo $!; wait"])
        .stdout(Stdio::piped());
    let mut tree = ProcessTree::spawn(shell).expect("sh");
    let stdout = tree.child.stdout().take().expect("piped");
    let line = BufReader::new(stdout).lines().next_line().await.unwrap();
    println!("{HELD}{}", line.expect("a pid"));
    // Until killed. The input also ends when the outer test is gone, so this one never stays.
    std::io::Read::read_to_end(&mut std::io::stdin(), &mut Vec::new()).unwrap();
}

/// This test binary, running only the test `name`.
#[cfg(unix)]
fn test_run(name: &str) -> tokio::process::Command {
    let mut run = command(std::env::current_exe().expect("the test binary"));
    run.args(["--exact", name, "--nocapture"])
        .stdout(Stdio::piped());
    run
}

/// Nothing is dropped in a killed process, so this is what the watchdog is for.
#[cfg(unix)]
#[tokio::test]
async fn a_process_tree_ends_when_the_test_process_is_killed() {
    use tokio::io::{AsyncBufReadExt, BufReader};

    // Somebody else's process, which must be left alone.
    let mut sleep = command("sleep");
    sleep.arg("300");
    let mut bystander = ProcessTree::spawn(sleep).expect("sleep");

    let mut run = test_run("everything::hold_a_process_tree");
    run.env(HOLD_A_TREE, "1").stdin(Stdio::piped());
    let mut run = ProcessTree::spawn(run).expect("the test binary");
    let stdout = run.child.stdout().take().expect("piped");
    let mut lines = BufReader::new(stdout).lines();
    let held = loop {
        let line = lines.next_line().await.unwrap().expect("a held process");
        if let Some((_, pid)) = line.split_once(HELD) {
            break nix::unistd::Pid::from_raw(pid.parse().unwrap());
        }
    };
    assert_eq!(nix::sys::signal::kill(held, None), Ok(()));

    run.child.start_kill().expect("kill the test process");

    wait_until("the tree of the killed test process to end", async || {
        nix::sys::signal::kill(held, None) == Err(nix::errno::Errno::ESRCH)
    })
    .await;
    assert!(!bystander.ended());
}

/// The app starts the server over stdio in the process group of the test, so an empty group after a
/// run shows that the run left nothing behind.
#[cfg(unix)]
#[tokio::test]
async fn server_everything_over_stdio_leaves_no_process_behind() {
    if !enabled() {
        eprintln!("skipped: set MCP_STUDIO_EVERYTHING=1 to run");
        return;
    }
    let mut run = test_run("everything::server_everything_over_stdio");
    run.env("MCP_STUDIO_EVERYTHING", "1");
    let mut run = ProcessTree::spawn(run).expect("the test binary");
    let mut stdout = run.child.stdout().take().expect("piped");
    let mut output = String::new();
    tokio::io::AsyncReadExt::read_to_string(&mut stdout, &mut output)
        .await
        .unwrap();
    let status = run.child.wait().await.unwrap();
    assert!(status.success() && output.contains("1 passed"), "{output}");

    wait_until("the processes of the test run to end", || {
        let ended = run.ended();
        async move { ended }
    })
    .await;
}
