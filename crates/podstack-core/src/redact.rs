// SPDX-License-Identifier: GPL-3.0-or-later
//! Redaction de segredos para logs, auditoria, envelopes e JSON.
//!
//! Regras:
//! - chaves que contenham `password`/`passwd`/`token`/`secret`/`key`/
//!   `authorization`/`credential`/`cookie` têm o valor
//!   trocado por [`REDACTED`];
//! - objetos `env` redigem apenas as entradas sensíveis;
//! - blocos PEM de chave privada são removidos;
//! - parâmetros `token=...`, `password=...`, `Authorization: Bearer ...` e
//!   userinfo de URL (`scheme://user:senha@host`) são mascarados.

use serde_json::{Map, Value};

/// Marcador usado no lugar de segredos.
pub const REDACTED: &str = "[REDACTED]";

const SENSITIVE_WORDS: &[&str] = &[
    "password",
    "passwd",
    "passphrase",
    "token",
    "secret",
    "key",
    "authorization",
    "credential",
    "cookie",
    "private",
    "identityfile",
];

/// `true` se o nome de campo indica segredo.
pub fn is_sensitive_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    SENSITIVE_WORDS.iter().any(|word| lower.contains(word))
}

/// Redige um [`Value`] recursivamente, sem alterar a estrutura.
pub fn redact_json(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, item) in map {
                if is_sensitive_key(key) {
                    out.insert(key.clone(), Value::String(REDACTED.into()));
                } else if key.eq_ignore_ascii_case("env") && item.is_object() {
                    out.insert(key.clone(), redact_env_object(item));
                } else {
                    out.insert(key.clone(), redact_json(item));
                }
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(redact_json).collect()),
        Value::String(text) => Value::String(redact_str(text)),
        other => other.clone(),
    }
}

fn redact_env_object(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, item) in map {
                if is_sensitive_key(key) {
                    out.insert(key.clone(), Value::String(REDACTED.into()));
                } else {
                    out.insert(key.clone(), redact_json(item));
                }
            }
            Value::Object(out)
        }
        other => redact_json(other),
    }
}

/// Redige uma string livre (headers, query strings, PEM, URLs com userinfo).
pub fn redact_str(input: &str) -> String {
    let without_pem = redact_pem(input);
    let without_userinfo = redact_url_userinfo(&without_pem);
    let without_assignments = redact_assignments(&without_userinfo);
    without_assignments
}

fn redact_pem(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    loop {
        let Some(begin) = rest.find("-----BEGIN ") else {
            out.push_str(rest);
            break;
        };
        let after_begin = begin + "-----BEGIN ".len();
        let Some(header_end_rel) = rest[after_begin..].find("-----") else {
            out.push_str(rest);
            break;
        };
        let header = &rest[after_begin..after_begin + header_end_rel];
        if !header.contains("PRIVATE KEY") {
            // não é chave privada: copia o marcador e segue procurando
            let cut = after_begin + header_end_rel + "-----".len();
            out.push_str(&rest[..cut]);
            rest = &rest[cut..];
            continue;
        }
        let end_marker_start = after_begin + header_end_rel + "-----".len();
        match rest[end_marker_start..].find("-----END ") {
            Some(end_rel) => {
                let end_abs = end_marker_start + end_rel;
                let end_close_rel = rest[end_abs..].find("-----");
                out.push_str(&rest[..begin]);
                out.push_str(REDACTED);
                if let Some(close_rel) = end_close_rel {
                    let cut = end_abs + close_rel + "-----".len();
                    rest = &rest[cut..];
                } else {
                    rest = "";
                }
            }
            None => {
                out.push_str(&rest[..begin]);
                out.push_str(REDACTED);
                rest = "";
            }
        }
    }
    out
}

fn redact_url_userinfo(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(scheme) = rest.find("://") {
        let after = scheme + 3;
        out.push_str(&rest[..after]);
        let authority_rest = &rest[after..];
        let authority_end = authority_rest
            .find(|c: char| c == '/' || c == '?' || c == '#' || c.is_whitespace())
            .unwrap_or(authority_rest.len());
        let authority = &authority_rest[..authority_end];
        if let Some(at) = authority.rfind('@') {
            let userinfo = &authority[..at];
            if let Some(colon) = userinfo.find(':') {
                out.push_str(&userinfo[..=colon]);
                out.push_str(REDACTED);
                out.push_str(&authority[at..]);
                rest = &authority_rest[authority_end..];
                continue;
            }
        }
        out.push_str(authority);
        rest = &authority_rest[authority_end..];
    }
    out.push_str(rest);
    out
}

fn is_name_boundary(byte: u8) -> bool {
    !(byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

fn is_value_end(byte: u8) -> bool {
    matches!(
        byte,
        b'&' | b' ' | b'\t' | b'\n' | b'\r' | b'"' | b'\'' | b',' | b';' | b'}' | b')' | b']'
    )
}

fn redact_assignments(input: &str) -> String {
    const NAMES: &[&str] = &[
        "authorization",
        "access_token",
        "refresh_token",
        "client_secret",
        "password",
        "passwd",
        "passphrase",
        "credential",
        "secret",
        "token",
        "api_key",
        "apikey",
        "key",
    ];
    let bytes = input.as_bytes();
    let lower: Vec<u8> = bytes.iter().map(|b| b.to_ascii_lowercase()).collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    let mut copied_until = 0usize;

    while i < bytes.len() {
        if i > 0 && !is_name_boundary(bytes[i - 1]) {
            i += 1;
            continue;
        }
        let mut matched: Option<usize> = None;
        for name in NAMES {
            let name_bytes = name.as_bytes();
            if i + name_bytes.len() > lower.len() {
                continue;
            }
            if &lower[i..i + name_bytes.len()] != name_bytes {
                continue;
            }
            let mut j = i + name_bytes.len();
            // separador opcional com espaços antes de '=' ou ':'
            let mut k = j;
            while k < bytes.len() && (bytes[k] == b' ' || bytes[k] == b'\t') {
                k += 1;
            }
            if k >= bytes.len() || (bytes[k] != b'=' && bytes[k] != b':') {
                continue;
            }
            // no caso de ':' em texto corrido, exige espaço depois ou Bearer
            j = k + 1;
            while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
                j += 1;
            }
            if j >= bytes.len() {
                continue;
            }
            let quote = if bytes[j] == b'"' || bytes[j] == b'\'' {
                Some(bytes[j])
            } else {
                None
            };
            let value_start = if quote.is_some() { j + 1 } else { j };
            let mut value_end = if let Some(q) = quote {
                let mut end = value_start;
                while end < bytes.len() && bytes[end] != q {
                    end += 1;
                }
                end
            } else {
                let mut end = value_start;
                while end < bytes.len() && !is_value_end(bytes[end]) {
                    end += 1;
                }
                end
            };
            // `Authorization: Bearer <token>`: o valor é o esquema + credencial
            if quote.is_none() && *name == "authorization" {
                let rest = &lower[value_start..];
                if rest.starts_with(b"bearer ") || rest.starts_with(b"basic ") {
                    let mut end = value_end;
                    while end < bytes.len()
                        && !matches!(bytes[end], b'\n' | b'\r' | b'"' | b'\'' | b'}' | b',')
                    {
                        end += 1;
                    }
                    value_end = end;
                }
            }
            if value_end <= value_start {
                continue;
            }
            matched = Some(value_end);
            // copia tudo até value_start, insere REDACTED, pula o valor
            out.push_str(&input[copied_until..value_start]);
            out.push_str(REDACTED);
            copied_until = value_end;
            i = value_end;
            break;
        }
        if matched.is_some() {
            continue;
        }
        i += 1;
    }
    out.push_str(&input[copied_until..]);
    out
}
