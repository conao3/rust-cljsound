use std::{io, path::PathBuf, process::ExitCode};

use clap::{Parser, Subcommand, ValueEnum};
use cljsound::{
    document::{Document, Mode},
    lsp,
};

#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    Check {
        #[command(subcommand)]
        command: Check,
    },
    Server {
        #[command(subcommand)]
        command: Server,
    },
}

#[derive(Subcommand)]
enum Check {
    CheckFile {
        #[arg(long)]
        path: PathBuf,
        #[arg(long, value_enum, default_value = "parallel")]
        mode: Mode,
        #[arg(long, value_enum, default_value = "text")]
        output: Output,
    },
}

#[derive(Subcommand)]
enum Server {
    RunServer {
        #[arg(long, value_enum, default_value = "parallel")]
        mode: Mode,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Output {
    Text,
    Json,
}

fn run(cli: Cli) -> io::Result<bool> {
    match cli.command {
        Command::Check {
            command: Check::CheckFile { path, mode, output },
        } => {
            let doc = Document::check(std::fs::read_to_string(&path)?, 0)?;
            let diagnostics = doc.diagnostics(mode);
            match output {
                Output::Text => {
                    for diag in &diagnostics {
                        println!(
                            "{}:{}:{}: {} [{}]: {}",
                            path.display(),
                            diag.range.start.line + 1,
                            diag.range.start.character + 1,
                            if diag.severity == 1 {
                                "error"
                            } else {
                                "warning"
                            },
                            diag.code,
                            diag.message
                        );
                    }
                }
                Output::Json => println!("{}", serde_json::to_string_pretty(&diagnostics)?),
            }
            Ok(diagnostics.iter().all(|diag| diag.severity != 1))
        }
        Command::Server {
            command: Server::RunServer { mode },
        } => lsp::serve(io::stdin().lock(), io::stdout().lock(), mode),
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
