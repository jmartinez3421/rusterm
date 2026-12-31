//! Órdenes ejecutadas en cada directorio. Solo en memoria.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

const MAX_PER_DIRECTORY: usize = 200;

#[derive(Default)]
pub struct History {
    /// De más antigua a más reciente, sin repeticiones.
    commands: HashMap<PathBuf, Vec<String>>,
}

impl History {
    pub fn record(&mut self, directory: &Path, command: &str) {
        // Un espacio delante es la forma habitual de pedir que no se recuerde.
        if command.starts_with(' ') || command.trim().is_empty() {
            return;
        }
        let command = command.trim_end();
        let commands = self.commands.entry(directory.to_owned()).or_default();
        commands.retain(|known| known != command);
        if commands.len() == MAX_PER_DIRECTORY {
            commands.remove(0);
        }
        commands.push(command.to_owned());
    }

    pub fn forget(&mut self, directory: &Path, command: &str) {
        if let Some(commands) = self.commands.get_mut(directory) {
            commands.retain(|known| known != command.trim_end());
        }
    }

    /// Resto de la orden más reciente que empieza por `input`.
    pub fn complete(&self, directory: &Path, input: &str) -> Option<String> {
        self.commands
            .get(directory)?
            .iter()
            .rev()
            .find_map(|command| super::remainder(command, input))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_most_recent_match_in_the_directory_wins() {
        let mut history = History::default();
        let (a, b) = (Path::new("/a"), Path::new("/b"));
        for command in ["git push", "git pull", "git push", " secreto", "ls"] {
            history.record(a, command);
        }
        assert_eq!(history.complete(a, "git p").as_deref(), Some("ush"));
        assert_eq!(history.complete(a, "git push"), None);
        assert_eq!(history.complete(a, "sec"), None);
        assert_eq!(history.complete(b, "git p"), None);
        for index in 0..300 {
            history.record(a, &format!("n{index}"));
        }
        assert_eq!(history.commands[a].len(), MAX_PER_DIRECTORY);
    }
}
