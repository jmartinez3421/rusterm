use std::path::Path;

use super::provider::{ContextProvider, Scan, quote};

pub struct Docker;

const COMPOSE_FILES: [&str; 4] = [
    "compose.yaml",
    "compose.yml",
    "docker-compose.yml",
    "docker-compose.yaml",
];

impl ContextProvider for Docker {
    fn scan(&self, directory: &Path, scan: &mut Scan) {
        if let Some(compose) = scan.find_up(directory, &COMPOSE_FILES) {
            let text = scan.read(&compose).unwrap_or_default();
            let services = services(&text);
            for command in ["up -d", "logs -f", "restart", "build", "exec", "stop"] {
                for service in &services {
                    scan.project
                        .push(format!("docker compose {command} {}", quote(service)));
                }
            }
            scan.standard(&[
                "docker compose up -d",
                "docker compose down",
                "docker compose logs -f",
                "docker compose ps",
                "docker compose build",
            ]);
        }
        if scan.exists(&directory.join("Dockerfile")) {
            let name = directory
                .file_name()
                .map(|name| name.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            // Docker solo admite minúsculas, cifras y separadores en el nombre.
            let valid = |char: char| char.is_ascii_alphanumeric() || "._-".contains(char);
            if !name.is_empty() && name.chars().all(valid) {
                scan.project.push(format!("docker build -t {name} ."));
            }
            scan.standard(&["docker build ."]);
        }
    }
}

/// Claves directas de `services:`. Basta la sangría: no hace falta un analizador de YAML.
fn services(text: &str) -> Vec<String> {
    let mut lines = text.lines().filter(|line| {
        let line = line.trim();
        !line.is_empty() && !line.starts_with('#')
    });
    let header = |line: &str| line.split('#').next().unwrap_or("").trim_end() == "services:";
    if !lines.by_ref().any(header) {
        return Vec::new();
    }
    let indent = |line: &str| line.len() - line.trim_start().len();
    let mut level = None;
    let mut services = Vec::new();
    for line in lines {
        if indent(line) == 0 {
            break;
        }
        if indent(line) != *level.get_or_insert(indent(line)) {
            continue;
        }
        if let Some((name, _)) = line.trim().split_once(':') {
            let name = name.trim_matches(['"', '\'']);
            if !name.is_empty() && !name.starts_with("<<") {
                services.push(name.to_owned());
            }
        }
    }
    services
}

#[cfg(test)]
mod tests {
    use super::{super::provider::tests::Project, *};

    #[test]
    fn reads_services_by_indentation() {
        let text = "# x\nversion: '3'\nservices:  # todos\n\n    api:\n      image: a\n      ports:\n        - 80:80\n    # nota\n    \"db\":\n      image: b\nvolumes:\n    datos:\n";
        assert_eq!(services(text), ["api", "db"]);
        assert!(services("volumes:\n  a:\n").is_empty());
    }

    #[test]
    fn suggests_compose_and_build() {
        let project = Project::new(&[
            ("compose.yaml", "services:\n  web:\n    image: x\n"),
            ("Dockerfile", ""),
        ]);
        let scan = project.scan(&Docker, "");
        for command in ["docker compose up -d web", "docker compose logs -f web"] {
            assert!(scan.project.iter().any(|known| known == command));
        }
        assert!(
            scan.project
                .iter()
                .any(|known| known.starts_with("docker build -t rust-term-project"))
        );
    }
}
