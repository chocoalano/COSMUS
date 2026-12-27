//! Aplikasi yang berjalan, siapa yang menandatanganinya, dan cara membukanya.
#![expect(unsafe_code, reason = "Security framework dan proc_pidinfo hanya tersedia lewat C")]

use std::{
    ffi::c_int,
    mem::{self, MaybeUninit},
    path::{Path, PathBuf},
    ptr::{self, NonNull},
    sync::{Mutex, PoisonError, mpsc},
    time::Duration,
};

use block2::RcBlock;
use cosmus_approval::{App, Document, SeenApp, Signer};
use cosmus_domain::automation::Platform;
use objc2::{rc::Retained, runtime::AnyObject};
use objc2_app_kit::{
    NSApplicationActivationPolicy, NSRunningApplication, NSWorkspace, NSWorkspaceOpenConfiguration,
};
use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFString, CFType, CFURL, Type};
use objc2_foundation::{NSArray, NSBundle, NSDictionary, NSError, NSProcessInfo, NSString, NSURL, ns_string};
use objc2_security::{
    SecCSFlags, SecCode, SecRequirement, SecStaticCode, kSecCSCheckAllArchitectures, kSecCSCheckNestedCode,
    kSecCSDoNotValidateResources, kSecCSSigningInformation, kSecCSStrictValidate, kSecCodeInfoTeamIdentifier,
    kSecGuestAttributePid,
};

use crate::{BridgeError, Bundle, FoundApp, Outcome, is_same_file};

/// Aplikasi besar bisa lama terbuka. Lewat dari ini hasilnya tidak pasti.
const LAUNCH: Duration = Duration::from_secs(20);

/// Memeriksa tanda tangan tidak pernah membuka jaringan. Hanya `egress` yang boleh.
const OFFLINE: SecCSFlags = SecCSFlags::NoNetworkAccess;

/// Aplikasi berjendela yang tanda tangannya sah.
pub fn running() -> Vec<FoundApp> {
    let mut found: Vec<FoundApp> = Vec::new();
    for running in NSWorkspace::sharedWorkspace().runningApplications() {
        let pid = running.processIdentifier();
        if running.activationPolicy() != NSApplicationActivationPolicy::Regular || is_own(pid) {
            continue;
        }
        let Some(id) = running.bundleIdentifier().map(|id| id.to_string()) else { continue };
        if found.iter().any(|known| known.app.id == id) {
            continue;
        }
        let Some(signer) = signer_of_process(pid, &id) else { continue };
        found.push(FoundApp {
            name: running.localizedName().map(|name| name.to_string()).unwrap_or_default(),
            is_developer_tool: running.bundleURL().is_some_and(|url| is_developer_tool(&url)),
            app: App { platform: Platform::MacOs, id, signer },
        });
    }
    found.sort_by_key(|found| found.name.to_lowercase());
    found
}

/// Keadaan satu aplikasi, dan PID-nya bila tepat satu yang berjalan.
pub fn look(app: &App) -> Option<(SeenApp, Option<i32>)> {
    if app.platform != Platform::MacOs || !App::is_valid_id(&app.id) {
        return None;
    }
    let id = NSString::from_str(&app.id);
    let copies: Vec<_> =
        NSRunningApplication::runningApplicationsWithBundleIdentifier(&id).into_iter().collect();
    let Some(first) = copies.first() else {
        let url = installed(&app.id)?;
        let seen = SeenApp {
            signer: signer_of_file(&url, &app.id, SecCSFlags(kSecCSDoNotValidateResources)),
            copies: 0,
            is_developer_tool: is_developer_tool(&url),
        };
        return Some((seen, None));
    };
    let pid = first.processIdentifier();
    let seen = SeenApp {
        signer: signer_of_process(pid, &app.id),
        copies: copies.len(),
        is_developer_tool: first.bundleURL().is_some_and(|url| is_developer_tool(&url)),
    };
    Some((seen, (copies.len() == 1).then_some(pid)))
}

/// Yang diserahkan ke aplikasinya saat dibuka.
#[derive(Clone, Copy)]
enum Item<'a> {
    Nothing,
    File(&'a Document),
    Page(&'a str),
}

/// Membuka aplikasi tanpa argumen, alamat, atau file, dan tanpa merebut fokus dari COSMUS.
pub fn launch(app: &App, may_go_on: &dyn Fn() -> bool) -> Result<Outcome, BridgeError> {
    open(app, Item::Nothing, may_go_on).map(|(outcome, _)| outcome)
}

/// Membuka tepat satu berkas dengan aplikasi ini, bila isinya masih yang dipilih orangnya. PID-nya diisi bila aplikasinya
/// menerimanya. Tampil atau tidaknya berkas itu dibuktikan pemanggil.
pub fn open_file(
    app: &App,
    file: &Document,
    may_go_on: &dyn Fn() -> bool,
) -> Result<(Outcome, Option<i32>), BridgeError> {
    open(app, Item::File(file), may_go_on)
}

/// Meminta browser ini membuka tepat satu alamat. Seperti berkas, tampil atau tidaknya dibuktikan pemanggil.
pub fn open_page(
    app: &App,
    address: &str,
    may_go_on: &dyn Fn() -> bool,
) -> Result<(Outcome, Option<i32>), BridgeError> {
    open(app, Item::Page(address), may_go_on)
}

fn open(
    app: &App,
    item: Item<'_>,
    may_go_on: &dyn Fn() -> bool,
) -> Result<(Outcome, Option<i32>), BridgeError> {
    let item_url = match item {
        Item::Nothing => None,
        Item::File(file) => Some(NSURL::fileURLWithPath(&NSString::from_str(&file.path))),
        Item::Page(address) => Some(url_of(address).ok_or(BridgeError::Unsupported)?),
    };
    let url = installed(&app.id).ok_or(BridgeError::AppChanged)?;
    // Di sini seluruh isi paketnya diperiksa, tidak hanya programnya.
    if signer_of_file(&url, &app.id, SecCSFlags(kSecCSStrictValidate)).as_ref() != Some(&app.signer) {
        return Err(BridgeError::AppChanged);
    }
    if !may_go_on() {
        return Err(BridgeError::Withdrawn);
    }
    // Paling akhir, supaya waktu antara mencocokkan dan membukanya sesingkat mungkin.
    if matches!(item, Item::File(file) if !is_same_file(file)) {
        return Err(BridgeError::FileChanged);
    }
    let config = NSWorkspaceOpenConfiguration::configuration();
    config.setActivates(false);
    config.setAddsToRecentItems(false);
    config.setAllowsRunningApplicationSubstitution(false);
    let (sender, opened) = mpsc::channel();
    let sender = Mutex::new(sender);
    let done = RcBlock::new(move |running: *mut NSRunningApplication, _: *mut NSError| {
        // SAFETY: AppKit memberi pointer yang sah atau kosong, dan ia hidup selama blok ini berjalan.
        let pid = unsafe { running.as_ref() }.map(NSRunningApplication::processIdentifier);
        let _ = sender.lock().unwrap_or_else(PoisonError::into_inner).send(pid);
    });
    let workspace = NSWorkspace::sharedWorkspace();
    if let Some(item) = item_url {
        workspace.openURLs_withApplicationAtURL_configuration_completionHandler(
            &NSArray::from_retained_slice(&[item]),
            &url,
            &config,
            Some(&done),
        );
    } else {
        workspace.openApplicationAtURL_configuration_completionHandler(&url, &config, Some(&done));
    }
    Ok(match opened.recv_timeout(LAUNCH) {
        Ok(Some(pid)) if signer_of_process(pid, &app.id).as_ref() == Some(&app.signer) => {
            (Outcome::Verified, Some(pid))
        }
        Ok(None) => (Outcome::NotDone(BridgeError::TargetUnavailable), None),
        Ok(Some(_)) | Err(_) => (Outcome::Uncertain, None),
    })
}

/// Kosong bila macOS menuliskannya berbeda dari yang disetujui.
fn url_of(address: &str) -> Option<Retained<NSURL>> {
    let url = NSURL::URLWithString(&NSString::from_str(address))?;
    url.absoluteString().is_some_and(|text| text.to_string() == address).then_some(url)
}

/// Proses milik WebKit yang menggambar satu halaman untuk Safari. Elemen halamannya datang dari proses ini.
pub fn is_page_of_webkit(pid: i32) -> bool {
    signer_of_process(pid, "com.apple.WebKit.WebContent") == Some(Signer::Apple)
}

/// Penanda tangan proses yang sedang berjalan. Kosong bila proses itu milik pengguna lain, isinya sudah berubah
/// dari yang ditandatangani, atau berkasnya sudah diganti.
pub fn signer_of_process(pid: i32, id: &str) -> Option<Signer> {
    if !is_same_user(pid) {
        return None;
    }
    // SAFETY: konstanta CFString dari Security, hidup sepanjang proses.
    let key = unsafe { kSecGuestAttributePid };
    let attributes = CFDictionary::from_slices(&[key], &[&*CFNumber::new_i32(pid)]);
    let mut code = ptr::null_mut();
    // SAFETY: kamusnya berkunci CFString dan bernilai CFNumber seperti yang didokumentasikan, dan `code` hidup.
    let result = unsafe {
        SecCode::copy_guest_with_attributes(
            None,
            Some(attributes.as_opaque()),
            SecCSFlags::DefaultFlags,
            NonNull::from(&mut code),
        )
    };
    let code: CFRetained<SecCode> = owned(result, code)?;
    let team = || {
        let mut file = ptr::null();
        // SAFETY: `file` hidup selama pemanggilan.
        let result = unsafe { code.copy_static_code(SecCSFlags::DefaultFlags, NonNull::from(&mut file)) };
        team_of(&*owned(result, file.cast_mut())?)
    };
    // SAFETY: kode dan syaratnya objek Security yang sah.
    signer(id, |requirement| unsafe { code.check_validity(OFFLINE, Some(requirement)) } == 0, team)
}

fn signer_of_file(url: &NSURL, id: &str, flags: SecCSFlags) -> Option<Signer> {
    let file = static_code(url)?;
    let flags = OFFLINE | flags;
    // SAFETY: kode dan syaratnya objek Security yang sah.
    signer(id, |requirement| unsafe { file.check_validity(flags, Some(requirement)) } == 0, || team_of(&file))
}

/// Paket aplikasi tempat proses ini berjalan. Kosong bila programnya dijalankan di luar paket `.app`.
pub fn own_bundle() -> Option<Bundle> {
    let path = PathBuf::from(NSBundle::mainBundle().bundlePath().to_string());
    if path.extension()? != "app" { None } else { bundle_at(&path) }
}

/// Dibaca langsung dari berkasnya. `NSBundle` mengingat isi lama sebuah tempat sesudah paketnya diganti.
pub fn bundle_at(path: &Path) -> Option<Bundle> {
    let url = NSURL::fileURLWithPath(&NSString::from_str(path.join("Contents/Info.plist").to_str()?));
    // SAFETY: kunci plist selalu string, dan nilainya dibaca sebagai objek apa saja lalu diperiksa jenisnya.
    let facts: Retained<NSDictionary<NSString, AnyObject>> =
        unsafe { NSDictionary::dictionaryWithContentsOfURL_error(&url) }.ok()?;
    let fact = |name: &str| {
        let value = facts.objectForKey(&NSString::from_str(name))?;
        value.downcast::<NSString>().ok().map(|value| value.to_string())
    };
    Some(Bundle {
        path: path.to_owned(),
        id: fact("CFBundleIdentifier")?,
        version: fact("CFBundleShortVersionString")?,
        build: fact("CFBundleVersion")?,
    })
}

/// Tanda tangan paket baru utuh sampai ke kode di dalamnya, dan pembuatnya sama dengan yang terpasang. Paket ad-hoc
/// tidak punya pembuat, jadi baginya hanya keutuhan dan pengenalnya yang bisa diperiksa.
pub fn is_from_same_maker(new: &Bundle, current: &Bundle) -> bool {
    let url =
        |bundle: &Bundle| bundle.path.to_str().map(|path| NSURL::fileURLWithPath(&NSString::from_str(path)));
    let (Some(new_url), Some(current_url)) = (url(new), url(current)) else { return false };
    let whole = SecCSFlags(kSecCSStrictValidate | kSecCSCheckNestedCode | kSecCSCheckAllArchitectures);
    if !App::is_valid_id(&current.id) || !is_whole(&new_url, &current.id, whole) {
        return false;
    }
    match signer_of_file(&current_url, &current.id, SecCSFlags(kSecCSDoNotValidateResources)) {
        Some(maker) => signer_of_file(&new_url, &current.id, whole) == Some(maker),
        None => true,
    }
}

fn is_whole(url: &NSURL, id: &str, flags: SecCSFlags) -> bool {
    let Some(rule) = requirement(&format!(r#"identifier "{id}""#)) else { return false };
    // SAFETY: syaratnya objek Security yang sah.
    static_code(url).is_some_and(|file| unsafe { file.check_validity(OFFLINE | flags, Some(&rule)) } == 0)
}

fn static_code(url: &NSURL) -> Option<CFRetained<SecStaticCode>> {
    let url: &CFURL = url.as_ref();
    let mut file = ptr::null();
    // SAFETY: `file` hidup selama pemanggilan.
    let result =
        unsafe { SecStaticCode::create_with_path(url, SecCSFlags::DefaultFlags, NonNull::from(&mut file)) };
    owned(result, file.cast_mut())
}

/// Versi macOS yang sedang berjalan, seperti `27.2.1`.
pub fn os_version() -> String {
    let version = NSProcessInfo::processInfo().operatingSystemVersion();
    format!("{}.{}.{}", version.majorVersion, version.minorVersion, version.patchVersion)
}

/// Hanya tiga jenis penanda tangan yang dikenal: Apple, Mac App Store, dan Developer ID. Tanda tangan ad-hoc dan
/// tanda tangan pengembangan ditolak, karena siapa pun bisa membuatnya.
fn signer(
    id: &str,
    meets: impl Fn(&SecRequirement) -> bool,
    team: impl FnOnce() -> Option<String>,
) -> Option<Signer> {
    // Keduanya masuk ke teks syarat, jadi bentuknya diperiksa lebih dulu.
    if !App::is_valid_id(id) {
        return None;
    }
    let is_met = |text: &str| requirement(text).is_some_and(|requirement| meets(&requirement));
    if is_met(&format!(r#"anchor apple and identifier "{id}""#)) {
        return Some(Signer::Apple);
    }
    let team = team()?;
    let signer = Signer::parse(&format!("team:{team}"))?;
    let rule = format!(
        r#"anchor apple generic and identifier "{id}" and (certificate leaf[field.1.2.840.113635.100.6.1.9] exists or (certificate 1[field.1.2.840.113635.100.6.2.6] exists and certificate leaf[field.1.2.840.113635.100.6.1.13] exists and certificate leaf[subject.OU] = "{team}"))"#
    );
    is_met(&rule).then_some(signer)
}

fn requirement(text: &str) -> Option<CFRetained<SecRequirement>> {
    let mut requirement = ptr::null_mut();
    // SAFETY: `requirement` hidup selama pemanggilan.
    let result = unsafe {
        SecRequirement::create_with_string(
            &CFString::from_str(text),
            SecCSFlags::DefaultFlags,
            NonNull::from(&mut requirement),
        )
    };
    owned(result, requirement)
}

/// Team ID di dalam tanda tangan. Belum bisa dipercaya sampai syarat di [`signer`] terpenuhi.
fn team_of(file: &SecStaticCode) -> Option<String> {
    let mut information = ptr::null();
    // SAFETY: `information` hidup selama pemanggilan.
    let result = unsafe {
        SecCode::copy_signing_information(
            file,
            SecCSFlags(kSecCSSigningInformation),
            NonNull::from(&mut information),
        )
    };
    let information: CFRetained<CFDictionary> = owned(result, information.cast_mut())?;
    // SAFETY: Security mendokumentasikan kamus ini berkunci CFString dan bernilai tipe Core Foundation.
    let information = unsafe { CFRetained::cast_unchecked::<CFDictionary<CFString, CFType>>(information) };
    // SAFETY: konstanta CFString dari Security, hidup sepanjang proses.
    let team = information.get(unsafe { kSecCodeInfoTeamIdentifier })?;
    team.downcast_ref::<CFString>().map(ToString::to_string)
}

fn owned<T: Type>(result: i32, value: *mut T) -> Option<CFRetained<T>> {
    let value = NonNull::new(value).filter(|_| result == 0)?;
    // SAFETY: aturan "Create" dan "Copy" Core Foundation memberi kepemilikan nilai ini kepada pemanggil.
    Some(unsafe { CFRetained::from_raw(value) })
}

fn installed(id: &str) -> Option<Retained<NSURL>> {
    NSWorkspace::sharedWorkspace().URLForApplicationWithBundleIdentifier(&NSString::from_str(id))
}

/// Kategori ditulis pembuat aplikasinya, jadi hanya dipakai untuk memperketat.
fn is_developer_tool(url: &NSURL) -> bool {
    let category = NSBundle::bundleWithURL(url)
        .and_then(|bundle| bundle.objectForInfoDictionaryKey(ns_string!("LSApplicationCategoryType")))
        .and_then(|category| category.downcast::<NSString>().ok());
    category.is_some_and(|category| category.to_string() == "public.app-category.developer-tools")
}

fn is_own(pid: i32) -> bool {
    u32::try_from(pid) == Ok(std::process::id())
}

/// Aplikasi milik root atau pengguna lain tidak pernah menjadi target.
fn is_same_user(pid: i32) -> bool {
    let mut info = MaybeUninit::<libc::proc_bsdinfo>::zeroed();
    let Ok(size) = c_int::try_from(mem::size_of::<libc::proc_bsdinfo>()) else { return false };
    // SAFETY: kernel menulis paling banyak `size` byte ke `info`, yang hidup selama pemanggilan.
    let written =
        unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, info.as_mut_ptr().cast(), size) };
    // SAFETY: seluruh isinya bilangan bulat dan sudah diisi nol, jadi selalu nilai yang sah.
    let info = unsafe { info.assume_init() };
    // SAFETY: fungsi tanpa argumen dan tanpa syarat.
    let own = unsafe { libc::geteuid() };
    written == size && info.pbi_uid == own && info.pbi_ruid == own
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn file(path: &Path, id: &str) -> Option<Signer> {
        let url = NSURL::fileURLWithPath(&NSString::from_str(path.to_str().unwrap()));
        signer_of_file(&url, id, SecCSFlags(kSecCSStrictValidate))
    }

    #[test]
    fn the_signer_comes_from_the_signature_and_not_from_the_name() {
        let editor = Path::new("/System/Applications/TextEdit.app");
        assert_eq!(file(editor, "com.apple.TextEdit"), Some(Signer::Apple));
        assert_eq!(file(editor, "com.apple.Notes"), None, "ID lain");
        assert_eq!(file(editor, r#"com.apple.TextEdit" or anchor apple generic"#), None);
        assert_eq!(file(Path::new("/tidak/ada.app"), "com.apple.TextEdit"), None);
    }

    #[test]
    fn a_changed_or_unsigned_program_has_no_signer() {
        let dir = tempfile::tempdir().unwrap();
        let copy = dir.path().join("cat");
        fs::copy("/bin/cat", &copy).unwrap();
        assert_eq!(file(&copy, "com.apple.cat"), Some(Signer::Apple), "salinan utuh");
        let mut bytes = fs::read(&copy).unwrap();
        let text = b"usage: cat";
        let mut changed = 0;
        for at in 0..bytes.len() - text.len() {
            if &bytes[at..at + text.len()] == text {
                bytes[at] = b'U';
                changed += 1;
            }
        }
        assert!(changed > 0);
        fs::write(&copy, bytes).unwrap();
        assert_eq!(file(&copy, "com.apple.cat"), None);
        let own = std::env::current_exe().unwrap();
        assert_eq!(file(&own, own.file_name().unwrap().to_str().unwrap()), None, "tanda tangan ad-hoc");
    }

    /// Memakai aplikasi pihak ketiga yang kebetulan terpasang. Tanpa satu pun, tidak ada yang diperiksa di sini.
    #[test]
    fn a_team_signature_counts_only_for_its_own_app() {
        let apps = fs::read_dir("/Applications").into_iter().flatten().flatten().map(|entry| entry.path());
        let signed = apps.filter_map(|path| {
            let url = NSURL::fileURLWithPath(&NSString::from_str(path.to_str()?));
            let id = NSBundle::bundleWithURL(&url)?.bundleIdentifier()?.to_string();
            let quick = SecCSFlags(kSecCSDoNotValidateResources);
            matches!(signer_of_file(&url, &id, quick)?, Signer::Team(_)).then_some((url, id))
        });
        for (url, id) in signed.take(1) {
            let quick = SecCSFlags(kSecCSDoNotValidateResources);
            assert_eq!(signer_of_file(&url, &format!("{id}.palsu"), quick), None, "{id}");
        }
    }

    #[test]
    fn only_processes_of_this_user_can_be_verified() {
        assert!(is_same_user(std::process::id().try_into().unwrap()));
        assert!(!is_same_user(1), "launchd milik root");
        assert!(!is_same_user(99_999_999));
        assert_eq!(signer_of_process(1, "com.apple.xpc.launchd"), None);
        assert_eq!(signer_of_process(std::process::id().try_into().unwrap(), "id.cosmus.tes"), None);
    }
}
