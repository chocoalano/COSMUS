use std::{
    io::{self, Read},
    os::unix::net::{UnixListener, UnixStream},
    path::Path,
    process::Command,
};

use cosmus_local_runtime::guard::Ending;
use rustix::process::{Pid, Resource, Signal, getrlimit, kill_process};

use crate::{MIB, assert_gone, stage};

pub fn own_tests() -> Vec<(&'static str, fn())> {
    vec![
        ("the_limits_reach_the_runtime", the_limits_reach_the_runtime),
        ("a_guard_asked_to_stop_ends_the_runtime", a_guard_asked_to_stop_ends_the_runtime),
    ]
}

pub fn listen(path: &Path) -> impl Fn() -> UnixStream {
    let listener = UnixListener::bind(path).unwrap();
    move || listener.accept().unwrap().0
}

pub fn reach(path: &Path) -> io::Result<impl Read> {
    UnixStream::connect(path)
}

/// Batas yang terlihat dari dalam runtime.
pub fn limits() -> String {
    let limit = |resource| getrlimit(resource).maximum.map_or("bebas".into(), |most| most.to_string());
    [Resource::Cpu, Resource::Fsize, Resource::Core, Resource::Nofile].map(limit).join(" ")
}

#[expect(clippy::disallowed_types, reason = "membaca daftar proses seperti yang bisa dilakukan proses lain")]
fn ps(arguments: &[&str]) -> String {
    let output = Command::new("/bin/ps").args(arguments).output().unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

pub fn is_alive(pid: u32) -> bool {
    !ps(&["-o", "pid=", "-p", &pid.to_string()]).trim().is_empty()
}

/// Baris perintah beserta environment-nya, dari semua proses atau hanya baris perintah satu proses.
pub fn command_lines(pid: Option<u32>) -> String {
    match pid {
        Some(pid) => ps(&["-ww", "-o", "command=", "-p", &pid.to_string()]),
        None => ps(&["-axwwE", "-o", "command"]),
    }
}

/// `sandbox-exec` berganti menjadi runtime, jadi induk runtime adalah penjaganya.
pub fn guard_of(runtime: u32) -> u32 {
    ps(&["-o", "ppid=", "-p", &runtime.to_string()]).trim().parse().unwrap()
}

fn send(pid: u32, signal: Signal) {
    kill_process(Pid::from_raw(pid.try_into().unwrap()).unwrap(), signal).unwrap();
}

pub fn kill(pid: u32) {
    send(pid, Signal::KILL);
}

fn the_limits_reach_the_runtime() {
    let (_dir, stage) = stage();
    let running = stage.start("hidup", 256 * MIB, 77);
    assert_eq!(running.report().limits, "77 0 0 64");
}

/// `killall cosmus` dan keluar dari OS mengirim sinyal ini ke COSMUS dan penjaganya sekaligus.
fn a_guard_asked_to_stop_ends_the_runtime() {
    let (_dir, stage) = stage();
    for signal in [Signal::TERM, Signal::INT, Signal::HUP] {
        let mut running = stage.start("hidup", 256 * MIB, 60);
        let pid = running.report().pid;
        send(guard_of(pid), signal);
        assert_gone(pid);
        assert_eq!(running.ending(), Ending::Stopped);
        assert!(!running.socket.parent().unwrap().exists());
    }
}
