//! Sugerencias según el proyecto y el historial del directorio.

mod cargo;
mod docker;
mod dotnet;
mod generic;
mod git;
mod history;
mod make;
mod node;
mod project;
mod provider;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::SystemTime,
};

use gpui::Global;

use history::History;
use provider::{ContextProvider, Scan};
pub use provider::{is_printable, quote};

const MAX_CACHED_DIRECTORIES: usize = 64;

/// Órdenes completas que se pueden sugerir en un directorio, por orden de preferencia.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Candidates {
    project: Vec<String>,
    standard: Vec<String>,
    icon: Option<&'static str>,
}

impl Candidates {
    /// Icono que corresponde al proyecto.
    pub fn icon(&self) -> Option<&'static str> {
        self.icon
    }
}

struct Cached {
    /// Lo que se miró y la fecha que tenía. Sin fecha si no existía.
    stamps: Vec<(PathBuf, Option<SystemTime>)>,
    candidates: Arc<Candidates>,
}

/// Motor compartido por todas las terminales.
pub struct Engine {
    providers: Vec<Box<dyn ContextProvider>>,
    cache: Mutex<HashMap<PathBuf, Cached>>,
    history: Mutex<History>,
}

/// Acceso al motor desde las vistas. Sin él no hay sugerencias.
pub struct Autocomplete(pub Arc<Engine>);

impl Global for Autocomplete {}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn modified(path: &Path) -> Option<SystemTime> {
    path.metadata().ok()?.modified().ok()
}

impl Engine {
    /// `definitions` es la carpeta con las definiciones del usuario.
    pub fn new(definitions: PathBuf) -> Self {
        Self {
            providers: vec![
                Box::new(node::Node),
                Box::new(cargo::Cargo),
                Box::new(dotnet::DotNet),
                Box::new(make::Make),
                Box::new(docker::Docker),
                Box::new(generic::Generic::new(definitions)),
                Box::new(git::Git),
            ],
            cache: Mutex::default(),
            history: Mutex::default(),
        }
    }

    /// Escanea un directorio o devuelve lo que ya se sabía. Lee disco: solo en segundo plano.
    pub fn scan(&self, directory: &Path) -> Arc<Candidates> {
        if let Some(cached) = lock(&self.cache).get(directory)
            && cached
                .stamps
                .iter()
                .all(|(path, stamp)| modified(path) == *stamp)
        {
            return cached.candidates.clone();
        }

        let mut scan = Scan::default();
        for provider in &self.providers {
            provider.scan(directory, &mut scan);
        }
        let icon = project::icon(directory, &mut scan);
        let candidates = Arc::new(Candidates {
            icon,
            project: scan.project,
            standard: scan.standard,
        });
        let cached = Cached {
            stamps: scan.stamps,
            candidates: candidates.clone(),
        };
        let mut cache = lock(&self.cache);
        if cache.len() >= MAX_CACHED_DIRECTORIES {
            cache.clear();
        }
        cache.insert(directory.to_owned(), cached);
        candidates
    }

    pub fn record(&self, directory: &Path, command: &str) {
        lock(&self.history).record(directory, command);
    }

    /// Olvida la última orden registrada: resultó no existir.
    pub fn forget(&self, directory: &Path, command: &str) {
        lock(&self.history).forget(directory, command);
    }

    /// Lo que falta para completar `input`, si hay algo que sugerir.
    pub fn suggest(
        &self,
        directory: &Path,
        input: &str,
        candidates: &Candidates,
    ) -> Option<String> {
        let input = input.trim_start();
        if input.is_empty() {
            return None;
        }
        if let Some(rest) = lock(&self.history).complete(directory, input) {
            return Some(rest);
        }
        // Tras `&&`, `;` o `|` empieza otra orden.
        let segment = input
            .rsplit(['&', '|', ';'])
            .next()
            .unwrap_or(input)
            .trim_start();
        // Con una sola letra casi todo encaja: no sería una sugerencia fiable.
        if segment.chars().count() < 2 {
            return None;
        }
        candidates
            .project
            .iter()
            .chain(&candidates.standard)
            .find_map(|candidate| remainder(candidate, segment))
    }
}

fn remainder(candidate: &str, input: &str) -> Option<String> {
    let rest = candidate.strip_prefix(input)?;
    (!rest.is_empty()).then(|| rest.to_owned())
}

#[cfg(test)]
mod tests {
    use std::{fs, time::Duration};

    use super::{provider::tests::Project, *};

    fn suggest(engine: &Engine, project: &Project, input: &str) -> Option<String> {
        let candidates = engine.scan(project.path());
        engine.suggest(project.path(), input, &candidates)
    }

    #[test]
    fn history_beats_project_and_project_beats_standard() {
        let project = Project::new(&[
            (
                "package.json",
                r#"{"scripts":{"dev":"x","install-all":"y"}}"#,
            ),
            ("pnpm-lock.yaml", ""),
        ]);
        let engine = Engine::new("/no/existe".into());
        assert_eq!(suggest(&engine, &project, "pnpm d").as_deref(), Some("ev"));
        // `install-all` es del proyecto; `install`, habitual.
        assert_eq!(
            suggest(&engine, &project, "pnpm inst").as_deref(),
            Some("all-all")
        );
        engine.record(project.path(), "pnpm deploy --prod");
        assert_eq!(
            suggest(&engine, &project, "pnpm d").as_deref(),
            Some("eploy --prod")
        );
        engine.forget(project.path(), "pnpm deploy --prod");
        assert_eq!(suggest(&engine, &project, "pnpm d").as_deref(), Some("ev"));
    }

    #[test]
    fn suggests_only_with_enough_confidence() {
        let project = Project::new(&[("Cargo.toml", "[package]\nname='a'")]);
        let engine = Engine::new("/no/existe".into());
        assert_eq!(suggest(&engine, &project, ""), None);
        assert_eq!(suggest(&engine, &project, "c"), None);
        assert_eq!(
            suggest(&engine, &project, "cargo te").as_deref(),
            Some("st")
        );
        assert_eq!(suggest(&engine, &project, "cargo test"), None);
        assert_eq!(suggest(&engine, &project, "zz"), None);
        assert_eq!(
            suggest(&engine, &project, "cd x && cargo te").as_deref(),
            Some("st")
        );
    }

    #[test]
    fn rescans_when_a_manifest_changes_or_appears() {
        // Con `.git` la búsqueda no sale del proyecto: fuera, otros tests crean carpetas.
        let project = Project::new(&[(".git/HEAD", "")]);
        let engine = Engine::new("/no/existe".into());
        assert_eq!(suggest(&engine, &project, "make de"), None);
        std::thread::sleep(Duration::from_millis(10));
        project.write("Makefile", "deploy:\n");
        assert_eq!(
            suggest(&engine, &project, "make de").as_deref(),
            Some("ploy")
        );
        std::thread::sleep(Duration::from_millis(10));
        fs::write(project.path().join("Makefile"), "demo:\n").unwrap();
        assert_eq!(suggest(&engine, &project, "make de").as_deref(), Some("mo"));
        // Sin cambios se devuelve el mismo resultado, no otro igual.
        assert!(Arc::ptr_eq(
            &engine.scan(project.path()),
            &engine.scan(project.path())
        ));
    }
}
