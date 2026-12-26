//! Penghenti otomasi yang terjangkau dari aplikasi mana pun: menu di bar menu dan satu pintasan global. macOS hanya
//! memberi tahu saat kombinasi itu ditekan, sehingga COSMUS tidak pernah melihat tombol lain dan tidak perlu izin.
#![expect(unsafe_code, reason = "pintasan global hanya tersedia lewat C, dan menu memanggil lewat selector")]

use std::{
    ffi::c_void,
    ptr::{self, NonNull},
    rc::Rc,
};

use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, sel};
use objc2_app_kit::{NSEventModifierFlags, NSMenu, NSMenuItem, NSStatusBar, NSStatusItem};
use objc2_foundation::{NSObject, NSObjectProtocol, NSString, ns_string};

type OnStop = Rc<dyn Fn()>;
type Status = i32;
type Handler =
    unsafe extern "C-unwind" fn(call: *mut c_void, event: *mut c_void, data: *mut c_void) -> Status;

const DONE: Status = 0;
const NOT_HANDLED: Status = -9874;
const KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
const HOT_KEY_PRESSED: u32 = 5;
const DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
const HOT_KEY_ID: u32 = u32::from_be_bytes(*b"hkid");
/// Gagal didaftarkan bila aplikasi lain sudah memakainya, daripada diam-diam tidak pernah sampai.
const EXCLUSIVE: u32 = 1;
const PERIOD: u32 = 0x2f;
const CONTROL_OPTION_COMMAND: u32 = 0x1000 | 0x0800 | 0x0100;
const OURS: KeyId = KeyId { signature: u32::from_be_bytes(*b"CSMS"), id: 1 };
/// `NSVariableStatusItemLength`.
const FITS_TITLE: f64 = -1.;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct KeyId {
    signature: u32,
    id: u32,
}

#[repr(C)]
struct EventType {
    class: u32,
    kind: u32,
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C-unwind" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn InstallEventHandler(
        target: *mut c_void,
        handler: Handler,
        count: usize,
        types: *const EventType,
        data: *mut c_void,
        out: *mut *mut c_void,
    ) -> Status;
    fn RemoveEventHandler(handler: *mut c_void) -> Status;
    fn RegisterEventHotKey(
        code: u32,
        modifiers: u32,
        id: KeyId,
        target: *mut c_void,
        options: u32,
        out: *mut *mut c_void,
    ) -> Status;
    fn UnregisterEventHotKey(key: *mut c_void) -> Status;
    fn GetEventParameter(
        event: *mut c_void,
        name: u32,
        wanted: u32,
        actual: *mut u32,
        size: usize,
        actual_size: *mut usize,
        out: *mut c_void,
    ) -> Status;
}

define_class!(
    // SAFETY: NSObject tidak punya syarat turunan, dan kelas ini tidak menimpa `dealloc`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = OnStop]
    struct Presser;

    // SAFETY: NSObjectProtocol tidak punya syarat tambahan.
    unsafe impl NSObjectProtocol for Presser {}

    impl Presser {
        #[unsafe(method(stop:))]
        fn stop(&self, _: &NSMenuItem) {
            (self.ivars())();
        }
    }
);

/// Hanya bisa menghentikan. Melepasnya membutuhkan orangnya di jendela COSMUS.
pub struct StopSwitch {
    item: Retained<NSStatusItem>,
    state: Retained<NSMenuItem>,
    shortcut: Option<Shortcut>,
    /// Menu hanya memegang penerimanya secara lemah.
    _presser: Retained<Presser>,
    #[cfg(feature = "test-support")]
    menu: Retained<NSMenu>,
}

impl StopSwitch {
    /// `on_stop` dipanggil di thread utama. `None` bila dipasang dari thread lain.
    pub fn install(on_stop: impl Fn() + 'static) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let on_stop: OnStop = Rc::new(on_stop);
        let shortcut = Shortcut::register(on_stop.clone());

        let presser = Presser::alloc(mtm).set_ivars(on_stop);
        // SAFETY: `init` milik NSObject dan ivar-nya sudah diisi.
        let presser: Retained<Presser> = unsafe { msg_send![super(presser), init] };
        let state = NSMenuItem::new(mtm);
        state.setEnabled(false);
        let stop = NSMenuItem::new(mtm);
        stop.setTitle(ns_string!("Hentikan otomasi"));
        // SAFETY: `presser` punya selector ini dan hidup selama menunya.
        unsafe {
            stop.setTarget(Some(&presser));
            stop.setAction(Some(sel!(stop:)));
        }
        if shortcut.is_some() {
            stop.setKeyEquivalent(ns_string!("."));
            stop.setKeyEquivalentModifierMask(
                NSEventModifierFlags::Control | NSEventModifierFlags::Option | NSEventModifierFlags::Command,
            );
        }
        let menu = NSMenu::new(mtm);
        // Selalu bisa ditekan, juga bila keadaan yang ditampilkan ternyata sudah lama.
        menu.setAutoenablesItems(false);
        menu.addItem(&state);
        menu.addItem(&stop);

        let item = NSStatusBar::systemStatusBar().statusItemWithLength(FITS_TITLE);
        if let Some(button) = item.button(mtm) {
            button.setTitle(ns_string!("COSMUS"));
        }
        item.setMenu(Some(&menu));
        let switch = Self {
            item,
            state,
            shortcut,
            _presser: presser,
            #[cfg(feature = "test-support")]
            menu,
        };
        switch.show(true);
        Some(switch)
    }

    pub fn show(&self, is_stopped: bool) {
        let label = if is_stopped { "Otomasi berhenti" } else { "Otomasi aktif" };
        self.state.setTitle(&NSString::from_str(label));
    }

    /// `false` bila aplikasi lain sudah memakai kombinasinya.
    pub fn has_shortcut(&self) -> bool {
        self.shortcut.is_some()
    }
}

impl Drop for StopSwitch {
    fn drop(&mut self) {
        NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
    }
}

struct Shortcut {
    key: NonNull<c_void>,
    handler: NonNull<c_void>,
    /// Alamatnya dipegang `handler`.
    _on_stop: Box<OnStop>,
}

impl Shortcut {
    fn register(on_stop: OnStop) -> Option<Self> {
        let on_stop = Box::new(on_stop);
        let (mut key, mut handler) = (ptr::null_mut(), ptr::null_mut());
        let pressed = EventType { class: KEYBOARD, kind: HOT_KEY_PRESSED };
        // SAFETY: dipanggil di thread utama. Semua penunjuk hidup selama pemanggilan, dan isi `on_stop` tidak berpindah
        // sampai `handler` dilepas di `drop`.
        unsafe {
            let target = GetApplicationEventTarget();
            let result =
                RegisterEventHotKey(PERIOD, CONTROL_OPTION_COMMAND, OURS, target, EXCLUSIVE, &mut key);
            let key = NonNull::new(key).filter(|_| result == DONE)?;
            let data = ptr::from_ref::<OnStop>(&on_stop).cast_mut().cast();
            let result = InstallEventHandler(target, on_hot_key, 1, &pressed, data, &mut handler);
            let Some(handler) = NonNull::new(handler).filter(|_| result == DONE) else {
                UnregisterEventHotKey(key.as_ptr());
                return None;
            };
            Some(Self { key, handler, _on_stop: on_stop })
        }
    }
}

impl Drop for Shortcut {
    fn drop(&mut self) {
        // SAFETY: keduanya berasal dari `register`, dan dilepas tepat sekali sebelum `_on_stop`.
        unsafe {
            RemoveEventHandler(self.handler.as_ptr());
            UnregisterEventHotKey(self.key.as_ptr());
        }
    }
}

/// Dipanggil macOS di thread utama.
unsafe extern "C-unwind" fn on_hot_key(_: *mut c_void, event: *mut c_void, data: *mut c_void) -> Status {
    let mut id = KeyId { signature: 0, id: 0 };
    // SAFETY: `event` sah selama pemanggilan ini, dan paling banyak satu `KeyId` yang ditulis.
    let result = unsafe {
        let (size, id) = (size_of::<KeyId>(), ptr::from_mut(&mut id).cast());
        GetEventParameter(event, DIRECT_OBJECT, HOT_KEY_ID, ptr::null_mut(), size, ptr::null_mut(), id)
    };
    if result != DONE || id != OURS {
        return NOT_HANDLED;
    }
    // SAFETY: `data` menunjuk `_on_stop` milik `Shortcut` yang memasang handler ini, dan baru dilepas sesudah handler-nya.
    let on_stop = unsafe { &*data.cast::<OnStop>() }.clone();
    on_stop();
    DONE
}

#[cfg(feature = "test-support")]
mod by_hand {
    use super::*;

    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C-unwind" {
        fn CreateEvent(
            allocator: *const c_void,
            class: u32,
            kind: u32,
            when: f64,
            attributes: u32,
            out: *mut *mut c_void,
        ) -> Status;
        fn SetEventParameter(
            event: *mut c_void,
            name: u32,
            kind: u32,
            size: usize,
            data: *const c_void,
        ) -> Status;
        fn SendEventToEventTarget(event: *mut c_void, target: *mut c_void) -> Status;
        fn ReleaseEvent(event: *mut c_void);
    }

    impl StopSwitch {
        pub fn label(&self) -> String {
            self.state.title().to_string()
        }

        pub fn press_menu(&self) {
            self.menu.performActionForItemAtIndex(1);
        }

        /// Peristiwa yang sama dengan yang dikirim macOS saat kombinasinya ditekan. `is_ours` salah berarti pintasan
        /// lain yang didaftarkan di proses ini.
        pub fn press_shortcut(&self, is_ours: bool) {
            let id = if is_ours { OURS } else { KeyId { id: OURS.id + 1, ..OURS } };
            let mut event = ptr::null_mut();
            // SAFETY: peristiwanya dibuat, dipakai, lalu dilepas di sini, dan `id` hidup selama itu.
            unsafe {
                assert_eq!(CreateEvent(ptr::null(), KEYBOARD, HOT_KEY_PRESSED, 0., 0, &mut event), DONE);
                let id = ptr::from_ref(&id).cast();
                assert_eq!(SetEventParameter(event, DIRECT_OBJECT, HOT_KEY_ID, size_of::<KeyId>(), id), DONE);
                SendEventToEventTarget(event, GetApplicationEventTarget());
                ReleaseEvent(event);
            }
        }
    }
}
