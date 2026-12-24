//! What the integration tests share: the test programs of the workspace, the one way a test starts a
//! process and the one way it waits.

use std::{
    ffi::OsStr,
    future::Future,
    path::{Path, PathBuf},
    sync::Once,
    time::{Duration, Instant},
};

use tokio::process::Command;

/// Generous: a deadline only ends a hanging test, a slow machine must not fail one.
const DEADLINE: Duration = Duration::from_secs(30);

/// Builds the reference server and the proxy program, once for all tests of this binary, and returns
/// the path of one of them.
fn program(name: &str) -> PathBuf {
    static BUILD: Once = Once::new();
    BUILD.call_once(|| {
        let status = std::process::Command::new(env!("CARGO"))
            .args([
                "build",
                "-p",
                "mcp-studio-testserver",
                "-p",
                "mcp-studio-proxy",
            ])
            .status()
            .expect("cargo build");
        assert!(status.success());
    });
    let exe = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    };
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/debug")
        .join(exe)
        .canonicalize()
        .expect("the program was built")
}

/// The reference server.
pub fn server_binary() -> PathBuf {
    program("mcp-studio-testserver")
}

/// The reference server as the command of a server definition.
pub fn server_command() -> String {
    server_binary().to_string_lossy().into_owned()
}

/// The stdio bridge to the app.
pub fn proxy_binary() -> PathBuf {
    program("mcp-studio-proxy")
}

/// A process that inherits no variable of MCP Studio or of a tool the tests may be run from, so it
/// cannot reach a running instance.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    for (name, _) in std::env::vars_os() {
        let text = name.to_string_lossy();
        if ["MCP_STUDIO_", "POIMEN_", "HERDR_"]
            .iter()
            .any(|prefix| text.starts_with(prefix))
        {
            command.env_remove(&name);
        }
    }
    command
}

/// Waits until `condition` holds; fails the test with `what` after the deadline.
pub async fn wait_until<F, Fut>(what: &str, mut condition: F)
where
    F: FnMut() -> Fut,
    Fut: Future<Output = bool>,
{
    let started = Instant::now();
    while !condition().await {
        assert!(started.elapsed() < DEADLINE, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Waits until the query returns true: the recording is written to the database in the background.
pub async fn wait_for_row(pool: &sqlx::SqlitePool, what: &str, sql: &'static str) {
    wait_until(what, || async {
        sqlx::query_scalar::<_, bool>(sql)
            .fetch_one(pool)
            .await
            .unwrap_or(false)
    })
    .await;
}
