use std::{
    cmp::Reverse,
    path::{Path, PathBuf},
    time::SystemTime,
};

use super::provider::{ContextProvider, Scan, is_printable, quote};

pub struct Git;

const MAX_BRANCHES: usize = 200;

impl ContextProvider for Git {
    fn scan(&self, directory: &Path, scan: &mut Scan) {
        let Some((git, common)) = locate(scan, directory) else {
            return;
        };
        scan.standard(&[
            "git status",
            "git commit -m \"",
            "git pull",
            "git push",
            "git add .",
            "git diff",
            "git log --oneline",
            "git fetch",
            "git switch -c ",
            "git stash",
        ]);
        let head = scan.read(&git.join("HEAD")).unwrap_or_default();
        let current = head
            .trim()
            .strip_prefix("ref: refs/heads/")
            .unwrap_or_default();
        let branches = branches(scan, &common);
        for command in ["switch", "checkout", "merge", "rebase"] {
            for branch in &branches {
                if branch != current {
                    scan.project
                        .push(format!("git {command} {}", quote(branch)));
                }
            }
        }
    }
}

/// Carpeta de git de este árbol de trabajo y la común a todos ellos, que es la de las ramas.
fn locate(scan: &mut Scan, directory: &Path) -> Option<(PathBuf, PathBuf)> {
    let dot_git = scan.find_up(directory, &[".git"])?;
    if dot_git.is_dir() {
        return Some((dot_git.clone(), dot_git));
    }
    // En un worktree o submódulo `.git` es un archivo que apunta a la carpeta.
    let text = scan.read(&dot_git)?;
    let git = dot_git
        .parent()?
        .join(text.trim().strip_prefix("gitdir: ")?);
    let common = match scan.read(&git.join("commondir")) {
        Some(path) => git.join(path.trim()),
        None => git.clone(),
    };
    Some((git, common))
}

/// Ramas locales y remotas, primero las usadas más recientemente.
fn branches(scan: &mut Scan, common: &Path) -> Vec<String> {
    let mut found: Vec<(Option<SystemTime>, String)> = Vec::new();
    let mut add = |time: Option<SystemTime>, name: String| {
        if is_printable(&name)
            && !name.starts_with('-')
            && !found.iter().any(|(_, known)| *known == name)
        {
            found.push((time, name));
        }
    };
    let heads = common.join("refs/heads");
    for path in files(scan, &heads, 0) {
        if let Some(name) = relative(&path, &heads) {
            // El registro cambia con cada commit o cambio de rama, y sobrevive a `git gc`.
            let time = super::modified(&common.join("logs/refs/heads").join(&name));
            add(time.or_else(|| super::modified(&path)), name);
        }
    }
    let packed = scan.read(&common.join("packed-refs")).unwrap_or_default();
    let packed = || packed.lines().filter_map(|line| line.split_once(' '));
    for name in packed().filter_map(|(_, name)| name.strip_prefix("refs/heads/")) {
        let time = super::modified(&common.join("logs/refs/heads").join(name));
        add(time, name.to_owned());
    }
    let remotes = common.join("refs/remotes/origin");
    let loose = files(scan, &remotes, 0);
    let loose = loose.iter().filter_map(|path| relative(path, &remotes));
    let packed = packed()
        .filter_map(|(_, name)| Some(name.strip_prefix("refs/remotes/origin/")?.to_owned()));
    for name in loose.chain(packed).filter(|name| name != "HEAD") {
        add(None, name);
    }
    found.sort_by_key(|(time, _)| Reverse(*time));
    found.truncate(MAX_BRANCHES);
    found.into_iter().map(|(_, name)| name).collect()
}

fn relative(path: &Path, root: &Path) -> Option<String> {
    Some(path.strip_prefix(root).ok()?.to_str()?.to_owned())
}

/// Archivos de una carpeta y sus subcarpetas: `feat/a` es `feat` y dentro `a`.
fn files(scan: &mut Scan, folder: &Path, depth: usize) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for path in scan.list(folder) {
        if !path.is_dir() {
            found.push(path);
        } else if depth < 5 {
            found.extend(files(scan, &path, depth + 1));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::{super::provider::tests::Project, *};

    fn git(folder: &Path, arguments: &[&str]) {
        let output = Command::new("git")
            .current_dir(folder)
            .args(["-c", "user.name=a", "-c", "user.email=a@example.com"])
            .args(["-c", "commit.gpgsign=false"])
            .args(arguments)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn switches(scan: &Scan) -> Vec<&str> {
        let prefix = "git switch ";
        scan.project
            .iter()
            .filter_map(|known| known.strip_prefix(prefix))
            .collect()
    }

    #[test]
    fn lists_branches_of_a_real_repository() {
        let project = Project::new(&[("repo/sub/x", "")]);
        let repo = project.path().join("repo");
        git(&repo, &["init", "-q", "-b", "main"]);
        git(&repo, &["commit", "-q", "--allow-empty", "-m", "a"]);
        git(&repo, &["branch", "feat/uno"]);
        git(&repo, &["branch", "a&b"]);
        assert_eq!(switches(&project.scan(&Git, "repo/sub")).len(), 2);

        // Empaquetadas dejan de ser archivos sueltos.
        git(&repo, &["pack-refs", "--all"]);
        let scan = project.scan(&Git, "repo/sub");
        let mut names = switches(&scan);
        names.sort();
        assert_eq!(names, ["'a&b'", "feat/uno"]);

        git(&repo, &["worktree", "add", "-q", "../otro", "feat/uno"]);
        let scan = project.scan(&Git, "otro");
        let mut names = switches(&scan);
        names.sort();
        assert_eq!(names, ["'a&b'", "main"]);
    }

    #[test]
    fn outside_a_repository_there_is_nothing() {
        assert!(Project::new(&[]).scan(&Git, "").standard.is_empty());
    }
}
