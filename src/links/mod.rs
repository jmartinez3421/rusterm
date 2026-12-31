//! Cmd+clic: qué hay bajo el puntero y cómo abrirlo.

mod detect;
pub mod editor;
mod line;
mod resolve;

use std::path::{Path, PathBuf};

use alacritty_terminal::{index::Point, term::Term};

use detect::Candidate;
use line::LogicalLine;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    pub path: PathBuf,
    pub line: Option<u32>,
    pub column: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Url(String),
    File(Location),
}

/// Algo que se puede abrir y las celdas que ocupa, ambas incluidas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub start: Point,
    pub end: Point,
    pub target: Target,
}

impl Link {
    pub fn contains(&self, point: Point) -> bool {
        (self.start..=self.end).contains(&point)
    }
}

/// Lo que podría haber bajo una celda. Se obtiene con `Term` bloqueado, sin tocar el disco.
pub struct Probe {
    line: LogicalLine,
    candidates: Vec<Candidate>,
}

impl Probe {
    pub fn new<T>(term: &Term<T>, point: Point) -> Option<Self> {
        let line = LogicalLine::at(term, point)?;
        let candidates = match line.hyperlink(term, point) {
            Some(candidate) => vec![candidate],
            None => detect::detect(line.text(), line.offset(point)?),
        };
        (!candidates.is_empty()).then_some(Self { line, candidates })
    }

    /// El primer candidato que existe. Lee disco: solo en segundo plano.
    pub fn resolve(self, cwd: Option<&Path>) -> Option<Link> {
        self.candidates.into_iter().find_map(|candidate| {
            let target = match candidate.target {
                detect::Target::Url(url) => Target::Url(url),
                detect::Target::File { path, line, column } => Target::File(Location {
                    path: resolve::resolve(&path, cwd)?,
                    line,
                    column,
                }),
            };
            let (start, end) = self.line.cells(candidate.range)?;
            Some(Link { start, end, target })
        })
    }
}
