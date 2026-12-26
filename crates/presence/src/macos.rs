#![expect(unsafe_code, reason = "LocalAuthentication hanya tersedia lewat Objective-C")]

use std::{sync::mpsc, time::Duration};

use block2::RcBlock;
use objc2::{rc::Retained, runtime::Bool};
use objc2_foundation::{NSError, NSString};
use objc2_local_authentication::{LAContext, LAPolicy};

use crate::{PresenceError, Reason};

/// Touch ID, Apple Watch, atau password akun Mac.
const POLICY: LAPolicy = LAPolicy::DeviceOwnerAuthentication;
const DIALOG_TIME: Duration = Duration::from_secs(60);

pub fn is_available() -> bool {
    // SAFETY: `context` valid selama pemanggilan, dan policy berasal dari konstanta Apple.
    unsafe { LAContext::new().canEvaluatePolicy_error(POLICY) }.is_ok()
}

pub fn confirm(reason: &Reason, interactive: bool) -> Result<(), PresenceError> {
    // Context baru tiap kali, sehingga verifikasi sebelumnya tidak pernah dipakai ulang.
    // SAFETY: konstruktor tanpa argumen.
    let context: Retained<LAContext> = unsafe { LAContext::new() };
    // SAFETY: `context` valid selama pemanggilan.
    if unsafe { context.canEvaluatePolicy_error(POLICY) }.is_err() {
        return Err(PresenceError::Unavailable);
    }
    let (answer, answered) = mpsc::channel();
    let reply = RcBlock::new(move |confirmed: Bool, _: *mut NSError| {
        // Penerima sudah pergi berarti batas waktunya lewat, dan jawaban ini memang harus dibuang.
        let _ = answer.send(confirmed.as_bool());
    });
    // SAFETY: `context` valid selama pemanggilan. Blok hanya menyentuh Sender, yang aman dipanggil dari thread lain.
    unsafe {
        context.setInteractionNotAllowed(!interactive);
        context.evaluatePolicy_localizedReason_reply(POLICY, &NSString::from_str(reason.as_str()), &reply);
    }
    let confirmed = answered.recv_timeout(DIALOG_TIME);
    // SAFETY: `context` masih dipegang. Ini menutup dialog yang tidak dijawab.
    unsafe { context.invalidate() };
    if confirmed == Ok(true) { Ok(()) } else { Err(PresenceError::NotConfirmed) }
}
