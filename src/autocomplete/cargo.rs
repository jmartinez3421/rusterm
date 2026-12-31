use std::path::Path;

use toml::{Table, Value};

use super::provider::{ContextProvider, Scan, is_printable, quote};

pub struct Cargo;

impl ContextProvider for Cargo {
    fn scan(&self, directory: &Path, scan: &mut Scan) {
        let Some(manifest) = scan.find_up(directory, &["Cargo.toml"]) else {
            return;
        };
        scan.standard(&[
            "cargo run",
            "cargo test",
            "cargo clippy",
            "cargo build --release",
            "cargo build",
            "cargo check",
            "cargo fmt",
            "cargo add ",
            "cargo update",
        ]);
        let Some(table) = parse(scan, &manifest) else {
            return;
        };
        let root = manifest.parent().unwrap_or(directory);

        let mut binaries = names(table.get("bin"));
        for path in scan.list(&root.join("src/bin")) {
            let binary = path.extension().is_some_and(|extension| extension == "rs")
                || path.join("main.rs").exists();
            if let Some(name) = path.file_stem().and_then(|name| name.to_str())
                && binary
                && !binaries.iter().any(|known| known == name)
            {
                binaries.push(name.to_owned());
            }
        }
        for name in binaries {
            scan.project
                .push(format!("cargo run --bin {}", quote(&name)));
        }

        for feature in table
            .get("features")
            .and_then(Value::as_table)
            .into_iter()
            .flat_map(Table::keys)
            .filter(|feature| *feature != "default" && is_printable(feature))
        {
            for command in ["run", "build", "test"] {
                scan.project
                    .push(format!("cargo {command} --features {}", quote(feature)));
            }
        }

        for name in members(scan, root, &table) {
            for command in ["test", "run", "build", "clippy"] {
                scan.project
                    .push(format!("cargo {command} -p {}", quote(&name)));
            }
        }
    }
}

fn parse(scan: &mut Scan, manifest: &Path) -> Option<Table> {
    scan.read(manifest)?.parse().ok()
}

fn names(items: Option<&Value>) -> Vec<String> {
    items
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| item.get("name")?.as_str())
        .filter(|name| is_printable(name))
        .map(str::to_owned)
        .collect()
}

/// Nombres de los paquetes del workspace. De los comodines solo se admite `carpeta/*`, que es la
/// forma habitual.
fn members(scan: &mut Scan, root: &Path, table: &Table) -> Vec<String> {
    let patterns: Vec<String> = table
        .get("workspace")
        .and_then(|workspace| workspace.get("members")?.as_array())
        .into_iter()
        .flatten()
        .filter_map(|member| Some(member.as_str()?.to_owned()))
        .collect();
    let mut folders = Vec::new();
    for pattern in patterns {
        match pattern.strip_suffix("/*") {
            Some(parent) => folders.extend(scan.list(&root.join(parent))),
            None => folders.push(root.join(pattern)),
        }
    }
    folders
        .iter()
        .filter_map(|folder| {
            let manifest = parse(scan, &folder.join("Cargo.toml"))?;
            let name = manifest.get("package")?.get("name")?.as_str()?;
            is_printable(name).then(|| name.to_owned())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{super::provider::tests::Project, *};

    #[test]
    fn reads_binaries_features_and_members() {
        let project = Project::new(&[
            (
                "Cargo.toml",
                "[package]\nname='a'\n[[bin]]\nname='servidor'\n[features]\ndefault=[]\nrapido=[]\n[workspace]\nmembers=['crates/*','tools']",
            ),
            ("src/bin/extra.rs", ""),
            ("src/bin/otro/main.rs", ""),
            ("crates/uno/Cargo.toml", "[package]\nname='paquete-uno'"),
            ("crates/roto/Cargo.toml", "= no"),
            ("tools/Cargo.toml", "[package]\nname='tools'"),
        ]);
        let scan = project.scan(&Cargo, "src");
        for command in [
            "cargo run --bin servidor",
            "cargo run --bin extra",
            "cargo run --bin otro",
            "cargo build --features rapido",
            "cargo test -p paquete-uno",
            "cargo run -p tools",
        ] {
            assert!(
                scan.project.iter().any(|known| known == command),
                "{command}"
            );
        }
        assert!(!scan.project.iter().any(|known| known.contains("default")));
        assert_eq!(scan.standard[0], "cargo run");
    }

    #[test]
    fn a_broken_manifest_still_offers_the_usual_commands() {
        let project = Project::new(&[("Cargo.toml", "[package")]);
        let scan = project.scan(&Cargo, "");
        assert!(scan.project.is_empty());
        assert!(!scan.standard.is_empty());
        assert!(Project::new(&[]).scan(&Cargo, "").standard.is_empty());
    }
}
