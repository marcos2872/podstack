// SPDX-License-Identifier: GPL-3.0-or-later
//! Formatação localizada de bytes, durações, percentuais, IDs e datas
//! relativas (`docs/port/05-design-system.md` §7). Funções puras.

use chrono::{DateTime, Utc};

/// Normaliza texto para busca: minúsculas e sem diacríticos pt-BR comuns.
pub fn normalize_search(input: &str) -> String {
    input
        .chars()
        .flat_map(|c| {
            let lower = c.to_lowercase().next().unwrap_or(c);
            match lower {
                'á' | 'à' | 'â' | 'ã' | 'ä' => vec!['a'],
                'é' | 'è' | 'ê' | 'ë' => vec!['e'],
                'í' | 'ì' | 'î' | 'ï' => vec!['i'],
                'ó' | 'ò' | 'ô' | 'õ' | 'ö' => vec!['o'],
                'ú' | 'ù' | 'û' | 'ü' => vec!['u'],
                'ç' => vec!['c'],
                'ñ' => vec!['n'],
                other => vec![other],
            }
        })
        .collect()
}

/// Busca multi-termo em AND, case/diacritic-insensitive, sobre vários campos.
pub fn matches_query(fields: &[&str], query: &str) -> bool {
    let terms: Vec<String> = normalize_search(query)
        .split_whitespace()
        .map(|s| s.to_string())
        .collect();
    if terms.is_empty() {
        return true;
    }
    let haystack: String = fields
        .iter()
        .map(|f| normalize_search(f))
        .collect::<Vec<_>>()
        .join("\u{1f}");
    terms.iter().all(|term| haystack.contains(term.as_str()))
}

/// Formata bytes com unidade binária (B, KB, MB, GB, TB), 1 decimal quando < 10.
pub fn format_bytes(bytes: u64, decimal_comma: bool) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    let sep: &str = if decimal_comma { "," } else { "." };
    if unit == 0 {
        return format!("{bytes} B");
    }
    let rounded = if value >= 10.0 {
        format!("{value:.0}")
    } else {
        let text = format!("{value:.1}");
        text.replace('.', sep)
    };
    format!("{rounded} {}", UNITS[unit])
}

/// Percentual inteiro com sufixo (`12%`); valores fracionários viram 1 decimal.
pub fn format_percent(value: f32) -> String {
    format_percent_localized(value, false)
}

/// Percentual respeitando separador decimal do locale (`12,4%` pt-BR / `12.4%` en-US).
pub fn format_percent_localized(value: f32, pt_br: bool) -> String {
    if !value.is_finite() {
        return "—".to_string();
    }
    let v = value.max(0.0);
    if (v - v.round()).abs() < 0.05 {
        format!("{:.0}%", v)
    } else if pt_br {
        format!("{:.1}%", v).replace('.', ",")
    } else {
        format!("{:.1}%", v)
    }
}

/// Duração relativa ("há 15 min" / "15 min ago").
pub fn format_relative_age(
    created: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
    pt_br: bool,
) -> String {
    let Some(created) = created else {
        return "—".to_string();
    };
    let secs = (now - created).num_seconds().max(0);
    let ago = |amount: i64, unit_pt: &str, unit_en: &str| -> String {
        if pt_br {
            format!("há {amount} {unit_pt}")
        } else {
            format!("{amount} {unit_en} ago")
        }
    };
    if secs < 60 {
        if pt_br {
            "agora".to_string()
        } else {
            "just now".to_string()
        }
    } else if secs < 3600 {
        ago(secs / 60, "min", "min")
    } else if secs < 86_400 {
        ago(secs / 3600, "h", "h")
    } else {
        ago(secs / 86_400, "d", "d")
    }
}

/// Contagem regressiva `m:ss` (ex.: `1:48`).
pub fn format_countdown(seconds: i64) -> String {
    let secs = seconds.max(0);
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// Duração curta: `412 ms`, `1,2 s`, `1 min 12 s`.
pub fn format_duration_ms(ms: u64, pt_br: bool) -> String {
    if ms < 1000 {
        return format!("{ms} ms");
    }
    let secs = ms as f64 / 1000.0;
    if secs < 60.0 {
        let sep: &str = if pt_br { "," } else { "." };
        return format!("{:.1} s", secs).replace('.', sep);
    }
    let total = ms / 1000;
    let minutes = total / 60;
    let rem = total % 60;
    let _ = pt_br;
    format!("{minutes} min {rem} s")
}

/// Nome amigável de distro + versão (ex.: `ubuntu` + `24.04` -> `Ubuntu 24.04`).
pub fn format_distro(distro: &str, version: &str) -> String {
    let name = distro.trim();
    let version = version.trim();
    if name.is_empty() {
        return if version.is_empty() {
            "—".to_string()
        } else {
            version.to_string()
        };
    }
    let friendly = match name.to_ascii_lowercase().as_str() {
        "ubuntu" => "Ubuntu".to_string(),
        "fedora" => "Fedora".to_string(),
        "debian" => "Debian".to_string(),
        "alpine" => "Alpine".to_string(),
        "arch" | "archlinux" => "Arch Linux".to_string(),
        "opensuse" | "opensuse-leap" => "openSUSE".to_string(),
        "rocky" => "Rocky Linux".to_string(),
        "alma" | "almalinux" => "AlmaLinux".to_string(),
        "centos" => "CentOS".to_string(),
        "rhel" | "redhat" => "RHEL".to_string(),
        "nixos" => "NixOS".to_string(),
        "gentoo" => "Gentoo".to_string(),
        "amazon" | "amzn" => "Amazon Linux".to_string(),
        "oracle" | "oraclelinux" => "Oracle Linux".to_string(),
        _ => {
            let mut chars = name.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => name.to_string(),
            }
        }
    };
    if version.is_empty() {
        friendly
    } else {
        format!("{friendly} {version}")
    }
}

/// Recursos de máquina localizados: `8 vCPU · 16 GiB` (pt-BR) / `8 vCPUs · 16 GiB` (en-US).
pub fn format_machine_resources(cpus: u32, memory_mib: u64, pt_br: bool) -> String {
    let mem_gib = memory_mib / 1024;
    if pt_br {
        format!("{cpus} vCPU · {mem_gib} GiB")
    } else if cpus == 1 {
        format!("1 vCPU · {mem_gib} GiB")
    } else {
        format!("{cpus} vCPUs · {mem_gib} GiB")
    }
}

/// Remove prefixos de algoritmo (`sha256:`, `sha512:`, `sha1:`, `md5:`) de IDs/Digests.
pub fn strip_id_algorithm(id: &str) -> &str {
    for prefix in ["sha256:", "sha512:", "sha1:", "md5:", "SHA256:", "SHA512:"] {
        if let Some(rest) = id.strip_prefix(prefix) {
            return rest;
        }
    }
    id
}

/// ID/hash no meio com elipse: 8+4 para longos, 4+4 para médios, sem prefixo
/// de algoritmo (`sha256:` etc.). O valor completo permanece disponível no
/// inspetor/cópia.
pub fn short_id(id: &str) -> String {
    let clean = strip_id_algorithm(id.trim());
    let chars: Vec<char> = clean.chars().collect();
    if chars.len() <= 10 {
        return clean.to_string();
    }
    if chars.len() >= 14 {
        let head: String = chars[..8].iter().collect();
        let tail: String = chars[chars.len() - 4..].iter().collect();
        format!("{head}…{tail}")
    } else {
        let head: String = chars[..4].iter().collect();
        let tail: String = chars[chars.len() - 4..].iter().collect();
        format!("{head}…{tail}")
    }
}

/// Encurta texto longo em fim de linha com elipse (ex.: última ação em lista).
pub fn truncate_end(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        text.to_string()
    }
}

/// Formata data/hora local curta (`14:02:11` ou `23/12 14:02:11`).
pub fn format_audit_time(ts: Option<DateTime<Utc>>, now: DateTime<Utc>) -> String {
    let Some(ts) = ts else {
        return "—".to_string();
    };
    if ts.date_naive() == now.date_naive() {
        ts.format("%H:%M:%S").to_string()
    } else {
        ts.format("%d/%m %H:%M:%S").to_string()
    }
}

/// Formata timestamps de log no fuso local (UTC armazenado como RFC 3339).
pub fn format_log_time(ts: Option<DateTime<Utc>>) -> String {
    match ts {
        Some(ts) => ts
            .with_timezone(&chrono::Local)
            .format("%H:%M:%S%.3f")
            .to_string(),
        None => String::new(),
    }
}

/// Número em pt-BR (vírgula decimal) ou en-US (ponto).
pub fn format_decimal(value: f32, decimals: usize, pt_br: bool) -> String {
    let text = format!("{value:.decimals$}");
    if pt_br {
        text.replace('.', ",")
    } else {
        text
    }
}

/// Regra de layout: abaixo de 1100 px o inspetor vira drawer e a sidebar rail.
pub fn is_compact_layout(viewport_width: f32) -> bool {
    viewport_width < crate::theme::tokens::size::COMPACT_BREAKPOINT
}

/// Largura do drawer do inspetor: 360 px em compacto, 360/400 em regular/wide.
pub fn inspector_width_for(viewport_width: f32) -> f32 {
    use crate::theme::tokens::size;
    if viewport_width < size::COMPACT_BREAKPOINT {
        size::INSPECTOR
    } else if viewport_width >= size::WIDE_BREAKPOINT {
        size::INSPECTOR_WIDE
    } else {
        size::INSPECTOR
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn bytes_formatting() {
        assert_eq!(format_bytes(0, true), "0 B");
        assert_eq!(format_bytes(1024, true), "1,0 KB");
        assert_eq!(format_bytes(1024, false), "1.0 KB");
        assert_eq!(format_bytes(1024 * 1024, true), "1,0 MB");
        assert_eq!(format_bytes(42 * 1024 * 1024, true), "42 MB");
        assert_eq!(format_bytes(128 * 1024 * 1024, true), "128 MB");
        let gb = 2 * 1024 * 1024 * 1024 + 100 * 1024 * 1024;
        assert_eq!(format_bytes(gb, true), "2,1 GB");
        assert_eq!(format_bytes(gb, false), "2.1 GB");
    }

    #[test]
    fn percent_and_duration_formatting() {
        assert_eq!(format_percent(12.0), "12%");
        assert_eq!(format_percent(12.4), "12.4%");
        assert_eq!(format_percent_localized(12.4, true), "12,4%");
        assert_eq!(format_percent_localized(12.4, false), "12.4%");
        assert_eq!(format_percent_localized(12.0, true), "12%");
        assert_eq!(format_percent(f32::NAN), "—");
        assert_eq!(format_countdown(108), "1:48");
        assert_eq!(format_countdown(-5), "0:00");
        assert_eq!(format_duration_ms(412, true), "412 ms");
        assert_eq!(format_duration_ms(1200, true), "1,2 s");
        assert_eq!(format_duration_ms(1200, false), "1.2 s");
        assert_eq!(format_duration_ms(72_000, true), "1 min 12 s");
    }

    #[test]
    fn relative_age_and_ids() {
        let now = Utc.with_ymd_and_hms(2026, 12, 24, 12, 0, 0).unwrap();
        let t = now - chrono::Duration::minutes(15);
        assert_eq!(format_relative_age(Some(t), now, true), "há 15 min");
        assert_eq!(format_relative_age(Some(t), now, false), "15 min ago");
        assert_eq!(format_relative_age(None, now, true), "—");
        assert_eq!(short_id("abc"), "abc");
        assert_eq!(short_id("3f9a2c1b9e4d"), "3f9a…9e4d");
        assert_eq!(short_id("3f9a2c1b9e4d5f6a"), "3f9a2c1b…5f6a");
        assert_eq!(short_id("abcdef123456"), "abcd…3456");
        assert_eq!(short_id("sha256:3f9a2c1b9e4d5f6a77889900"), "3f9a2c1b…9900");
        assert_eq!(short_id("sha256:abc"), "abc");
        assert_eq!(strip_id_algorithm("sha512:deadbeef"), "deadbeef");
        assert_eq!(short_id("  sha256:3f9a2c1b9e4d5f6a  "), "3f9a2c1b…5f6a");
        assert_eq!(truncate_end("list containers", 4), "list…");
        assert_eq!(truncate_end("list", 8), "list");
    }

    #[test]
    fn search_is_accent_and_case_insensitive() {
        assert!(matches_query(&["Container API"], "api"));
        assert!(matches_query(&["banco de dados"], "DADOS banco"));
        assert!(!matches_query(&["api"], "db"));
        assert_eq!(normalize_search("Ação ÇÃO"), "acao cao");
        assert!(matches_query(&["api", "nginx"], ""));
    }

    #[test]
    fn audit_time_and_inspector_width() {
        let now = Utc.with_ymd_and_hms(2026, 12, 24, 12, 0, 0).unwrap();
        let today = Utc.with_ymd_and_hms(2026, 12, 24, 14, 2, 11).unwrap();
        assert_eq!(format_audit_time(Some(today), now), "14:02:11");
        let other = Utc.with_ymd_and_hms(2026, 12, 23, 14, 2, 11).unwrap();
        assert_eq!(format_audit_time(Some(other), now), "23/12 14:02:11");
        assert!(is_compact_layout(960.0));
        assert!(is_compact_layout(1099.0));
        assert!(!is_compact_layout(1100.0));
        assert_eq!(inspector_width_for(960.0), 360.0);
        assert_eq!(inspector_width_for(1100.0), 360.0);
        assert_eq!(inspector_width_for(1500.0), 400.0);
    }

    #[test]
    fn distro_and_resources_are_friendly_and_localized() {
        assert_eq!(format_distro("ubuntu", "24.04"), "Ubuntu 24.04");
        assert_eq!(format_distro("fedora", "42"), "Fedora 42");
        assert_eq!(format_distro("debian", "12"), "Debian 12");
        assert_eq!(format_distro("arch", ""), "Arch Linux");
        assert_eq!(format_distro("weird", "1"), "Weird 1");
        assert_eq!(format_distro("", ""), "—");
        assert_eq!(
            format_machine_resources(8, 16 * 1024, true),
            "8 vCPU · 16 GiB"
        );
        assert_eq!(
            format_machine_resources(8, 16 * 1024, false),
            "8 vCPUs · 16 GiB"
        );
        assert_eq!(
            format_machine_resources(1, 4 * 1024, false),
            "1 vCPU · 4 GiB"
        );
    }
}
