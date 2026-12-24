//! `rsadb` — a small command-line front end for the library.

mod cli;
mod commands;
mod connect;

use clap::Parser as _;
use std::io::Write as _;
use std::process::ExitCode;

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let args = cli::Cli::parse();
    match commands::run(args).await {
        Ok(()) => ExitCode::SUCCESS,
        // The reader of our output went away (`rsadb ls / | head`): stop quietly, as a tool
        // killed by SIGPIPE would.
        Err(err) if cli::is_broken_pipe(&err) => ExitCode::from(cli::BROKEN_PIPE_EXIT),
        Err(err) => {
            // Nothing is left to report a failure to if stderr itself is gone; the status says it.
            let _ = writeln!(std::io::stderr(), "rsadb: {err}");
            ExitCode::from(cli::exit_code(&err))
        }
    }
}
