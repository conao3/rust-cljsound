use std::{io, path::PathBuf, process::ExitCode};

use clap::{Args, Parser, Subcommand, ValueEnum};
use cljsound::{
    check::{self, FileDiagnostic},
    content_mapper,
    document::Mode,
    lsp,
};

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
    /// Run the LSP server
    Server {
        #[command(subcommand)]
        command: Server,
    },
    /// Run the TypeScript 7.1 content mapper over stdio
    ContentMapper,
}

#[derive(Args)]
#[command(args_conflicts_with_subcommands = true)]
struct CheckArgs {
    #[command(subcommand)]
    command: Option<CheckSubcommand>,
    /// Files or directories to check (defaults to current directory)
    paths: Vec<PathBuf>,
    /// Diagnostic filtering mode (parallel for clojure-lsp co-existence, standalone for all checks)
    #[arg(long, value_enum, default_value = "parallel")]
    mode: Mode,
    /// Output format for reported diagnostics
    #[arg(long, value_enum, default_value = "text")]
    output: Output,
}

#[derive(Subcommand)]
enum CheckSubcommand {
    /// Check a single Clojure file without workspace-wide contract resolution
    CheckFile {
        /// Path to the Clojure (.clj or .cljc) file to check
        #[arg(long)]
        path: PathBuf,
        /// Diagnostic filtering mode
        #[arg(long, value_enum, default_value = "parallel")]
        mode: Mode,
        /// Output format for reported diagnostics
        #[arg(long, value_enum, default_value = "text")]
        output: Output,
    },
}

#[derive(Subcommand)]
enum Server {
    /// Start the LSP server over stdin/stdout
    RunServer {
        /// Initial diagnostic filtering mode (can be overridden by initializationOptions.mode)
        #[arg(long, value_enum, default_value = "parallel")]
        mode: Mode,
    },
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

fn run(cli: Cli) -> io::Result<bool> {
    match cli.command {
        Command::Check(CheckArgs {
            command: Some(CheckSubcommand::CheckFile { path, mode, output }),
            ..
        }) => {
            let diagnostics = check::check_file(&path, mode)?;
            let ok = diagnostics.iter().all(|diag| diag.severity != 1);
            match output {
                Output::Text => {
                    let display = check::normalize_path(&path);
                    for diag in &diagnostics {
                        println!("{}", check::format_text_line(&display, diag));
                    }
                }
                Output::Json => println!("{}", serde_json::to_string_pretty(&diagnostics)?),
                Output::Sarif => {
                    let normalized = check::normalize_path(&path);
                    let wrapped: Vec<_> = diagnostics
                        .into_iter()
                        .map(|diagnostic| FileDiagnostic {
                            path: normalized.clone(),
                            diagnostic,
                        })
                        .collect();
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&check::to_sarif(&wrapped))?
                    );
                }
            }
            Ok(ok)
        }
        Command::Check(CheckArgs {
            command: None,
            paths,
            mode,
            output,
        }) => {
            let diagnostics = check::check_paths(&paths, mode)?;
            let ok = diagnostics.iter().all(|item| item.diagnostic.severity != 1);
            match output {
                Output::Text => {
                    for item in &diagnostics {
                        println!("{}", check::format_text_line(&item.path, &item.diagnostic));
                    }
                }
                Output::Json => println!("{}", serde_json::to_string_pretty(&diagnostics)?),
                Output::Sarif => {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&check::to_sarif(&diagnostics))?
                    );
                }
            }
            Ok(ok)
        }
        Command::Server {
            command: Server::RunServer { mode },
        } => lsp::serve(io::stdin().lock(), io::stdout().lock(), mode),
        Command::ContentMapper => {
            content_mapper::serve(io::stdin().lock(), io::stdout().lock()).map(|()| true)
        }
    }
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("cljsound: {error}");
            ExitCode::from(2)
        }
    }
}
