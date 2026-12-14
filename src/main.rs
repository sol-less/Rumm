#![cfg_attr(not(feature = "alpm-backend"), allow(dead_code))]
#[cfg(feature = "alpm-backend")]
mod alpm_backend;
mod cli;
mod exec;
mod lock;
mod plan;
mod privilege;
mod ui;

use exec::Backend;
use plan::{Command, Opts};
use std::process::ExitCode;

#[cfg(feature = "alpm-backend")]
fn real_backend(opts: &Opts) -> Result<Box<dyn Backend>, String> {
    alpm_backend::AlpmBackend::new(opts).map(|b| Box::new(b) as Box<dyn Backend>)
}

#[cfg(not(feature = "alpm-backend"))]
fn real_backend(_: &Opts) -> Result<Box<dyn Backend>, String> {
    Err("this build has no libalpm backend; use --dry-run".into())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match cli::parse(&args) {
        Ok(Command::About) => ui::about(),
        Ok(Command::Version) => ui::version(),
        Ok(Command::Help) => ui::help(),
        Ok(Command::Run(steps, opts)) => {
            if steps.is_empty() {
                ui::help();
                return ExitCode::from(2);
            }
            let mut backend: Box<dyn Backend> = if opts.dry_run {
                ui::note("dry-run: nothing will be changed");
                Box::new(exec::DryRun)
            } else {
                if lock::needs_lock(&steps) && !privilege::is_root() {
                    eprintln!(
                        "rumm: you cannot perform this operation unless you are root (try: sudo rumm {})",
                        args.join(" ")
                    );
                    return ExitCode::FAILURE;
                }
                match real_backend(&opts) {
                    Ok(b) => b,
                    Err(e) => {
                        eprintln!("rumm: {e}");
                        return ExitCode::FAILURE;
                    }
                }
            };
            let path = lock::lock_path(opts.dbpath.as_deref());
            let _guard = if !lock::needs_lock(&steps) {
                None
            } else if backend.mutates() && !backend.owns_lock() {
                match lock::Lock::acquire(&path) {
                    Ok(g) => Some(g),
                    Err(e) => {
                        eprintln!("rumm: {e}");
                        return ExitCode::FAILURE;
                    }
                }
            } else {
                if let Some(msg) = lock::peek(&path) {
                    ui::note(&format!("warning: {msg}"));
                }
                None
            };
            let report = exec::execute(&steps, opts.keep_going, backend.as_mut());
            ui::summary(report.done, report.failed, report.skipped);
            if report.failed > 0 {
                return ExitCode::FAILURE;
            }
        }
        Err(e) => {
            eprintln!("rumm: {e}");
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}
