//! `mcp-studio-proxy (--server <id-or-name> | --mock <name>) [--discovery <file>]`
//!
//! Point an MCP client (Claude Code, Claude Desktop, an IDE) at this program instead of the real
//! server. It connects to the running MCP Studio app, which starts the real server, records every
//! message, and forwards them unchanged. With `--mock` the app answers from a mock and starts no
//! server. This program only pipes bytes between the client's stdio and the app.

use std::path::PathBuf;

use anyhow::{bail, Context};
use serde::{Deserialize, Serialize};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
};

/// Written by the app to `<app data dir>/proxy.json`.
#[derive(Deserialize)]
struct Discovery {
    port: u16,
    token: String,
}

const USAGE: &str =
    "usage: mcp-studio-proxy (--server <id-or-name> | --mock <name>) [--discovery <file>]

  --server <id-or-name>  connect to a server through MCP Studio, which records the traffic
  --mock <name>          connect to a mock, which answers from a recorded session
  --discovery <file>     the proxy.json of the running app";

/// The app declares the same line in `proxy.rs` of `mcp-studio-core`.
#[derive(Serialize)]
struct Hello<'a> {
    token: &'a str,
    #[serde(flatten)]
    target: &'a Target,
}

/// What the client is connected to; one field of [`Hello`], named after the variant.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Target {
    /// Id or name of a server.
    Server(String),
    /// Name of a mock.
    Mock(String),
}

#[derive(Deserialize)]
struct Reply {
    ok: bool,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Debug)]
struct Args {
    target: Target,
    discovery: Option<PathBuf>,
}

/// The arguments after the program name; `None` when they ask for the help.
fn parse_args(args: impl IntoIterator<Item = String>) -> anyhow::Result<Option<Args>> {
    let mut server = None;
    let mut mock = None;
    let mut discovery = None;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--server" => server = Some(args.next().context("--server needs an id or a name")?),
            "--mock" => mock = Some(args.next().context("--mock needs a name")?),
            "--discovery" => discovery = args.next().map(PathBuf::from),
            "-h" | "--help" => return Ok(None),
            other => bail!("unknown argument {other}"),
        }
    }
    let target = match (server, mock) {
        (Some(server), None) => Target::Server(server),
        (None, Some(mock)) => Target::Mock(mock),
        (Some(_), Some(_)) => bail!("--server and --mock cannot be used together"),
        (None, None) => bail!("--server <id-or-name> or --mock <name> is required"),
    };
    Ok(Some(Args { target, discovery }))
}

fn discovery_file(argument: Option<PathBuf>) -> anyhow::Result<PathBuf> {
    argument
        .or_else(|| std::env::var_os("MCP_STUDIO_DISCOVERY").map(PathBuf::from))
        .or_else(|| {
            dirs::data_dir().map(|d| d.join("dev.gravionlabs.mcp-studio").join("proxy.json"))
        })
        .context("cannot locate the MCP Studio data directory")
}

async fn run() -> anyhow::Result<()> {
    let Some(args) = parse_args(std::env::args().skip(1))? else {
        eprintln!("{USAGE}");
        return Ok(());
    };
    let discovery = discovery_file(args.discovery)?;
    let text = std::fs::read_to_string(&discovery).with_context(|| {
        format!(
            "MCP Studio does not seem to be running (could not read {}). Start the app and try again.",
            discovery.display()
        )
    })?;
    let discovery: Discovery = serde_json::from_str(&text).context("proxy.json is not valid")?;

    let stream = TcpStream::connect(("127.0.0.1", discovery.port))
        .await
        .context("could not reach MCP Studio; is the app running?")?;
    let (read_half, mut write_half) = stream.into_split();

    let mut hello = serde_json::to_vec(&Hello {
        token: &discovery.token,
        target: &args.target,
    })?;
    hello.push(b'\n');
    write_half.write_all(&hello).await?;

    let mut reader = BufReader::new(read_half);
    let mut line = String::new();
    reader.read_line(&mut line).await?;
    let reply: Reply =
        serde_json::from_str(line.trim()).context("unexpected answer from MCP Studio")?;
    if !reply.ok {
        bail!(
            "{}",
            reply
                .error
                .unwrap_or_else(|| "MCP Studio refused the connection".into())
        );
    }

    // Client -> app, then close our write side so the app can end the server's stdin.
    let upstream = tokio::spawn(async move {
        let mut stdin = tokio::io::stdin();
        let _ = tokio::io::copy(&mut stdin, &mut write_half).await;
        let _ = write_half.shutdown().await;
    });
    // App -> client. Ends when the app closes the connection.
    let mut stdout = tokio::io::stdout();
    tokio::io::copy(&mut reader, &mut stdout).await?;
    stdout.flush().await?;
    upstream.abort();
    Ok(())
}

#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        eprintln!("mcp-studio-proxy: {error:#}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> anyhow::Result<Option<Args>> {
        parse_args(args.iter().map(|arg| (*arg).to_owned()))
    }

    fn target(args: &[&str]) -> Target {
        parse(args).unwrap().unwrap().target
    }

    fn refusal(args: &[&str]) -> String {
        parse(args).unwrap_err().to_string()
    }

    #[test]
    fn one_target_is_taken() {
        assert_eq!(target(&["--server", "a b"]), Target::Server("a b".into()));
        assert_eq!(
            target(&["--mock", "My Shop", "--discovery", "x.json"]),
            Target::Mock("My Shop".into())
        );
    }

    #[test]
    fn both_targets_or_none_are_refused() {
        for both in [
            ["--server", "a", "--mock", "b"],
            ["--mock", "b", "--server", "a"],
        ] {
            assert!(refusal(&both).contains("cannot be used together"));
        }
        assert!(refusal(&[]).contains("--server <id-or-name> or --mock <name> is required"));
    }

    #[test]
    fn a_target_without_its_value_is_refused() {
        assert!(refusal(&["--mock"]).contains("--mock needs a name"));
        assert!(refusal(&["--server", "a", "--mock"]).contains("--mock needs a name"));
        assert!(refusal(&["--server"]).contains("--server needs"));
    }

    #[test]
    fn the_hello_names_only_the_chosen_target() {
        let hello = |target: Target| {
            serde_json::to_string(&Hello {
                token: "t",
                target: &target,
            })
            .unwrap()
        };
        assert_eq!(
            hello(Target::Server("a".into())),
            r#"{"token":"t","server":"a"}"#
        );
        assert_eq!(
            hello(Target::Mock("b".into())),
            r#"{"token":"t","mock":"b"}"#
        );
    }
}
