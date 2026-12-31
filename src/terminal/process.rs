//! Lanzamiento de procesos y directorio del que está en primer plano.

use std::{
    fs::File,
    os::fd::AsRawFd,
    path::PathBuf,
    sync::{Mutex, PoisonError},
};

/// Ejecuta `spawn` sin que ningún otro hilo lance un proceso a la vez.
///
/// macOS no puede crear una tubería ya marcada para no heredarse. Si otro hilo lanza un proceso
/// justo entonces, ese proceso se queda con ella y `Command::spawn`, que espera a que se cierre,
/// no vuelve hasta que el otro termina: una terminal no arrancaría hasta cerrar otra.
pub fn spawn_alone<T>(spawn: impl FnOnce() -> T) -> T {
    static SPAWNING: Mutex<()> = Mutex::new(());
    let _guard = SPAWNING.lock().unwrap_or_else(PoisonError::into_inner);
    spawn()
}

/// Programas que esperan órdenes: tenerlos en primer plano no es tener algo en marcha.
const SHELLS: [&str; 11] = [
    "zsh", "bash", "sh", "fish", "dash", "ksh", "tcsh", "csh", "nu", "login", "xonsh",
];

/// Líder del grupo en primer plano del PTY.
fn foreground(pty: &File) -> Option<libc::pid_t> {
    // SAFETY: `pty` mantiene abierto el descriptor durante la llamada.
    let pid = unsafe { libc::tcgetpgrp(pty.as_raw_fd()) };
    (pid > 0).then_some(pid)
}

/// Directorio del programa en primer plano. Son dos llamadas al sistema sin disco. `None` si el
/// proceso no es del usuario (`login`, `sudo`) o ha terminado.
pub fn foreground_cwd(pty: &File) -> Option<PathBuf> {
    cwd(foreground(pty)?)
}

/// Nombre del programa en primer plano, si no es un shell.
pub fn foreground_program(pty: &File) -> Option<String> {
    name(foreground(pty)?).filter(|name| !SHELLS.contains(&name.as_str()))
}

#[cfg(target_os = "macos")]
fn name(pid: libc::pid_t) -> Option<String> {
    let mut buffer = [0u8; 64];
    // SAFETY: el búfer mide lo que se indica y vive hasta el final de la llamada.
    let length = unsafe { libc::proc_name(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
    let name = buffer.get(..usize::try_from(length).ok()?)?;
    (!name.is_empty()).then(|| String::from_utf8_lossy(name).into_owned())
}

#[cfg(not(target_os = "macos"))]
fn name(pid: libc::pid_t) -> Option<String> {
    let name = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    Some(name.trim_end().to_owned())
}

#[cfg(target_os = "macos")]
fn cwd(pid: libc::pid_t) -> Option<PathBuf> {
    use std::{ffi::OsStr, mem, os::unix::ffi::OsStrExt};

    let size = mem::size_of::<libc::proc_vnodepathinfo>();
    // SAFETY: es una estructura C sin punteros ni invariantes; todo a cero es un valor válido.
    let mut info: libc::proc_vnodepathinfo = unsafe { mem::zeroed() };
    // SAFETY: el búfer mide exactamente `size` bytes y vive hasta el final de la llamada.
    let written = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            (&raw mut info).cast(),
            size as libc::c_int,
        )
    };
    if written != size as libc::c_int {
        return None;
    }
    let path: Vec<u8> = info
        .pvi_cdir
        .vip_path
        .as_flattened()
        .iter()
        .map(|byte| *byte as u8)
        .take_while(|byte| *byte != 0)
        .collect();
    (!path.is_empty()).then(|| PathBuf::from(OsStr::from_bytes(&path)))
}

#[cfg(not(target_os = "macos"))]
fn cwd(pid: libc::pid_t) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
}
