use std::process::ExitCode;

use clap::Parser;
use plankey::adapters::inbound::commands::Cli;

#[tokio::main]
async fn main() -> ExitCode {
    match plankey::bootstrap::run(Cli::parse().command).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("plankey: {error}");
            ExitCode::FAILURE
        }
    }
}
