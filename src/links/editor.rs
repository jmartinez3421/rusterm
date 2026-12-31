//! Apertura de archivos en el editor configurado.

use std::{
    env,
    ffi::OsString,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use anyhow::{Context as _, ensure};

use super::Location;
use crate::terminal::process::spawn_alone;

/// Editores que se prueban si no hay ninguno configurado: programa, aplicación y argumentos.
const KNOWN: [(&str, &str, &str); 4] = [
    (
        "zed",
        "/Applications/Zed.app/Contents/MacOS/cli",
        "{file}:{line}:{col}",
    ),
    (
        "cursor",
        "/Applications/Cursor.app/Contents/Resources/app/bin/cursor",
        "-g {file}:{line}:{col}",
    ),
    (
        "code",
        "/Applications/Visual Studio Code.app/Contents/Resources/app/bin/code",
        "-g {file}:{line}:{col}",
    ),
    (
        "webstorm",
        "/Applications/WebStorm.app/Contents/MacOS/webstorm",
        "--line {line} {file}",
    ),
];

/// Las apps abiertas desde Finder no heredan el PATH del shell.
const EXTRA_PATH: [&str; 2] = ["/opt/homebrew/bin", "/usr/local/bin"];

/// Orden para una terminal nueva, si la plantilla usa el editor de terminal del usuario.
pub fn terminal_command(template: Option<&str>, location: &Location) -> Option<String> {
    let template = template?.trim();
    if !template.starts_with("$EDITOR") && !template.starts_with("$VISUAL") {
        return None;
    }
    let quoted = Location {
        path: quote(&location.path).into(),
        ..location.clone()
    };
    let words: Vec<String> = complete(template)
        .split_whitespace()
        .map(|word| fill(word, &quoted))
        .collect();
    Some(words.join(" "))
}

fn quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', r"'\''"))
}

/// Abre el archivo y espera a que el programa termine de lanzarse. Bloquea.
pub fn open(template: Option<&str>, location: &Location) -> anyhow::Result<()> {
    let search_path = search_path();
    let arguments = match template {
        Some(template) => arguments(template, location),
        None => known_editor(&search_path, location),
    };
    let (program, arguments) = arguments
        .split_first()
        .context("`editor` está vacío en config.toml")?;
    // `Command` busca el programa en el PATH de este proceso, no en el que se le pasa al hijo.
    let program = find(program, &search_path).unwrap_or_else(|| program.into());
    let mut command = Command::new(&program);
    command
        .args(arguments)
        .env("PATH", &search_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let status = spawn_alone(|| command.spawn())
        .and_then(|mut child| child.wait())
        .with_context(|| format!("no se pudo ejecutar {}", program.display()))?;
    ensure!(
        status.success(),
        "{} terminó con {status}",
        program.display()
    );
    Ok(())
}

fn search_path() -> OsString {
    let current = env::var_os("PATH").unwrap_or_default();
    let folders = env::split_paths(&current).chain(EXTRA_PATH.map(PathBuf::from));
    env::join_paths(folders).unwrap_or(current)
}

fn find(program: &str, search_path: &OsString) -> Option<PathBuf> {
    if program.contains('/') {
        return None;
    }
    env::split_paths(search_path)
        .map(|folder| folder.join(program))
        .find(|path| path.is_file())
}

fn known_editor(search_path: &OsString, location: &Location) -> Vec<String> {
    for (name, bundled, options) in KNOWN {
        let program = find(name, search_path)
            .or_else(|| Some(PathBuf::from(bundled)).filter(|path| path.is_file()));
        if let Some(program) = program {
            let mut command = vec![program.to_string_lossy().into_owned()];
            command.extend(arguments(options, location));
            return command;
        }
    }
    // Con `-t` abre el editor de texto: nunca ejecuta el archivo.
    let path = location.path.to_string_lossy().into_owned();
    vec!["open".to_owned(), "-t".to_owned(), path]
}

fn complete(template: &str) -> String {
    if template.contains("{file}") {
        template.to_owned()
    } else {
        format!("{template} {{file}}:{{line}}:{{col}}")
    }
}

/// Separa por espacios antes de sustituir: la ruta siempre es un solo argumento.
fn arguments(template: &str, location: &Location) -> Vec<String> {
    if template.trim().is_empty() {
        return Vec::new();
    }
    complete(template)
        .split_whitespace()
        .map(|word| fill(word, location))
        .collect()
}

fn fill(word: &str, location: &Location) -> String {
    let mut word = word.to_owned();
    if location.column.is_none() || location.line.is_none() {
        word = word.replace(":{col}", "");
    }
    if location.line.is_none() {
        word = word.replace(":{line}", "");
    }
    let number = |value: Option<u32>| value.unwrap_or(1).to_string();
    // La ruta, al final: podría contener `{line}`.
    word.replace("{line}", &number(location.line))
        .replace("{col}", &number(location.column))
        .replace("{file}", &location.path.to_string_lossy())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn location(line: Option<u32>, column: Option<u32>) -> Location {
        Location {
            path: "/mi app/a.rs".into(),
            line,
            column,
        }
    }

    #[test]
    fn templates_drop_what_is_unknown() {
        let code = "code -g {file}:{line}:{col}";
        assert_eq!(
            arguments(code, &location(Some(4), Some(2))),
            ["code", "-g", "/mi app/a.rs:4:2"]
        );
        assert_eq!(
            arguments(code, &location(Some(4), None)),
            ["code", "-g", "/mi app/a.rs:4"]
        );
        assert_eq!(
            arguments("zed", &location(None, None)),
            ["zed", "/mi app/a.rs"]
        );
        assert_eq!(
            arguments("webstorm --line {line} {file}", &location(None, None)),
            ["webstorm", "--line", "1", "/mi app/a.rs"]
        );
        assert!(arguments(" ", &location(None, None)).is_empty());
    }

    #[test]
    fn terminal_editors_get_a_quoted_path() {
        let command = terminal_command(Some("$EDITOR +{line} {file}"), &location(Some(4), None));
        assert_eq!(command.as_deref(), Some("$EDITOR +4 '/mi app/a.rs'"));
        assert_eq!(terminal_command(Some("zed"), &location(None, None)), None);
        assert_eq!(terminal_command(None, &location(None, None)), None);
    }

    #[test]
    fn runs_the_program_and_reports_failures() {
        let place = location(Some(1), None);
        assert!(open(Some("true"), &place).is_ok());
        assert!(open(Some("false"), &place).is_err());
        assert!(open(Some("no-existe-este-editor"), &place).is_err());
    }
}
