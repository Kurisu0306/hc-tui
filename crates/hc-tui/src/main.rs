use std::process::ExitCode;

use hc_tui::cli::{Action, Options, SKILL, help_text, parse, run_options, upgrade, version_text};
use hc_tui::restart::exec_installed;

fn main() -> ExitCode {
    match parse(std::env::args().skip(1)) {
        Ok(Action::Help) => {
            println!("{}", help_text());
            ExitCode::SUCCESS
        }
        Ok(Action::Version) => {
            println!("{}", version_text());
            ExitCode::SUCCESS
        }
        Ok(Action::Skill) => {
            print!("{SKILL}");
            ExitCode::SUCCESS
        }
        Ok(Action::Upgrade) => upgrade(),
        Ok(Action::Run(options)) => run_client(&options),
        Ok(Action::ImportHerdr(options)) => import_herdr(&options),
        Err(message) => {
            eprintln!("error: {message}");
            eprintln!("Try 'hc-tui --help' for more information.");
            ExitCode::from(2)
        }
    }
}

/// `hc-tui import-herdr`: no terminal UI, no core start.
fn import_herdr(options: &hc_tui::import_cli::ImportOptions) -> ExitCode {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("error: runtime: {e}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(hc_tui::import_cli::run(
        options,
        &hc_proto::endpoint::env_snapshot(),
        &hc_proto::endpoint::Sys,
    )) {
        Ok(report) => {
            print!("{report}");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

/// Runs the client. A restart execs the installed binary only after the
/// runtime is gone and `run_options` has restored the terminal.
fn run_client(options: &Options) -> ExitCode {
    let outcome = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt.block_on(run_options(
            options,
            &hc_proto::endpoint::env_snapshot(),
            &hc_proto::endpoint::Sys,
        )),
        Err(e) => {
            eprintln!("error: runtime: {e}");
            return ExitCode::FAILURE;
        }
    };
    match outcome {
        Ok(None) => ExitCode::SUCCESS,
        Ok(Some(bin)) => {
            let error = exec_installed(&bin, std::env::args_os().skip(1));
            eprintln!("error: restart: {}: {error}", bin.display());
            ExitCode::FAILURE
        }
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}
