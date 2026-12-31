//! Contrato de los providers y utilidades de lectura comunes.

use std::{
    borrow::Cow,
    fs,
    io::Read,
    path::{Path, PathBuf},
    time::SystemTime,
};

/// Un manifiesto mayor que esto no es un manifiesto.
const MAX_FILE_SIZE: u64 = 2 * 1024 * 1024;
const MAX_ENTRIES: usize = 2000;
const MAX_DEPTH: usize = 12;

/// Detecta un tipo de proyecto y aporta órdenes completas.
pub trait ContextProvider: Send + Sync {
    fn scan(&self, directory: &Path, scan: &mut Scan);
}

/// Resultado del escaneo. Toda lectura pasa por aquí para saber de qué depende.
#[derive(Default)]
pub struct Scan {
    /// Con nombres sacados del proyecto: scripts, ramas, servicios.
    pub project: Vec<String>,
    /// Habituales de la herramienta.
    pub standard: Vec<String>,
    pub stamps: Vec<(PathBuf, Option<SystemTime>)>,
}

impl Scan {
    pub fn standard(&mut self, commands: &[&str]) {
        self.standard
            .extend(commands.iter().map(|command| command.to_string()));
    }

    fn stamp(&mut self, path: &Path) {
        if !self.stamps.iter().any(|(known, _)| known == path) {
            self.stamps.push((path.to_owned(), super::modified(path)));
        }
    }

    pub fn exists(&mut self, path: &Path) -> bool {
        self.stamp(path);
        path.exists()
    }

    pub fn read(&mut self, path: &Path) -> Option<String> {
        self.stamp(path);
        let mut file = fs::File::open(path).ok()?;
        let metadata = file.metadata().ok()?;
        if !metadata.is_file() || metadata.len() > MAX_FILE_SIZE {
            return None;
        }
        let mut text = String::new();
        file.read_to_string(&mut text).ok()?;
        Some(text)
    }

    /// Contenido de una carpeta, ordenado por nombre.
    pub fn list(&mut self, path: &Path) -> Vec<PathBuf> {
        self.stamp(path);
        let Ok(entries) = fs::read_dir(path) else {
            return Vec::new();
        };
        let mut paths: Vec<PathBuf> = entries
            .take(MAX_ENTRIES)
            .filter_map(|entry| Some(entry.ok()?.path()))
            .collect();
        paths.sort();
        paths
    }

    /// Busca el primero de `names` en `directory` y sus padres, sin salir del repositorio ni
    /// llegar a la carpeta personal.
    pub fn find_up(&mut self, directory: &Path, names: &[&str]) -> Option<PathBuf> {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        for (depth, folder) in directory.ancestors().take(MAX_DEPTH).enumerate() {
            if depth > 0 && home.as_deref() == Some(folder) {
                return None;
            }
            // La fecha de la carpeta delata la aparición de un manifiesto nuevo.
            self.stamp(folder);
            for name in names {
                let path = folder.join(name);
                if path.exists() {
                    return Some(path);
                }
            }
            if folder.join(".git").exists() {
                return None;
            }
        }
        None
    }
}

/// Entrecomilla una palabra si el shell podría interpretarla.
pub fn quote(word: &str) -> Cow<'_, str> {
    let safe = |byte: u8| byte.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&byte);
    if !word.is_empty() && word.bytes().all(safe) {
        Cow::Borrowed(word)
    } else {
        Cow::Owned(format!("'{}'", word.replace('\'', r"'\''")))
    }
}

/// Descarta nombres que no se pueden escribir en una línea.
pub fn is_printable(word: &str) -> bool {
    !word.is_empty() && !word.chars().any(char::is_control)
}

#[cfg(test)]
pub mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// Proyecto temporal que se borra al terminar.
    pub struct Project(PathBuf);

    impl Project {
        pub fn new(files: &[(&str, &str)]) -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let name = format!(
                "rust-term-project-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            let project = Self(std::env::temp_dir().join(name));
            fs::create_dir_all(&project.0).unwrap();
            for (path, text) in files {
                project.write(path, text);
            }
            project
        }

        pub fn write(&self, path: &str, text: &str) {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        pub fn path(&self) -> &Path {
            &self.0
        }

        pub fn scan(&self, provider: &dyn ContextProvider, folder: &str) -> Scan {
            let mut scan = Scan::default();
            provider.scan(&self.0.join(folder), &mut scan);
            scan
        }
    }

    impl Drop for Project {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn words_the_shell_would_interpret_are_quoted() {
        assert_eq!(quote("feat/a-1"), "feat/a-1");
        assert_eq!(quote("x;rm -rf ~"), "'x;rm -rf ~'");
        assert_eq!(quote("it's"), r"'it'\''s'");
    }

    #[test]
    fn searching_up_stops_at_the_repository() {
        let project = Project::new(&[
            ("Makefile", ""),
            ("repo/.git/HEAD", ""),
            ("repo/a/b/x", ""),
            ("repo/package.json", ""),
        ]);
        let mut scan = Scan::default();
        let start = project.path().join("repo/a/b");
        assert_eq!(
            scan.find_up(&start, &["package.json"]),
            Some(project.path().join("repo/package.json"))
        );
        assert_eq!(scan.find_up(&start, &["Makefile"]), None);
    }
}
