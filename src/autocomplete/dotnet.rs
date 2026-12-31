use std::path::{Path, PathBuf};

use super::provider::{ContextProvider, Scan, is_printable, quote};

pub struct DotNet;

const MAX_DEPTH: usize = 3;
const MAX_FOLDERS: usize = 300;

impl ContextProvider for DotNet {
    fn scan(&self, directory: &Path, scan: &mut Scan) {
        let has_project = scan.list(directory).iter().any(|path| {
            matches!(
                path.extension().and_then(|extension| extension.to_str()),
                Some("sln" | "slnx" | "csproj")
            )
        });
        if !has_project {
            return;
        }
        scan.standard(&[
            "dotnet build",
            "dotnet run",
            "dotnet test",
            "dotnet watch",
            "dotnet restore",
        ]);
        let mut projects = Vec::new();
        let mut folders = 0;
        find_projects(scan, directory, 0, &mut folders, &mut projects);
        for command in ["run", "test", "watch", "build"] {
            for project in &projects {
                let Some(path) = project
                    .strip_prefix(directory)
                    .ok()
                    .and_then(Path::to_str)
                    .filter(|path| is_printable(path))
                else {
                    continue;
                };
                // `dotnet build` y `dotnet test` reciben el proyecto sin opción.
                let option = if matches!(command, "run" | "watch") {
                    "--project "
                } else {
                    ""
                };
                scan.project
                    .push(format!("dotnet {command} {option}{}", quote(path)));
            }
        }
    }
}

fn find_projects(
    scan: &mut Scan,
    folder: &Path,
    depth: usize,
    folders: &mut usize,
    projects: &mut Vec<PathBuf>,
) {
    *folders += 1;
    let mut children = Vec::new();
    for path in scan.list(folder) {
        let name = path.file_name().and_then(|name| name.to_str());
        if path
            .extension()
            .is_some_and(|extension| extension == "csproj")
        {
            projects.push(path);
        } else if depth < MAX_DEPTH
            && let Some(name) = name
            && !name.starts_with('.')
            && !matches!(name, "bin" | "obj" | "node_modules" | "packages")
            && path.is_dir()
        {
            children.push(path);
        }
    }
    for child in children {
        if *folders >= MAX_FOLDERS {
            return;
        }
        find_projects(scan, &child, depth + 1, folders, projects);
    }
}

#[cfg(test)]
mod tests {
    use super::{super::provider::tests::Project, *};

    #[test]
    fn finds_projects_below_the_solution() {
        let project = Project::new(&[
            ("App.slnx", ""),
            ("src/Api/Api.csproj", ""),
            ("src/Api/obj/Falso.csproj", ""),
            ("tests/Con espacio/T.csproj", ""),
        ]);
        let scan = project.scan(&DotNet, "");
        assert!(scan.standard.iter().any(|known| known == "dotnet watch"));
        assert_eq!(
            scan.project[..2],
            [
                "dotnet run --project src/Api/Api.csproj",
                "dotnet run --project 'tests/Con espacio/T.csproj'"
            ]
        );
        assert!(
            scan.project
                .iter()
                .any(|known| known == "dotnet test src/Api/Api.csproj")
        );
        assert!(!scan.project.iter().any(|known| known.contains("Falso")));
        assert!(project.scan(&DotNet, "src").standard.is_empty());
    }
}
