//! Aplikasi yang tidak menyebutkan kontrolnya: jendelanya ditangkap, dibaca di perangkat ini, lalu gambarnya dilepas.
//! Hanya berkas ini yang menangkap layar, dan gambarnya tidak pernah meninggalkannya.
#![expect(unsafe_code, reason = "ScreenCaptureKit dan Vision hanya tersedia lewat Objective-C")]

use std::{
    ptr::NonNull,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use block2::RcBlock;
use cosmus_approval::{Action, Around, Frame, Mark, Place, SeenElement, Spot, is_prohibited, judge_press};
use cosmus_domain::automation::READ_CHARS;
use objc2::{
    AnyThread,
    rc::{Retained, autoreleasepool},
};
use objc2_core_foundation::{CFRetained, CGRect};
use objc2_core_graphics::{CGImage, CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};
use objc2_foundation::{NSArray, NSDictionary, NSError, ns_string};
use objc2_screen_capture_kit::{
    SCContentFilter, SCScreenshotManager, SCShareableContent, SCStreamConfiguration, SCWindow,
};
use objc2_vision::{VNImageRequestHandler, VNRecognizeTextRequest, VNRequestTextRecognitionLevel};

use crate::{
    BridgeError, Outcome, Permission,
    macos_ax::{Field, Screen, Under, comes_true, comes_true_within},
    macos_hand::{self as hand, Hand},
    sight::{self, Area, Line, Sight},
};

/// Waktu tunggu jawaban OS untuk satu permintaan.
const REPLY: Duration = Duration::from_secs(5);
/// Bacaan yang lebih tua dari ini tidak dipakai untuk mengklik.
const FRESH: Duration = Duration::from_secs(2);
/// Pembacaan pertama setelah COSMUS dipasang bisa memakan waktu satu menit, jadi sesudahnya layar dibaca lagi.
const TRIES: usize = 3;
/// Kolom yang baru diklik butuh waktu sebelum menerima ketikan.
const SETTLE: Duration = Duration::from_millis(150);
/// Di layar yang bukan Retina, pengenal macOS kadang menambahkan huruf yang tidak ada. Gambarnya diperbesar dulu.
const SHARPEST: f64 = 2.;
/// Waktu tunggu sampai jendela atau kolomnya aktif.
const FOCUS: Duration = Duration::from_secs(1);
const WINDOWS: usize = 8;
/// Yang lebih kecil dari ini hanya hiasan, bukan jendela isi.
const SMALLEST: f64 = 40.;

/// Jangkauan adapter ini.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    Apps,
    /// Hanya jendela proses ini sendiri, tanpa izin apa pun.
    #[cfg(feature = "test-support")]
    OwnProcess,
}

pub fn permission() -> Permission {
    if CGPreflightScreenCaptureAccess() { Permission::Granted } else { Permission::Missing }
}

pub fn request_permission() {
    CGRequestScreenCaptureAccess();
}

/// Gambar satu jendela. Tidak bisa disalin atau dicetak, dan habis saat dibaca.
struct Shot(CFRetained<CGImage>);

// SAFETY: CGImage tidak berubah setelah dibuat, dan `Shot` tidak bisa disalin sehingga pemiliknya selalu satu.
unsafe impl Send for Shot {}

struct Window {
    id: u32,
    title: String,
    area: Area,
    seen: Retained<SCWindow>,
}

// SAFETY: SCWindow hanya berisi keterangan yang tidak berubah, dan OS sendiri menyerahkannya di antrean lain.
unsafe impl Send for Window {}

/// Aplikasi yang akan dilihat. PID-nya sudah diperiksa pemanggil.
pub struct Eye {
    pub pid: i32,
    pub reach: Reach,
    /// Hanya ada bila izin aksesibilitasnya ada. Tanpa ini layar hanya bisa dibaca.
    pub screen: Option<Screen>,
}

impl Eye {
    fn windows(&self, title: Option<&str>) -> Result<Vec<Window>, BridgeError> {
        let (sender, answer) = mpsc::channel();
        let pid = self.pid;
        let handler = RcBlock::new(move |content: *mut SCShareableContent, _: *mut NSError| {
            // SAFETY: OS memberi objek yang hidup selama pemanggilan ini, atau kosong bila gagal.
            let content = unsafe { content.as_ref() };
            // Penunggunya bisa sudah menyerah.
            let _ = sender.send(content.map(|content| windows_of(content, pid)));
        });
        match self.reach {
            // SAFETY: penangannya memegang semua yang dipakainya.
            Reach::Apps => unsafe {
                SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(
                    true, true, &handler,
                );
            },
            #[cfg(feature = "test-support")]
            // SAFETY: penangannya memegang semua yang dipakainya.
            Reach::OwnProcess => unsafe {
                SCShareableContent::getCurrentProcessShareableContentWithCompletionHandler(&handler);
            },
        }
        let windows = answer.recv_timeout(REPLY).ok().flatten().ok_or(BridgeError::TargetUnavailable)?;
        Ok(windows.into_iter().filter(|window| title.is_none_or(|title| title == window.title)).collect())
    }

    /// Tanpa judul, aplikasinya harus punya tepat satu jendela.
    fn only(&self, title: Option<&str>) -> Result<Window, BridgeError> {
        let mut windows = self.windows(title)?;
        let window = windows.pop().ok_or(BridgeError::NotFound)?;
        if windows.is_empty() { Ok(window) } else { Err(BridgeError::Ambiguous) }
    }

    fn look(&self, window: &Window) -> Result<Sight, BridgeError> {
        // Objek sementara milik OS ikut dilepas di sini, jadi gambarnya sudah tidak ada saat tulisannya dipakai.
        autoreleasepool(|_| Ok(Sight::new(window.area, read(shoot(window)?, window.area)?)))
    }

    /// Layar yang baru saja dibaca, dan kapan pembacaannya dimulai. Belum ada efek apa pun, jadi gambar yang sesekali
    /// tidak diberikan OS boleh diminta lagi.
    fn look_now(&self, title: Option<&str>) -> Result<(Window, Sight, Instant), BridgeError> {
        for _ in 0..TRIES {
            let since = Instant::now();
            let look = self.only(title).and_then(|window| Ok((self.look(&window)?, window)));
            match look {
                Ok((sight, window)) if since.elapsed() < FRESH => return Ok((window, sight, since)),
                Ok(_) | Err(BridgeError::TargetUnavailable) => {}
                Err(error) => return Err(error),
            }
        }
        Err(BridgeError::TargetUnavailable)
    }

    /// Berapa kali `sign` terlihat di tiap jendelanya.
    fn signs(&self, sign: &str) -> Result<Vec<(u32, usize)>, BridgeError> {
        let windows = self.windows(None)?;
        windows.iter().take(WINDOWS).map(|window| Ok((window.id, self.look(window)?.signs(sign)))).collect()
    }

    /// Tandanya baru muncul sesudah klik di jendela `clicked`. Yang sudah ada sebelumnya tidak membuktikan apa pun, dan
    /// jendela lain hanya dipercaya bila baru dibuka atau yang diklik sudah tertutup.
    fn has_new_sign(&self, sign: &str, clicked: u32, had: &[(u32, usize)]) -> bool {
        let Ok(now) = self.signs(sign) else { return false };
        let is_still_open = now.iter().any(|(id, _)| *id == clicked);
        now.iter().any(|(id, count)| match had.iter().find(|(known, _)| known == id) {
            Some((_, had)) => count > had && (*id == clicked || !is_still_open),
            None => *count > 0,
        })
    }

    pub fn marks(&self) -> Result<Vec<Mark>, BridgeError> {
        let windows = self.windows(None)?.into_iter().take(WINDOWS);
        let sights = windows.map(|window| Ok((window.title.clone(), self.look(&window)?)));
        Ok(sight::marks(&sights.collect::<Result<Vec<_>, _>>()?))
    }

    pub fn see(&self, action: &Action) -> Result<SeenElement, BridgeError> {
        let nothing = |matches| SeenElement {
            matches,
            is_secret: false,
            can_do: matches == 1,
            label: None,
            window: None,
            around: None,
            spot: None,
        };
        let (mark, place) = match action {
            Action::ScreenRead { window } => return Ok(nothing(self.windows(window.as_deref())?.len())),
            Action::ScreenType { mark, place, .. } => (mark, Some(*place)),
            Action::ScreenPress { mark, .. } => (mark, None),
            _ => return Err(BridgeError::Unsupported),
        };
        let windows = self.windows(mark.window.as_deref())?;
        let [window] = &windows[..] else { return Ok(nothing(windows.len())) };
        let sight = self.look(window)?;
        let found = sight.find(&mark.text);
        let Some(line) = found.first() else { return Ok(nothing(0)) };
        let spot = Some(spot_of(window, &sight, line));
        let Some(place) = place else {
            let at = sight.on(line);
            let under = at.and_then(|at| self.screen.as_ref()?.under(at, &line.text));
            return Ok(SeenElement {
                matches: found.len(),
                is_secret: under.as_ref().is_some_and(|under| under.is_secret),
                can_do: at.is_some(),
                // Nama tombolnya sendiri bisa menyebut yang sebenarnya dilakukannya.
                label: under
                    .as_ref()
                    .and_then(|under| under.prohibited.clone())
                    .or_else(|| Some(line.text.clone())),
                window: Some(window.title.clone()),
                around: Some(around(under, &sight, line)),
                spot,
            });
        };
        let field = self.screen.as_ref().and_then(|screen| field_of(screen, &sight, line, place));
        Ok(SeenElement {
            matches: found.len(),
            is_secret: field.as_ref().is_some_and(|(_, field)| field.is_secret) || hand::is_secret_input(),
            can_do: field.is_some(),
            label: Some(line.text.clone()),
            window: Some(window.title.clone()),
            around: None,
            spot,
        })
    }

    /// Menjalankan satu aksi pada target yang masih di `spot`. `Err` selalu berarti belum ada yang diklik atau diketik.
    pub fn act(
        &self,
        action: &Action,
        spot: Option<Spot>,
        before: &dyn Fn() -> Result<(), BridgeError>,
    ) -> Result<Outcome, BridgeError> {
        let (mark, place, expect) = match action {
            Action::ScreenRead { window } => {
                before()?;
                let text = self.look_now(window.as_deref())?.1.text();
                // Satu karakter lebih, supaya penyimpan tahu teksnya terpotong.
                return Ok(Outcome::Read(text.chars().take(READ_CHARS + 1).collect()));
            }
            Action::ScreenType { mark, place, .. } => (mark, Some(*place), None),
            Action::ScreenPress { mark, expect } => (mark, None, expect.as_deref()),
            _ => return Err(BridgeError::Unsupported),
        };
        let screen = self.screen.as_ref().ok_or(BridgeError::PermissionMissing)?;
        let title = mark.window.as_deref();
        before()?;
        // Bila gagal, jendelanya mungkin masih tertutup, dan itu ditolak tepat sebelum klik.
        let _ = screen.focus(title, FOCUS, &|| Ok(()));
        let had = expect.map(|sign| self.signs(sign)).transpose()?.unwrap_or_default();

        let (window, sight, since) = self.look_now(title)?;
        let line = only_line(&sight, mark)?;
        if spot.is_some_and(|spot| !spot.is_same_place(spot_of(&window, &sight, line))) {
            return Err(BridgeError::Moved);
        }
        let (at, field) = if let Some(place) = place {
            let (at, field) = field_of(screen, &sight, line, place).ok_or(BridgeError::Unproven)?;
            if field.is_secret || hand::is_secret_input() {
                return Err(BridgeError::SecretField);
            }
            (at, Some(field))
        } else {
            let at = sight.on(line).ok_or(BridgeError::NotWritable)?;
            // Bila tertutup, yang dibaca sesudah ini adalah kontrol jendela di atasnya.
            hand::must_be_on_top(window.id, at)?;
            let under = screen.under(at, &line.text);
            if under.as_ref().is_some_and(|under| under.is_secret) {
                return Err(BridgeError::SecretField);
            }
            if under.as_ref().is_some_and(|under| under.prohibited.is_some()) {
                return Err(BridgeError::NotWritable);
            }
            // Dialognya bisa muncul atau berganti isi sejak persetujuannya diperiksa.
            if judge_press(Some(&line.text), Some(&around(under, &sight, line))).is_err() {
                return Err(BridgeError::Moved);
            }
            (at, None)
        };
        before()?;
        // Jendelanya bisa bergeser selama tulisannya dibaca.
        let now = self.only(title)?;
        if (now.id, now.area) != (window.id, window.area) {
            return Err(BridgeError::Moved);
        }
        if since.elapsed() > FRESH {
            return Err(BridgeError::TargetUnavailable);
        }
        before()?;
        let hand = Hand { pid: self.pid, reach: self.reach };
        hand.click(window.id, at)?;

        let is_proven = if let (Some(value), Some(field)) = (action.value(), field) {
            thread::sleep(SETTLE);
            let is_ready = || screen.is_typing_into(&field);
            if !comes_true_within(FOCUS, is_ready) {
                return Ok(Outcome::Partial);
            }
            let count = || field.text().map(|text| text.matches(value).count());
            let had = count();
            if !hand.write(value, &|| before().is_ok() && is_ready()) {
                return Ok(Outcome::Partial);
            }
            // Isinya dibaca dari aplikasinya sendiri, jadi huruf yang mirip atau tertinggal tidak lolos.
            had.is_some_and(|had| comes_true(|| count().is_some_and(|now| now > had)))
        } else {
            expect.is_some_and(|sign| comes_true(|| self.has_new_sign(sign, window.id, &had)))
        };
        Ok(if is_proven { Outcome::Verified } else { Outcome::Uncertain })
    }
}

/// Sekitar yang akan diklik menurut aplikasinya sendiri, ditambah tulisan yang terlihat di dekatnya.
fn around(under: Option<Under>, sight: &Sight, line: &Line) -> Around {
    let near = sight.near(line);
    match under.and_then(|under| under.around) {
        Some(mut around) => {
            around.texts.extend(near);
            around
        }
        None => Around { frame: Frame::Unsure, texts: near },
    }
}

fn only_line<'a>(sight: &'a Sight, mark: &Mark) -> Result<&'a Line, BridgeError> {
    match sight.find(&mark.text)[..] {
        [line] if is_prohibited(&line.text) => Err(BridgeError::NotWritable),
        [line] => Ok(line),
        [] => Err(BridgeError::NotFound),
        _ => Err(BridgeError::Ambiguous),
    }
}

fn field_of(screen: &Screen, sight: &Sight, line: &Line, place: Place) -> Option<((f64, f64), Field)> {
    let at = sight.field(line, place, |at| screen.field_at(at).is_some())?;
    Some((at, screen.field_at(at)?))
}

#[expect(clippy::cast_possible_truncation, reason = "letak di layar")]
fn spot_of(window: &Window, sight: &Sight, line: &Line) -> Spot {
    let round = |(x, y): (f64, f64)| (x.round() as i32, y.round() as i32);
    Spot {
        window: window.id,
        size: round((window.area.width, window.area.height)),
        at: round(sight.place_of(line)),
    }
}

fn windows_of(content: &SCShareableContent, pid: i32) -> Vec<Window> {
    // SAFETY: hanya membaca keterangan yang sudah ada di objeknya.
    let windows = unsafe { content.windows() };
    // SAFETY: sama, untuk tiap jendelanya.
    let windows = windows.iter().filter_map(|seen| unsafe {
        let is_theirs = seen.owningApplication().is_some_and(|app| app.processID() == pid);
        let area = area(seen.frame());
        let is_content = seen.isOnScreen() && seen.windowLayer() == 0;
        let is_big = area.width >= SMALLEST && area.height >= SMALLEST;
        (is_theirs && is_content && is_big).then(|| Window {
            id: seen.windowID(),
            title: seen.title().map(|title| title.to_string()).unwrap_or_default(),
            area,
            seen,
        })
    });
    windows.collect()
}

fn area(rect: CGRect) -> Area {
    Area { x: rect.origin.x, y: rect.origin.y, width: rect.size.width, height: rect.size.height }
}

fn shoot(window: &Window) -> Result<Shot, BridgeError> {
    let (sender, answer) = mpsc::channel();
    let handler = RcBlock::new(move |image: *mut CGImage, _: *mut NSError| {
        // SAFETY: OS memberi gambar yang hidup selama pemanggilan ini, jadi kepemilikannya diminta di sini.
        let image = NonNull::new(image).map(|image| Shot(unsafe { CFRetained::retain(image) }));
        // Penunggunya bisa sudah menyerah, dan gambarnya langsung dilepas.
        let _ = sender.send(image);
    });
    // SAFETY: hanya satu jendela ini yang ikut, dan penangannya memegang semua yang dipakainya.
    unsafe {
        let filter =
            SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), &window.seen);
        let settings = SCStreamConfiguration::new();
        let scale = f64::from(filter.pointPixelScale()).max(SHARPEST);
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "ukuran jendela")]
        let pixels = |points: f64| (points * scale) as usize;
        settings.setWidth(pixels(window.area.width));
        settings.setHeight(pixels(window.area.height));
        settings.setScalesToFit(true);
        settings.setShowsCursor(false);
        settings.setIgnoreShadowsSingleWindow(true);
        SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(
            &filter,
            &settings,
            Some(&handler),
        );
    }
    answer.recv_timeout(REPLY).ok().flatten().ok_or(BridgeError::TargetUnavailable)
}

/// Membaca dan menghabiskan gambarnya. Pengenalnya bagian dari macOS dan bekerja tanpa jaringan.
fn read(shot: Shot, window: Area) -> Result<Vec<Line>, BridgeError> {
    let request = VNRecognizeTextRequest::new();
    request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
    // Yang dibaca harus yang tertulis, bukan kata terdekat di kamus.
    request.setUsesLanguageCorrection(false);
    let languages = [ns_string!("id-ID"), ns_string!("en-US")];
    request.setRecognitionLanguages(&NSArray::from_slice(&languages));
    // SAFETY: tanpa pilihan tambahan, jadi tidak ada isi kamus yang tipenya bisa salah.
    let handler = unsafe {
        VNImageRequestHandler::initWithCGImage_options(
            VNImageRequestHandler::alloc(),
            &shot.0,
            &NSDictionary::new(),
        )
    };
    let requests = NSArray::from_slice(&[&***request]);
    handler.performRequests_error(&requests).map_err(|_| BridgeError::Unreadable)?;
    let found = request.results().ok_or(BridgeError::Unreadable)?;
    let lines = found.iter().filter_map(|found| {
        let text = found.topCandidates(1).firstObject()?.string().to_string();
        // SAFETY: hanya membaca letaknya.
        let part = unsafe { found.boundingBox() };
        // Letaknya berupa pecahan yang dihitung dari sudut kiri bawah.
        let area = Area {
            x: window.x + part.origin.x * window.width,
            y: window.y + (1. - part.origin.y - part.size.height) * window.height,
            width: part.size.width * window.width,
            height: part.size.height * window.height,
        };
        Some(Line { text, area })
    });
    Ok(lines.collect())
}
