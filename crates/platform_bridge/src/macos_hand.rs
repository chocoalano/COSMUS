//! Klik dan ketikan untuk satu aplikasi. Hanya berkas ini yang mengirim masukan ke aplikasi lain.
#![expect(unsafe_code, reason = "pemeriksaan masukan rahasia dan ketikan Unicode hanya tersedia lewat C")]

use std::{sync::mpsc, thread, time::Duration};

use dispatch2::DispatchQueue;
use objc2::MainThreadMarker;
use objc2_app_kit::NSWindow;
use objc2_core_foundation::{CFRetained, CGPoint};
use objc2_core_graphics::{
    CGDisplayBounds, CGEvent, CGEventField, CGEventFlags, CGEventTapLocation, CGEventType, CGMainDisplayID,
    CGMouseButton,
};
use objc2_foundation::NSPoint;

use crate::{BridgeError, macos_screen::Reach};

/// Waktu tunggu thread utama COSMUS.
const REPLY: Duration = Duration::from_secs(2);
const BETWEEN: Duration = Duration::from_millis(30);
/// macOS memotong ketikan yang lebih panjang dari 20 satuan per kejadian.
const UNITS: usize = 16;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    safe fn IsSecureEventInputEnabled() -> u8;
}

/// Sebuah kolom rahasia sedang aktif di aplikasi mana pun.
pub fn is_secret_input() -> bool {
    IsSecureEventInputEnabled() != 0
}

/// Tidak ada jendela lain di atas titik itu.
pub fn must_be_on_top(window: u32, at: (f64, f64)) -> Result<(), BridgeError> {
    let top = on_main(move |mtm| {
        let point = from_below(at);
        NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(point, 0, mtm)
    });
    if top.ok_or(BridgeError::TargetUnavailable)? == isize::try_from(window).unwrap_or_default() {
        Ok(())
    } else {
        Err(BridgeError::Covered)
    }
}

pub struct Hand {
    pub pid: i32,
    pub reach: Reach,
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
                for event in [down, up] {
                    CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event));
                    thread::sleep(BETWEEN);
                }
            }
            #[cfg(feature = "test-support")]
            Reach::OwnProcess => own::click(window, at),
        }
        Ok(())
    }

    /// Mengetik tepat `text`. `false` bila berhenti di tengah atau kolomnya ternyata rahasia.
    pub fn write(&self, text: &str, may_go_on: &dyn Fn() -> bool) -> bool {
        parts(text).iter().all(|part| may_go_on() && !is_secret_input() && self.key(part))
    }

    fn key(&self, part: &[u16]) -> bool {
        let event = |is_down| -> Option<CFRetained<CGEvent>> {
            let event = CGEvent::new_keyboard_event(None, 0, is_down)?;
            CGEvent::set_flags(Some(&event), CGEventFlags(0));
            // SAFETY: `part` hidup selama pemanggilan dan panjangnya miliknya sendiri.
            unsafe { CGEvent::keyboard_set_unicode_string(Some(&event), part.len() as _, part.as_ptr()) };
            Some(event)
        };
        let [Some(down), Some(up)] = [event(true), event(false)] else { return false };
        for event in [down, up] {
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
fn from_below((x, y): (f64, f64)) -> NSPoint {
    NSPoint::new(x, CGDisplayBounds(CGMainDisplayID()).size.height - y)
}

fn on_main<T: Send + 'static>(ask: impl FnOnce(MainThreadMarker) -> T + Send + 'static) -> Option<T> {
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
    use super::*;

    #[test]
    fn long_text_is_split_between_letters() {
        let text = "Laporan Désember 🙂🙂🙂🙂🙂🙂🙂🙂🙂 selesai";
        let parts = parts(text);
        assert!(parts.len() > 1 && parts.iter().all(|part| !part.is_empty() && part.len() <= 20));
        let whole: String = parts.iter().map(|part| String::from_utf16(part).unwrap()).collect();
        assert_eq!(whole, text);
    }
}
