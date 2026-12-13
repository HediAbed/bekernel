use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use vm_host::{BootCheckRequest, JobRequest, Transcript, boot_check, printable_text, run_job};

#[derive(Debug, Parser)]
#[command(about = "Run the bekernel virtual machine without a browser")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    #[command(about = "Start the desktop image and print its layers as JSON")]
    BootCheck {
        #[arg(long, help = "Single-CPU kernel")]
        kernel: PathBuf,
        #[arg(long, help = "SMP kernel")]
        smp_kernel: PathBuf,
        #[arg(long, help = "Directory with layers.json and the layer files")]
        layers: PathBuf,
    },
    #[command(about = "Run a build job in the virtual machine")]
    RunJob {
        #[arg(help = "File that describes the build job")]
        job_file: PathBuf,
        #[arg(long, help = "Single-CPU kernel")]
        kernel: PathBuf,
        #[arg(long, help = "SMP kernel")]
        smp_kernel: PathBuf,
    },
}

fn boot_check_command(request: &BootCheckRequest) -> Result<(), String> {
    let transcript = Transcript::default();
    match boot_check(request, &transcript) {
        Ok(report) => {
            let line = serde_json::to_string(&report).map_err(|error| error.to_string())?;
            writeln!(io::stdout(), "{line}").map_err(|error| error.to_string())
        }
        Err(error) => Err(format!("{}\n{error}", printable_text(&transcript.text()))),
    }
}

fn run_job_command(request: &JobRequest) -> Result<(), String> {
    let transcript = Transcript::default();
    run_job(request, &transcript).map_err(|error| format!("{}\n{error}", printable_text(&transcript.text())))
}

fn main() -> ExitCode {
    let outcome = match Cli::parse().command {
        Command::BootCheck { kernel, smp_kernel, layers } => {
            boot_check_command(&BootCheckRequest { kernel, smp_kernel, layers })
        }
        Command::RunJob { job_file, kernel, smp_kernel } => {
            run_job_command(&JobRequest { job_file, kernel, smp_kernel })
        }
    };
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            let _ = writeln!(io::stderr(), "{message}");
            ExitCode::FAILURE
        }
    }
}
