use std::{
    io::{self, Read, Write},
    path::Path,
    process::Command,
};

use cosmus_local_runtime::guard::Ending;
use socket2::{Domain, SockAddr, Socket, Type};

use crate::{MIB, stage};

pub fn own_tests() -> Vec<(&'static str, fn())> {
    vec![("a_runtime_that_leaves_a_file_is_stopped", a_runtime_that_leaves_a_file_is_stopped)]
}

fn socket() -> io::Result<Socket> {
    Socket::new(Domain::UNIX, Type::STREAM, None)
}

pub fn listen(path: &Path) -> impl Fn() -> Box<dyn Write> {
    let listener = socket().unwrap();
    listener.bind(&SockAddr::unix(path).unwrap()).unwrap();
    listener.listen(4).unwrap();
    move || Box::new(listener.accept().unwrap().0)
}

pub fn reach(path: &Path) -> io::Result<impl Read> {
    let socket = socket()?;
    socket.connect(&SockAddr::unix(path)?)?;
    Ok(socket)
}

/// Batasnya dipasang job object, dan runtime tidak bisa bertanya kepadanya.
pub fn limits() -> String {
    "job object".into()
}

#[expect(clippy::disallowed_types, reason = "melihat proses seperti yang bisa dilakukan proses lain")]
fn processes(filter: &str, property: &str) -> String {
    let script = format!(
        "[Console]::OutputEncoding = [Text.Encoding]::UTF8; \
         Get-CimInstance Win32_Process {filter} | ForEach-Object {{ $_.{property} }}"
    );
    let output =
        Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command", &script]).output();
    String::from_utf8_lossy(&output.unwrap().stdout).into_owned()
}

fn of(pid: u32) -> String {
    format!("-Filter 'ProcessId = {pid}'")
}

pub fn command_lines(pid: Option<u32>) -> String {
    // Tiap argumennya bertanda kutip, tidak seperti di macOS.
    processes(&pid.map(of).unwrap_or_default(), "CommandLine").replace('"', "")
}

pub fn is_alive(pid: u32) -> bool {
    !processes(&of(pid), "ProcessId").trim().is_empty()
}

pub fn guard_of(runtime: u32) -> u32 {
    processes(&of(runtime), "ParentProcessId").trim().parse().unwrap()
}

#[expect(clippy::disallowed_types, reason = "mematikan penjaga dari luar, seperti Task Manager")]
pub fn kill(pid: u32) {
    let done = Command::new("taskkill.exe").args(["/F", "/PID", &pid.to_string()]).output().unwrap();
    assert!(done.status.success(), "{done:?}");
}

/// Selama soketnya belum ada, runtime bisa membuat berkas di foldernya. Yang memakainya untuk hal lain dihentikan.
fn a_runtime_that_leaves_a_file_is_stopped() {
    let (_dir, stage) = stage();
    let mut running = stage.start("menitip", 256 * MIB, 60);
    assert_eq!(running.ending(), Ending::NotStarted);
    assert!(!running.socket.parent().unwrap().exists());
}
