// SPDX-License-Identifier: GPL-3.0-or-later
//! Binário único `podstack`: roteia subcomandos normais para
//! `podstack_cli::run`, `mcp serve` para `podstack_mcp::run_stdio` e
//! `agent ...` para `podstack_agent`.

use std::process::ExitCode;

fn usage() -> &'static str {
    "uso:\n  podstack <recurso> <verbo> [flags]   (CLI; use --help)\n  podstack mcp serve [--client ID] [--exec in-process|subprocess]\n  podstack agent <install|uninstall|status|doctor|print-config> [flags]\n"
}

fn value_after(args: &[String], index: &mut usize, flag: &str) -> Option<String> {
    let arg = args.get(*index)?;
    if let Some(rest) = arg.strip_prefix(&format!("{flag}=")) {
        *index += 1;
        return Some(rest.to_string());
    }
    if arg == flag {
        let value = args.get(*index + 1)?.clone();
        *index += 2;
        return Some(value);
    }
    None
}

async fn run_mcp(args: &[String]) -> i32 {
    let Some(first) = args.first() else {
        eprintln!("{}", usage());
        return 2;
    };
    if first != "serve" {
        eprintln!("podstack mcp: subcomando desconhecido '{first}' (esperado: serve)");
        return 2;
    }
    let mut client = "unknown".to_string();
    let mut exec_mode: Option<String> = None;
    let mut index = 1usize;
    while index < args.len() {
        if let Some(value) = value_after(args, &mut index, "--client") {
            client = value;
        } else if let Some(value) = value_after(args, &mut index, "--exec") {
            exec_mode = Some(value);
        } else if args[index] == "--help" || args[index] == "-h" {
            println!("uso: podstack mcp serve [--client ID] [--exec in-process|subprocess]");
            return 0;
        } else {
            eprintln!(
                "podstack mcp serve: argumento desconhecido '{}'",
                args[index]
            );
            return 2;
        }
    }
    match podstack_mcp::run_stdio(&client, exec_mode.as_deref()).await {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("podstack mcp serve: {err}");
            1
        }
    }
}

fn run_agent(args: &[String]) -> i32 {
    let Some(sub) = args.first() else {
        eprintln!("{}", usage());
        return 2;
    };
    let mut client = "claude-code".to_string();
    let mut project = false;
    let mut print_only = false;
    let mut index = 1usize;
    while index < args.len() {
        if let Some(value) = value_after(args, &mut index, "--client") {
            client = value;
        } else if args[index] == "--project" {
            project = true;
            index += 1;
        } else if args[index] == "--print" {
            print_only = true;
            index += 1;
        } else if args[index] == "--help" || args[index] == "-h" {
            println!(
                "uso: podstack agent <install|uninstall|status|doctor|print-config> [--client ID] [--project] [--print]"
            );
            return 0;
        } else {
            eprintln!("podstack agent: argumento desconhecido '{}'", args[index]);
            return 2;
        }
    }
    let outcome = match sub.as_str() {
        "install" => podstack_agent::install(&client, project, print_only),
        "uninstall" => podstack_agent::uninstall(&client, project),
        "status" => podstack_agent::status(),
        "doctor" => podstack_agent::doctor(),
        "print-config" => podstack_agent::print_config(&client),
        other => {
            eprintln!("podstack agent: subcomando desconhecido '{other}'");
            return 2;
        }
    };
    match outcome {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("podstack agent: {err}");
            1
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let code = match args.get(1).map(String::as_str) {
        Some("mcp") => run_mcp(&args[2..]).await,
        Some("agent") => run_agent(&args[2..]),
        _ => podstack_cli::run(args, &mut podstack_cli::StdIo),
    };
    ExitCode::from(code.clamp(0, 255) as u8)
}
