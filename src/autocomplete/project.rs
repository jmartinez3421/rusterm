//! Icono que corresponde al proyecto de un directorio.

use std::path::Path;

use super::provider::Scan;

/// Manifiestos que delatan el lenguaje, del más al menos concluyente.
const MANIFESTS: [(&str, &str); 10] = [
    ("Cargo.toml", "brand-rust"),
    ("pubspec.yaml", "brand-flutter"),
    ("deno.json", "brand-deno"),
    ("package.json", "brand-node"),
    ("pyproject.toml", "brand-python"),
    ("requirements.txt", "brand-python"),
    ("go.mod", "brand-go"),
    ("Gemfile", "brand-ruby"),
    ("composer.json", "brand-php"),
    ("Package.swift", "brand-swift"),
];

const CONTAINERS: [&str; 5] = [
    "compose.yaml",
    "compose.yml",
    "docker-compose.yml",
    "docker-compose.yaml",
    "Dockerfile",
];

/// Nombre de uno de los iconos incluidos. `None` si no hay ningún proyecto.
pub fn icon(directory: &Path, scan: &mut Scan) -> Option<&'static str> {
    let is_dotnet = |path: &Path| {
        let extension = path.extension().and_then(|extension| extension.to_str());
        matches!(extension, Some("sln" | "slnx" | "csproj"))
    };
    if scan.list(directory).iter().any(|path| is_dotnet(path)) {
        return Some("brand-dotnet");
    }
    if let Some(manifest) = scan.find_up(directory, &MANIFESTS.map(|(file, _)| file)) {
        let (file, icon) = MANIFESTS
            .iter()
            .find(|(file, _)| manifest.ends_with(file))?;
        return Some(match *file {
            "package.json" => javascript(&manifest, scan),
            _ => icon,
        });
    }
    if scan.find_up(directory, &CONTAINERS).is_some() {
        return Some("brand-docker");
    }
    scan.find_up(directory, &[".git"]).map(|_| "git-branch")
}

/// Node abarca demasiado: se afina con lo que más distingue a un proyecto de otro.
fn javascript(manifest: &Path, scan: &mut Scan) -> &'static str {
    let text = scan.read(manifest).unwrap_or_default();
    let package: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    let depends = |name: &str| {
        ["dependencies", "devDependencies", "peerDependencies"]
            .iter()
            .any(|kind| package.get(kind).is_some_and(|it| it.get(name).is_some()))
    };
    if depends("react") {
        "brand-react"
    } else if scan
        .find_up(
            manifest.parent().unwrap_or(manifest),
            &["bun.lock", "bun.lockb"],
        )
        .is_some()
    {
        "brand-bun"
    } else if depends("typescript") {
        "brand-typescript"
    } else {
        "brand-node"
    }
}

#[cfg(test)]
mod tests {
    use super::{super::provider::tests::Project, *};

    #[test]
    fn the_closest_manifest_gives_the_icon() {
        let project = Project::new(&[
            (".git/HEAD", ""),
            ("Cargo.toml", ""),
            ("docs/x.md", ""),
            ("web/package.json", r#"{"dependencies":{"react":"19"}}"#),
            ("web/src/x", ""),
            ("api/Api.csproj", ""),
            (
                "cli/package.json",
                r#"{"devDependencies":{"typescript":"6"}}"#,
            ),
            ("roto/package.json", "{"),
            ("bun/package.json", "{}"),
            ("bun/bun.lock", ""),
        ]);
        for (folder, expected) in [
            ("", "brand-rust"),
            ("docs", "brand-rust"),
            ("web/src", "brand-react"),
            ("api", "brand-dotnet"),
            ("cli", "brand-typescript"),
            ("roto", "brand-node"),
            ("bun", "brand-bun"),
        ] {
            let mut scan = Scan::default();
            let icon = icon(&project.path().join(folder), &mut scan);
            assert_eq!(icon, Some(expected), "{folder}");
        }
    }

    #[test]
    fn without_a_manifest_there_may_still_be_something() {
        let repository = Project::new(&[(".git/HEAD", "")]);
        let mut scan = Scan::default();
        assert_eq!(icon(repository.path(), &mut scan), Some("git-branch"));
        let containers = Project::new(&[(".git/HEAD", ""), ("Dockerfile", "")]);
        assert_eq!(icon(containers.path(), &mut scan), Some("brand-docker"));
        assert_eq!(icon(Project::new(&[]).path(), &mut scan), None);
    }
}
