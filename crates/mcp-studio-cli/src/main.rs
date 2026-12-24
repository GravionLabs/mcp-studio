mod processes;
mod report;
mod run;
mod servers;

use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// MCP Studio command-line program.
#[derive(Debug, Parser)]
#[command(name = "mcp-studio-cli", version, about, long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    Run(run::RunArgs),
}

fn main() -> ExitCode {
    // Usage errors end here with exit code 2.
    let cli = Cli::parse();
    match cli.command {
        Command::Run(args) => run::main(args),
    }
}
