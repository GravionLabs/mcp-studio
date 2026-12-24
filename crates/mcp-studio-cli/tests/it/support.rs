//! What the integration tests share: the reference server, the one way a test starts a process and
//! the one way it waits.

#[cfg(unix)]
use std::time::{Duration, Instant};
use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
    process::Command,
    sync::Once,
};

/// Generous: a deadline only ends a hanging test, a slow machine must not fail one.
#[cfg(unix)]
const DEADLINE: Duration = Duration::from_secs(30);

/// The reference server, built once for all tests of this binary.
pub fn server_binary() -> PathBuf {
    static BUILD: Once = Once::new();
    BUILD.call_once(|| {
        let status = Command::new(env!("CARGO"))
            .args(["build", "-p", "mcp-studio-testserver"])
            .status()
            .expect("cargo build");
        assert!(status.success());
    });
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/debug")
        .join(format!(
            "mcp-studio-testserver{}",
            std::env::consts::EXE_SUFFIX
        ))
        .canonicalize()
        .expect("the program was built")
}

/// A process that inherits no variable of MCP Studio or of a tool the tests may be run from, and no
/// model key.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    for (name, _) in std::env::vars_os() {
        let text = name.to_string_lossy();
        if ["MCP_STUDIO_", "POIMEN_", "HERDR_"]
            .iter()
            .any(|prefix| text.starts_with(prefix))
            || text == "ANTHROPIC_API_KEY"
            || text == "OPENAI_API_KEY"
        {
            command.env_remove(&name);
        }
    }
    command
}

/// Waits until `condition` holds; fails the test with `what` after the deadline.
#[cfg(unix)]
pub fn wait_until(what: &str, mut condition: impl FnMut() -> bool) {
    let started = Instant::now();
    while !condition() {
        assert!(started.elapsed() < DEADLINE, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}
