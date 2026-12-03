use clap::Parser;

/// MCP Studio command-line program.
#[derive(Debug, Parser)]
#[command(name = "mcp-studio-cli", version, about, long_about = None)]
struct Cli {}

fn main() -> anyhow::Result<()> {
    let _cli = Cli::parse();
    Ok(())
}
