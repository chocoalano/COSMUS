//! Yang terjangkau dari aplikasi mana pun: penghenti otomasi dan, bila ditawarkan, **Bicara dengan COSMUS**. Keduanya ada
//! di bar menu dan punya pintasan global. macOS hanya memberi tahu saat kombinasi itu ditekan, sehingga COSMUS tidak
//! pernah melihat tombol lain dan tidak perlu izin.
#![expect(unsafe_code, reason = "pintasan global hanya tersedia lewat C, dan menu memanggil lewat selector")]

use std::{
    ffi::c_void,
    ptr::{self, NonNull},
    rc::Rc,
};

use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, sel};
use objc2_app_kit::{NSEventModifierFlags, NSMenu, NSMenuItem, NSStatusBar, NSStatusItem};
use objc2_foundation::{NSObject, NSObjectProtocol, NSString, ns_string};

type OnPress = Rc<dyn Fn()>;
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
const CONTROL_OPTION_COMMAND: u32 = 0x1000 | 0x0800 | 0x0100;
const STOP: Key = Key { code: 0x2f, letter: ".", id: 1 };
const TALK: Key = Key { code: 0x0b, letter: "b", id: 2 };
/// `NSVariableStatusItemLength`.
const FITS_TITLE: f64 = -1.;

/// Satu tombol, selalu bersama Control, Option, dan Command.
#[derive(Clone, Copy)]
struct Key {
    code: u32,
    /// Hurufnya di menu.
    letter: &'static str,
    id: u32,
}

impl Key {
    const fn name(self) -> KeyId {
        KeyId { signature: u32::from_be_bytes(*b"CSMS"), id: self.id }
    }
}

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
    #[ivars = OnPress]
    struct Presser;

    // SAFETY: NSObjectProtocol tidak punya syarat tambahan.
    unsafe impl NSObjectProtocol for Presser {}

    impl Presser {
        #[unsafe(method(press:))]
        fn press(&self, _: &NSMenuItem) {
            (self.ivars())();
        }
    }
);

/// Satu baris menu dan pintasannya.
struct Row {
    item: Retained<NSMenuItem>,
    shortcut: Option<Shortcut>,
    /// Menu hanya memegang penerimanya secara lemah.
    presser: Retained<Presser>,
}

impl Row {
    fn new(title: &str, key: Key, on_press: OnPress, mtm: MainThreadMarker) -> Self {
        let shortcut = Shortcut::register(key, on_press.clone());
        let presser = Presser::alloc(mtm).set_ivars(on_press);
        // SAFETY: `init` milik NSObject dan ivar-nya sudah diisi.
        let presser: Retained<Presser> = unsafe { msg_send![super(presser), init] };
        let item = NSMenuItem::new(mtm);
        item.setTitle(&NSString::from_str(title));
        // SAFETY: `presser` punya selector ini dan hidup selama barisnya.
        unsafe {
            item.setTarget(Some(&presser));
            item.setAction(Some(sel!(press:)));
        }
        if shortcut.is_some() {
            item.setKeyEquivalent(&NSString::from_str(key.letter));
            item.setKeyEquivalentModifierMask(
                NSEventModifierFlags::Control | NSEventModifierFlags::Option | NSEventModifierFlags::Command,
            );
        }
        Self { item, shortcut, presser }
    }
}

/// Bisa menghentikan dan membuka percakapan. Melepas penghentinya membutuhkan orangnya di jendela COSMUS.
pub struct StopSwitch {
    item: Retained<NSStatusItem>,
    state: Retained<NSMenuItem>,
    stop: Row,
    talk: Option<Row>,
    menu: Retained<NSMenu>,
}

impl StopSwitch {
    /// `on_stop` dipanggil di thread utama. `None` bila dipasang dari thread lain.
    pub fn install(on_stop: impl Fn() + 'static) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let stop = Row::new("Hentikan otomasi", STOP, Rc::new(on_stop), mtm);
        let state = NSMenuItem::new(mtm);
        state.setEnabled(false);
        let menu = NSMenu::new(mtm);
        // Selalu bisa ditekan, juga bila keadaan yang ditampilkan ternyata sudah lama.
        menu.setAutoenablesItems(false);
        menu.addItem(&state);
        menu.addItem(&stop.item);

        let item = NSStatusBar::systemStatusBar().statusItemWithLength(FITS_TITLE);
        if let Some(button) = item.button(mtm) {
            button.setTitle(ns_string!("COSMUS"));
        }
        item.setMenu(Some(&menu));
        let switch = Self { item, state, stop, talk: None, menu };
        switch.show(true);
        Some(switch)
    }

    /// Menambahkan **Bicara dengan COSMUS**. `on_talk` dipanggil di thread utama.
    #[must_use]
    pub fn offering_talk(mut self, on_talk: impl Fn() + 'static) -> Self {
        let talk = Row::new("Bicara dengan COSMUS", TALK, Rc::new(on_talk), self.stop.presser.mtm());
        self.menu.addItem(&talk.item);
        self.talk = Some(talk);
        self
    }

    pub fn show(&self, is_stopped: bool) {
        let label = if is_stopped { "Otomasi berhenti" } else { "Otomasi aktif" };
        self.state.setTitle(&NSString::from_str(label));
    }

    /// `false` bila aplikasi lain sudah memakai kombinasinya.
    pub fn has_shortcut(&self) -> bool {
        self.stop.shortcut.is_some()
    }

    /// `false` bila bicara tidak ditawarkan, atau aplikasi lain sudah memakai kombinasinya.
    pub fn has_talk_shortcut(&self) -> bool {
        self.talk.as_ref().is_some_and(|talk| talk.shortcut.is_some())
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
    _pressed: Box<Pressed>,
}

struct Pressed {
    name: KeyId,
    on_press: OnPress,
}

impl Shortcut {
    fn register(key: Key, on_press: OnPress) -> Option<Self> {
        let (code, name) = (key.code, key.name());
        let pressed = Box::new(Pressed { name, on_press });
        let (mut key, mut handler) = (ptr::null_mut(), ptr::null_mut());
        let wanted = EventType { class: KEYBOARD, kind: HOT_KEY_PRESSED };
        // SAFETY: dipanggil di thread utama. Semua penunjuk hidup selama pemanggilan, dan isi `pressed` tidak berpindah
        // sampai `handler` dilepas di `drop`.
        unsafe {
            let target = GetApplicationEventTarget();
            let result = RegisterEventHotKey(code, CONTROL_OPTION_COMMAND, name, target, EXCLUSIVE, &mut key);
            let key = NonNull::new(key).filter(|_| result == DONE)?;
            let data = ptr::from_ref::<Pressed>(&pressed).cast_mut().cast();
            let result = InstallEventHandler(target, on_hot_key, 1, &wanted, data, &mut handler);
            let Some(handler) = NonNull::new(handler).filter(|_| result == DONE) else {
                UnregisterEventHotKey(key.as_ptr());
                return None;
            };
            Some(Self { key, handler, _pressed: pressed })
        }
    }
}

impl Drop for Shortcut {
    fn drop(&mut self) {
        // SAFETY: keduanya berasal dari `register`, dan dilepas tepat sekali sebelum `_pressed`.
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
    // SAFETY: `data` menunjuk `_pressed` milik `Shortcut` yang memasang handler ini, dan baru dilepas sesudah handler-nya.
    let pressed = unsafe { &*data.cast::<Pressed>() };
    // Pintasan yang lain punya penerimanya sendiri.
    if result != DONE || id != pressed.name {
        return NOT_HANDLED;
    }
    let on_press = pressed.on_press.clone();
    on_press();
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

        pub fn press_talk_menu(&self) {
            self.menu.performActionForItemAtIndex(2);
        }

        /// Peristiwa yang sama dengan yang dikirim macOS saat kombinasinya ditekan. `is_ours` salah berarti pintasan
        /// lain yang didaftarkan di proses ini.
        pub fn press_shortcut(&self, is_ours: bool) {
            Self::press_key(if is_ours { STOP.id } else { TALK.id + 1 });
        }

        pub fn press_talk_shortcut(&self) {
            Self::press_key(TALK.id);
        }

        fn press_key(id: u32) {
            let id = KeyId { id, ..STOP.name() };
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
