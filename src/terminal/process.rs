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

/// Consulta el grupo en primer plano del PTY y el directorio de su líder. Son dos llamadas
/// al sistema sin disco. `None` si el proceso no es del usuario (`login`, `sudo`) o ha terminado.
pub fn foreground_cwd(pty: &File) -> Option<PathBuf> {
    // SAFETY: `pty` mantiene abierto el descriptor durante la llamada.
    let pid = unsafe { libc::tcgetpgrp(pty.as_raw_fd()) };
    if pid <= 0 {
        return None;
    }
    cwd(pid)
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
