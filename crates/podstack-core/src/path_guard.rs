// SPDX-License-Identifier: GPL-3.0-or-later
//! Guardas de caminhos do host: `agent.allowedLocalPaths` e destinos de
//! exportação sem `..`/symlink.

use crate::settings::Settings;
use serde_json::Value;
use std::fs;
use std::path::{Component, Path, PathBuf};

/// Motivo de rejeição de caminho do host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathGuardError {
    Empty,
    NotAbsolute,
    ControlChars,
    Traversal,
    Symlink,
    OutsideAllowed,
    NotFound,
}

impl PathGuardError {
    pub fn message(self) -> &'static str {
        match self {
            Self::Empty => "caminho vazio",
            Self::NotAbsolute => "o caminho precisa ser absoluto",
            Self::ControlChars => "o caminho contém caracteres de controle",
            Self::Traversal => "o caminho não pode conter '..'",
            Self::Symlink => "o caminho não pode ser um symlink",
            Self::OutsideAllowed => "o caminho está fora das raízes de agent.allowedLocalPaths",
            Self::NotFound => "o diretório/caminho não existe ou não é acessível",
        }
    }
}

/// Raízes canônicas permitidas obtidas de `agent.allowedLocalPaths`.
/// Entradas relativas, com `..`, controles ou inexistentes são ignoradas.
pub fn allowed_roots(settings: &Settings) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let Some(items) = settings
        .get("agent.allowedLocalPaths")
        .and_then(Value::as_array)
    else {
        return roots;
    };
    for raw in items.iter().filter_map(Value::as_str) {
        if raw.trim().is_empty() || raw.chars().any(|c| c.is_control()) {
            continue;
        }
        let path = Path::new(raw);
        if !path.is_absolute() || path_has_traversal(path) {
            continue;
        }
        let Ok(canon) = fs::canonicalize(path) else {
            continue;
        };
        if !fs::metadata(&canon).map(|m| m.is_dir()).unwrap_or(false) {
            continue;
        }
        if !roots.contains(&canon) {
            roots.push(canon);
        }
    }
    roots
}

fn path_has_traversal(path: &Path) -> bool {
    path.components()
        .any(|component| matches!(component, Component::ParentDir))
}

fn path_has_control(path: &Path) -> bool {
    path.to_string_lossy().chars().any(|c| c.is_control())
}

/// Valida forma lexical de um caminho absoluto (rejeita `..`, relativo e controles).
pub fn validate_lexical_absolute(raw: &str) -> Result<PathBuf, PathGuardError> {
    if raw.trim().is_empty() {
        return Err(PathGuardError::Empty);
    }
    if raw.chars().any(|c| c.is_control()) {
        return Err(PathGuardError::ControlChars);
    }
    let path = Path::new(raw);
    if !path.is_absolute() {
        return Err(PathGuardError::NotAbsolute);
    }
    if path_has_traversal(path) {
        return Err(PathGuardError::Traversal);
    }
    Ok(path.to_path_buf())
}

fn canonicalize_existing_ancestor(path: &Path) -> Result<PathBuf, PathGuardError> {
    let mut current = path;
    loop {
        match fs::canonicalize(current) {
            Ok(canon) => return Ok(canon),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                current = current.parent().ok_or(PathGuardError::NotFound)?;
            }
            Err(_) => return Err(PathGuardError::NotFound),
        }
    }
}

fn within_roots(canon: &Path, roots: &[PathBuf]) -> bool {
    roots
        .iter()
        .any(|root| canon == root || canon.starts_with(root))
}

/// Confere um caminho do host contra as raízes permitidas.
/// Para escrita, rejeita destino symlink e valida o ancestral existente;
/// para leitura, resolve o realpath completo.
pub fn check_allowed_host_path(
    raw: &str,
    roots: &[PathBuf],
    for_write: bool,
) -> Result<PathBuf, PathGuardError> {
    let lexical = validate_lexical_absolute(raw)?;
    if roots.is_empty() {
        return Err(PathGuardError::OutsideAllowed);
    }
    if for_write {
        match fs::symlink_metadata(&lexical) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(PathGuardError::Symlink);
                }
                let canon = fs::canonicalize(&lexical).map_err(|_| PathGuardError::NotFound)?;
                if !within_roots(&canon, roots) {
                    return Err(PathGuardError::OutsideAllowed);
                }
                return Ok(canon);
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(PathGuardError::NotFound),
        }
        let ancestor = canonicalize_existing_ancestor(&lexical)?;
        if !within_roots(&ancestor, roots) {
            return Err(PathGuardError::OutsideAllowed);
        }
        Ok(lexical)
    } else {
        match fs::canonicalize(&lexical) {
            Ok(canon) => {
                if within_roots(&canon, roots) {
                    Ok(canon)
                } else {
                    Err(PathGuardError::OutsideAllowed)
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let ancestor = canonicalize_existing_ancestor(&lexical)?;
                if within_roots(&ancestor, roots) {
                    Ok(lexical)
                } else {
                    Err(PathGuardError::OutsideAllowed)
                }
            }
            Err(_) => Err(PathGuardError::NotFound),
        }
    }
}

/// Resolve um destino de escrita sem `..`/symlink e com diretório pai
/// canônico existente. Devolve o caminho canônico do alvo final.
pub fn canonical_write_target(raw: &Path) -> Result<PathBuf, PathGuardError> {
    if raw.as_os_str().is_empty() {
        return Err(PathGuardError::Empty);
    }
    if path_has_control(raw) {
        return Err(PathGuardError::ControlChars);
    }
    if !raw.is_absolute() {
        return Err(PathGuardError::NotAbsolute);
    }
    if path_has_traversal(raw) {
        return Err(PathGuardError::Traversal);
    }
    let Some(file_name) = raw.file_name() else {
        return Err(PathGuardError::Empty);
    };
    if file_name == "." || file_name == ".." {
        return Err(PathGuardError::Traversal);
    }
    let Some(parent) = raw.parent() else {
        return Err(PathGuardError::NotAbsolute);
    };
    let canon_parent = fs::canonicalize(parent).map_err(|_| PathGuardError::NotFound)?;
    if !fs::metadata(&canon_parent)
        .map(|m| m.is_dir())
        .unwrap_or(false)
    {
        return Err(PathGuardError::NotFound);
    }
    let target = canon_parent.join(file_name);
    if let Ok(meta) = fs::symlink_metadata(&target) {
        if meta.file_type().is_symlink() {
            return Err(PathGuardError::Symlink);
        }
        if meta.is_dir() {
            return Err(PathGuardError::NotFound);
        }
    }
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_traversal_relative_and_empty() {
        assert_eq!(
            validate_lexical_absolute("../x"),
            Err(PathGuardError::NotAbsolute)
        );
        assert_eq!(
            validate_lexical_absolute("/tmp/a/../b"),
            Err(PathGuardError::Traversal)
        );
        assert_eq!(validate_lexical_absolute(""), Err(PathGuardError::Empty));
    }

    #[test]
    fn allowed_roots_filter_invalid_and_check_confined_paths() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("allowed");
        let outside = dir.path().join("outside");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&outside).unwrap();
        let roots = vec![fs::canonicalize(&root).unwrap()];
        let inside = root.join("file.txt");
        fs::write(&inside, b"ok").unwrap();
        assert!(check_allowed_host_path(&inside.to_string_lossy(), &roots, false).is_ok());

        // symlink que escapa
        let link = root.join("escape");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        assert_eq!(
            check_allowed_host_path(&link.join("f").to_string_lossy(), &roots, false),
            Err(PathGuardError::OutsideAllowed)
        );

        // allowlist vazia bloqueia tudo
        assert_eq!(
            check_allowed_host_path(&inside.to_string_lossy(), &[], false),
            Err(PathGuardError::OutsideAllowed)
        );

        // escrita em destino symlink é rejeitada
        let target = outside.join("victim");
        fs::write(&target, b"old").unwrap();
        let symlink_dest = root.join("dest");
        std::os::unix::fs::symlink(&target, &symlink_dest).unwrap();
        assert_eq!(
            check_allowed_host_path(&symlink_dest.to_string_lossy(), &roots, true),
            Err(PathGuardError::Symlink)
        );
    }
}
