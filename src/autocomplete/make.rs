use std::path::Path;

use super::provider::{ContextProvider, Scan};

pub struct Make;

impl ContextProvider for Make {
    fn scan(&self, directory: &Path, scan: &mut Scan) {
        // Make no busca en las carpetas superiores.
        for name in ["GNUmakefile", "makefile", "Makefile"] {
            if let Some(text) = scan.read(&directory.join(name)) {
                for target in targets(&text) {
                    scan.project.push(format!("make {target}"));
                }
                return;
            }
        }
    }
}

/// Objetivos con nombre propio: ni patrones, ni variables, ni los especiales como `.PHONY`.
fn targets(text: &str) -> Vec<&str> {
    let mut targets = Vec::new();
    for line in text.lines() {
        // Las recetas van sangradas; `a := b` y `a ::= b` son asignaciones.
        let Some((names, rest)) = line.split_once(':') else {
            continue;
        };
        let assignment = rest.trim_start_matches(':').starts_with('=');
        if line.starts_with([' ', '\t', '#', '.']) || assignment || names.contains('=') {
            continue;
        }
        for name in names.split_whitespace() {
            let plain = name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_-./".contains(&byte));
            if plain && !targets.contains(&name) {
                targets.push(name);
            }
        }
    }
    targets
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_only_real_targets() {
        let text = "CC := gcc\nX = a:b\n.PHONY: build test\nbuild test: deps\n\techo a:b\n%.o: %.c\n$(OUT): x\ndeps::\n# nota: algo\nbuild: otra\nV ::= 1\n";
        assert_eq!(targets(text), ["build", "test", "deps"]);
    }
}
