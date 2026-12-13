use std::{io::Write, process::ExitCode};

use bekernel_server::{
    cli::{Cli, LOG_PREFIX},
    launch::launch,
};
use clap::Parser;

#[tokio::main]
async fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => error.exit(),
    };
    match launch(cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            writeln!(std::io::stderr().lock(), "{LOG_PREFIX}: {error}").ok();
            ExitCode::FAILURE
        }
    }
}
