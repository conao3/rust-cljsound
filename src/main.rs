use std::{
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

use clap::{Args, Parser, Subcommand, ValueEnum};
use cljsound::{check, content_mapper, document::Mode, lsp};

#[derive(Parser)]
#[command(
    version,
    about = "A Clojure type checker and diagnostics language server"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Check Clojure files or directories
    Check(CheckArgs),
    /// Run the LSP server over stdin/stdout
    Server {
        /// Initial diagnostic filtering mode (can be overridden by initializationOptions.mode)
        #[arg(long, value_enum, default_value = "parallel")]
        mode: Mode,
    },
    /// Run the TypeScript 7.1 content mapper over stdio
    ContentMapper,
}

#[derive(Args)]
struct CheckArgs {
    /// Files or directories to check (defaults to current directory)
    paths: Vec<PathBuf>,
    /// Diagnostic filtering mode (parallel for clojure-lsp co-existence, standalone for all checks)
    #[arg(long, value_enum, default_value = "parallel")]
    mode: Mode,
    /// Output format for reported diagnostics
    #[arg(long, value_enum, default_value = "text")]
    output: Output,
    /// Exit with status 1 when any possible type error (warning) is reported
    #[arg(long)]
    deny_warnings: bool,
    /// Exit with status 2 when no .clj or .cljc file is found
    #[arg(long)]
    fail_on_empty: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum Output {
    /// Human-readable `path:line:col: severity [code]: message` lines
    Text,
    /// Pretty-printed JSON diagnostic array
    Json,
    /// SARIF 2.1.0 report for GitHub Code Scanning
    Sarif,
}

const TROUBLE: u8 = 2;

fn check(args: &CheckArgs) -> io::Result<ExitCode> {
    let report = check::check_paths(&args.paths, args.mode)?;
    let diagnostics = &report.diagnostics;
    match write_report(diagnostics, args.output) {
        // The reader stopped early, as `head` does. The exit status still
        // describes the checked files.
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => {}
        written => written?,
    }
    for error in &report.unreadable {
        eprintln!("cljsound: {error}");
    }
    if report.files == 0 {
        let level = if args.fail_on_empty { "" } else { "warning: " };
        eprintln!("cljsound: {level}no .clj or .cljc files found");
    }
    if !report.unreadable.is_empty() || (args.fail_on_empty && report.files == 0) {
        return Ok(ExitCode::from(TROUBLE));
    }
    let failed = diagnostics
        .iter()
        .any(|item| args.deny_warnings || item.diagnostic.severity == 1);
    Ok(success(!failed))
}

fn write_report(diagnostics: &[check::FileDiagnostic], output: Output) -> io::Result<()> {
    let mut out = io::BufWriter::new(io::stdout().lock());
    match output {
        Output::Text => {
            for item in diagnostics {
                writeln!(
                    out,
                    "{}",
                    check::format_text_line(&item.path, &item.diagnostic)
                )?;
            }
        }
        Output::Json => writeln!(out, "{}", serde_json::to_string_pretty(diagnostics)?)?,
        Output::Sarif => writeln!(
            out,
            "{}",
            serde_json::to_string_pretty(&check::to_sarif(diagnostics))?
        )?,
    }
    out.flush()
}

fn success(ok: bool) -> ExitCode {
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn run(cli: Cli) -> io::Result<ExitCode> {
    match cli.command {
        Command::Check(args) => check(&args),
        Command::Server { mode } => {
            lsp::serve(io::stdin().lock(), io::stdout().lock(), mode).map(success)
        }
        Command::ContentMapper => content_mapper::serve(io::stdin().lock(), io::stdout().lock())
            .map(|()| ExitCode::SUCCESS),
    }
}

fn main() -> ExitCode {
    run(Cli::parse()).unwrap_or_else(|error| {
        eprintln!("cljsound: {error}");
        ExitCode::from(TROUBLE)
    })
}
