//! Lo que macOS pide abrir: doble clic en un ejecutable, o `open -a Rusterm carpeta`.

use std::path::{Path, PathBuf};

use crate::{
    autocomplete::{is_printable, quote},
    terminal::osc::file_path,
};

/// La terminal nueva que hay que abrir.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opening {
    /// Ausente para la carpeta personal, como hace la Terminal de macOS.
    pub cwd: Option<PathBuf>,
    pub command: Option<String>,
}

impl Opening {
    /// Una carpeta se abre; un archivo se ejecuta. Consulta el disco.
    pub fn from_url(url: &str) -> Option<Self> {
        let path = file_path(url.strip_prefix("file://")?.as_bytes())?;
        if path.is_dir() {
            return Some(Self {
                cwd: Some(path),
                command: None,
            });
        }
        path.is_file().then(|| run(&path)).flatten()
    }
}

fn run(path: &Path) -> Option<Opening> {
    // Un carácter de control en el nombre llegaría al shell como si se pulsara esa tecla.
    let path = path.to_str().filter(|path| is_printable(path))?;
    Some(Opening {
        cwd: None,
        command: Some(quote(path).into_owned()),
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn folders_are_entered_and_files_are_run() {
        let root = std::env::temp_dir().join(format!("rusterm-{}-abrir", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("mi carpeta")).unwrap();
        for name in ["it's; ls", "a\rb"] {
            fs::write(root.join(name), "").unwrap();
        }
        let open = |name: &str| Opening::from_url(&format!("file://{}/{name}", root.display()));

        assert_eq!(
            open("mi%20carpeta/"),
            Some(Opening {
                cwd: Some(root.join("mi carpeta/")),
                command: None
            })
        );
        assert_eq!(
            open("it's;%20ls"),
            Some(Opening {
                cwd: None,
                command: Some(format!(r"'{}/it'\''s; ls'", root.display()))
            })
        );
        assert_eq!(open("a%0Db"), None, "pulsaría Intro a mitad de la ruta");
        assert_eq!(open("no-existe"), None);
        assert_eq!(Opening::from_url("https://example.com"), None);
        fs::remove_dir_all(&root).unwrap();
    }
}
