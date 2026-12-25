// SPDX-License-Identifier: GPL-3.0-or-later
//! Cloud-init NoCloud: geração de user-data/meta-data/network-config e
//! escritor ISO9660 mínimo com Rock Ridge (sem ferramentas externas).

use crate::error::{invalid_params, io_error};
use crate::util::{
    atomic_write, ensure_private_dir, has_control_chars, valid_machine_id, valid_machine_name,
    valid_ssh_user,
};
use podstack_protocol::RpcError;
use std::collections::BTreeMap;
use std::ffi::CString;
use std::os::raw::c_char;
use std::path::Path;

#[derive(Debug, Clone, Default)]
pub struct CloudMount {
    pub source_tag: String,
    pub target: String,
    pub read_only: bool,
}

#[derive(Debug, Clone, Default)]
pub struct CloudInitOptions {
    pub machine_id: String,
    pub hostname: String,
    pub user: String,
    pub password: String,
    pub user_data: String,
    pub ssh_authorized_keys: Vec<String>,
    pub environment: BTreeMap<String, String>,
    pub mounts: Vec<CloudMount>,
}

fn yaml_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn valid_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first == '_' || first.is_ascii_alphabetic()) {
        return false;
    }
    chars.all(|c| c == '_' || c.is_ascii_alphanumeric())
}

#[link(name = "crypt")]
extern "C" {
    fn crypt(key: *const c_char, salt: *const c_char) -> *mut c_char;
}

/// Hash SHA-512 crypt (`$6$...`). A senha nunca é passada por argv nem logada.
pub fn password_hash(password: &str) -> Result<String, RpcError> {
    if password.is_empty() {
        return Ok(String::new());
    }
    let alphabet = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789./";
    let mut salt = String::from("$6$");
    let bytes = crate::util::new_uuid_v7();
    for b in bytes.bytes().take(16) {
        salt.push(alphabet[(b as usize) % alphabet.len()] as char);
    }
    let key = CString::new(password)
        .map_err(|_| invalid_params("Senha inválida para o seed.", "contém byte NUL"))?;
    let salt_c = CString::new(salt).map_err(|_| io_error("Salt inválido.", ""))?;
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let ptr = unsafe { crypt(key.as_ptr(), salt_c.as_ptr()) };
    if ptr.is_null() {
        return Err(io_error("Não foi possível gerar o hash da senha.", ""));
    }
    let hash = unsafe { std::ffi::CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned();
    if hash.is_empty() || hash.starts_with('*') {
        return Err(io_error("Não foi possível gerar o hash da senha.", ""));
    }
    Ok(hash)
}

fn guest_setup_script() -> &'static str {
    r#"#!/bin/sh
set -u
user="${1:-podstack}"
ssh_service=ssh
if command -v apt-get >/dev/null 2>&1; then
  export DEBIAN_FRONTEND=noninteractive
  apt-get update >/dev/null 2>&1 || true
  apt-get install -y xauth x11-apps xdg-utils pulseaudio alsa-utils >/dev/null 2>&1 || true
  if ! id -nG "$user" 2>/dev/null | grep -qw audio; then usermod -aG audio "$user" || true; fi
elif command -v dnf >/dev/null 2>&1; then
  dnf install -y xauth xorg-x11-apps xdg-utils pipewire pipewire-pulseaudio wireplumber alsa-utils >/dev/null 2>&1 || true
  ssh_service=sshd
fi
mkdir -p /etc/ssh/sshd_config.d
printf 'X11Forwarding yes\n' > /etc/ssh/sshd_config.d/10-podstack-x11.conf
systemctl restart "$ssh_service" 2>/dev/null || systemctl restart sshd 2>/dev/null || true
"#
}

fn env_block(opts: &CloudInitOptions) -> String {
    let mut out = String::new();
    for (k, v) in &opts.environment {
        out.push_str(&format!("      {k}={v}\n"));
    }
    out
}

pub fn render_meta_data(opts: &CloudInitOptions) -> String {
    format!(
        "instance-id: {}\nlocal-hostname: {}\n",
        yaml_quote(&opts.machine_id),
        yaml_quote(&opts.hostname)
    )
}

pub fn render_user_data(opts: &CloudInitOptions, password_hash: &str) -> String {
    if !opts.user_data.is_empty() {
        return opts.user_data.clone();
    }
    let user = if opts.user.is_empty() {
        "podstack"
    } else {
        &opts.user
    };
    let mut data = String::from("#cloud-config\nusers:\n");
    data.push_str(&format!("  - name: {}\n", yaml_quote(user)));
    data.push_str("    shell: /bin/bash\n");
    data.push_str("    sudo: 'ALL=(ALL) NOPASSWD:ALL'\n");
    if password_hash.is_empty() {
        data.push_str("    lock_passwd: true\n");
    } else {
        data.push_str("    lock_passwd: false\n");
        data.push_str(&format!("    passwd: {}\n", yaml_quote(password_hash)));
    }
    if !opts.ssh_authorized_keys.is_empty() {
        data.push_str("    ssh_authorized_keys:\n");
        for key in &opts.ssh_authorized_keys {
            data.push_str(&format!("      - {}\n", yaml_quote(key)));
        }
    }
    data.push_str("ssh_pwauth: false\n");
    data.push_str("package_update: true\npackages:\n  - xauth\nwrite_files:\n");
    if !opts.environment.is_empty() {
        data.push_str("  - path: /etc/environment\n    append: true\n    permissions: '0644'\n    content: |\n");
        data.push_str(&env_block(opts));
    }
    data.push_str("  - path: /etc/ssh/sshd_config.d/10-podstack-x11.conf\n    permissions: '0644'\n    content: |\n      X11Forwarding yes\n");
    data.push_str(
        "  - path: /usr/local/sbin/podstack-guest-setup\n    permissions: '0755'\n    content: |\n",
    );
    for line in guest_setup_script().lines() {
        data.push_str("      ");
        data.push_str(line);
        data.push('\n');
    }
    data.push_str("runcmd:\n");
    data.push_str(&format!(
        "  - /usr/local/sbin/podstack-guest-setup {}\n",
        yaml_quote(user)
    ));
    for mount in &opts.mounts {
        if !mount.target.is_empty() {
            data.push_str(&format!("  - [mkdir, -p, {}]\n", yaml_quote(&mount.target)));
            if !mount.read_only {
                data.push_str(&format!(
                    "  - [mount, -t, virtiofs, {}, {}]\n",
                    yaml_quote(&mount.source_tag),
                    yaml_quote(&mount.target)
                ));
            } else {
                data.push_str(&format!(
                    "  - [mount, -t, virtiofs, -o, ro, {}, {}]\n",
                    yaml_quote(&mount.source_tag),
                    yaml_quote(&mount.target)
                ));
            }
        }
    }
    data
}

pub fn render_network_config() -> String {
    "version: 2\nethernets:\n  eth0:\n    match:\n      name: 'en*'\n    dhcp4: true\n".into()
}

pub fn validate_options(opts: &CloudInitOptions) -> Result<String, RpcError> {
    if !valid_machine_id(&opts.machine_id) {
        return Err(invalid_params(
            "instance-id inválido para o seed.",
            &opts.machine_id,
        ));
    }
    if !valid_machine_name(&opts.hostname) {
        return Err(invalid_params(
            "Hostname inválido (esperado RFC1123).",
            &opts.hostname,
        ));
    }
    let user = if opts.user.is_empty() {
        "podstack"
    } else {
        &opts.user
    };
    if !valid_ssh_user(user) {
        return Err(invalid_params("Usuário inválido para o seed.", user));
    }
    for key in &opts.ssh_authorized_keys {
        if key.is_empty() || has_control_chars(key) {
            return Err(invalid_params("Chave SSH inválida para o seed.", ""));
        }
    }
    for (name, value) in &opts.environment {
        if !valid_env_name(name) || has_control_chars(value) {
            return Err(invalid_params(
                "Variável de ambiente inválida para o seed.",
                name,
            ));
        }
    }
    for mount in &opts.mounts {
        if !mount.source_tag.is_empty() && !crate::util::valid_mount_tag(&mount.source_tag) {
            return Err(invalid_params("Tag de mount inválida.", &mount.source_tag));
        }
        if !mount.target.is_empty()
            && (!mount.target.starts_with('/') || mount.target.split('/').any(|c| c == ".."))
        {
            return Err(invalid_params("Destino de mount inválido.", &mount.target));
        }
    }
    password_hash(&opts.password)
}

/// Gera o seed ISO (volume `cidata`) em `path` de forma atômica (0600).
pub fn write_seed_iso(path: &Path, opts: &CloudInitOptions) -> Result<(), RpcError> {
    let hash = validate_options(opts)?;
    let mut normalized = opts.clone();
    if normalized.user.is_empty() {
        normalized.user = "podstack".into();
    }
    let meta_data = render_meta_data(&normalized);
    let user_data = render_user_data(&normalized, &hash);
    let network = render_network_config();
    let entries = [
        ("meta-data", "META_DAT.;1", meta_data.as_bytes()),
        ("user-data", "USER_DAT.;1", user_data.as_bytes()),
        ("network-config", "NETWORK_.;1", network.as_bytes()),
    ];
    let iso = build_iso9660(&entries)?;
    if let Some(parent) = path.parent() {
        ensure_private_dir(parent)
            .map_err(|e| io_error("Não foi possível criar o diretório do seed.", e.to_string()))?;
    }
    atomic_write(path, &iso, 0o600)
        .map_err(|e| io_error("Não foi possível gravar o seed ISO.", e.to_string()))?;
    Ok(())
}

fn both_u32(v: u32) -> [u8; 8] {
    let le = v.to_le_bytes();
    let be = v.to_be_bytes();
    [le[0], le[1], le[2], le[3], be[0], be[1], be[2], be[3]]
}

fn both_u16(v: u16) -> [u8; 4] {
    let le = v.to_le_bytes();
    let be = v.to_be_bytes();
    [le[0], le[1], be[0], be[1]]
}

fn dir_date_now() -> [u8; 7] {
    let now = chrono::Utc::now();
    use chrono::Datelike;
    use chrono::Timelike;
    [
        (now.year() - 1900) as u8,
        now.month() as u8,
        now.day() as u8,
        now.hour() as u8,
        now.minute() as u8,
        now.second() as u8,
        0,
    ]
}

fn susp_nm(name: &str) -> Vec<u8> {
    let bytes = name.as_bytes();
    let mut out = Vec::with_capacity(5 + bytes.len());
    out.push(b'N');
    out.push(b'M');
    out.push((5 + bytes.len()) as u8);
    out.push(1);
    out.push(0);
    out.extend_from_slice(bytes);
    out
}

fn susp_px(mode: u32, links: u32) -> Vec<u8> {
    let mut out = vec![b'P', b'X', 36, 1];
    out.extend_from_slice(&both_u32(mode));
    out.extend_from_slice(&both_u32(links));
    out.extend_from_slice(&both_u32(unsafe { libc::geteuid() }));
    out.extend_from_slice(&both_u32(unsafe { libc::getegid() }));
    out
}

fn susp_sp() -> Vec<u8> {
    vec![b'S', b'P', 7, 1, 0xBE, 0xEF, 0]
}

fn susp_rr(flags: u8) -> Vec<u8> {
    vec![b'R', b'R', 5, 1, flags]
}

fn dir_record(extent: u32, size: u32, flags: u8, fi: &[u8], susp: &[u8]) -> Vec<u8> {
    let mut rec = Vec::new();
    rec.push(0); // len placeholder
    rec.push(0); // ext attr
    rec.extend_from_slice(&both_u32(extent));
    rec.extend_from_slice(&both_u32(size));
    rec.extend_from_slice(&dir_date_now());
    rec.push(flags);
    rec.push(0);
    rec.push(0);
    rec.extend_from_slice(&both_u16(1));
    rec.push(fi.len() as u8);
    rec.extend_from_slice(fi);
    if fi.len().is_multiple_of(2) {
        rec.push(0);
    }
    if !susp.is_empty() {
        rec.extend_from_slice(susp);
        if rec.len() % 2 == 1 {
            rec.push(0);
        }
    }
    let len = rec.len();
    if len > 255 {
        panic!("ISO directory record too large");
    }
    rec[0] = len as u8;
    rec
}

fn build_iso9660(entries: &[(&str, &str, &[u8])]) -> Result<Vec<u8>, RpcError> {
    let now = chrono::Utc::now();
    use chrono::Datelike;
    use chrono::Timelike;
    let pvd_date = format!(
        "{:04}{:02}{:02}{:02}{:02}{:02}00",
        now.year(),
        now.month(),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    );
    let root_lba = 20u32;
    let mut next_lba = 21u32;
    let mut file_locs: Vec<(u32, u32)> = Vec::new();
    for (_, _, data) in entries {
        let sectors = data.len().div_ceil(2048).max(1) as u32;
        file_locs.push((next_lba, data.len() as u32));
        next_lba += sectors;
    }
    let total_sectors = next_lba;

    // Root directory records.
    let mut root_dir: Vec<u8> = Vec::new();
    let mut dot_susp = susp_sp();
    dot_susp.extend_from_slice(&susp_rr(0x01));
    dot_susp.extend_from_slice(&susp_px(0o040700, 2));
    root_dir.extend_from_slice(&dir_record(root_lba, 2048, 0x02, &[0x00], &dot_susp));
    let mut dotdot_susp = susp_rr(0x01);
    dotdot_susp.extend_from_slice(&susp_px(0o040700, 2));
    root_dir.extend_from_slice(&dir_record(root_lba, 2048, 0x02, &[0x01], &dotdot_susp));
    for (i, (lower, iso_name, data)) in entries.iter().enumerate() {
        let (lba, size) = file_locs[i];
        let mut susp = susp_rr(0x09);
        susp.extend_from_slice(&susp_px(0o100600, 1));
        susp.extend_from_slice(&susp_nm(lower));
        let _ = data;
        root_dir.extend_from_slice(&dir_record(lba, size, 0x00, iso_name.as_bytes(), &susp));
    }

    let mut iso = vec![0u8; total_sectors as usize * 2048];

    // PVD sector 16.
    let pvd = &mut iso[16 * 2048..17 * 2048];
    pvd[0] = 1;
    pvd[1..6].copy_from_slice(b"CD001");
    pvd[6] = 1;
    for b in &mut pvd[8..40] {
        *b = b' ';
    }
    for b in &mut pvd[40..72] {
        *b = b' ';
    }
    pvd[40..40 + 6].copy_from_slice(b"cidata");
    pvd[80..88].copy_from_slice(&both_u32(total_sectors));
    pvd[120..124].copy_from_slice(&both_u16(1));
    pvd[124..128].copy_from_slice(&both_u16(1));
    pvd[128..132].copy_from_slice(&both_u16(2048));
    pvd[132..140].copy_from_slice(&both_u32(10));
    pvd[140..144].copy_from_slice(&root_lba.to_le_bytes());
    pvd[148..152].copy_from_slice(&root_lba.to_be_bytes());
    let root_rec = dir_record(root_lba, 2048, 0x02, &[0x00], &[]);
    pvd[156..156 + root_rec.len()].copy_from_slice(&root_rec);
    for b in &mut pvd[190..318] {
        *b = b' ';
    }
    for b in &mut pvd[318..446] {
        *b = b' ';
    }
    for b in &mut pvd[446..574] {
        *b = b' ';
    }
    for b in &mut pvd[574..702] {
        *b = b' ';
    }
    let app = b"PODSTACK";
    pvd[574..574 + app.len()].copy_from_slice(app);
    for b in &mut pvd[702..813] {
        *b = b' ';
    }
    let mut pvd_ts = [b'0'; 17];
    pvd_ts[..pvd_date.len()].copy_from_slice(pvd_date.as_bytes());
    pvd_ts[16] = 0;
    pvd[813..830].copy_from_slice(&pvd_ts);
    pvd[830..847].copy_from_slice(&pvd_ts);
    pvd[847..864].copy_from_slice(&pvd_ts);
    pvd[864..881].copy_from_slice(&pvd_ts);
    pvd[881] = 1;
    pvd[882] = 0;

    // Terminator sector 17.
    let term = &mut iso[17 * 2048..18 * 2048];
    term[0] = 255;
    term[1..6].copy_from_slice(b"CD001");
    term[6] = 1;

    // L path table sector 18, M path table sector 19.
    let lpt = &mut iso[18 * 2048..18 * 2048 + 10];
    lpt[0] = 1;
    lpt[1] = 0;
    lpt[2..6].copy_from_slice(&root_lba.to_le_bytes());
    lpt[6..8].copy_from_slice(&1u16.to_le_bytes());
    lpt[8] = 0;
    lpt[9] = 0;
    let mpt = &mut iso[19 * 2048..19 * 2048 + 10];
    mpt[0] = 1;
    mpt[1] = 0;
    mpt[2..6].copy_from_slice(&root_lba.to_be_bytes());
    mpt[6..8].copy_from_slice(&1u16.to_be_bytes());
    mpt[8] = 0;
    mpt[9] = 0;

    // Root directory sector 20.
    iso[20 * 2048..20 * 2048 + root_dir.len()].copy_from_slice(&root_dir);

    // File data.
    for (i, (_, _, data)) in entries.iter().enumerate() {
        let (lba, _) = file_locs[i];
        let start = lba as usize * 2048;
        iso[start..start + data.len()].copy_from_slice(data);
    }
    Ok(iso)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn parse_iso_names(iso: &[u8]) -> BTreeMap<String, Vec<u8>> {
        assert_eq!(&iso[16 * 2048 + 1..16 * 2048 + 6], b"CD001");
        let mut map = BTreeMap::new();
        let root_lba =
            u32::from_le_bytes(iso[16 * 2048 + 140..16 * 2048 + 144].try_into().unwrap()) as usize;
        let root_size = u32::from_le_bytes(
            iso[16 * 2048 + 156 + 10..16 * 2048 + 156 + 14]
                .try_into()
                .unwrap(),
        ) as usize;
        let dir = &iso[root_lba * 2048..root_lba * 2048 + root_size];
        let mut pos = 0usize;
        while pos < dir.len() {
            let len = dir[pos] as usize;
            if len == 0 {
                break;
            }
            let rec = &dir[pos..pos + len];
            let extent = u32::from_le_bytes(rec[2..6].try_into().unwrap()) as usize;
            let size = u32::from_le_bytes(rec[10..14].try_into().unwrap()) as usize;
            let fi_len = rec[32] as usize;
            let fi = &rec[33..33 + fi_len];
            if fi_len == 1 && (fi[0] == 0 || fi[0] == 1) {
                pos += len;
                continue;
            }
            let susp_start = 33 + fi_len + if fi_len.is_multiple_of(2) { 1 } else { 0 };
            let susp = &rec[susp_start..];
            let mut name = None;
            let mut i = 0;
            while i + 4 <= susp.len() {
                let sig = &susp[i..i + 2];
                let elen = susp[i + 2] as usize;
                if elen < 4 || i + elen > susp.len() {
                    break;
                }
                if sig == b"NM" {
                    name = Some(String::from_utf8_lossy(&susp[i + 5..i + elen]).into_owned());
                }
                i += elen;
            }
            if let Some(name) = name {
                map.insert(name, iso[extent * 2048..extent * 2048 + size].to_vec());
            }
            pos += len;
        }
        map
    }

    #[test]
    fn seed_iso_contains_expected_files_and_content() {
        let dir = tempfile::tempdir().unwrap();
        let path: PathBuf = dir.path().join("seed.iso");
        let mut opts = CloudInitOptions {
            machine_id: "0190-abc".into(),
            hostname: "dev".into(),
            user: "podstack".into(),
            ssh_authorized_keys: vec!["ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAITest test@host".into()],
            mounts: vec![CloudMount {
                source_tag: "host0".into(),
                target: "/mnt/data".into(),
                read_only: true,
            }],
            ..Default::default()
        };
        opts.environment
            .insert("HTTPS_PROXY".into(), "http://proxy:8080".into());
        write_seed_iso(&path, &opts).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert_eq!(&bytes[16 * 2048 + 40..16 * 2048 + 46], b"cidata");
        let files = parse_iso_names(&bytes);
        assert!(files.contains_key("meta-data"));
        assert!(files.contains_key("user-data"));
        assert!(files.contains_key("network-config"));
        let meta = String::from_utf8(files["meta-data"].clone()).unwrap();
        assert!(meta.contains("local-hostname: 'dev'"));
        let user_data = String::from_utf8(files["user-data"].clone()).unwrap();
        assert!(user_data.contains("ssh_authorized_keys"));
        assert!(user_data.contains("mount, -t, virtiofs, -o, ro"));
        assert!(user_data.contains("HTTPS_PROXY=http://proxy:8080"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn password_hash_is_sha512_crypt_and_not_plaintext() {
        let hash = password_hash("Senha-Muito-Secreta-42").unwrap();
        assert!(hash.starts_with("$6$"));
        assert!(!hash.contains("Senha-Muito-Secreta-42"));
    }

    #[test]
    fn rejects_invalid_hostname_and_user() {
        let dir = tempfile::tempdir().unwrap();
        let mut opts = CloudInitOptions {
            machine_id: "id-1".into(),
            hostname: "Bad_Host".into(),
            ..Default::default()
        };
        assert_eq!(
            write_seed_iso(&dir.path().join("a.iso"), &opts)
                .unwrap_err()
                .code,
            podstack_protocol::codes::JSONRPC_INVALID_PARAMS
        );
        opts.hostname = "ok".into();
        opts.user = "Root User".into();
        assert_eq!(
            write_seed_iso(&dir.path().join("b.iso"), &opts)
                .unwrap_err()
                .code,
            podstack_protocol::codes::JSONRPC_INVALID_PARAMS
        );
    }
}
