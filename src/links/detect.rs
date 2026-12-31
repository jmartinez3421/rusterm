//! Detección de URLs y rutas en una línea de texto. Pura.

use std::{ops::Range, sync::LazyLock};

use regex::{Captures, Regex};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Url(String),
    File {
        path: String,
        line: Option<u32>,
        column: Option<u32>,
    },
}

/// Posible enlace. `range` son bytes de la línea.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub range: Range<usize>,
    pub target: Target,
}

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("expresión fija y cubierta por tests")
}

static URL: LazyLock<Regex> = LazyLock::new(|| regex(r#"https?://[^\s<>"'`|\\^{}]+"#));

/// De más a menos específicas. Quien llama se queda con la primera ruta que existe, así que
/// las últimas pueden ser generosas.
static PATHS: LazyLock<[Regex; 6]> = LazyLock::new(|| {
    [
        // Python: File "ruta", line 3
        regex(r#""(?<path>[^"]+)", line (?<line>\d+)"#),
        // MSBuild: ruta(24,8)
        regex(r#"(?<path>[^\s"'`<>|:;,()]+)\((?<line>\d+)(?:,(?<column>\d+))?(?:,\d+)*\)"#),
        // ruta:42:10, también precedida de `-->`, `(` o `file://`
        regex(r#"(?<path>[^\s"'`<>|:;,()\[\]{}=]+):(?<line>\d+)(?::(?<column>\d+))?"#),
        // Lo mismo admitiendo corchetes y paréntesis: app/[slug]/page.tsx:3
        regex(r#"(?<path>[^\s"'`<>|:]+):(?<line>\d+)(?::(?<column>\d+))?"#),
        // Entre comillas, con espacios.
        regex(r#"["'`](?<path>[^"'`]+)["'`]"#),
        // Una palabra suelta, como en la salida de `ls`.
        regex(r#"(?<path>[^\s"'`<>|:;,()\[\]{}=]+)"#),
    ]
});

/// Candidatos que cubren el byte `at`, del más al menos fiable.
pub fn detect(text: &str, at: usize) -> Vec<Candidate> {
    if let Some(url) = URL
        .find_iter(text)
        .map(|found| found.start()..found.start() + trim_url(found.as_str()).len())
        .find(|range| range.contains(&at))
    {
        return vec![Candidate {
            target: Target::Url(text[url.clone()].to_owned()),
            range: url,
        }];
    }
    let mut candidates: Vec<Candidate> = Vec::new();
    for pattern in &*PATHS {
        let found = pattern
            .captures_iter(text)
            .filter_map(|captures| file(&captures))
            .find(|candidate| candidate.range.contains(&at));
        if let Some(candidate) = found
            && !candidates.contains(&candidate)
        {
            candidates.push(candidate);
        }
    }
    candidates
}

fn file(captures: &Captures) -> Option<Candidate> {
    let number = |name: &str| captures.name(name)?.as_str().parse().ok();
    let found = captures.name("path")?;
    let line = number("line");
    // Sin número detrás, un punto final es de la frase.
    let path = if line.is_none() {
        found.as_str().trim_end_matches('.')
    } else {
        found.as_str()
    };
    // `.`, `..` y `/` existen siempre, pero nadie quiere abrirlos.
    if path.trim_matches(['.', '/', '~']).is_empty() {
        return None;
    }
    let end = ["column", "line"]
        .iter()
        .find_map(|name| captures.name(name))
        .map_or(found.start() + path.len(), |last| last.end());
    Some(Candidate {
        range: found.start()..end,
        target: Target::File {
            path: path.to_owned(),
            line,
            column: number("column"),
        },
    })
}

/// Quita la puntuación de la frase. Un paréntesis final solo es de la URL si se abre dentro.
fn trim_url(url: &str) -> &str {
    let mut url = url;
    while let Some(last) = url.chars().last() {
        let unbalanced = |open: char, close: char| {
            last == close && url.matches(close).count() > url.matches(open).count()
        };
        if !matches!(last, '.' | ',' | ';' | ':' | '!' | '?')
            && !unbalanced('(', ')')
            && !unbalanced('[', ']')
        {
            break;
        }
        url = &url[..url.len() - last.len_utf8()];
    }
    url
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Candidatos al apuntar al centro de `needle`.
    fn at(text: &str, needle: &str) -> Vec<Candidate> {
        detect(text, text.find(needle).unwrap() + needle.len() / 2)
    }

    #[track_caller]
    fn first_file(text: &str, needle: &str, path: &str, line: Option<u32>, column: Option<u32>) {
        let expected = Target::File {
            path: path.into(),
            line,
            column,
        };
        assert_eq!(at(text, needle)[0].target, expected, "{text}");
    }

    #[test]
    fn urls_lose_the_punctuation_of_the_sentence() {
        for (text, url) in [
            ("ver https://a.es/b?c=1&d=ñ.", "https://a.es/b?c=1&d=ñ"),
            ("(http://a.es/x)", "http://a.es/x"),
            (
                "https://es.wikipedia.org/wiki/A_(b)",
                "https://es.wikipedia.org/wiki/A_(b)",
            ),
            ("local: http://localhost:3000/", "http://localhost:3000/"),
        ] {
            assert_eq!(
                at(text, "://"),
                [Candidate {
                    range: text.find("http").unwrap()..text.find("http").unwrap() + url.len(),
                    target: Target::Url(url.into())
                }]
            );
        }
        assert!(
            at("ftp://x.es hola", "hola")
                .iter()
                .all(|found| !matches!(found.target, Target::Url(_)))
        );
    }

    #[test]
    fn compiler_and_stack_trace_formats() {
        first_file(
            "src/main.rs:42:10",
            "main",
            "src/main.rs",
            Some(42),
            Some(10),
        );
        first_file(
            "  --> src/app.rs:15:5",
            "app",
            "src/app.rs",
            Some(15),
            Some(5),
        );
        first_file("src/x.ts:7: error", "x.ts", "src/x.ts", Some(7), None);
        first_file(
            "Program.cs(24,8): error CS1002",
            "Prog",
            "Program.cs",
            Some(24),
            Some(8),
        );
        first_file("A/B.cs(24): warning", "B.cs", "A/B.cs", Some(24), None);
        first_file(
            "    at f (/srv/a.js:10:5)",
            "a.js",
            "/srv/a.js",
            Some(10),
            Some(5),
        );
        first_file(
            "    at file:///srv/a.mjs:1:2",
            "a.mjs",
            "///srv/a.mjs",
            Some(1),
            Some(2),
        );
        first_file(
            "  File \"/mi app/a.py\", line 3, in f",
            "a.py",
            "/mi app/a.py",
            Some(3),
            None,
        );
        first_file("Cargo.toml  README.md", "READ", "README.md", None, None);
        first_file("mira src/a.rs.", "a.rs", "src/a.rs", None, None);
    }

    #[test]
    fn unusual_names_are_offered_as_alternatives() {
        let paths = |text: &str, needle: &str| -> Vec<String> {
            at(text, needle)
                .into_iter()
                .filter_map(|found| match found.target {
                    Target::File { path, .. } => Some(path),
                    Target::Url(_) => None,
                })
                .collect()
        };
        assert!(paths("app/[slug]/page.tsx:3:1", "page").contains(&"app/[slug]/page.tsx".into()));
        assert!(paths("abre 'mi archivo.txt' ya", "archivo").contains(&"mi archivo.txt".into()));
        assert!(paths("cd .. / ~", "..").is_empty());
    }

    #[test]
    fn the_range_covers_path_and_position() {
        let text = "x src/a.rs:4:2: y";
        assert_eq!(&text[at(text, "a.rs")[0].range.clone()], "src/a.rs:4:2");
        assert!(detect("", 0).is_empty());
        assert!(detect("a b", 1).is_empty());
    }
}
