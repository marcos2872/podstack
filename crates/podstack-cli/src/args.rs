// SPDX-License-Identifier: GPL-3.0-or-later
//! Parser de flags/posicionais por comando (após remoção das globais).

use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Default)]
pub struct Parsed {
    pub positionals: Vec<String>,
    pub opts: HashMap<String, Vec<String>>,
    pub bools: HashSet<String>,
    pub rest: Vec<String>,
}

impl Parsed {
    pub fn has(&self, name: &str) -> bool {
        self.bools.contains(name)
    }

    pub fn value(&self, name: &str) -> Option<&str> {
        self.opts
            .get(name)
            .and_then(|values| values.last())
            .map(String::as_str)
    }

    pub fn values(&self, name: &str) -> Vec<String> {
        self.opts.get(name).cloned().unwrap_or_default()
    }

    pub fn positional(&self, index: usize) -> Option<&str> {
        self.positionals.get(index).map(String::as_str)
    }
}

/// `value_flags`/`bool_flags` usam nomes canônicos sem `--`.
/// `aliases` mapeia `-a`/`--foo` -> nome canônico.
pub fn parse_args(
    tokens: &[String],
    value_flags: &[&str],
    bool_flags: &[&str],
    aliases: &[(&str, &str)],
) -> Result<Parsed, String> {
    let values: HashSet<&str> = value_flags.iter().copied().collect();
    let bools: HashSet<&str> = bool_flags.iter().copied().collect();
    let alias_map: HashMap<&str, &str> = aliases.iter().copied().collect();
    let mut parsed = Parsed::default();
    let mut iter = tokens.iter().peekable();
    let mut after_dd = false;

    while let Some(token) = iter.next() {
        if after_dd {
            parsed.rest.push(token.clone());
            continue;
        }
        if token == "--" {
            after_dd = true;
            continue;
        }
        if token == "-" || !token.starts_with('-') {
            parsed.positionals.push(token.clone());
            continue;
        }

        let (raw_name, inline_value) = if let Some(rest) = token.strip_prefix("--") {
            match rest.find('=') {
                Some(idx) => (
                    format!("--{}", &rest[..idx]),
                    Some(rest[idx + 1..].to_string()),
                ),
                None => (token.clone(), None),
            }
        } else {
            (token.clone(), None)
        };

        let canonical = alias_map
            .get(raw_name.as_str())
            .copied()
            .or_else(|| {
                if raw_name.starts_with("--") {
                    Some(raw_name.trim_start_matches('-'))
                } else {
                    None
                }
            })
            .ok_or_else(|| format!("flag desconhecida: {token}"))?;

        if values.contains(canonical) {
            let value = match inline_value {
                Some(v) => v,
                None => iter
                    .next()
                    .cloned()
                    .ok_or_else(|| format!("a flag {raw_name} exige um valor"))?,
            };
            parsed
                .opts
                .entry(canonical.to_string())
                .or_default()
                .push(value);
        } else if bools.contains(canonical) {
            if inline_value.is_some() {
                return Err(format!("a flag {raw_name} não aceita valor"));
            }
            parsed.bools.insert(canonical.to_string());
        } else {
            return Err(format!("flag desconhecida: {token}"));
        }
    }
    Ok(parsed)
}
