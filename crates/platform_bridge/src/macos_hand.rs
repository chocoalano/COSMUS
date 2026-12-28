//! Klik dan ketikan untuk satu aplikasi. Hanya berkas ini yang mengirim masukan ke aplikasi lain.
#![expect(unsafe_code, reason = "pemeriksaan masukan rahasia dan ketikan Unicode hanya tersedia lewat C")]

#[cfg(feature = "test-support")]
use std::sync::atomic::{AtomicU32, Ordering};
use std::{
    sync::{Mutex, PoisonError, mpsc},
    thread,
    time::{Duration, Instant},
};

use cosmus_approval::Stroke;
use dispatch2::DispatchQueue;
use objc2::MainThreadMarker;
use objc2_app_kit::NSWindow;
use objc2_core_foundation::{CFRetained, CGPoint};
use objc2_core_graphics::{
    CGDisplayBounds, CGEvent, CGEventField, CGEventFlags, CGEventSource, CGEventSourceStateID,
    CGEventTapLocation, CGEventType, CGMainDisplayID, CGMouseButton, CGPreflightPostEventAccess,
    CGScrollEventUnit,
};
use objc2_foundation::NSPoint;

use crate::{
    BridgeError, Permission, macos_marker,
    macos_screen::Reach,
    takeover::{Count, Watch},
};

/// Waktu tunggu thread utama COSMUS.
const REPLY: Duration = Duration::from_secs(2);
const BETWEEN: Duration = Duration::from_millis(30);
/// macOS memotong ketikan yang lebih panjang dari 20 satuan per kejadian.
const UNITS: usize = 16;
/// Kode tombol di papan ketik utama, sama di semua tata letak.
const ENTER: u16 = 36;
const TAB: u16 = 48;
const ESCAPE: u16 = 53;
/// Geseran terjauh sekali kirim, dalam titik. Penghentian diperiksa di antaranya.
const NOTCH: i32 = 80;
/// Lama ditahan sebelum digeser, dan geseran terjauh sekali kirim. Tarikan yang jauh memakai langkah yang lebih panjang.
const HOLD: Duration = Duration::from_millis(150);
const STRIDE: f64 = 24.;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    safe fn IsSecureEventInputEnabled() -> u8;
}

pub fn permission() -> Permission {
    if CGPreflightPostEventAccess() { Permission::Granted } else { Permission::Missing }
}

/// Sebuah kolom rahasia sedang aktif di aplikasi mana pun.
pub fn is_secret_input() -> bool {
    IsSecureEventInputEnabled() != 0
}

/// `kCGAnyInputEventType`, yang tidak ada di binding.
const ANY_INPUT: CGEventType = CGEventType(u32::MAX);
/// macOS mencatat masukan sedikit sesudah dikirim.
const OWN_ECHO: Duration = Duration::from_secs(1);
static LAST_SENT: Mutex<Option<Instant>> = Mutex::new(None);

pub fn user_idle() -> Option<Duration> {
    let seconds =
        CGEventSource::seconds_since_last_event_type(CGEventSourceStateID::HIDSystemState, ANY_INPUT);
    let idle = Duration::try_from_secs_f64(seconds).ok()?;
    let sent = *LAST_SENT.lock().unwrap_or_else(PoisonError::into_inner);
    is_from_person(idle, sent.map(|at| at.elapsed())).then_some(idle)
}

/// Masukan yang dikirim COSMUS tidak membuktikan bahwa ada orang di depan perangkat.
fn is_from_person(idle: Duration, since_sent: Option<Duration>) -> bool {
    since_sent.is_none_or(|since| idle + OWN_ECHO < since || since + OWN_ECHO < idle)
}

fn note_sent() -> Instant {
    let now = Instant::now();
    *LAST_SENT.lock().unwrap_or_else(PoisonError::into_inner) = Some(now);
    now
}

/// Untuk kejadian mouse, yang lewat jalur perangkat dan ikut dihitung OS.
fn note_counted(own: Count) {
    let now = note_sent();
    WATCH.lock().unwrap_or_else(PoisonError::into_inner).owe(own, now);
}

/// Hanya satu langkah yang memakai perangkatnya pada satu waktu.
static WATCH: Mutex<Watch> = Mutex::new(Watch::since(Count { presses: 0, keys: 0, turns: 0, moves: 0 }));
/// Lama tanpa masukan orangnya sebelum COSMUS memakai perangkatnya.
const QUIET: Duration = Duration::from_secs(1);
const GLANCE: Duration = Duration::from_millis(50);

/// Kejadian perangkat sejak OS menyala. Hanya jumlahnya, tanpa tombol atau posisinya.
fn count() -> Count {
    let of = |kinds: &[CGEventType]| {
        let state = CGEventSourceStateID::HIDSystemState;
        kinds
            .iter()
            .fold(0, |sum: u32, kind| sum.wrapping_add(CGEventSource::counter_for_event_type(state, *kind)))
    };
    let count = Count {
        presses: of(&[CGEventType::LeftMouseDown, CGEventType::RightMouseDown, CGEventType::OtherMouseDown]),
        keys: of(&[CGEventType::KeyDown]),
        turns: of(&[CGEventType::ScrollWheel]),
        moves: of(&[CGEventType::MouseMoved, CGEventType::LeftMouseDragged]),
    };
    #[cfg(feature = "test-support")]
    let count = Count { keys: count.keys.wrapping_add(PRETENDED.load(Ordering::Acquire)), ..count };
    count
}

/// Tombol yang seolah ditekan orangnya. Tidak ada yang dikirim ke mana pun.
#[cfg(feature = "test-support")]
static PRETENDED: AtomicU32 = AtomicU32::new(0);

/// Klik dan tombol yang sudah dihitung OS, termasuk dari COSMUS bila lewat jalur perangkat.
#[cfg(feature = "test-support")]
pub fn counted() -> (u32, u32) {
    let count = count();
    (count.presses, count.keys)
}

#[cfg(feature = "test-support")]
pub fn pretend_a_key() {
    PRETENDED.fetch_add(1, Ordering::AcqRel);
}

/// Orangnya memakai mouse, trackpad, atau papan ketik sejak [`wait_for_quiet`] terakhir.
pub fn is_touched() -> bool {
    WATCH.lock().unwrap_or_else(PoisonError::into_inner).is_touched(count(), Instant::now())
}

/// Menunggu sampai orangnya berhenti memakai perangkatnya, lalu mulai mengawasinya. `Ok(false)` bila sesudah `patience`
/// masih dipakai.
pub fn wait_for_quiet(
    patience: Duration,
    may_go_on: &dyn Fn() -> Result<(), BridgeError>,
) -> Result<bool, BridgeError> {
    let until = Instant::now() + patience;
    let mut quiet_since = user_idle().and_then(|idle| Instant::now().checked_sub(idle));
    begin();
    loop {
        if quiet_since.is_none_or(|since| since.elapsed() >= QUIET) {
            return Ok(true);
        }
        may_go_on()?;
        if Instant::now() >= until {
            return Ok(false);
        }
        thread::sleep(GLANCE);
        if is_touched() {
            quiet_since = Some(Instant::now());
            begin();
        }
    }
}

fn begin() {
    *WATCH.lock().unwrap_or_else(PoisonError::into_inner) = Watch::since(count());
}

pub struct Hand {
    pub pid: i32,
    pub reach: Reach,
}

/// Tidak ada jendela lain di atas titik itu. Panel COSMUS sendiri menyingkir lebih dulu.
pub fn must_be_on_top(window: u32, at: (f64, f64)) -> Result<(), BridgeError> {
    let look = |steps_aside: bool| {
        let top = on_main(move |mtm| {
            let point = from_below(at);
            let top = NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(point, 0, mtm);
            (top, steps_aside && macos_marker::step_aside(top, point, mtm))
        });
        top.ok_or(BridgeError::TargetUnavailable)
    };
    let (mut top, has_moved) = look(true)?;
    if has_moved {
        thread::sleep(GLANCE);
        (top, _) = look(false)?;
    }
    if top == isize::try_from(window).unwrap_or_default() { Ok(()) } else { Err(BridgeError::Covered) }
}

impl Hand {
    /// Klik kiri sekali. `Err` berarti belum ada yang dikirim.
    pub fn click(&self, window: u32, at: (f64, f64)) -> Result<(), BridgeError> {
        let point = CGPoint::new(at.0, at.1);
        let event = |kind| {
            let event = CGEvent::new_mouse_event(None, kind, point, CGMouseButton::Left)?;
            CGEvent::set_integer_value_field(Some(&event), CGEventField::MouseEventClickState, 1);
            // Tombol yang sedang ditahan pengguna tidak ikut.
            CGEvent::set_flags(Some(&event), CGEventFlags(0));
            Some(event)
        };
        let events = [event(CGEventType::LeftMouseDown), event(CGEventType::LeftMouseUp)];
        let [Some(down), Some(up)] = events else { return Err(BridgeError::TargetUnavailable) };
        must_be_on_top(window, at)?;
        match self.reach {
            Reach::Apps => {
                for (event, own) in [(down, Count::CLICK), (up, Count::MOVE)] {
                    note_counted(own);
                    CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event));
                    thread::sleep(BETWEEN);
                }
            }
            #[cfg(feature = "test-support")]
            Reach::OwnProcess => own::click(window, at),
        }
        Ok(())
    }

    /// Menekan di titik pertama, membawanya ke titik kedua, lalu melepasnya di sana. `Ok(false)` berarti berhenti di
    /// tengah, dan yang ditarik sudah dilepas lagi di tempat asalnya. `Err` berarti belum ada yang dikirim.
    pub fn drag(
        &self,
        window: u32,
        (from, to): ((f64, f64), (f64, f64)),
        may_go_on: &dyn Fn() -> bool,
    ) -> Result<bool, BridgeError> {
        let event = |kind| {
            let event =
                CGEvent::new_mouse_event(None, kind, CGPoint::new(from.0, from.1), CGMouseButton::Left)?;
            CGEvent::set_integer_value_field(Some(&event), CGEventField::MouseEventClickState, 1);
            // Tombol yang sedang ditahan pengguna tidak ikut.
            CGEvent::set_flags(Some(&event), CGEventFlags(0));
            Some(event)
        };
        // Ketiganya sudah ada sebelum tombolnya ditekan, supaya melepasnya tidak pernah gagal.
        let kinds = [CGEventType::LeftMouseDown, CGEventType::LeftMouseDragged, CGEventType::LeftMouseUp];
        let [Some(down), Some(carry), Some(up)] = kinds.map(event) else {
            return Err(BridgeError::TargetUnavailable);
        };
        for at in [to, from] {
            must_be_on_top(window, at)?;
        }
        let send = |grip, at: (f64, f64)| {
            let (event, own, pause) = match grip {
                Grip::Down => (&down, Count::CLICK, HOLD),
                Grip::Carry => (&carry, Count::MOVE, BETWEEN),
                Grip::Up => (&up, Count::MOVE, BETWEEN),
            };
            CGEvent::set_location(Some(event), CGPoint::new(at.0, at.1));
            note_counted(own);
            match self.reach {
                Reach::Apps => CGEvent::post(CGEventTapLocation::HIDEventTap, Some(event)),
                #[cfg(feature = "test-support")]
                Reach::OwnProcess => own::drag(window, at, grip),
            }
            thread::sleep(pause);
        };
        Ok(carry_over(from, to, send, may_go_on))
    }

    /// Menggulir yang ada di bawah titik itu. Jarak positif memperlihatkan yang di atasnya. `Err` berarti sisanya tidak
    /// dikirim.
    pub fn scroll(
        &self,
        window: u32,
        at: (f64, f64),
        distance: i32,
        may_go_on: &dyn Fn() -> Result<(), BridgeError>,
    ) -> Result<(), BridgeError> {
        let point = CGPoint::new(at.0, at.1);
        let mut left = distance;
        while left != 0 {
            let part = left.clamp(-NOTCH, NOTCH);
            let wheel = CGEvent::new_scroll_wheel_event2(None, CGScrollEventUnit::Pixel, 1, part, 0, 0);
            // Guliran sampai ke jendela di bawah penunjuk, jadi penunjuknya dibawa ke sana lebih dulu.
            let there = CGEvent::new_mouse_event(None, CGEventType::MouseMoved, point, CGMouseButton::Left);
            let (Some(there), Some(wheel)) = (there, wheel) else {
                return Err(BridgeError::TargetUnavailable);
            };
            CGEvent::set_location(Some(&wheel), point);
            may_go_on()?;
            must_be_on_top(window, at)?;
            for (event, own) in [(there, Count::MOVE), (wheel, Count::TURN)] {
                // Tombol yang sedang ditahan pengguna bisa mengubah guliran menjadi perbesaran.
                CGEvent::set_flags(Some(&event), CGEventFlags(0));
                note_counted(own);
                match self.reach {
                    Reach::Apps => CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event)),
                    #[cfg(feature = "test-support")]
                    Reach::OwnProcess => own::scroll(window, at, &event),
                }
                thread::sleep(BETWEEN);
            }
            left -= part;
        }
        Ok(())
    }

    /// Mengetik tepat `text`. `false` bila berhenti di tengah atau kolomnya ternyata rahasia.
    pub fn write(&self, text: &str, may_go_on: &dyn Fn() -> bool) -> bool {
        parts(text).iter().all(|part| may_go_on() && !is_secret_input() && self.key(part))
    }

    /// Menekan Enter sekali. `false` berarti tidak ada yang dikirim.
    pub fn enter(&self) -> bool {
        self.stroke(Stroke::Enter)
    }

    /// Menekan satu tombol sekali. `false` berarti tidak ada yang dikirim.
    pub fn stroke(&self, stroke: Stroke) -> bool {
        let (code, held) = match stroke {
            Stroke::Enter => (ENTER, CGEventFlags(0)),
            Stroke::Tab => (TAB, CGEventFlags(0)),
            Stroke::BackTab => (TAB, CGEventFlags::MaskShift),
            Stroke::Escape => (ESCAPE, CGEventFlags(0)),
        };
        self.press(held, |is_down| CGEvent::new_keyboard_event(None, code, is_down))
    }

    fn key(&self, part: &[u16]) -> bool {
        self.press(CGEventFlags(0), |is_down| {
            let event = CGEvent::new_keyboard_event(None, 0, is_down)?;
            // SAFETY: `part` hidup selama pemanggilan dan panjangnya miliknya sendiri.
            unsafe { CGEvent::keyboard_set_unicode_string(Some(&event), part.len() as _, part.as_ptr()) };
            Some(event)
        })
    }

    fn press(&self, held: CGEventFlags, event: impl Fn(bool) -> Option<CFRetained<CGEvent>>) -> bool {
        let [Some(down), Some(up)] = [event(true), event(false)] else { return false };
        for event in [down, up] {
            // Tombol yang sedang ditahan pengguna tidak ikut.
            CGEvent::set_flags(Some(&event), held);
            // Dikirim langsung ke prosesnya, jadi OS tidak menghitungnya. Yang terhitung selagi mengetik adalah orangnya.
            note_sent();
            match self.reach {
                Reach::Apps => CGEvent::post_to_pid(self.pid, Some(&event)),
                #[cfg(feature = "test-support")]
                Reach::OwnProcess => own::key(&event),
            }
            thread::sleep(BETWEEN);
        }
        true
    }
}

/// Bagian dari satu tarikan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Grip {
    Down,
    Carry,
    Up,
}

/// Apa pun yang terjadi, yang ditekan selalu dilepas tepat satu kali: di `to`, atau kembali di `from`.
fn carry_over(
    from: (f64, f64),
    to: (f64, f64),
    send: impl Fn(Grip, (f64, f64)),
    may_go_on: &dyn Fn() -> bool,
) -> bool {
    send(Grip::Down, from);
    let has_arrived = path(from, to).all(|at| {
        let may = may_go_on();
        if may {
            send(Grip::Carry, at);
        }
        may
    }) && may_go_on();
    if !has_arrived {
        send(Grip::Carry, from);
    }
    send(Grip::Up, if has_arrived { to } else { from });
    has_arrived
}

/// Titik yang dilewati, berakhir tepat di `to`. Aplikasi mengenali tarikan dari geserannya, jadi paling sedikit beberapa
/// titik.
fn path(from: (f64, f64), to: (f64, f64)) -> impl Iterator<Item = (f64, f64)> {
    let (width, height) = (to.0 - from.0, to.1 - from.1);
    let steps = (width.hypot(height) / STRIDE).ceil().clamp(4., 40.);
    let part = (1..).map(f64::from).take_while(move |step| *step <= steps).map(move |step| step / steps);
    part.map(move |part| (width.mul_add(part, from.0), height.mul_add(part, from.1)))
}

/// Potongan yang muat di satu kejadian, tanpa memotong satu huruf pun.
fn parts(text: &str) -> Vec<Vec<u16>> {
    let mut parts = vec![Vec::new()];
    for letter in text.chars() {
        let mut units = [0; 2];
        let units = letter.encode_utf16(&mut units);
        if parts.last().is_some_and(|part| part.len() + units.len() > UNITS) {
            parts.push(Vec::new());
        }
        parts.last_mut().expect("selalu ada satu").extend_from_slice(units);
    }
    parts
}

/// AppKit menghitung dari sudut kiri bawah layar utama.
pub(crate) fn from_below((x, y): (f64, f64)) -> NSPoint {
    NSPoint::new(x, CGDisplayBounds(CGMainDisplayID()).size.height - y)
}

pub(crate) fn on_main<T: Send + 'static>(
    ask: impl FnOnce(MainThreadMarker) -> T + Send + 'static,
) -> Option<T> {
    if let Some(mtm) = MainThreadMarker::new() {
        return Some(ask(mtm));
    }
    let (sender, answer) = mpsc::channel();
    DispatchQueue::main().exec_async(move || {
        // Penunggunya bisa sudah menyerah.
        let _ = MainThreadMarker::new().map(|mtm| sender.send(ask(mtm)));
    });
    answer.recv_timeout(REPLY).ok()
}

/// Kejadian yang hanya sampai ke jendela proses ini sendiri.
#[cfg(feature = "test-support")]
mod own {
    use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSEventType};
    use objc2_core_graphics::CGEvent;

    use super::{from_below, on_main};

    pub fn click(window: u32, at: (f64, f64)) {
        on_main(move |mtm| {
            let app = NSApplication::sharedApplication(mtm);
            let number = isize::try_from(window).ok()?;
            let at = app.windowWithWindowNumber(number)?.convertPointFromScreen(from_below(at));
            for kind in [NSEventType::LeftMouseDown, NSEventType::LeftMouseUp] {
                let flags = NSEventModifierFlags(0);
                let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                    kind, at, flags, 0., number, None, 0, 1, 1.,
                )?;
                app.postEvent_atStart(&event, false);
            }
            Some(())
        });
    }

    pub fn drag(window: u32, at: (f64, f64), grip: super::Grip) {
        let kind = match grip {
            super::Grip::Down => NSEventType::LeftMouseDown,
            super::Grip::Carry => NSEventType::LeftMouseDragged,
            super::Grip::Up => NSEventType::LeftMouseUp,
        };
        on_main(move |mtm| {
            let app = NSApplication::sharedApplication(mtm);
            let number = isize::try_from(window).ok()?;
            let at = app.windowWithWindowNumber(number)?.convertPointFromScreen(from_below(at));
            let flags = NSEventModifierFlags(0);
            let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                kind, at, flags, 0., number, None, 0, 1, 1.,
            )?;
            app.postEvent_atStart(&event, false);
            Some(())
        });
    }

    /// Guliran yang tidak datang dari WindowServer membuat macOS 26 menelan klik berikutnya di jendela itu, jadi isi
    /// yang bisa digulir digeser di sini sejauh yang diminta kejadiannya. Kontrol lain tetap menerima kejadiannya.
    pub fn scroll(window: u32, at: (f64, f64), event: &CGEvent) {
        let event = NSEvent::eventWithCGEvent(event).map(Sent);
        on_main(move |mtm| {
            let Sent(event) = { event }.filter(|Sent(event)| event.r#type() == NSEventType::ScrollWheel)?;
            let app = NSApplication::sharedApplication(mtm);
            let window = app.windowWithWindowNumber(isize::try_from(window).ok()?)?;
            let view = window.contentView()?;
            let at = window.convertPointFromScreen(from_below(at));
            let hit = view.hitTest(view.convertPoint_fromView(at, None))?;
            let Some(list) = hit.enclosingScrollView() else {
                hit.scrollWheel(&event);
                return Some(());
            };
            let clip = list.contentView();
            let mut seen = clip.bounds();
            let up = event.scrollingDeltaY();
            seen.origin.y += if clip.isFlipped() { -up } else { up };
            clip.scrollToPoint(clip.constrainBoundsRect(seen).origin);
            list.reflectScrolledClipView(&clip);
            Some(())
        });
    }

    pub fn key(event: &CGEvent) {
        let event = NSEvent::eventWithCGEvent(event).map(Sent);
        on_main(move |mtm| {
            let event = event;
            event.map(|Sent(event)| NSApplication::sharedApplication(mtm).postEvent_atStart(&event, false))
        });
    }

    struct Sent(objc2::rc::Retained<NSEvent>);

    // SAFETY: kejadiannya tidak diubah setelah dibuat, dan hanya diserahkan sekali ke thread utama.
    unsafe impl Send for Sent {}
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    #[test]
    fn input_sent_by_cosmus_is_not_a_person() {
        let seconds = Duration::from_secs;
        assert!(is_from_person(seconds(3), None));
        assert!(!is_from_person(seconds(3), Some(seconds(3))));
        assert!(!is_from_person(seconds(300), Some(seconds(300))), "sesudah COSMUS mengetik, orangnya pergi");
        assert!(is_from_person(seconds(1), Some(seconds(300))), "orangnya memakai perangkat sesudah itu");
    }

    /// T155: tombolnya selalu dilepas tepat satu kali, dan tarikan yang terputus berakhir di tempat asalnya.
    #[test]
    fn a_drag_always_lets_go() {
        let (from, to) = ((100., 100.), (400., 500.));
        let carried = |patience: usize| {
            let (sent, asked) = (RefCell::new(Vec::new()), Cell::new(0));
            let may_go_on = || {
                asked.set(asked.get() + 1);
                asked.get() <= patience
            };
            let has_arrived = carry_over(from, to, |grip, at| sent.borrow_mut().push((grip, at)), &may_go_on);
            (has_arrived, sent.into_inner(), asked.get())
        };
        let (has_arrived, whole, asked) = carried(usize::MAX);
        assert!(has_arrived);
        assert_eq!((whole[0], whole[whole.len() - 1]), ((Grip::Down, from), (Grip::Up, to)));
        assert_eq!(whole[whole.len() - 2], (Grip::Carry, to), "berhenti dulu di tujuannya");
        assert_eq!(asked, whole.len() - 1, "ditanya di tiap geseran, dan sekali lagi tepat sebelum dilepas");
        for patience in 0..asked {
            let (has_arrived, sent, _) = carried(patience);
            assert!(!has_arrived, "{patience}");
            assert_eq!(sent[sent.len() - 2..], [(Grip::Carry, from), (Grip::Up, from)], "{patience}");
            let of = |kind| sent.iter().filter(|(grip, _)| *grip == kind).count();
            assert_eq!((of(Grip::Down), of(Grip::Up)), (1, 1), "{patience}");
            assert_eq!(sent.len(), patience + 3, "tidak ada geseran sesudah izinnya berakhir");
        }
        let near: Vec<_> = path((0., 0.), (3., 0.)).collect();
        assert_eq!((near.len(), near[3]), (4, (3., 0.)));
        assert_eq!(path((0., 0.), (5_000., 0.)).count(), 40);
    }

    #[test]
    fn long_text_is_split_between_letters() {
        let text = "Laporan Désember 🙂🙂🙂🙂🙂🙂🙂🙂🙂 selesai";
        let parts = parts(text);
        assert!(parts.len() > 1 && parts.iter().all(|part| !part.is_empty() && part.len() <= 20));
        let whole: String = parts.iter().map(|part| String::from_utf16(part).unwrap()).collect();
        assert_eq!(whole, text);
    }
}
