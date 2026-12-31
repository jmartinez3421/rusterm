//! Definiciones declarativas en TOML, incluidas o del usuario.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::provider::{ContextProvider, Scan, is_printable, quote};

/// Incluidas en la app. Un archivo del usuario con el mismo nombre las sustituye.
const BUILT_IN: [(&str, &str); 3] = [
    (
        "pyproject.toml",
        include_str!("../../assets/completions/pyproject.toml"),
    ),
    (
        "deno.toml",
        include_str!("../../assets/completions/deno.toml"),
    ),
    (
        "just.toml",
        include_str!("../../assets/completions/just.toml"),
    ),
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Definition {
    /// Archivo que activa la definición, en el directorio o por encima.
    trigger: String,
    command: String,
    #[serde(default)]
    subcommands: Vec<String>,
    #[serde(default)]
    extract: Vec<Extract>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Extract {
    format: Format,
    /// Camino hasta una tabla, separado por puntos.
    keys: String,
    /// Orden para cada clave, con `{key}`.
    template: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Format {
    Json,
    Toml,
}

pub struct Generic {
    folder: PathBuf,
}

impl Generic {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    fn definitions(&self, scan: &mut Scan) -> Vec<Definition> {
        let mut sources: Vec<(String, String)> = BUILT_IN
            .iter()
            .map(|(name, text)| (name.to_string(), text.to_string()))
            .collect();
        for path in scan.list(&self.folder) {
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if !name.ends_with(".toml") {
                continue;
            }
            if let Some(text) = scan.read(&path) {
                sources.retain(|(known, _)| known != name);
                sources.push((name.to_owned(), text));
            }
        }
        sources
            .into_iter()
            .filter_map(|(name, text)| {
                toml::from_str(&text)
                    .inspect_err(|error| log::warn!("completions/{name} no es válido: {error}"))
                    .ok()
            })
            .collect()
    }
}

impl ContextProvider for Generic {
    fn scan(&self, directory: &Path, scan: &mut Scan) {
        for definition in self.definitions(scan) {
            let Some(trigger) = scan.find_up(directory, &[&definition.trigger]) else {
                continue;
            };
            let text = if definition.extract.is_empty() {
                None
            } else {
                scan.read(&trigger)
            };
            for extract in &definition.extract {
                let keys = text
                    .as_deref()
                    .and_then(|text| extract.keys(text))
                    .unwrap_or_default();
                for key in keys.iter().filter(|key| is_printable(key)) {
                    scan.project
                        .push(extract.template.replace("{key}", &quote(key)));
                }
            }
            for subcommand in &definition.subcommands {
                scan.standard
                    .push(format!("{} {subcommand}", definition.command));
            }
        }
    }
}

impl Extract {
    fn keys(&self, text: &str) -> Option<Vec<String>> {
        let value: serde_json::Value = match self.format {
            Format::Json => serde_json::from_str(text).ok()?,
            Format::Toml => toml::from_str(text).ok()?,
        };
        let table = self
            .keys
            .split('.')
            .try_fold(&value, |value, key| value.get(key))?;
        Some(table.as_object()?.keys().cloned().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::{super::provider::tests::Project, *};

    #[test]
    fn built_in_definitions_are_valid_and_work() {
        for (name, text) in BUILT_IN {
            assert!(toml::from_str::<Definition>(text).is_ok(), "{name}");
        }
        let project = Project::new(&[
            ("pyproject.toml", "[project.scripts]\napi = 'x:y'"),
            ("deno.json", r#"{"tasks":{"dev":"x"}}"#),
        ]);
        let scan = project.scan(&Generic::new("/no/existe".into()), "");
        assert_eq!(
            scan.project,
            ["deno task dev", "uv run api"]
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
        );
        assert!(scan.standard.iter().any(|known| known == "uv sync"));
    }

    #[test]
    fn the_user_can_add_and_replace_definitions() {
        let project = Project::new(&[
            (
                "defs/just.toml",
                "trigger='justfile'\ncommand='just'\nsubcommands=['mio']",
            ),
            ("defs/roto.toml", "trigger = "),
            (
                "defs/nuevo.toml",
                "trigger='a.json'\ncommand='a'\n[[extract]]\nformat='json'\nkeys='x.y'\ntemplate='a {key} ya'",
            ),
            ("justfile", ""),
            ("a.json", r#"{"x":{"y":{"uno":1}}}"#),
        ]);
        let scan = project.scan(&Generic::new(project.path().join("defs")), "");
        assert_eq!(scan.standard, ["just mio"]);
        assert_eq!(scan.project, ["a uno ya"]);
    }
}
