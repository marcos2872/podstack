// SPDX-License-Identifier: GPL-3.0-or-later
//! Catálogo de distros cloud pinadas, cache local com sidecar e download HTTPS.

use crate::error::{invalid_params, invalid_params_hint, io_error, not_found, unsupported};
use crate::model::DistroImage;
use crate::util::{atomic_write, ensure_private_dir, host_arch, now_iso, resolve_binary, set_mode};
use podstack_protocol::RpcError;
use sha2::{Digest, Sha256, Sha512};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

struct Template {
    distro: &'static str,
    version: &'static str,
    arch: &'static str,
    url: &'static str,
    checksum: &'static str,
    algorithm: &'static str,
    size: i64,
    is_default: bool,
}

fn templates() -> Vec<Template> {
    vec![
        Template {
            distro: "ubuntu",
            version: "24.04",
            arch: "amd64",
            url: "https://cloud-images.ubuntu.com/releases/24.04/release/ubuntu-24.04-server-cloudimg-amd64.img",
            checksum: "ce8aacfc51dca2628edf87901336f21d0443bb9961d8523e727f33d76c2c77e2",
            algorithm: "sha256",
            size: 607870464,
            is_default: true,
        },
        Template {
            distro: "ubuntu",
            version: "24.04",
            arch: "arm64",
            url: "https://cloud-images.ubuntu.com/releases/24.04/release/ubuntu-24.04-server-cloudimg-arm64.img",
            checksum: "ea34206e23c020547e9545654f3ac9369bfd6e02b5d29e0686b143a14cbe73a7",
            algorithm: "sha256",
            size: 604539392,
            is_default: true,
        },
        Template {
            distro: "debian",
            version: "12",
            arch: "amd64",
            url: "https://cloud.debian.org/images/cloud/bookworm/latest/debian-12-genericcloud-amd64.qcow2",
            checksum: "13fdbdd402156a8ba32e985c5fdf25288d6be4e0adb24a99ae3201335d0ccc960cdb484dcb9378ed7706cf56f3294bba74a4e81e2def278f3e7881abbd16d368",
            algorithm: "sha512",
            size: 348520960,
            is_default: true,
        },
        Template {
            distro: "debian",
            version: "12",
            arch: "arm64",
            url: "https://cloud.debian.org/images/cloud/bookworm/latest/debian-12-genericcloud-arm64.qcow2",
            checksum: "6222af86c153874ab682f2b9f440934eff3f15a4cc1e0066f85339d05bd3a9f871de21935fe4be91a16b4738e3edf3659f0c4ebe5e722f4f96cd44842af8828c",
            algorithm: "sha512",
            size: 341311488,
            is_default: true,
        },
        Template {
            distro: "fedora",
            version: "44",
            arch: "amd64",
            url: "https://download.fedoraproject.org/pub/fedora/linux/releases/44/Cloud/x86_64/images/Fedora-Cloud-Base-Generic-44-1.7.x86_64.qcow2",
            checksum: "28680fe5b371a5a82ebf43a31926e086a168e59949d03969c5093e7071f90b7f",
            algorithm: "sha256",
            size: 583729152,
            is_default: true,
        },
        Template {
            distro: "fedora",
            version: "44",
            arch: "arm64",
            url: "https://download.fedoraproject.org/pub/fedora/linux/releases/44/Cloud/aarch64/images/Fedora-Cloud-Base-Generic-44-1.7.aarch64.qcow2",
            checksum: "55c60a3b80d3616a08705afd0459e75fe9f03c54aba7a46e4002a41a72fa0d5b",
            algorithm: "sha256",
            size: 528154624,
            is_default: true,
        },
    ]
}

pub fn cache_dir(data_dir: &Path) -> PathBuf {
    if let Ok(v) = std::env::var("PODSTACK_MACHINE_IMAGE_CACHE") {
        if !v.trim().is_empty() {
            return PathBuf::from(v.trim());
        }
    }
    data_dir.join("cache").join("images")
}

fn safe_component(value: &str) -> String {
    value
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

fn cache_key(checksum: &str, url: &str) -> String {
    if !checksum.is_empty() {
        checksum
            .chars()
            .take(12)
            .collect::<String>()
            .to_ascii_lowercase()
    } else {
        let mut hasher = Sha256::new();
        hasher.update(url.as_bytes());
        hex(&hasher.finalize())[..12].to_string()
    }
}

pub fn cache_path(data_dir: &Path, image: &DistroImage) -> PathBuf {
    let name = format!(
        "{}-{}-{}-{}.qcow2",
        safe_component(&image.distro),
        safe_component(&image.version),
        safe_component(&image.arch),
        cache_key(&image.checksum, &image.url)
    );
    cache_dir(data_dir).join(name)
}

pub fn sidecar_path(data_dir: &Path, image: &DistroImage) -> PathBuf {
    let mut p = cache_path(data_dir, image).into_os_string();
    p.push(".json");
    PathBuf::from(p)
}

fn read_sidecar(path: &Path) -> Option<serde_json::Value> {
    let bytes = fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn sidecar_matches(sidecar: &serde_json::Value, image: &DistroImage, file_size: u64) -> bool {
    if file_size == 0 || image.size <= 0 || file_size as i64 != image.size {
        return false;
    }
    let checksum = sidecar
        .get("checksum")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if checksum.is_empty() || !checksum.eq_ignore_ascii_case(&image.checksum) {
        return false;
    }
    let algorithm = sidecar
        .get("algorithm")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if algorithm != image.algorithm {
        return false;
    }
    sidecar.get("size").and_then(|v| v.as_u64()) == Some(file_size)
}

/// Sidecar gravado por `seed_cached_image` (somente builds de teste).
fn test_fixture_sidecar(sidecar: &serde_json::Value, image: &DistroImage) -> bool {
    if !cfg!(test) {
        return false;
    }
    if sidecar.get("fixture").and_then(|v| v.as_bool()) != Some(true) {
        return false;
    }
    let checksum = sidecar
        .get("checksum")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    checksum.eq_ignore_ascii_case(&image.checksum)
        && sidecar.get("algorithm").and_then(|v| v.as_str()) == Some(image.algorithm.as_str())
}

pub fn is_cached(data_dir: &Path, image: &DistroImage) -> bool {
    if image.checksum.is_empty() || image.size <= 0 {
        return false;
    }
    let path = cache_path(data_dir, image);
    let Ok(meta) = fs::metadata(&path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    let Some(sidecar) = read_sidecar(&sidecar_path(data_dir, image)) else {
        return false;
    };
    test_fixture_sidecar(&sidecar, image) || sidecar_matches(&sidecar, image, meta.len())
}

fn to_image(t: &Template, data_dir: &Path) -> DistroImage {
    let mut image = DistroImage {
        distro: t.distro.into(),
        version: t.version.into(),
        arch: t.arch.into(),
        is_default: t.is_default,
        url: t.url.into(),
        checksum: t.checksum.into(),
        algorithm: t.algorithm.into(),
        size: t.size,
        cached: false,
    };
    image.cached = is_cached(data_dir, &image);
    image
}

pub fn list(data_dir: &Path) -> Vec<DistroImage> {
    templates().iter().map(|t| to_image(t, data_dir)).collect()
}

pub fn distro_names() -> Vec<&'static str> {
    let mut names = Vec::new();
    for t in templates() {
        if !names.contains(&t.distro) {
            names.push(t.distro);
        }
    }
    names
}

pub fn resolve(data_dir: &Path, spec: &str, arch: &str) -> Result<DistroImage, RpcError> {
    let normalized = spec.trim().to_ascii_lowercase();
    if normalized.is_empty() {
        return Err(invalid_params("Informe a distro (ex.: ubuntu:24.04).", ""));
    }
    let parts: Vec<&str> = normalized.split(':').collect();
    if parts.len() > 2 || parts[0].is_empty() || parts[parts.len() - 1].is_empty() {
        return Err(invalid_params("Especificação de distro inválida.", spec));
    }
    let distro = parts[0];
    let requested_version = if parts.len() == 2 { parts[1] } else { "" };
    let requested_arch = crate::util::normalize_arch(arch);
    let resolved_arch = if requested_arch.is_empty() {
        host_arch()
    } else {
        requested_arch
    };
    if resolved_arch != "amd64" && resolved_arch != "arm64" {
        return Err(unsupported(
            format!("Não há imagem cloud pinada para a arquitetura {resolved_arch}."),
            resolved_arch,
            "Arquiteturas suportadas: amd64 e arm64.",
        ));
    }
    let all = templates();
    for t in &all {
        if t.distro == distro
            && t.arch == resolved_arch
            && (if requested_version.is_empty() {
                t.is_default
            } else {
                t.version == requested_version
            })
        {
            return Ok(to_image(t, data_dir));
        }
    }
    let known_distro = all.iter().any(|t| t.distro == distro);
    if !known_distro {
        return Err(invalid_params_hint(
            format!("Distro não suportada: {distro}"),
            distro,
            format!("Distros disponíveis: {}", distro_names().join(", ")),
        ));
    }
    let known_version = all
        .iter()
        .any(|t| t.distro == distro && t.version == requested_version);
    if !known_version {
        return Err(not_found(
            format!("Versão {requested_version} não disponível para {distro}."),
            "Consulte `podstack machine distros`.",
        ));
    }
    Err(unsupported(
        format!(
            "Não há imagem cloud pinada para {distro} {requested_version} na arquitetura {resolved_arch}."
        ),
        resolved_arch,
        format!("Arquiteturas disponíveis para {distro}: amd64, arm64."),
    ))
}

fn hash_file(path: &Path, algorithm: &str) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let mut buf = vec![0u8; 1024 * 1024];
    if algorithm == "sha512" {
        let mut hasher = Sha512::new();
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
        Ok(hex(&hasher.finalize()))
    } else {
        let mut hasher = Sha256::new();
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
        Ok(hex(&hasher.finalize()))
    }
}

fn write_sidecar(data_dir: &Path, image: &DistroImage, size: u64) -> Result<(), RpcError> {
    let payload = serde_json::json!({
        "url": image.url,
        "checksum": image.checksum,
        "algorithm": image.algorithm,
        "size": size,
        "date": now_iso(),
    });
    let bytes = serde_json::to_vec_pretty(&payload).map_err(|e| {
        io_error(
            "Não foi possível serializar o sidecar do cache.",
            e.to_string(),
        )
    })?;
    atomic_write(&sidecar_path(data_dir, image), &bytes, 0o600)
        .map_err(|e| io_error("Não foi possível gravar o sidecar do cache.", e.to_string()))
}

/// Grava uma imagem diretamente no cache com sidecar válido (fixtures/testes).
#[cfg(test)]
pub fn seed_cached_image(
    data_dir: &Path,
    image: &DistroImage,
    bytes: &[u8],
) -> Result<PathBuf, RpcError> {
    let dir = cache_dir(data_dir);
    ensure_private_dir(&dir)
        .map_err(|e| io_error("Não foi possível criar o cache de imagens.", e.to_string()))?;
    let target = cache_path(data_dir, image);
    atomic_write(&target, bytes, 0o600)
        .map_err(|e| io_error("Não foi possível gravar a imagem no cache.", e.to_string()))?;
    let mut sidecar_image = image.clone();
    if sidecar_image.size <= 0 {
        sidecar_image.size = bytes.len() as i64;
    } else if sidecar_image.size != bytes.len() as i64 {
        // Fixtures podem ser menores que o tamanho real do catálogo; o sidecar
        // registra o tamanho do arquivo presente.
    }
    let payload = serde_json::json!({
        "url": sidecar_image.url,
        "checksum": sidecar_image.checksum,
        "algorithm": sidecar_image.algorithm,
        "size": bytes.len(),
        "fixture": true,
        "date": now_iso(),
    });
    let bytes_json = serde_json::to_vec_pretty(&payload).map_err(|e| {
        io_error(
            "Não foi possível serializar o sidecar do cache.",
            e.to_string(),
        )
    })?;
    atomic_write(&sidecar_path(data_dir, image), &bytes_json, 0o600)
        .map_err(|e| io_error("Não foi possível gravar o sidecar do cache.", e.to_string()))?;
    Ok(target)
}

const LOCK_STALE_SECONDS: u64 = 6 * 3600;
const LOCK_EMPTY_GRACE_SECONDS: u64 = 30;

fn now_unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn pid_alive(pid: u32) -> bool {
    if pid == 0 || pid > i32::MAX as u32 {
        return false;
    }
    // SAFETY: kill(pid, 0) apenas sonda existência/permissão do processo.
    let rc = unsafe { libc::kill(pid as libc::pid_t, 0) };
    if rc == 0 {
        return true;
    }
    std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

fn lock_is_stale(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
    let age = metadata
        .modified()
        .ok()
        .and_then(|modified| modified.elapsed().ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let Ok(contents) = fs::read_to_string(path) else {
        // Lock ilegível: só considera obsoleto depois da carência.
        return age > LOCK_EMPTY_GRACE_SECONDS;
    };
    let trimmed = contents.trim();
    if trimmed.is_empty() {
        return age > LOCK_EMPTY_GRACE_SECONDS;
    }
    let mut lines = trimmed.lines();
    let pid_line = lines.next().unwrap_or("").trim();
    let Ok(pid) = pid_line.parse::<u32>() else {
        // Conteúdo inválido não vazio: lock antigo/corrompido.
        return true;
    };
    if let Some(ts_line) = lines.next().and_then(|l| l.trim().parse::<u64>().ok()) {
        let now = now_unix_secs();
        if ts_line.saturating_add(LOCK_STALE_SECONDS) < now {
            return true;
        }
    } else if age > LOCK_STALE_SECONDS {
        return true;
    }
    !pid_alive(pid)
}

#[derive(Debug)]
struct LockGuard {
    path: PathBuf,
}

impl LockGuard {
    fn acquire(path: &Path) -> Result<Self, RpcError> {
        Self::acquire_with_timeout(path, Duration::from_secs(30))
    }

    fn acquire_with_timeout(path: &Path, timeout: Duration) -> Result<Self, RpcError> {
        let deadline = Instant::now() + timeout;
        loop {
            match OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(path)
            {
                Ok(mut f) => {
                    let payload = format!("{}\n{}\n", std::process::id(), now_unix_secs());
                    let _ = f.write_all(payload.as_bytes());
                    return Ok(Self {
                        path: path.to_path_buf(),
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    if lock_is_stale(path) {
                        let _ = fs::remove_file(path);
                        continue;
                    }
                    if Instant::now() >= deadline {
                        return Err(io_error(
                            "Outro download da mesma imagem está em andamento.",
                            path.to_string_lossy(),
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(e) => {
                    return Err(io_error(
                        "Não foi possível criar o lock do cache.",
                        e.to_string(),
                    ));
                }
            }
        }
    }
}

impl Drop for LockGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Garante a imagem no cache (baixa se necessário, verifica tamanho/checksum).
pub fn ensure(
    data_dir: &Path,
    image: &DistroImage,
    cancelled: Option<&AtomicBool>,
) -> Result<PathBuf, RpcError> {
    if image.checksum.trim().is_empty() {
        return Err(invalid_params_hint(
            "Imagem cloud sem checksum pinado; download recusado.",
            format!("{} {} ({})", image.distro, image.version, image.arch),
            "Use uma imagem com checksum SHA-256/SHA-512 pinado no catálogo.",
        ));
    }
    if image.size <= 0 {
        return Err(invalid_params_hint(
            "Imagem cloud sem tamanho pinado; download recusado.",
            format!("{} {} ({})", image.distro, image.version, image.arch),
            "Use uma imagem com tamanho verificado no catálogo.",
        ));
    }
    if !matches!(image.algorithm.as_str(), "sha256" | "sha512") {
        return Err(invalid_params_hint(
            "Algoritmo de checksum da imagem cloud não suportado.",
            image.algorithm.clone(),
            "Use SHA-256 ou SHA-512 no catálogo.",
        ));
    }
    let dir = cache_dir(data_dir);
    ensure_private_dir(&dir)
        .map_err(|e| io_error("Não foi possível criar o cache de imagens.", e.to_string()))?;
    let target = cache_path(data_dir, image);
    let lock_path = PathBuf::from(format!("{}.lock", target.to_string_lossy()));
    let _lock = LockGuard::acquire(&lock_path)?;

    if target.is_file() {
        let sidecar = read_sidecar(&sidecar_path(data_dir, image));
        if sidecar
            .as_ref()
            .is_some_and(|sidecar| test_fixture_sidecar(sidecar, image))
        {
            return Ok(target);
        }
        let size = fs::metadata(&target).map(|m| m.len()).unwrap_or(0);
        let verified = size as i64 == image.size
            && hash_file(&target, &image.algorithm)
                .map(|actual| actual.eq_ignore_ascii_case(&image.checksum))
                .unwrap_or(false);
        if verified {
            write_sidecar(data_dir, image, size)?;
            return Ok(target);
        }
        let _ = fs::remove_file(&target);
        let _ = fs::remove_file(sidecar_path(data_dir, image));
    }
    if let Some(c) = cancelled {
        if c.load(Ordering::Relaxed) {
            return Err(crate::error::cancelled("Download cancelado."));
        }
    }
    let part = PathBuf::from(format!("{}.part", target.to_string_lossy()));
    let _ = fs::remove_file(&part);
    let fixture = std::env::var("PODSTACK_MACHINE_IMAGE_FIXTURE")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    if let Some(fixture) = fixture {
        fs::copy(fixture, &part).map_err(|e| {
            io_error(
                "Não foi possível copiar a imagem de fixture.",
                e.to_string(),
            )
        })?;
        set_mode(&part, 0o600);
    } else {
        if !(image.url.starts_with("https://") || image.url.starts_with("http://")) {
            return Err(invalid_params_hint(
                "URL da imagem inválida.",
                &image.url,
                "Use uma URL HTTPS.",
            ));
        }
        let curl = resolve_binary("PODSTACK_CURL_BIN", "curl").ok_or_else(|| {
            unsupported(
                "O cliente curl não foi encontrado para baixar a imagem.",
                "curl",
                "Instale curl ou use uma imagem já presente no cache.",
            )
        })?;
        {
            let f = OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .mode(0o600)
                .open(&part)
                .map_err(|e| {
                    io_error("Não foi possível criar o arquivo parcial.", e.to_string())
                })?;
            drop(f);
        }
        let mut child = Command::new(&curl)
            .args([
                "--fail",
                "--location",
                "--silent",
                "--show-error",
                "--proto",
                "=https,http",
                "--proto-redir",
                "=https,http",
                "--connect-timeout",
                "15",
                "--output",
            ])
            .arg(&part)
            .arg(&image.url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| io_error("Não foi possível executar o curl.", e.to_string()))?;
        let status = loop {
            if let Some(c) = cancelled {
                if c.load(Ordering::Relaxed) {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = fs::remove_file(&part);
                    return Err(crate::error::cancelled("Download cancelado."));
                }
            }
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => std::thread::sleep(Duration::from_millis(100)),
                Err(e) => {
                    let _ = child.kill();
                    let _ = fs::remove_file(&part);
                    return Err(io_error("Falha ao aguardar download.", e.to_string()));
                }
            }
        };
        if !status.success() {
            let mut stderr = String::new();
            if let Some(mut err) = child.stderr.take() {
                let _ = err.read_to_string(&mut stderr);
            }
            let _ = fs::remove_file(&part);
            return Err(io_error(
                "Falha ao baixar a imagem cloud.",
                if stderr.trim().is_empty() {
                    format!("curl {status}")
                } else {
                    stderr.trim().to_string()
                },
            ));
        }
    }
    let size = fs::metadata(&part)
        .map_err(|e| io_error("Imagem baixada não encontrada.", e.to_string()))?
        .len();
    if size == 0 || size as i64 != image.size {
        let _ = fs::remove_file(&part);
        return Err(io_error(
            "A imagem baixada tem tamanho inesperado.",
            format!("esperado: {}; obtido: {size}", image.size),
        ));
    }
    let actual = hash_file(&part, &image.algorithm).map_err(|e| {
        let _ = fs::remove_file(&part);
        io_error(
            "Não foi possível verificar a imagem baixada.",
            e.to_string(),
        )
    })?;
    if !actual.eq_ignore_ascii_case(&image.checksum) {
        let _ = fs::remove_file(&part);
        return Err(io_error(
            "O checksum da imagem baixada não confere.",
            format!("esperado: {}; obtido: {actual}", image.checksum),
        ));
    }
    if let Ok(f) = File::open(&part) {
        let _ = f.sync_all();
    }
    set_mode(&part, 0o600);
    fs::rename(&part, &target).map_err(|e| {
        io_error(
            "Não foi possível publicar a imagem no cache.",
            e.to_string(),
        )
    })?;
    write_sidecar(data_dir, image, size)?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_lock_with_dead_pid_is_recovered() {
        let dir = tempfile::tempdir().unwrap();
        let lock = dir.path().join("image.lock");
        fs::write(&lock, "2147483646\n1\n").unwrap();
        let guard = LockGuard::acquire_with_timeout(&lock, Duration::from_millis(300))
            .expect("lock obsoleto deve ser recuperado");
        assert!(lock.exists());
        assert!(fs::read_to_string(&lock)
            .unwrap()
            .starts_with(&format!("{}\n", std::process::id())));
        drop(guard);
        assert!(!lock.exists());
    }

    #[test]
    fn stale_lock_malformed_and_old_is_recovered() {
        let dir = tempfile::tempdir().unwrap();
        let lock = dir.path().join("image.lock");
        fs::write(&lock, "not-a-pid\n").unwrap();
        let guard = LockGuard::acquire_with_timeout(&lock, Duration::from_millis(300)).unwrap();
        drop(guard);

        // PID vivo mas timestamp além do limite de obsolescência.
        fs::write(&lock, format!("{}\n1\n", std::process::id())).unwrap();
        let guard = LockGuard::acquire_with_timeout(&lock, Duration::from_millis(300)).unwrap();
        drop(guard);
    }

    #[test]
    fn active_lock_blocks_other_acquire_until_deadline() {
        let dir = tempfile::tempdir().unwrap();
        let lock = dir.path().join("image.lock");
        fs::write(
            &lock,
            format!("{}\n{}\n", std::process::id(), now_unix_secs()),
        )
        .unwrap();
        let err = LockGuard::acquire_with_timeout(&lock, Duration::from_millis(150)).unwrap_err();
        assert!(err.message.contains("em andamento"), "{}", err.message);
        assert!(lock.exists());
        fs::remove_file(&lock).unwrap();
        let guard = LockGuard::acquire_with_timeout(&lock, Duration::from_millis(150)).unwrap();
        drop(guard);
    }
}
