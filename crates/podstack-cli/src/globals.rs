// SPDX-License-Identifier: GPL-3.0-or-later
//! Flags globais, ambiente e parsing de duração/tamanho.

use crate::errors::CliFailure;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    PtBr,
    EnUs,
}

impl Lang {
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "pt-br" | "pt_br" | "pt" => Some(Self::PtBr),
            "en-us" | "en_us" | "en" => Some(Self::EnUs),
            _ => None,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::PtBr => "pt-BR",
            Self::EnUs => "en-US",
        }
    }
}

pub fn t(lang: Lang, pt: &str, en: &str) -> String {
    match lang {
        Lang::PtBr => pt.to_string(),
        Lang::EnUs => en.to_string(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    Table,
    Text,
    Json,
    Jsonl,
    Quiet,
}

impl OutputFormat {
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "table" => Some(Self::Table),
            "text" => Some(Self::Text),
            "json" => Some(Self::Json),
            "jsonl" | "ndjson" => Some(Self::Jsonl),
            "quiet" => Some(Self::Quiet),
            _ => None,
        }
    }

    pub fn is_json(self) -> bool {
        matches!(self, Self::Json | Self::Jsonl)
    }
}

#[derive(Debug, Clone)]
pub struct Globals {
    pub format: OutputFormat,
    pub explicit_format: bool,
    pub socket: Option<PathBuf>,
    pub context: Option<String>,
    pub no_input: bool,
    pub yes: bool,
    pub dry_run: bool,
    pub wait: Option<bool>,
    pub timeout: Option<Duration>,
    pub for_duration: Option<Duration>,
    pub idempotency_key: Option<String>,
    pub retries: u32,
    pub max_output: Option<usize>,
    pub fields: Option<Vec<String>>,
    pub cursor: Option<String>,
    pub limit: Option<u64>,
    pub filter: Option<String>,
    pub verbose: bool,
    pub trace: bool,
    pub color: String,
    pub lang: Lang,
    pub preserve_exit_code: bool,
    pub trace_id: String,
}

impl Globals {
    pub fn default_with_env() -> Self {
        Self {
            format: OutputFormat::Table,
            explicit_format: false,
            socket: None,
            context: None,
            no_input: false,
            yes: false,
            dry_run: false,
            wait: None,
            timeout: None,
            for_duration: None,
            idempotency_key: None,
            retries: 0,
            max_output: None,
            fields: None,
            cursor: None,
            limit: None,
            filter: None,
            verbose: false,
            trace: false,
            color: if std::env::var_os("NO_COLOR").is_some() {
                "never".into()
            } else {
                "auto".into()
            },
            lang: std::env::var("PODSTACK_LANG")
                .ok()
                .and_then(|v| Lang::parse(&v))
                .unwrap_or(Lang::PtBr),
            preserve_exit_code: false,
            trace_id: podstack_protocol::new_trace_id(),
        }
    }
}

fn env_truthy(name: &str) -> bool {
    match std::env::var(name) {
        Ok(v) => matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        Err(_) => false,
    }
}

/// Pré-varre `--lang` para que erros de parsing de globais já saiam no idioma pedido.
fn prescan_lang(argv: &[String]) -> Lang {
    let mut after_dd = false;
    let mut iter = argv.iter().peekable();
    while let Some(arg) = iter.next() {
        if after_dd {
            break;
        }
        if arg == "--" {
            after_dd = true;
            continue;
        }
        if let Some(value) = arg.strip_prefix("--lang=") {
            if let Some(lang) = Lang::parse(value) {
                return lang;
            }
        }
        if arg == "--lang" {
            if let Some(value) = iter.peek() {
                if let Some(lang) = Lang::parse(value) {
                    return lang;
                }
            }
        }
    }
    std::env::var("PODSTACK_LANG")
        .ok()
        .and_then(|v| Lang::parse(&v))
        .unwrap_or(Lang::PtBr)
}

fn split_long(arg: &str) -> (&str, Option<&str>) {
    match arg.find('=') {
        Some(idx) => (&arg[..idx], Some(&arg[idx + 1..])),
        None => (arg, None),
    }
}

pub fn parse_duration(text: &str) -> Option<Duration> {
    let s = text.trim();
    if s.is_empty() {
        return None;
    }
    let lower = s.to_ascii_lowercase();
    let (number, unit) = if let Some(rest) = lower.strip_suffix("ms") {
        (rest, "ms")
    } else if let Some(rest) = lower.strip_suffix('s') {
        (rest, "s")
    } else if let Some(rest) = lower.strip_suffix('m') {
        (rest, "m")
    } else if let Some(rest) = lower.strip_suffix('h') {
        (rest, "h")
    } else {
        (lower.as_str(), "s")
    };
    let value: f64 = number.parse().ok()?;
    if !value.is_finite() || value < 0.0 {
        return None;
    }
    let secs = match unit {
        "ms" => value / 1000.0,
        "s" => value,
        "m" => value * 60.0,
        "h" => value * 3600.0,
        _ => return None,
    };
    Some(Duration::from_secs_f64(secs))
}

pub fn parse_size_bytes(text: &str) -> Option<u64> {
    let s = text.trim().to_ascii_lowercase().replace(' ', "");
    if s.is_empty() {
        return None;
    }
    let (num, mult) = if let Some(rest) = s.strip_suffix("tib") {
        (rest, 1024u64.pow(4))
    } else if let Some(rest) = s.strip_suffix("gib") {
        (rest, 1024u64.pow(3))
    } else if let Some(rest) = s.strip_suffix("mib") {
        (rest, 1024u64.pow(2))
    } else if let Some(rest) = s.strip_suffix("kib") {
        (rest, 1024u64)
    } else if let Some(rest) = s.strip_suffix("tb") {
        (rest, 1024u64.pow(4))
    } else if let Some(rest) = s.strip_suffix("gb") {
        (rest, 1024u64.pow(3))
    } else if let Some(rest) = s.strip_suffix("mb") {
        (rest, 1024u64.pow(2))
    } else if let Some(rest) = s.strip_suffix("kb") {
        (rest, 1024u64)
    } else if let Some(rest) = s.strip_suffix('t') {
        (rest, 1024u64.pow(4))
    } else if let Some(rest) = s.strip_suffix('g') {
        (rest, 1024u64.pow(3))
    } else if let Some(rest) = s.strip_suffix('m') {
        (rest, 1024u64.pow(2))
    } else if let Some(rest) = s.strip_suffix('k') {
        (rest, 1024u64)
    } else if let Some(rest) = s.strip_suffix('b') {
        (rest, 1)
    } else {
        (s.as_str(), 1)
    };
    let value: f64 = num.parse().ok()?;
    if !value.is_finite() || value < 0.0 {
        return None;
    }
    let bytes = value * mult as f64;
    if bytes > u64::MAX as f64 {
        return None;
    }
    Some(bytes as u64)
}

fn usage(lang: Lang, message: String) -> CliFailure {
    CliFailure::usage(message, lang)
}

fn take_value(
    iter: &mut std::iter::Peekable<std::iter::Skip<std::vec::IntoIter<String>>>,
    inline: Option<&str>,
    global_name: &str,
    lang: Lang,
) -> Result<String, CliFailure> {
    if let Some(value) = inline {
        return Ok(value.to_string());
    }
    iter.next().ok_or_else(|| {
        usage(
            lang,
            t(
                lang,
                &format!("a flag {global_name} exige um valor"),
                &format!("flag {global_name} requires a value"),
            ),
        )
    })
}

/// Pré-varre o formato pedido para que erros de parsing de globais saiam no
/// formato certo (`--json`/`--jsonl`/`--quiet`/`--format`).
pub fn prescan_format(argv: &[String]) -> Option<OutputFormat> {
    let mut i = 0usize;
    while i < argv.len() {
        let arg = &argv[i];
        if arg == "--" {
            break;
        }
        match arg.as_str() {
            "--json" => return Some(OutputFormat::Json),
            "--jsonl" => return Some(OutputFormat::Jsonl),
            "--quiet" | "-q" => return Some(OutputFormat::Quiet),
            "--format" | "--output" | "-o" => {
                if let Some(fmt) = argv.get(i + 1).and_then(|v| OutputFormat::parse(v)) {
                    return Some(fmt);
                }
                i += 1;
            }
            _ => {
                if let Some(value) = arg
                    .strip_prefix("--format=")
                    .or_else(|| arg.strip_prefix("--output="))
                    .or_else(|| arg.strip_prefix("-o="))
                {
                    if let Some(fmt) = OutputFormat::parse(value) {
                        return Some(fmt);
                    }
                }
            }
        }
        i += 1;
    }
    None
}

pub fn prescan_max_output(argv: &[String]) -> Option<usize> {
    let mut i = 0usize;
    while i < argv.len() {
        let arg = &argv[i];
        if arg == "--" {
            break;
        }
        if let Some(value) = arg.strip_prefix("--max-output=") {
            if let Some(bytes) = parse_size_bytes(value) {
                return Some(bytes as usize);
            }
        }
        if arg == "--max-output" {
            if let Some(value) = argv.get(i + 1) {
                if let Some(bytes) = parse_size_bytes(value) {
                    return Some(bytes as usize);
                }
            }
            i += 1;
        }
        i += 1;
    }
    None
}

/// Globals de fallback para erros ocorridos durante o parsing das próprias
/// flags globais (respeita idioma/formato/cap já presentes no argv).
pub fn fallback_globals(argv: &[String]) -> Globals {
    let mut globals = Globals::default_with_env();
    globals.lang = prescan_lang(argv);
    if let Some(format) = prescan_format(argv) {
        globals.format = format;
        globals.explicit_format = true;
    }
    globals.max_output = prescan_max_output(argv);
    if env_truthy("PODSTACK_NO_INPUT") {
        globals.no_input = true;
    }
    if let Ok(value) = std::env::var("PODSTACK_TIMEOUT") {
        globals.timeout = parse_duration(&value);
    }
    if let Ok(value) = std::env::var("PODSTACK_CONTEXT") {
        if !value.trim().is_empty() {
            globals.context = Some(value);
        }
    }
    globals
}

/// Extrai flags globais de qualquer posição antes de `--`.
/// Retorna `(globals, tokens_restantes, pediu_help)`.
pub fn extract_globals(argv: Vec<String>) -> Result<(Globals, Vec<String>, bool), CliFailure> {
    let program = argv
        .first()
        .cloned()
        .unwrap_or_else(|| "podstack".to_string());
    let lang_hint = prescan_lang(&argv);
    let mut globals = Globals::default_with_env();
    globals.lang = lang_hint;
    let mut rest: Vec<String> = Vec::new();
    let mut want_help = false;
    let mut after_dd = false;
    let mut iter = argv.into_iter().skip(1).peekable();
    let mut format_seen = false;

    while let Some(arg) = iter.next() {
        if after_dd {
            rest.push(arg);
            continue;
        }
        if arg == "--" {
            after_dd = true;
            rest.push(arg);
            continue;
        }
        if arg == "--help" || arg == "-h" {
            want_help = true;
            continue;
        }
        if arg == "--json" {
            globals.format = OutputFormat::Json;
            globals.explicit_format = true;
            format_seen = true;
            continue;
        }
        if arg == "--jsonl" {
            globals.format = OutputFormat::Jsonl;
            globals.explicit_format = true;
            format_seen = true;
            continue;
        }
        if arg == "--quiet" || arg == "-q" {
            globals.format = OutputFormat::Quiet;
            globals.explicit_format = true;
            format_seen = true;
            continue;
        }
        if arg == "--no-input" || arg == "-n" {
            globals.no_input = true;
            continue;
        }
        if arg == "--yes" || arg == "-y" {
            globals.yes = true;
            continue;
        }
        if arg == "--dry-run" {
            globals.dry_run = true;
            continue;
        }
        if arg == "--wait" {
            globals.wait = Some(true);
            continue;
        }
        if arg == "--no-wait" {
            globals.wait = Some(false);
            continue;
        }
        if arg == "--verbose" {
            globals.verbose = true;
            continue;
        }
        if arg == "--trace" {
            globals.trace = true;
            continue;
        }
        if arg == "--raw" {
            return Err(usage(
                globals.lang,
                t(
                    globals.lang,
                    "--raw não é suportado: a redaction é sempre aplicada (o modo bruto TTY+auditado não foi implementado)",
                    "--raw is not supported: redaction is always applied (the audited TTY+raw mode is not implemented)",
                ),
            ));
        }
        if arg == "--preserve-exit-code" {
            globals.preserve_exit_code = true;
            continue;
        }

        // `-o` é formato quando o valor é um formato conhecido; caso contrário
        // permanece para comandos como `files download ... -o hosts`.
        if arg == "-o" {
            if let Some(next) = iter.peek() {
                if let Some(fmt) = OutputFormat::parse(next) {
                    let _ = iter.next();
                    globals.format = fmt;
                    globals.explicit_format = true;
                    format_seen = true;
                    continue;
                }
            }
            rest.push(arg);
            continue;
        }
        if let Some(value) = arg.strip_prefix("-o=") {
            if let Some(fmt) = OutputFormat::parse(value) {
                globals.format = fmt;
                globals.explicit_format = true;
                format_seen = true;
                continue;
            }
            rest.push(arg);
            continue;
        }

        let (name, inline) = split_long(&arg);

        match name {
            "--format" => {
                let value = take_value(&mut iter, inline, name, globals.lang)?;
                globals.format = OutputFormat::parse(&value).ok_or_else(|| {
                    usage(
                        globals.lang,
                        t(
                            globals.lang,
                            &format!("formato inválido '{value}' (use table, text, json, jsonl ou quiet)"),
                            &format!("invalid format '{value}' (use table, text, json, jsonl or quiet)"),
                        ),
                    )
                })?;
                globals.explicit_format = true;
                format_seen = true;
            }
            "--output" => {
                // `--output` é alias global de formato quando o valor é um
                // formato conhecido; senão pertence ao comando (ex.: download).
                let inline_format = inline.and_then(OutputFormat::parse);
                if let Some(fmt) = inline_format {
                    globals.format = fmt;
                    globals.explicit_format = true;
                    format_seen = true;
                } else if inline.is_some() {
                    rest.push(arg.clone());
                } else if let Some(fmt) = iter.peek().and_then(|value| OutputFormat::parse(value)) {
                    let _ = iter.next();
                    globals.format = fmt;
                    globals.explicit_format = true;
                    format_seen = true;
                } else {
                    rest.push(arg.clone());
                }
            }
            "--socket" => {
                let value = take_value(&mut iter, inline, name, globals.lang)?;
                globals.socket = Some(PathBuf::from(value));
            }
            "--context" => {
                let value = take_value(&mut iter, inline, name, globals.lang)?;
                globals.context = Some(value);
            }
            "--lang" => {
                let value = take_value(&mut iter, inline, name, globals.lang)?;
                globals.lang = Lang::parse(&value).ok_or_else(|| {
                    usage(
                        globals.lang,
                        t(
                            globals.lang,
                            &format!("idioma inválido '{value}' (use pt-BR ou en-US)"),
                            &format!("invalid language '{value}' (use pt-BR or en-US)"),
                        ),
                    )
                })?;
            }
            "--timeout" => {
                let value = take_value(&mut iter, inline, name, globals.lang)?;
                globals.timeout = Some(parse_duration(&value).ok_or_else(|| {
                    usage(
                        globals.lang,
                        t(
                            globals.lang,
                            &format!("duração inválida '{value}' (ex.: 30s, 500ms, 2m)"),
                            &format!("invalid duration '{value}' (e.g. 30s, 500ms, 2m)"),
                        ),
                    )
                })?);
            }
            "--for" => {
                let value = take_value(&mut iter, inline, name, globals.lang)?;
                globals.for_duration = Some(parse_duration(&value).ok_or_else(|| {
                    usage(
                        globals.lang,
                        t(
                            globals.lang,
                            &format!("duração inválida '{value}' (ex.: 10s)"),
                            &format!("invalid duration '{value}' (e.g. 10s)"),
                        ),
                    )
                })?);
            }
            "--idempotency-key" => {
                let value = take_value(&mut iter, inline, name, globals.lang)?;
                globals.idempotency_key = Some(value);
            }
            "--retries" => {
                let value = take_value(&mut iter, inline, name, globals.lang)?;
                globals.retries = value.parse().map_err(|_| {
                    usage(
                        globals.lang,
                        t(
                            globals.lang,
                            &format!("--retries inválido '{value}'"),
                            &format!("invalid --retries '{value}'"),
                        ),
                    )
                })?;
            }
            "--max-output" => {
                let value = take_value(&mut iter, inline, name, globals.lang)?;
                let bytes = parse_size_bytes(&value).ok_or_else(|| {
                    usage(
                        globals.lang,
                        t(
                            globals.lang,
                            &format!("--max-output inválido '{value}'"),
                            &format!("invalid --max-output '{value}'"),
                        ),
                    )
                })?;
                globals.max_output = Some(bytes as usize);
            }
            "--fields" => {
                let value = take_value(&mut iter, inline, name, globals.lang)?;
                let fields: Vec<String> = value
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                if fields.is_empty() {
                    return Err(usage(
                        globals.lang,
                        t(globals.lang, "--fields vazio", "--fields is empty").to_string(),
                    ));
                }
                globals.fields = Some(fields);
            }
            "--cursor" => {
                let value = take_value(&mut iter, inline, name, globals.lang)?;
                globals.cursor = Some(value);
            }
            "--limit" => {
                let value = take_value(&mut iter, inline, name, globals.lang)?;
                globals.limit = Some(value.parse().map_err(|_| {
                    usage(
                        globals.lang,
                        t(
                            globals.lang,
                            &format!("--limit inválido '{value}'"),
                            &format!("invalid --limit '{value}'"),
                        ),
                    )
                })?);
            }
            "--filter" => {
                let value = take_value(&mut iter, inline, name, globals.lang)?;
                globals.filter = Some(value);
            }
            "--color" => {
                let value = take_value(&mut iter, inline, name, globals.lang)?;
                let value = value.to_ascii_lowercase();
                if !matches!(value.as_str(), "never" | "auto" | "always") {
                    return Err(usage(
                        globals.lang,
                        t(
                            globals.lang,
                            &format!("--color inválido '{value}' (use never, auto ou always)"),
                            &format!("invalid --color '{value}' (use never, auto or always)"),
                        ),
                    ));
                }
                globals.color = value;
            }
            _ => rest.push(arg),
        }
    }

    // Ambiente (menor precedência que flags explícitas).
    if !format_seen {
        if let Ok(value) = std::env::var("PODSTACK_OUTPUT") {
            if let Some(fmt) = OutputFormat::parse(&value) {
                globals.format = fmt;
            }
        }
    }
    if !globals.no_input && env_truthy("PODSTACK_NO_INPUT") {
        globals.no_input = true;
    }
    if globals.timeout.is_none() {
        if let Ok(value) = std::env::var("PODSTACK_TIMEOUT") {
            globals.timeout = parse_duration(&value);
        }
    }
    if globals.context.is_none() {
        if let Ok(value) = std::env::var("PODSTACK_CONTEXT") {
            if !value.trim().is_empty() {
                globals.context = Some(value);
            }
        }
    }
    if std::env::var_os("NO_COLOR").is_some() && !globals.explicit_format {
        globals.color = "never".into();
    }

    let mut tokens = Vec::with_capacity(rest.len() + 1);
    tokens.push(program);
    tokens.extend(rest);
    Ok((globals, tokens, want_help))
}

pub fn env_ci() -> bool {
    env_truthy("CI")
}
