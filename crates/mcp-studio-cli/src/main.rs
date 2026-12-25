mod common;
mod compare;
mod processes;
mod report;
mod run;
mod servers;
mod test;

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
    Test(test::TestArgs),
    Compare(compare::CompareArgs),
}

fn main() -> ExitCode {
    // Usage errors end here with exit code 2.
    let cli = Cli::parse();
    match cli.command {
        Command::Run(args) => run::main(args),
        Command::Test(args) => test::main(args),
        Command::Compare(args) => compare::main(args),
    }
}
