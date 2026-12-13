use std::path::PathBuf;
use std::process::ExitCode;

use browser::{BrowserError, Targets, run_desktop, run_host_tests, run_terminal};
use clap::{Args, Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(name = "bekernel-browser", version, about = "Run the bekernel browser tests in headless Chrome")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Args)]
struct TargetArguments {
    #[arg(long, help = "Chrome or Chromium executable")]
    browser: PathBuf,
    #[arg(long, help = "bekernel-server executable")]
    server: PathBuf,
    #[arg(long, help = "Directory with layers.json and the layer files")]
    layers: PathBuf,
    #[arg(long, help = "Directory of the web page")]
    site: PathBuf,
}

#[derive(Debug, Args)]
struct TerminalArguments {
    #[command(flatten)]
    targets: TargetArguments,
    #[arg(long, default_value_t = 1, help = "Number of runs")]
    repeat: u32,
}

#[derive(Debug, Subcommand)]
enum Command {
    #[command(about = "Test the desktop and print the results as JSON")]
    Desktop(TargetArguments),
    #[command(about = "Test the terminal and print the results as JSON")]
    Terminal(TerminalArguments),
    #[command(about = "Run the tests of the browser code and print the results as JSON")]
    HostTests(TargetArguments),
}

impl From<TargetArguments> for Targets {
    fn from(arguments: TargetArguments) -> Self {
        Self {
            browser: arguments.browser,
            server: arguments.server,
            layers: arguments.layers,
            site: arguments.site,
        }
    }
}

fn run(command: Command) -> Result<serde_json::Value, BrowserError> {
    match command {
        Command::Desktop(arguments) => run_desktop(&arguments.into()).map(|report| report.to_json()),
        Command::Terminal(arguments) => {
            run_terminal(&arguments.targets.into(), arguments.repeat).map(|report| report.to_json())
        }
        Command::HostTests(arguments) => run_host_tests(&arguments.into()).map(|report| report.to_json()),
    }
}

fn print_report(report: &serde_json::Value) -> Result<(), BrowserError> {
    let text = serde_json::to_string(report).map_err(BrowserError::Report)?;
    std::io::Write::write_all(&mut std::io::stdout(), format!("{text}\n").as_bytes())
        .map_err(|error| BrowserError::io("stdout")(error))
}

fn main() -> ExitCode {
    let outcome = run(Cli::parse().command).and_then(|report| print_report(&report));
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = std::io::Write::write_all(&mut std::io::stderr(), format!("{error}\n").as_bytes());
            ExitCode::FAILURE
        }
    }
}
