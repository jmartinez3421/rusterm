use std::path::Path;

use serde_json::Value;

use super::provider::{ContextProvider, Scan, is_printable, quote};

pub struct Node;

const LOCKFILES: [(&str, &str); 6] = [
    ("pnpm-lock.yaml", "pnpm"),
    ("bun.lock", "bun"),
    ("bun.lockb", "bun"),
    ("yarn.lock", "yarn"),
    ("package-lock.json", "npm"),
    ("npm-shrinkwrap.json", "npm"),
];

impl ContextProvider for Node {
    fn scan(&self, directory: &Path, scan: &mut Scan) {
        let Some(manifest) = scan.find_up(directory, &["package.json"]) else {
            return;
        };
        let package: Value = scan
            .read(&manifest)
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let folder = manifest.parent().unwrap_or(directory);
        let manager = manager(scan, folder, &package);

        let scripts: Vec<&String> = package
            .get("scripts")
            .and_then(Value::as_object)
            .into_iter()
            .flat_map(|scripts| scripts.keys())
            .filter(|script| is_printable(script))
            .collect();
        // npm y bun reservan `<gestor> <nombre>` para sus propias órdenes.
        if matches!(manager, "pnpm" | "yarn") {
            for script in &scripts {
                scan.project.push(format!("{manager} {}", quote(script)));
            }
        }
        for script in &scripts {
            scan.project
                .push(format!("{manager} run {}", quote(script)));
        }
        if manager == "npm" {
            for script in ["test", "start"] {
                if scripts.iter().any(|known| *known == script) {
                    scan.project.push(format!("npm {script}"));
                }
            }
        }
        let add = if manager == "npm" { "install " } else { "add " };
        scan.standard
            .extend(["install", add].map(|command| format!("{manager} {command}")));
    }
}

/// El lockfile manda; en un monorepo suele estar por encima del paquete.
fn manager(scan: &mut Scan, folder: &Path, package: &Value) -> &'static str {
    let names = LOCKFILES.map(|(file, _)| file);
    if let Some(lockfile) = scan.find_up(folder, &names) {
        return LOCKFILES
            .iter()
            .find(|(file, _)| lockfile.ends_with(file))
            .map_or("npm", |(_, manager)| manager);
    }
    let declared = package
        .get("packageManager")
        .and_then(Value::as_str)
        .and_then(|value| value.split('@').next());
    match declared {
        Some("pnpm") => "pnpm",
        Some("bun") => "bun",
        Some("yarn") => "yarn",
        _ => "npm",
    }
}

#[cfg(test)]
mod tests {
    use super::{super::provider::tests::Project, *};

    const PACKAGE: &str = r#"{"scripts":{"test":"t","dev":"d","con espacio":"x"}}"#;

    #[test]
    fn the_lockfile_decides_the_manager() {
        for (lockfile, expected) in [
            ("pnpm-lock.yaml", "pnpm dev"),
            ("bun.lock", "bun run dev"),
            ("bun.lockb", "bun run dev"),
            ("package-lock.json", "npm run dev"),
        ] {
            let project = Project::new(&[
                (".git/HEAD", ""),
                (lockfile, ""),
                ("apps/web/package.json", PACKAGE),
            ]);
            let scan = project.scan(&Node, "apps/web");
            assert!(
                scan.project.iter().any(|known| known == expected),
                "{lockfile}: {:?}",
                scan.project
            );
        }
    }

    #[test]
    fn keeps_script_order_and_quotes_names() {
        let project = Project::new(&[("package.json", PACKAGE)]);
        let scan = project.scan(&Node, "");
        assert_eq!(
            scan.project,
            [
                "npm run test",
                "npm run dev",
                "npm run 'con espacio'",
                "npm test"
            ]
        );
    }

    #[test]
    fn without_lockfile_uses_the_declared_manager() {
        let project = Project::new(&[(
            "package.json",
            r#"{"packageManager":"pnpm@9.1.0","scripts":{"dev":""}}"#,
        )]);
        assert_eq!(project.scan(&Node, "").project[0], "pnpm dev");
    }
}
