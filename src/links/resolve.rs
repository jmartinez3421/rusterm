//! De una ruta escrita en pantalla a un archivo que existe.

use std::path::{Path, PathBuf};

/// Busca `path` desde `cwd` y sus carpetas superiores hasta la raíz del repositorio.
pub fn resolve(path: &str, cwd: Option<&Path>) -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if let Some(rest) = path.strip_prefix("~/") {
        return existing(home?.join(rest));
    }
    if path.starts_with('/') {
        return existing(PathBuf::from(path));
    }
    let find = |path: &str| {
        for (depth, folder) in cwd?.ancestors().enumerate() {
            if depth > 0 && home.as_deref() == Some(folder) {
                return None;
            }
            if let Some(found) = existing(folder.join(path)) {
                return Some(found);
            }
            if folder.join(".git").exists() {
                return None;
            }
        }
        None
    };
    // `git diff` antepone a/ y b/.
    find(path).or_else(|| find(path.strip_prefix("a/").or(path.strip_prefix("b/"))?))
}

fn existing(path: PathBuf) -> Option<PathBuf> {
    path.exists().then_some(path)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn looks_up_to_the_repository_root() {
        let root = std::env::temp_dir().join(format!("rust-term-{}-resolver", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for path in ["fuera.rs", "repo/src/a.rs", "repo/crates/x/b.rs"] {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
        fs::create_dir_all(root.join("repo/.git")).unwrap();
        let cwd = root.join("repo/crates/x");
        let from = |path: &str| resolve(path, Some(&cwd));
        assert_eq!(from("b.rs"), Some(cwd.join("b.rs")));
        assert_eq!(from("src/a.rs"), Some(root.join("repo/src/a.rs")));
        assert_eq!(from("b/src/a.rs"), Some(root.join("repo/src/a.rs")));
        assert_eq!(from("fuera.rs"), None);
        assert_eq!(from("no.rs"), None);
        assert_eq!(resolve("src/a.rs", None), None);
        let absolute = root.join("fuera.rs");
        assert_eq!(from(absolute.to_str().unwrap()), Some(absolute));
        fs::remove_dir_all(&root).unwrap();
    }
}
