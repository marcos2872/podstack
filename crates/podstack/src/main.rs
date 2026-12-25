// SPDX-License-Identifier: GPL-3.0-or-later
//! Binário único `podstack`: roteia subcomandos normais para
//! `podstack_cli::run_async`, `mcp serve` para `podstack_mcp::run_stdio` e
//! `agent ...` para `podstack_agent`.

use std::process::ExitCode;

fn usage() -> &'static str {
    "uso:\n  podstack <recurso> <verbo> [flags]   (CLI; use --help)\n  podstack mcp serve [--client ID] [--exec in-process|subprocess]\n  podstack agent <install|uninstall|status|doctor|print-config> [CLIENT] [flags]\n"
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
            // `--client ""` não herda PODSTACK_MCP_CLIENT: usa o default.
            client = if value.trim().is_empty() {
                "unknown".to_string()
            } else {
                value
            };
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
    let mut client_flag: Option<String> = None;
    let mut client_positional: Option<String> = None;
    let accepts_positional = matches!(
        sub.as_str(),
        "install" | "uninstall" | "print-config" | "print_config"
    );
    let mut project = false;
    let mut print_only = false;
    let mut json_output = false;
    let mut update = false;
    let mut rotate = false;
    let mut transport = "stdio".to_string();
    let mut index = 1usize;
    while index < args.len() {
        if let Some(value) = value_after(args, &mut index, "--client") {
            client_flag = Some(value);
        } else if let Some(value) = value_after(args, &mut index, "--transport") {
            transport = value;
        } else if args[index] == "--project" {
            project = true;
            index += 1;
        } else if args[index] == "--print" || args[index] == "--dry-run" {
            print_only = true;
            index += 1;
        } else if args[index] == "--json" {
            json_output = true;
            index += 1;
        } else if args[index] == "--update" {
            update = true;
            index += 1;
        } else if args[index] == "--rotate" {
            rotate = true;
            index += 1;
        } else if accepts_positional && !args[index].starts_with('-') {
            if client_positional.is_some() {
                eprintln!("podstack agent: cliente especificado mais de uma vez");
                return 2;
            }
            client_positional = Some(args[index].clone());
            index += 1;
        } else if args[index] == "--help" || args[index] == "-h" {
            println!(
                "uso: podstack agent <install|uninstall|status|doctor|print-config> [CLIENT] [--client ID] [--project] [--print] [--json] [--update] [--rotate] [--transport stdio]\n\
                 \n\
                 CLIENT posicional (ex.: `podstack agent install claude-code --print`) é aceito\n\
                 em install/uninstall/print-config; --client ID funciona em todos os subcomandos.\n\
                 Clientes: claude-code, codex, pi, cursor, opencode."
            );
            return 0;
        } else {
            eprintln!("podstack agent: argumento desconhecido '{}'", args[index]);
            return 2;
        }
    }
    if client_flag.is_some() && client_positional.is_some() {
        eprintln!("podstack agent: informe o cliente via posicional ou --client, não ambos");
        return 2;
    }
    let client = client_flag
        .or(client_positional)
        .unwrap_or_else(|| "claude-code".to_string());
    if update && sub != "install" {
        eprintln!("podstack agent: --update só é válido com o subcomando install");
        return 2;
    }
    if update && rotate {
        eprintln!("podstack agent: --update e --rotate são mutuamente exclusivos");
        return 2;
    }
    if transport != "stdio" {
        eprintln!("podstack agent: transporte '{transport}' não suportado (somente stdio, D18)");
        return 2;
    }
    let outcome = match sub.as_str() {
        "install" if update => podstack_agent::update(&client, project, print_only),
        "install" => podstack_agent::install_with_options(&client, project, print_only, rotate),
        "uninstall" => podstack_agent::uninstall(&client, project),
        "status" => {
            if json_output {
                match serde_json::to_string_pretty(&podstack_agent::status_report()) {
                    Ok(text) => {
                        println!("{text}");
                        Ok(())
                    }
                    Err(err) => Err(anyhow::anyhow!(err)),
                }
            } else {
                podstack_agent::status()
            }
        }
        "doctor" => {
            let report = podstack_agent::doctor_report();
            if json_output {
                match serde_json::to_string_pretty(&report) {
                    Ok(text) => {
                        println!("{text}");
                        if report.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
                            Ok(())
                        } else {
                            Err(anyhow::anyhow!("diagnóstico encontrou problemas"))
                        }
                    }
                    Err(err) => Err(anyhow::anyhow!(err)),
                }
            } else {
                match podstack_agent::doctor_with_report(&report) {
                    Ok(true) => Ok(()),
                    Ok(false) => Err(anyhow::anyhow!("diagnóstico encontrou problemas")),
                    Err(err) => Err(err),
                }
            }
        }
        "print-config" | "print_config" => podstack_agent::print_config(&client),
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
        _ => podstack_cli::run_async(args, &mut podstack_cli::StdIo).await,
    };
    ExitCode::from(code.clamp(0, 255) as u8)
}
