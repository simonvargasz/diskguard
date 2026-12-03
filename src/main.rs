mod activity;
mod ai;
mod cleaner;
mod cli;
mod config;
mod diagnostics;
mod history;
mod i18n;
mod margin;
mod mcp;
mod models;
mod platform;
mod scanner;
mod tui;

use clap::Parser;
use cli::{run_cli, Cli};
use std::process::ExitCode;

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run_cli(cli) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("Error: {:#}", err);
            ExitCode::from(1)
        }
    }
}
