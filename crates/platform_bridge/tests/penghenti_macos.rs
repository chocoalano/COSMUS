//! Penghenti di bar menu dan pintasan globalnya. Peristiwanya dikirim langsung ke proses ini, jadi tidak ada penekanan
//! tombol yang ditiru dan tidak ada izin yang dibutuhkan.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
#[expect(clippy::disallowed_types, reason = "proses kedua berperan sebagai aplikasi lain")]
fn main() {
    use std::{
        cell::Cell,
        io::{BufRead, BufReader, Read},
        process::{Command, Stdio},
        rc::Rc,
    };

    use cosmus_platform_bridge::StopSwitch;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};

    let mtm = MainThreadMarker::new().expect("tes ini berjalan di thread utama");
    NSApplication::sharedApplication(mtm).setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    if std::env::args().any(|argument| argument == "aplikasi-lain") {
        let held = StopSwitch::install(|| {}).unwrap();
        println!("{}", held.has_shortcut());
        std::io::stdin().read_to_end(&mut Vec::new()).unwrap();
        return;
    }
    let badge =
        || NSApplication::sharedApplication(mtm).dockTile().badgeLabel().map(|label| label.to_string());
    cosmus_platform_bridge::set_badge(3);
    assert_eq!(badge().as_deref(), Some("3"));
    std::thread::spawn(|| cosmus_platform_bridge::set_badge(9)).join().unwrap();
    assert_eq!(badge().as_deref(), Some("3"), "thread lain tidak menyentuh AppKit");
    cosmus_platform_bridge::set_badge(0);
    assert_eq!(badge(), None);

    let stops = Rc::new(Cell::new(0));
    let install = || {
        let stops = stops.clone();
        StopSwitch::install(move || stops.set(stops.get() + 1)).expect("terpasang di thread utama")
    };

    let switch = install();
    assert!(switch.has_shortcut());
    switch.press_menu();
    assert_eq!(stops.get(), 1, "menu");
    switch.press_shortcut(true);
    assert_eq!(stops.get(), 2, "pintasan");

    switch.press_shortcut(false);
    assert_eq!(stops.get(), 2, "pintasan lain");

    // Menu selalu bisa ditekan, juga saat labelnya mengatakan sudah berhenti.
    switch.show(true);
    assert_eq!(switch.label(), "Otomasi berhenti");
    switch.press_menu();
    assert_eq!(stops.get(), 3);
    switch.show(false);
    assert_eq!(switch.label(), "Otomasi aktif");

    // Bicara punya baris dan pintasannya sendiri, dan keduanya tidak pernah tertukar.
    assert!(!switch.has_talk_shortcut(), "belum ditawarkan");
    switch.press_talk_shortcut();
    let talks = Rc::new(Cell::new(0));
    let heard = talks.clone();
    let switch = switch.offering_talk(move || heard.set(heard.get() + 1));
    assert!(switch.has_shortcut() && switch.has_talk_shortcut());
    switch.press_talk_menu();
    switch.press_talk_shortcut();
    assert_eq!((talks.get(), stops.get()), (2, 3));
    switch.press_menu();
    switch.press_shortcut(true);
    switch.press_shortcut(false);
    assert_eq!((talks.get(), stops.get()), (2, 5));
    stops.set(3);

    // Pintasan yang sudah dipakai tidak pernah diakui sebagai milik sendiri.
    let second = install();
    assert!(!second.has_shortcut());
    second.press_menu();
    assert_eq!(stops.get(), 4);
    drop(second);
    switch.press_shortcut(true);
    assert_eq!(stops.get(), 5, "melepas yang kedua tidak mematikan yang pertama");

    drop(switch);
    let again = install();
    assert!(again.has_shortcut(), "dilepas bersama pemiliknya");
    again.press_shortcut(true);
    assert_eq!(stops.get(), 6, "yang lama tidak ikut dipanggil");

    drop(again);
    let mut other = Command::new(std::env::current_exe().unwrap())
        .arg("aplikasi-lain")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut answer = String::new();
    BufReader::new(other.stdout.take().unwrap()).read_line(&mut answer).unwrap();
    assert_eq!(answer.trim(), "true");
    assert!(!install().has_shortcut(), "aplikasi lain sudah memakainya");
    drop(other.stdin.take());
    assert!(other.wait().unwrap().success());
    assert!(install().has_shortcut(), "bebas lagi setelah aplikasi itu ditutup");

    let elsewhere = std::thread::spawn(|| StopSwitch::install(|| {}).is_none()).join().unwrap();
    assert!(elsewhere, "di luar thread utama tidak dipasang");
    println!("penghenti_macos: ok");
}
