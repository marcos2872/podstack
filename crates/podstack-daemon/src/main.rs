// SPDX-License-Identifier: GPL-3.0-or-later
//! Binário `podstackd`: daemon JSON-RPC do PodStack.

use clap::Parser;
use podstack_core::Paths;
use podstack_daemon::{Daemon, DaemonConfig};
use std::path::PathBuf;
use std::process::ExitCode;
use tracing_subscriber::EnvFilter;

#[derive(Debug, Parser)]
#[command(
    name = "podstackd",
    version,
    about = "PodStack daemon (JSON-RPC NDJSON em Unix socket)"
)]
struct Args {
    /// Socket de controle (default: $XDG_RUNTIME_DIR/podstack/control.sock)
    #[arg(long, value_name = "PATH")]
    socket: Option<PathBuf>,
    /// Socket de agentes (default: $XDG_RUNTIME_DIR/podstack/agent.sock)
    #[arg(long, value_name = "PATH")]
    agent_socket: Option<PathBuf>,
    /// Não abre o agent.sock
    #[arg(long)]
    no_agent: bool,
}

fn init_tracing() {
    let default_level = std::env::var("PODSTACK_LOG_LEVEL").unwrap_or_else(|_| "info".to_string());
    let filter = EnvFilter::try_from_default_env()
        .or_else(|_| EnvFilter::try_new(&default_level))
        .unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .try_init();
}

#[tokio::main]
async fn main() -> ExitCode {
    init_tracing();
    let args = Args::parse();
    let paths = Paths::from_env();
    let mut config = DaemonConfig::from_paths(&paths);
    if let Some(socket) = args.socket {
        config.control_socket = socket;
    }
    if args.no_agent {
        config.agent_socket = None;
    } else if let Some(agent_socket) = args.agent_socket {
        config.agent_socket = Some(agent_socket);
    }

    let daemon = Daemon::new(config);
    let result = daemon
        .run_until(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await;
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::error!(error = %err, "podstackd encerrou com erro");
            eprintln!("podstackd: {err}");
            ExitCode::FAILURE
        }
    }
}
