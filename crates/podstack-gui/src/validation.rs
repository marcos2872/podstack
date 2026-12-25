// SPDX-License-Identifier: GPL-3.0-or-later
//! Validações puras de formulários (nome, portas, CIDR, recursos).

/// Erros de campo estáveis; a UI traduz via `field_error_text`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldError {
    Required,
    NameInvalid,
    ImageInvalid,
    PortInvalid,
    PortOutOfRange,
    PortConflict(u16),
    VolumeInvalid,
    CidrInvalid,
    GatewayInvalid,
    CpuRange,
    MemoryMin,
    DiskMin,
    UserInvalid,
    PhraseMismatch,
    SnapshotNameInvalid,
}

impl FieldError {
    pub fn key(&self) -> &'static str {
        match self {
            FieldError::Required => "campo obrigatório",
            FieldError::NameInvalid => "nome inválido",
            FieldError::ImageInvalid => "imagem inválida",
            FieldError::PortInvalid => "porta inválida",
            FieldError::PortOutOfRange => "porta fora da faixa 1–65535",
            FieldError::PortConflict(_) => "porta já em uso",
            FieldError::VolumeInvalid => "volume inválido",
            FieldError::CidrInvalid => "CIDR inválido",
            FieldError::GatewayInvalid => "gateway inválido",
            FieldError::CpuRange => "CPUs devem estar entre 1 e 256",
            FieldError::MemoryMin => "memória mínima de 1 GiB",
            FieldError::DiskMin => "disco mínimo de 1 GiB",
            FieldError::UserInvalid => "usuário inválido",
            FieldError::PhraseMismatch => "frase de confirmação não confere",
            FieldError::SnapshotNameInvalid => "nome de snapshot inválido",
        }
    }
}

/// RFC 1123 (minúsculas, dígitos e hífen; começa/termina alfanumérico; 1–63).
pub fn is_rfc1123_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 63 {
        return false;
    }
    let bytes = name.as_bytes();
    if !bytes[0].is_ascii_alphanumeric() || !bytes[bytes.len() - 1].is_ascii_alphanumeric() {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
        && !name.contains("--")
}

pub fn validate_container_name(name: &str) -> Result<(), FieldError> {
    if name.trim().is_empty() {
        Err(FieldError::Required)
    } else if !is_rfc1123_name(name) {
        Err(FieldError::NameInvalid)
    } else {
        Ok(())
    }
}

pub fn validate_machine_name(name: &str) -> Result<(), FieldError> {
    validate_container_name(name)
}

/// Referência de imagem: `repo`, `repo:tag`, `host:port/repo:tag`, `repo@sha256:...`.
pub fn validate_image_ref(reference: &str) -> Result<(), FieldError> {
    let r = reference.trim();
    if r.is_empty() {
        return Err(FieldError::Required);
    }
    if r.len() > 255 || r.starts_with('-') || r.contains(char::is_whitespace) {
        return Err(FieldError::ImageInvalid);
    }
    if let Some(tag) = r.rsplit(':').next() {
        // Host com porta (`registry:5000/repo`) não é tag.
        let has_tag = !r.contains('/') || r.rsplit('/').next().unwrap_or("").contains(':');
        if has_tag && (tag.is_empty() || tag.len() > 128) {
            return Err(FieldError::ImageInvalid);
        }
    }
    let allowed = r
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/' | ':' | '@'));
    if allowed {
        Ok(())
    } else {
        Err(FieldError::ImageInvalid)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortMapping {
    pub host_ip: String,
    pub host_port: u16,
    pub container_port: u16,
    pub protocol: String,
}

impl PortMapping {
    pub fn display(&self) -> String {
        let proto = if self.protocol == "udp" { "/udp" } else { "" };
        format!("{}:{}{proto}", self.host_port, self.container_port)
    }
}

/// Aceita `host:container` ou `host:container/proto`.
pub fn parse_port_mapping(
    spec: &str,
    existing_host_ports: &[u16],
) -> Result<PortMapping, FieldError> {
    let raw = spec.trim();
    if raw.is_empty() {
        return Err(FieldError::Required);
    }
    let (ports_part, protocol) = match raw.split_once('/') {
        Some((p, proto)) if proto.eq_ignore_ascii_case("tcp") => (p, "tcp".to_string()),
        Some((p, proto)) if proto.eq_ignore_ascii_case("udp") => (p, "udp".to_string()),
        Some(_) => return Err(FieldError::PortInvalid),
        None => (raw, "tcp".to_string()),
    };
    let mut parts = ports_part.split(':');
    let host = parts.next().ok_or(FieldError::PortInvalid)?;
    let container = parts.next().ok_or(FieldError::PortInvalid)?;
    if parts.next().is_some() {
        return Err(FieldError::PortInvalid);
    }
    let host_port: u16 = host.parse().map_err(|_| FieldError::PortInvalid)?;
    let container_port: u16 = container.parse().map_err(|_| FieldError::PortInvalid)?;
    if host_port == 0 || container_port == 0 {
        return Err(FieldError::PortOutOfRange);
    }
    if existing_host_ports.contains(&host_port) {
        return Err(FieldError::PortConflict(host_port));
    }
    Ok(PortMapping {
        host_ip: "127.0.0.1".to_string(),
        host_port,
        container_port,
        protocol,
    })
}

fn expand_home_path(path: &str) -> String {
    if path == "~" {
        if let Some(home) = std::env::var_os("HOME").filter(|value| !value.is_empty()) {
            return std::path::PathBuf::from(home)
                .to_string_lossy()
                .into_owned();
        }
    } else if let Some(rest) = path.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME").filter(|value| !value.is_empty()) {
            return std::path::PathBuf::from(home)
                .join(rest)
                .to_string_lossy()
                .into_owned();
        }
    }
    path.to_string()
}

fn has_parent_dir_segment(path: &str) -> bool {
    path.split('/').any(|part| part == "..")
}

/// `origem:destino[:ro]` com a mesma forma aceita pelo engine: origem é um
/// caminho absoluto existente no host (arquivo ou diretório; `~/...` é
/// expandido para o HOME) e destino é um caminho absoluto dentro do container.
/// Volumes nomeados não são suportados pelo engine; rejeite-os com
/// `VolumeInvalid`.
pub fn parse_volume_spec(spec: &str) -> Result<(String, String, bool), FieldError> {
    let s = spec.trim();
    if s.is_empty() {
        return Err(FieldError::Required);
    }
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() < 2 || parts.len() > 3 || parts[0].is_empty() || parts[1].is_empty() {
        return Err(FieldError::VolumeInvalid);
    }
    let read_only = if parts.len() == 3 {
        let mode = parts[2];
        if !matches!(mode, "ro" | "rw" | "z" | "Z" | "ro,Z" | "ro,z") {
            return Err(FieldError::VolumeInvalid);
        }
        mode.to_ascii_lowercase().split(',').any(|m| m == "ro")
    } else {
        false
    };
    let source = expand_home_path(parts[0]);
    let target = parts[1].to_string();
    if !std::path::Path::new(&source).is_absolute()
        || has_parent_dir_segment(&source)
        || !std::path::Path::new(&source).exists()
    {
        return Err(FieldError::VolumeInvalid);
    }
    if !std::path::Path::new(&target).is_absolute() || has_parent_dir_segment(&target) {
        return Err(FieldError::VolumeInvalid);
    }
    Ok((source, target, read_only))
}

pub fn validate_volume_spec(spec: &str) -> Result<(), FieldError> {
    parse_volume_spec(spec).map(|_| ())
}

/// `CHAVE=valor` não vazia.
pub fn validate_env_spec(spec: &str) -> Result<(), FieldError> {
    let s = spec.trim();
    if s.is_empty() {
        return Err(FieldError::Required);
    }
    match s.split_once('=') {
        Some((key, _))
            if !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') =>
        {
            Ok(())
        }
        _ => Err(FieldError::Required),
    }
}

fn parse_ipv4(part: &str) -> Option<u32> {
    let octets: Vec<&str> = part.split('.').collect();
    if octets.len() != 4 {
        return None;
    }
    let mut value = 0u32;
    for octet in octets {
        if octet.is_empty() || octet.len() > 3 || !octet.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let n: u8 = octet.parse().ok()?;
        value = (value << 8) | n as u32;
    }
    Some(value)
}

/// CIDR IPv4 válido (`10.88.0.0/24`).
pub fn parse_cidr(cidr: &str) -> Option<(u32, u8)> {
    let (ip, prefix) = cidr.trim().split_once('/')?;
    let ip = parse_ipv4(ip)?;
    if prefix.is_empty() || prefix.len() > 2 || !prefix.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let prefix: u8 = prefix.parse().ok()?;
    if prefix > 32 {
        return None;
    }
    let mask = if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix)
    };
    Some((ip & mask, prefix))
}

pub fn validate_cidr(cidr: &str) -> Result<(), FieldError> {
    if cidr.trim().is_empty() {
        return Err(FieldError::Required);
    }
    parse_cidr(cidr).map(|_| ()).ok_or(FieldError::CidrInvalid)
}

pub fn validate_ipv4(value: &str) -> Result<(), FieldError> {
    parse_ipv4(value.trim())
        .map(|_| ())
        .ok_or(FieldError::GatewayInvalid)
}

/// Sobreposição entre duas redes CIDR.
pub fn cidrs_overlap(a: &str, b: &str) -> bool {
    match (parse_cidr(a), parse_cidr(b)) {
        (Some((net_a, prefix_a)), Some((net_b, prefix_b))) => {
            let common = prefix_a.min(prefix_b);
            let mask = if common == 0 {
                0
            } else {
                u32::MAX << (32 - common)
            };
            (net_a & mask) == (net_b & mask)
        }
        _ => false,
    }
}

pub fn validate_machine_resources(
    cpus: u32,
    memory_mib: u64,
    disk_gib: u64,
) -> Result<(), FieldError> {
    if cpus == 0 || cpus > 256 {
        return Err(FieldError::CpuRange);
    }
    if memory_mib < 1024 {
        return Err(FieldError::MemoryMin);
    }
    if disk_gib < 1 {
        return Err(FieldError::DiskMin);
    }
    Ok(())
}

pub fn validate_linux_user(user: &str) -> Result<(), FieldError> {
    let u = user.trim();
    if u.is_empty() {
        return Err(FieldError::Required);
    }
    let ok = u.len() <= 32
        && u.chars()
            .next()
            .map(|c| c.is_ascii_lowercase() || c == '_')
            .unwrap_or(false)
        && u.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
    if ok {
        Ok(())
    } else {
        Err(FieldError::UserInvalid)
    }
}

/// Nome de snapshot: letras/dígitos/._- (1–64).
pub fn validate_snapshot_name(name: &str) -> Result<(), FieldError> {
    let n = name.trim();
    if n.is_empty() {
        return Err(FieldError::Required);
    }
    let ok = n.len() <= 64
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        && !n.starts_with('.');
    if ok {
        Ok(())
    } else {
        Err(FieldError::SnapshotNameInvalid)
    }
}

/// Frase de confirmação para perda ampla (`LIBERAR TUDO`, `remover tudo`).
pub fn validate_phrase(input: &str, expected: &str) -> Result<(), FieldError> {
    if input.trim() == expected {
        Ok(())
    } else {
        Err(FieldError::PhraseMismatch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_rfc1123() {
        assert!(validate_container_name("api").is_ok());
        assert!(validate_container_name("web-01").is_ok());
        assert_eq!(validate_container_name(""), Err(FieldError::Required));
        assert_eq!(validate_container_name("API"), Err(FieldError::NameInvalid));
        assert_eq!(
            validate_container_name("-api"),
            Err(FieldError::NameInvalid)
        );
        assert_eq!(
            validate_container_name("api_1"),
            Err(FieldError::NameInvalid)
        );
        assert_eq!(
            validate_container_name("a--b"),
            Err(FieldError::NameInvalid)
        );
        assert!(validate_machine_name("web-01").is_ok());
    }

    #[test]
    fn image_refs() {
        assert!(validate_image_ref("nginx:1.27").is_ok());
        assert!(validate_image_ref("registry.local:5000/app:dev").is_ok());
        assert!(validate_image_ref("ghcr.io/org/img@sha256:abcd").is_ok());
        assert_eq!(validate_image_ref(""), Err(FieldError::Required));
        assert_eq!(
            validate_image_ref("nginx:1.27;rm -rf"),
            Err(FieldError::ImageInvalid)
        );
        assert_eq!(validate_image_ref("-bad"), Err(FieldError::ImageInvalid));
    }

    #[test]
    fn port_mapping_and_conflicts() {
        let p = parse_port_mapping("8080:80", &[]).unwrap();
        assert_eq!(p.host_port, 8080);
        assert_eq!(p.container_port, 80);
        assert_eq!(p.protocol, "tcp");
        assert_eq!(p.display(), "8080:80");
        assert_eq!(
            parse_port_mapping("8080:80", &[8080]),
            Err(FieldError::PortConflict(8080))
        );
        assert_eq!(parse_port_mapping("80", &[]), Err(FieldError::PortInvalid));
        assert_eq!(
            parse_port_mapping("0:80", &[]),
            Err(FieldError::PortOutOfRange)
        );
        assert_eq!(
            parse_port_mapping("8080:80/sctp", &[]),
            Err(FieldError::PortInvalid)
        );
        assert_eq!(
            parse_port_mapping("5353:53/udp", &[]).unwrap().protocol,
            "udp"
        );
    }

    #[test]
    fn volumes_and_env() {
        let dir = std::env::temp_dir().join(format!(
            "podstack-volume-validation-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).expect("tempdir");
        let source = dir.to_string_lossy();
        assert!(validate_volume_spec(&format!("{source}:/var/lib/postgresql/data")).is_ok());
        assert!(validate_volume_spec(&format!("{source}:/src:ro")).is_ok());
        let parsed = parse_volume_spec(&format!("{source}:/src:ro")).unwrap();
        assert_eq!(parsed.0, source);
        assert_eq!(parsed.1, "/src");
        assert!(parsed.2);
        // Mesmas regras do engine: arquivo existente e destino "/" são aceitos.
        let file_source = dir.join("hosts");
        std::fs::write(&file_source, b"127.0.0.1 localhost").expect("file");
        assert!(
            validate_volume_spec(&format!("{}:/etc/hosts:ro", file_source.to_string_lossy()))
                .is_ok()
        );
        assert!(validate_volume_spec(&format!("{source}:/")).is_ok());
        // O motor só aceita bind absoluto existente; nome de volume e `~`
        // apontando para caminho inexistente são rejeitados.
        assert_eq!(
            validate_volume_spec("pgdata:/var/lib/postgresql/data"),
            Err(FieldError::VolumeInvalid)
        );
        let missing_home = format!(
            "~/podstack-missing-{}-{}:/src:ro",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        assert_eq!(
            validate_volume_spec(&missing_home),
            Err(FieldError::VolumeInvalid)
        );
        assert_eq!(
            validate_volume_spec("relative:/data"),
            Err(FieldError::VolumeInvalid)
        );
        assert_eq!(
            validate_volume_spec(&format!("{source}:relative")),
            Err(FieldError::VolumeInvalid)
        );
        assert_eq!(
            validate_volume_spec(&format!("{source}:/data:bad")),
            Err(FieldError::VolumeInvalid)
        );
        assert_eq!(
            validate_volume_spec(&format!("{source}/../x:/data")),
            Err(FieldError::VolumeInvalid)
        );
        assert_eq!(
            validate_volume_spec("onlyone"),
            Err(FieldError::VolumeInvalid)
        );
        let _ = std::fs::remove_dir_all(&dir);
        assert!(validate_env_spec("PORT=8080").is_ok());
        assert_eq!(validate_env_spec("SEMIGUAL"), Err(FieldError::Required));
    }

    #[test]
    fn cidr_and_overlap() {
        assert!(validate_cidr("10.88.0.0/24").is_ok());
        assert_eq!(validate_cidr("10.88.0.0/33"), Err(FieldError::CidrInvalid));
        assert_eq!(validate_cidr("10.88.0/24"), Err(FieldError::CidrInvalid));
        assert!(validate_ipv4("10.88.0.1").is_ok());
        assert_eq!(validate_ipv4("999.1.1.1"), Err(FieldError::GatewayInvalid));
        assert!(cidrs_overlap("10.88.0.0/24", "10.88.0.128/25"));
        assert!(!cidrs_overlap("10.88.0.0/24", "10.89.0.0/24"));
        assert_eq!(
            validate_machine_resources(0, 4096, 40),
            Err(FieldError::CpuRange)
        );
        assert_eq!(
            validate_machine_resources(2, 512, 40),
            Err(FieldError::MemoryMin)
        );
        assert_eq!(
            validate_machine_resources(2, 4096, 0),
            Err(FieldError::DiskMin)
        );
        assert!(validate_machine_resources(2, 4096, 40).is_ok());
        assert!(validate_linux_user("dev").is_ok());
        assert_eq!(validate_linux_user("Dev"), Err(FieldError::UserInvalid));
        assert!(validate_snapshot_name("antes-upgrade").is_ok());
        assert_eq!(
            validate_snapshot_name(".hidden"),
            Err(FieldError::SnapshotNameInvalid)
        );
        assert!(validate_phrase("LIBERAR TUDO", "LIBERAR TUDO").is_ok());
        assert_eq!(
            validate_phrase("liberar tudo", "LIBERAR TUDO"),
            Err(FieldError::PhraseMismatch)
        );
    }
}
