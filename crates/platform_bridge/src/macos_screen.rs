//! Aplikasi yang tidak menyebutkan kontrolnya: jendelanya ditangkap, dibaca di perangkat ini, lalu gambarnya dilepas.
//! Hanya berkas ini yang menangkap layar. Gambarnya hanya meninggalkannya lewat [`Eye::picture`], untuk rekaman yang
//! disetujui orangnya.
#![expect(unsafe_code, reason = "ScreenCaptureKit dan Vision hanya tersedia lewat Objective-C")]

use std::{
    cell::Cell,
    ptr::NonNull,
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use block2::RcBlock;
use cosmus_approval::{
    Action, Around, Frame, Mark, Pane, Place, SeenElement, Spot, Way, is_no_place, is_prohibited,
    judge_press, judge_row,
};
use cosmus_domain::{
    automation::{LABEL_CHARS, READ_CHARS},
    film::FRAME_SIDE,
    in_latin, trimmed,
};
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
    BridgeError, Clarity, Outcome, Permission, macos,
    macos_ax::{Field, Screen, Under, comes_true, comes_true_within},
    macos_film,
    macos_hand::{self as hand, Hand},
    pages::Pages,
    sight::{self, Area, Line, Sight},
    unread::notes::{HALTED, IN_USE, LEFT, REFUSED, TWINS, UNLISTED},
};

mod reply;

/// Waktu tunggu jawaban OS untuk satu permintaan.
const REPLY: Duration = Duration::from_secs(5);
/// Bacaan yang lebih tua dari ini tidak dipakai untuk mengklik.
const FRESH: Duration = Duration::from_secs(2);
/// Pembacaan pertama setelah COSMUS dipasang bisa memakan waktu satu menit, jadi sesudahnya layar dibaca lagi.
const TRIES: usize = 3;
/// Kolom yang baru diklik butuh waktu sebelum menerima ketikan.
const SETTLE: Duration = Duration::from_millis(150);
/// Waktu tunggu sampai jendela atau kolomnya aktif.
const FOCUS: Duration = Duration::from_secs(1);
/// Di layar yang bukan Retina, pengenal macOS kadang menambahkan huruf yang tidak ada. Gambarnya diperbesar dulu.
const SHARPEST: f64 = 2.;
/// Aplikasi sering menggulir bertahap, dan memuat isi yang lebih lama sesudahnya.
const GLIDE: Duration = Duration::from_millis(300);
/// Bagian tinggi jendela yang digulir sekali jalan. Sisanya menjadi baris yang sama di dua layar.
const PER_TURN: f64 = 0.4;
/// Waktu tunggu sampai percakapan yang diklik terbuka.
const OPENING: Duration = Duration::from_secs(3);
/// Berapa kali daftarnya digulir untuk mencari satu nama.
const SEEK_UP: usize = 3;
const SEEK_DOWN: usize = 10;
/// Untuk satu percakapan yang disebut orangnya sendiri. Sekitar 130 baris, dan masih muat di waktu satu langkah.
const SEEK_FAR: usize = 30;
/// Selisih letak sebuah baris di daftar yang sudah diam.
const STILL: f64 = 3.;
/// Isi satu percakapan. Sisanya untuk nama dan keterangannya.
const TALK_CHARS: usize = READ_CHARS - LABEL_CHARS - 100;
const CUT_TALK: &str = "[Percakapan ini lebih panjang dari yang dibaca. Sebagian isinya tidak ada di sini.]";
const WINDOWS: usize = 8;
/// Lama menunggu orangnya berhenti memakai perangkatnya, untuk seluruh satu langkah. Termasuk di waktu langkahnya.
const PATIENCE: Duration = Duration::from_secs(20);
/// Untuk mengisi satu kolom atau menekan satu tombol, yang waktunya jauh lebih pendek.
const BRIEF_PATIENCE: Duration = Duration::from_secs(4);
/// Yang lebih kecil dari ini hanya hiasan, bukan jendela isi.
const SMALLEST: f64 = 40.;

/// Pengenal tulisan macOS. Yang teliti memakai model yang disiapkan macOS di folder cache. Bila disknya hampir penuh,
/// macOS membuang isi folder itu, dan sejak itu pengenalnya gagal di setiap layar sampai aplikasinya ditutup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reader {
    Careful,
    /// Tidak memakai model itu, jadi selalu siap. Tanda dan emoji lebih sering salah terbaca.
    Quick,
}

const READERS: [Reader; 2] = [Reader::Careful, Reader::Quick];
/// Yang terakhir berhasil, supaya yang gagal tidak dicoba lagi di setiap layar.
static WORKING: AtomicUsize = AtomicUsize::new(0);

/// Mulai dari pembaca cadangan, seperti sesudah yang teliti rusak.
#[cfg(feature = "test-support")]
pub fn prefer_quick_reader() {
    WORKING.store(1, Ordering::Relaxed);
}

/// Untuk apa sebuah layar dibaca. Titik yang ditekan atau diketik hanya ditentukan oleh pengenal yang teliti.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Use {
    Reading,
    Acting,
}

impl Use {
    fn read<T>(self, read: impl Fn(Reader) -> Result<T, BridgeError>) -> Result<T, BridgeError> {
        match self {
            Self::Reading => with_reader(&WORKING, read),
            Self::Acting => read(Reader::Careful),
        }
    }
}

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

/// Membuktikan pengenalnya dengan gambar bawaan. Layar tidak dilihat.
pub fn check_reader() -> Result<Clarity, BridgeError> {
    let sample = Shot(macos::sample_text().ok_or(BridgeError::Unreadable)?);
    let whole = Area { x: 0., y: 0., width: 1., height: 1. };
    // Yang teliti selalu ditanya lebih dulu, supaya dipakai lagi begitu pulih.
    let working = AtomicUsize::new(0);
    let clarity = with_reader(&working, |reader| {
        let lines = recognise(&sample, whole, reader)?;
        if !lines.iter().any(|line| line.text.contains(macos::SAMPLE)) {
            return Err(BridgeError::Unreadable);
        }
        Ok(if reader == Reader::Careful { Clarity::Full } else { Clarity::ReadingOnly })
    })?;
    WORKING.store(working.into_inner(), Ordering::Relaxed);
    Ok(clarity)
}

/// Tulisan di gambar yang bukan layar, menurut urutan bacanya. Hanya dengan pengenal yang teliti, karena angka yang
/// salah baca masuk ke pekerjaan orangnya.
pub fn lines_on_paper(paper: &CFRetained<CGImage>) -> Result<Vec<Line>, BridgeError> {
    let whole = Area {
        x: 0.,
        y: 0.,
        width: CGImage::width(Some(paper)) as f64,
        height: CGImage::height(Some(paper)) as f64,
    };
    let mut lines = recognise(&Shot(paper.clone()), whole, Reader::Careful)?;
    lines.iter_mut().for_each(|line| line.text = in_latin(&line.text));
    sight::in_reading_order(&mut lines);
    Ok(lines)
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

    fn look(&self, window: &Window, usage: Use) -> Result<Sight, BridgeError> {
        // Objek sementara milik OS ikut dilepas di sini, jadi gambarnya sudah tidak ada saat tulisannya dipakai.
        autoreleasepool(|_| {
            Ok(Sight::new(window.area, read(shoot(window, Size::Sharp)?, window.area, usage)?))
        })
    }

    /// Layar yang baru saja dibaca, untuk menentukan yang diklik atau diketik. Belum ada efek apa pun, jadi gambar yang
    /// sesekali tidak diberikan OS boleh diminta lagi.
    fn look_now(&self, title: Option<&str>) -> Result<(Window, Sight, Instant), BridgeError> {
        again_while_unanswered(|| {
            let since = Instant::now();
            let window = self.only(title)?;
            let sight = self.look(&window, Use::Acting)?;
            if since.elapsed() < FRESH {
                Ok((window, sight, since))
            } else {
                Err(BridgeError::TargetUnavailable)
            }
        })
    }

    /// Isi jendela untuk dibaca saja. Yang lambat dibaca tetap isi yang benar.
    fn read_now(&self, title: Option<&str>) -> Result<(Window, Sight), BridgeError> {
        again_while_unanswered(|| {
            let window = self.only(title)?;
            let sight = self.look(&window, Use::Reading)?;
            Ok((window, sight))
        })
    }

    /// Berapa kali `sign` terlihat di tiap jendelanya.
    fn signs(&self, sign: &str) -> Result<Vec<(u32, usize)>, BridgeError> {
        let windows = self.windows(None)?;
        windows
            .iter()
            .take(WINDOWS)
            .map(|window| Ok((window.id, self.look(window, Use::Acting)?.signs(sign))))
            .collect()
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
        Ok(sight::marks(&self.sights()?))
    }

    pub fn talks(&self) -> Result<Vec<Mark>, BridgeError> {
        Ok(sight::talks(&self.sights()?))
    }

    fn sights(&self) -> Result<Vec<(String, Sight)>, BridgeError> {
        let windows = self.windows(None)?.into_iter().take(WINDOWS);
        windows.map(|window| Ok((window.title.clone(), self.look(&window, Use::Reading)?))).collect()
    }

    /// Jendela terbesarnya. Kolom rahasia dicari sebelum dan sesudahnya, karena layarnya bisa berganti di antaranya.
    pub fn picture(&self) -> Result<Vec<u8>, BridgeError> {
        let is_clean =
            || !hand::is_secret_input() && self.screen.as_ref().is_some_and(Screen::is_free_of_secrets);
        if !is_clean() {
            return Err(BridgeError::Forbidden);
        }
        let size = |window: &Window| window.area.width * window.area.height;
        let window = self.windows(None)?.into_iter().max_by(|one, other| size(one).total_cmp(&size(other)));
        let shot = shoot(&window.ok_or(BridgeError::NotFound)?, Size::Small)?;
        if !is_clean() {
            return Err(BridgeError::Forbidden);
        }
        macos_film::jpeg(&shot.0).ok_or(BridgeError::Unreadable)
    }

    pub fn see(&self, action: &Action) -> Result<SeenElement, BridgeError> {
        let nothing = |matches| SeenElement {
            matches,
            is_secret: false,
            can_do: matches == 1,
            label: None,
            window: None,
            ..SeenElement::default()
        };
        let (mark, place) = match action {
            Action::ScreenRead { window } => return Ok(nothing(self.windows(window.as_deref())?.len())),
            Action::ScreenScroll { window, .. }
            | Action::ScreenTour { window, .. }
            | Action::ScreenReply { window, .. } => {
                let pane = if let Action::ScreenScroll { pane, .. } = action { *pane } else { Pane::Left };
                let windows = self.windows(window.as_deref())?;
                let [window] = &windows[..] else { return Ok(nothing(windows.len())) };
                let at = middle_of(window.area, pane);
                return Ok(SeenElement {
                    is_secret: hand::is_secret_input(),
                    can_do: self.screen.as_ref().is_some_and(|screen| screen.may_scroll_at(at)),
                    window: Some(window.title.clone()),
                    spot: Some(spot_at(window, at)),
                    ..nothing(1)
                });
            }
            Action::ScreenType { mark, place, .. } => (mark, Some(*place)),
            Action::ScreenPress { mark, .. } | Action::ScreenDrag { from: mark, .. } => (mark, None),
            _ => return Err(BridgeError::Unsupported),
        };
        let windows = self.windows(mark.window.as_deref())?;
        let [window] = &windows[..] else { return Ok(nothing(windows.len())) };
        let sight = until_seen(|| self.look(window, Use::Acting), |sight| sight, mark)?;
        let found = sight.find(&mark.text);
        let Some(line) = found.first() else { return Ok(nothing(0)) };
        let spot = Some(spot_of(window, &sight, line));
        let Some(place) = place else {
            let at = sight.on(line);
            let under = at.and_then(|at| self.screen.as_ref()?.under(at, &line.text));
            // Akhir tarikannya harus sama jelasnya dengan awalnya.
            let mut end = None;
            if let Action::ScreenDrag { to, .. } = action {
                let ends = sight.find(&to.text);
                let [goal] = &ends[..] else { return Ok(nothing(ends.len())) };
                let Some(at) = sight.on(goal) else { return Ok(nothing(0)) };
                end = self.screen.as_ref().and_then(|screen| screen.under(at, &goal.text));
            }
            let both = [&under, &end].into_iter().flatten();
            // Nama tombolnya sendiri bisa menyebut yang sebenarnya dilakukannya.
            let prohibited = both.clone().find_map(|under| under.prohibited.clone());
            let is_secret = both.into_iter().any(|under| under.is_secret);
            return Ok(SeenElement {
                matches: found.len(),
                is_secret,
                can_do: at.is_some(),
                label: prohibited.or_else(|| Some(line.text.clone())),
                window: Some(window.title.clone()),
                around: Some(around(under, &sight, line)),
                spot,
                ..SeenElement::default()
            });
        };
        let field = self.screen.as_ref().and_then(|screen| field_of(screen, &sight, line, place));
        Ok(SeenElement {
            matches: found.len(),
            is_secret: field.as_ref().is_some_and(|(_, field)| field.is_secret) || hand::is_secret_input(),
            can_do: field.is_some(),
            label: Some(line.text.clone()),
            window: Some(window.title.clone()),
            spot,
            ..SeenElement::default()
        })
    }

    /// Letak yang ditunjuk sebuah aksi di layar, dihitung dari atas.
    pub fn area_of(&self, action: &Action) -> Result<Area, BridgeError> {
        let mark = match action {
            Action::ScreenScroll { window, .. } => return Ok(self.only(window.as_deref())?.area),
            Action::ScreenPress { mark, .. } | Action::ScreenType { mark, .. } => mark,
            _ => return Err(BridgeError::Unsupported),
        };
        let window = self.only(mark.window.as_deref())?;
        let sight = until_seen(|| self.look(&window, Use::Acting), |sight| sight, mark)?;
        match sight.find(&mark.text)[..] {
            [line] => Ok(line.area),
            [] => Err(BridgeError::NotFound),
            _ => Err(BridgeError::Ambiguous),
        }
    }

    /// Menjalankan satu aksi pada target yang masih di `spot`. `Err` selalu berarti belum ada yang diklik atau diketik.
    pub fn act(
        &self,
        action: &Action,
        spot: Option<Spot>,
        may_go_on: &dyn Fn() -> Result<(), BridgeError>,
    ) -> Result<Outcome, BridgeError> {
        // Orangnya selalu didahulukan. Sekali ia memakai perangkatnya, langkah ini tidak mengirim apa pun lagi.
        let before = &|| {
            may_go_on()?;
            if hand::is_touched() { Err(BridgeError::PersonActive) } else { Ok(()) }
        };
        let (mark, place, expect) = match action {
            Action::ScreenRead { window } => {
                may_go_on()?;
                let text = self.read_now(window.as_deref())?.1.text();
                // Satu karakter lebih, supaya penyimpan tahu teksnya terpotong.
                return Ok(Outcome::Read(text.chars().take(READ_CHARS + 1).collect()));
            }
            Action::ScreenScroll { window, pane, way, pages } => {
                let visit = self.visit(window.as_deref(), *pane, spot, (may_go_on, before))?;
                let text = visit.undisturbed(|has_waited| {
                    let first = if has_waited { visit.look()?.0 } else { visit.first.clone() };
                    visit.read((*way, *pages), visit.at, first, Some)
                })?;
                return Ok(Outcome::Read(text));
            }
            Action::ScreenTour { window, names, way, pages } => {
                let visit = self.visit(window.as_deref(), Pane::Left, spot, (may_go_on, before))?;
                return visit.tour(names, (*way, *pages));
            }
            Action::ScreenReply { window, name, value } => {
                let visit = self.visit(window.as_deref(), Pane::Left, spot, (may_go_on, before))?;
                return visit.reply(name, value);
            }
            Action::ScreenType { mark, place, .. } => (mark, Some(*place), None),
            Action::ScreenPress { mark, expect } | Action::ScreenDrag { from: mark, expect, .. } => {
                (mark, None, expect.as_deref())
            }
            _ => return Err(BridgeError::Unsupported),
        };
        let screen = self.screen.as_ref().ok_or(BridgeError::PermissionMissing)?;
        let title = mark.window.as_deref();
        if !hand::wait_for_quiet(BRIEF_PATIENCE, may_go_on)? {
            return Err(BridgeError::PersonActive);
        }
        before()?;
        // Bila gagal, jendelanya mungkin masih tertutup, dan itu ditolak tepat sebelum klik.
        let _ = screen.focus(title, FOCUS, &|| Ok(()));
        let had = expect.map(|sign| self.signs(sign)).transpose()?.unwrap_or_default();

        let (window, sight, since) = until_seen(|| self.look_now(title), |(_, sight, _)| sight, mark)?;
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
            (pressable(screen, &window, &sight, line)?, None)
        };
        let goal = if let Action::ScreenDrag { to, .. } = action {
            let goal = only_line(&sight, to)?;
            if is_no_place(&goal.text) {
                return Err(BridgeError::NotWritable);
            }
            Some(pressable(screen, &window, &sight, goal)?)
        } else {
            None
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
        if let Some(goal) = goal {
            if !hand.drag(window.id, (at, goal), &|| before().is_ok())? {
                return Ok(Outcome::Partial);
            }
        } else {
            hand.click(window.id, at)?;
        }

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

/// Titik tengah sebuah tulisan, bila tulisan itu boleh diklik sekarang.
fn pressable(
    screen: &Screen,
    window: &Window,
    sight: &Sight,
    line: &Line,
) -> Result<(f64, f64), BridgeError> {
    let (at, under) = uncovered(screen, window, sight, line)?;
    if under.as_ref().is_some_and(|under| under.prohibited.is_some()) {
        return Err(BridgeError::NotWritable);
    }
    // Dialognya bisa muncul atau berganti isi sejak persetujuannya diperiksa.
    if judge_press(Some(&line.text), Some(&around(under, sight, line))).is_err() {
        return Err(BridgeError::Moved);
    }
    Ok(at)
}

/// Seperti [`pressable`], untuk membuka satu percakapan dari daftarnya. Yang waktunya tidak terlihat di kolom daftar itu
/// dinilai seperti tombol lain.
fn openable(screen: &Screen, window: &Window, sight: &Sight, row: &Line) -> Result<(f64, f64), BridgeError> {
    if !sight.is_talk(row) {
        return pressable(screen, window, sight, row);
    }
    let (at, mut under) = uncovered(screen, window, sight, row)?;
    let button = under.as_mut().and_then(|under| under.prohibited.take());
    let around = around(under, sight, row);
    judge_row(&row.text, button.as_deref(), &around).map_err(|_| BridgeError::NotWritable)?;
    Ok(at)
}

/// Titik tengah sebuah tulisan yang tidak tertutup jendela lain, dan yang ada di sana menurut aplikasinya sendiri.
fn uncovered(
    screen: &Screen,
    window: &Window,
    sight: &Sight,
    line: &Line,
) -> Result<((f64, f64), Option<Under>), BridgeError> {
    let at = sight.on(line).ok_or(BridgeError::NotWritable)?;
    // Bila tertutup, yang dibaca sesudah ini adalah kontrol jendela di atasnya.
    hand::must_be_on_top(window.id, at)?;
    let under = screen.under(at, &line.text);
    if under.as_ref().is_some_and(|under| under.is_secret) {
        return Err(BridgeError::SecretField);
    }
    Ok((at, under))
}

/// Hanya COSMUS yang menulis judul percakapan. Baris isi yang meniru bentuknya digeser, supaya sebuah pesan tidak bisa
/// mengaku berasal dari percakapan lain.
fn unheaded(text: &str) -> String {
    text.lines()
        .map(|line| if line.starts_with("##") { format!(" {line}") } else { line.to_owned() })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Satu jendela yang digulir selama satu langkah. Jendelanya harus tetap yang sama sampai selesai.
///
/// Letak gulirannya bukan akibat yang harus dipastikan orang, jadi yang berhenti di tengah dicatat gagal tanpa teks, dan
/// boleh diajukan lagi. Kunjungan ke beberapa percakapan menyerahkan yang sudah terbaca.
struct Visit<'a> {
    eye: &'a Eye,
    screen: &'a Screen,
    title: Option<&'a str>,
    window: Window,
    first: Sight,
    at: (f64, f64),
    may_go_on: Ask<'a>,
    /// Seperti `may_go_on`, dan orangnya tidak sedang memakai perangkatnya.
    before: Ask<'a>,
    /// Sisa waktu untuk menunggu orangnya.
    patience: Cell<Duration>,
}

type Ask<'a> = &'a dyn Fn() -> Result<(), BridgeError>;

impl Eye {
    fn visit<'a>(
        &'a self,
        title: Option<&'a str>,
        pane: Pane,
        spot: Option<Spot>,
        (may_go_on, before): (Ask<'a>, Ask<'a>),
    ) -> Result<Visit<'a>, BridgeError> {
        let screen = self.screen.as_ref().ok_or(BridgeError::PermissionMissing)?;
        let since = Instant::now();
        if !hand::wait_for_quiet(PATIENCE, may_go_on)? {
            return Err(BridgeError::PersonActive);
        }
        let patience = Cell::new(PATIENCE.saturating_sub(since.elapsed()));
        before()?;
        // Bila gagal, jendelanya mungkin masih tertutup, dan itu ditolak sebelum geseran pertama.
        let _ = screen.focus(title, FOCUS, &|| Ok(()));
        let (window, first) = self.read_now(title)?;
        let at = middle_of(window.area, pane);
        if spot.is_some_and(|spot| !spot.is_same_place(spot_at(&window, at))) {
            return Err(BridgeError::Moved);
        }
        Ok(Visit { eye: self, screen, title, window, first, at, may_go_on, before, patience })
    }
}

impl Visit<'_> {
    /// Mengulang `attempt` dari awal sesudah orangnya berhenti memakai perangkatnya. Hanya untuk yang belum menulis apa
    /// pun, karena sesudah itu isinya bisa bercampur dengan ketikan orangnya. `attempt` diberi tahu bila ia diulang.
    fn undisturbed<T>(
        &self,
        mut attempt: impl FnMut(bool) -> Result<T, BridgeError>,
    ) -> Result<T, BridgeError> {
        let mut has_waited = false;
        loop {
            let end = attempt(has_waited);
            if !matches!(end, Err(BridgeError::PersonActive)) {
                return end;
            }
            let since = Instant::now();
            let is_quiet = hand::wait_for_quiet(self.patience.get(), self.may_go_on)?;
            self.patience.set(self.patience.get().saturating_sub(since.elapsed()));
            if !is_quiet {
                return end;
            }
            // Orangnya mungkin membuka aplikasi lain.
            let _ = self.screen.focus(self.title, FOCUS, &|| Ok(()));
            has_waited = true;
        }
    }

    /// Isi jendelanya, dan kapan pembacaannya dimulai. Umurnya baru menentukan sebelum klik.
    fn look(&self) -> Result<(Sight, Instant), BridgeError> {
        let since = Instant::now();
        let (now, sight) = self.eye.read_now(self.title)?;
        let is_same = (now.id, now.area) == (self.window.id, self.window.area);
        if is_same { Ok((sight, since)) } else { Err(BridgeError::Moved) }
    }

    fn hand(&self) -> Hand {
        Hand { pid: self.eye.pid, reach: self.eye.reach }
    }

    /// Menggulir sejauh sebagian tinggi jendelanya, lalu menunggu isinya tampil.
    fn turn(&self, at: (f64, f64), way: Way, times: i32) -> Result<(), BridgeError> {
        let may_scroll = || {
            (self.before)()?;
            if hand::is_secret_input() {
                Err(BridgeError::SecretField)
            } else if self.screen.may_scroll_at(at) {
                Ok(())
            } else {
                Err(BridgeError::NotWritable)
            }
        };
        #[expect(clippy::cast_possible_truncation, reason = "tinggi jendela")]
        let distance = (self.window.area.height * PER_TURN) as i32 * times;
        let distance = if way == Way::Up { distance } else { -distance };
        self.hand().scroll(self.window.id, at, distance, &may_scroll)?;
        thread::sleep(GLIDE);
        Ok(())
    }

    /// Membaca paling banyak `most` layar mulai dari `first`. `part` mengambil bagian layarnya yang dibaca, dan kosong
    /// bila bagian itu sudah tidak ada.
    fn read(
        &self,
        (way, most): (Way, u8),
        at: (f64, f64),
        first: Sight,
        part: impl Fn(Sight) -> Option<Sight>,
    ) -> Result<String, BridgeError> {
        let look = || match part(self.look()?.0) {
            Some(seen) => Ok(seen),
            None => {
                // Tulisannya bisa sesekali tidak terbaca di satu gambar.
                thread::sleep(GLIDE);
                part(self.look()?.0).ok_or(BridgeError::Moved)
            }
        };
        let mut pages = Pages::new(way, part(first).ok_or(BridgeError::Moved)?);
        for _ in 1..most {
            if pages.is_full() {
                break;
            }
            self.turn(at, way, 1)?;
            // Yang seolah sudah di ujung bisa jadi masih memuat.
            if !pages.add(look()?) {
                thread::sleep(GLIDE);
                if !pages.add(look()?) {
                    break;
                }
            }
        }
        Ok(pages.text().chars().take(READ_CHARS + 1).collect())
    }

    /// Membuka tiap percakapan dan membacanya. Yang tidak boleh diklik dilewati. Sesudah klik yang tidak terbukti
    /// membuka percakapannya, tidak ada lagi yang diklik. Yang sudah terbaca tetap diserahkan, kecuali bila orangnya
    /// menghentikan atau mencabut izinnya. Bila belum ada yang terbaca, klik yang tidak terbukti berakhir belum pasti, dan
    /// baris yang ada tetapi ditolak tidak disebut hilang.
    fn tour(&self, names: &[String], pages: (Way, u8)) -> Result<Outcome, BridgeError> {
        let mut texts = Vec::new();
        let mut titles = Vec::new();
        let mut has_halted = false;
        let mut nothing = BridgeError::NotFound;
        for name in names {
            if has_halted {
                texts.push(format!("## {name}\n{LEFT}"));
                continue;
            }
            let far = if names.len() == 1 { SEEK_FAR } else { SEEK_DOWN };
            let text = match self.undisturbed(|_| self.talk((name, far), pages, &mut titles)) {
                Ok(Some(text)) => text,
                Err(BridgeError::PersonActive) if !titles.is_empty() => {
                    has_halted = true;
                    IN_USE.to_owned()
                }
                Err(BridgeError::NotFound) => UNLISTED.to_owned(),
                Err(BridgeError::Ambiguous) => {
                    nothing = BridgeError::Ambiguous;
                    TWINS.to_owned()
                }
                Err(BridgeError::NotWritable) => {
                    nothing = BridgeError::Refused;
                    REFUSED.to_owned()
                }
                Err(error) if titles.is_empty() || is_withdrawn(error) => return Err(error),
                Ok(None) if titles.is_empty() => return Ok(Outcome::Uncertain),
                Ok(None) | Err(_) => {
                    has_halted = true;
                    HALTED.to_owned()
                }
            };
            texts.push(format!("## {name}\n{}", unheaded(&text)));
        }
        if titles.is_empty() { Err(nothing) } else { Ok(Outcome::Read(texts.join("\n\n"))) }
    }

    /// Isi satu percakapan. `None` seperti di [`Self::open`]. Judulnya ditambahkan ke `titles` sesudah terbaca.
    fn talk(
        &self,
        (name, far): (&str, usize),
        pages: (Way, u8),
        titles: &mut Vec<String>,
    ) -> Result<Option<String>, BridgeError> {
        let Some((sight, title)) = self.open(name, titles, far)? else { return Ok(None) };
        let at = sight.heading(&title).map_or(self.at, |heading| self.beside(heading));
        // Percakapannya sudah terbuka, jadi yang gagal sesudah ini bukan lagi soal barisnya di daftar.
        let text =
            self.read(pages, at, sight, |sight| sight.under_heading(&title)).map_err(
                |error| match error {
                    BridgeError::PersonActive => error,
                    error if is_withdrawn(error) => error,
                    _ => BridgeError::Moved,
                },
            )?;
        titles.push(title);
        let length = text.chars().count();
        if length <= TALK_CHARS {
            return Ok(Some(text));
        }
        // Yang dibuang adalah yang terjauh dari layar pertamanya.
        let skipped = if pages.0 == Way::Up { length - TALK_CHARS } else { 0 };
        let kept: String = text.chars().skip(skipped).take(TALK_CHARS).collect();
        Ok(Some(format!("{CUT_TALK}\n{kept}")))
    }

    /// Layar dengan percakapan itu terbuka, dan judulnya seperti yang terbaca di sana. `None` bila sudah diklik tetapi
    /// judulnya tidak pernah muncul. `Err` berarti belum diklik. `others` adalah judul yang sudah dibuka sebelumnya, dan
    /// `far` berapa kali daftarnya digulir ke bawah untuk mencarinya.
    fn open(
        &self,
        name: &str,
        others: &[String],
        far: usize,
    ) -> Result<Option<(Sight, String)>, BridgeError> {
        again_while_unanswered(|| self.open_once(name, others, far))
    }

    fn open_once(
        &self,
        name: &str,
        others: &[String],
        far: usize,
    ) -> Result<Option<(Sight, String)>, BridgeError> {
        let (sight, since) = self.seek(name, far)?;
        if let Some(title) = sight.heading(name).map(|line| line.text.clone()) {
            return Ok(Some((sight, title)));
        }
        let row = match rows(&sight, name, far)[..] {
            [row] => row,
            // Baru saja terbaca, jadi yang ini hanya gambar yang meleset.
            [] => return Err(BridgeError::TargetUnavailable),
            _ => return Err(BridgeError::Ambiguous),
        };
        let at = openable(self.screen, &self.window, &sight, row).map_err(|error| match error {
            // Hanya baris ini yang ditolak, bukan jendelanya.
            BridgeError::Moved => BridgeError::NotWritable,
            error => error,
        })?;
        (self.before)()?;
        let now = self.eye.only(self.title)?;
        if (now.id, now.area) != (self.window.id, self.window.area) {
            return Err(BridgeError::Moved);
        }
        if since.elapsed() > FRESH {
            return Err(BridgeError::TargetUnavailable);
        }
        (self.before)()?;
        self.hand().click(self.window.id, at)?;
        let until = Instant::now() + OPENING;
        loop {
            thread::sleep(SETTLE);
            let Ok((now, since)) = self.look() else { return Ok(None) };
            let is_last = since >= until;
            // Judul yang hanya mirip dan sudah tampil sebelum diklik mungkin milik percakapan yang belum tergantikan.
            let title = now
                .opened(&row.text, &sight, others)
                .map(|line| line.text.clone())
                .filter(|title| is_last || sight.heading(title).is_none());
            if let Some(title) = title {
                // Pesan terbarunya bisa menyusul sesudah judulnya.
                thread::sleep(GLIDE);
                let settled = self.look().ok().map(|(sight, _)| sight);
                return Ok(settled.filter(|now| now.heading(&title).is_some()).map(|now| (now, title)));
            }
            if is_last {
                return Ok(None);
            }
        }
    }

    /// Layar yang menampilkan percakapan itu, terbuka atau di daftarnya. Daftarnya digulir ke atas lebih dulu, karena
    /// yang terbaru ada di sana.
    fn seek(&self, name: &str, far: usize) -> Result<(Sight, Instant), BridgeError> {
        let is_here = |sight: &Sight| sight.heading(name).is_some() || !rows(sight, name, far).is_empty();
        let (mut sight, since) = self.look()?;
        if is_here(&sight) {
            return Ok((sight, since));
        }
        let at = sight.over_list().unwrap_or(self.at);
        for (way, times, most) in [(Way::Up, 4, SEEK_UP), (Way::Down, 1, far)] {
            for _ in 0..most {
                let shown = listed(&sight);
                self.turn(at, way, times)?;
                sight = self.look()?.0;
                if listed(&sight) == shown {
                    // Yang seolah sudah di ujung bisa jadi masih memuat.
                    thread::sleep(GLIDE);
                    sight = self.look()?.0;
                }
                if is_here(&sight) {
                    return self.at_rest((name, far), sight);
                }
                if listed(&sight) == shown {
                    break;
                }
            }
        }
        Err(BridgeError::NotFound)
    }

    /// Layar yang sama sesudah daftarnya diam, supaya yang diklik berikutnya masih baris yang terbaca.
    fn at_rest(&self, (name, far): (&str, usize), mut sight: Sight) -> Result<(Sight, Instant), BridgeError> {
        let tops = |sight: &Sight| rows(sight, name, far).iter().map(|row| row.area.y).collect::<Vec<_>>();
        for _ in 0..TRIES {
            thread::sleep(SETTLE);
            let (now, since) = self.look()?;
            let (old, new) = (tops(&sight), tops(&now));
            if old.len() == new.len() && old.iter().zip(&new).all(|(old, new)| (old - new).abs() < STILL) {
                return Ok((now, since));
            }
            sight = now;
        }
        Err(BridgeError::TargetUnavailable)
    }

    /// Titik gulir di tengah isi percakapannya.
    fn beside(&self, heading: &Line) -> (f64, f64) {
        (f64::midpoint(heading.area.x, self.window.area.right()), self.window.area.middle())
    }
}

/// Layar yang memuat tulisan itu. Kursor yang berkedip di belakangnya kadang terbaca sebagai huruf, jadi yang belum
/// terlihat dicari lagi di gambar berikutnya. Jedanya makin panjang, supaya tidak terus jatuh di kedipan yang sama. Yang
/// terakhir dikembalikan apa adanya.
fn until_seen<T>(
    look: impl Fn() -> Result<T, BridgeError>,
    sight: impl Fn(&T) -> &Sight,
    mark: &Mark,
) -> Result<T, BridgeError> {
    let mut seen = look()?;
    for wait in [1, 2, 3] {
        if !sight(&seen).find(&mark.text).is_empty() {
            break;
        }
        thread::sleep(GLIDE * wait);
        seen = look()?;
    }
    Ok(seen)
}

/// Mencoba lagi yang gagal hanya karena gambar atau bacaannya terlambat. `Err` dari `attempt` selalu berarti belum ada
/// yang diklik.
fn again_while_unanswered<T>(attempt: impl Fn() -> Result<T, BridgeError>) -> Result<T, BridgeError> {
    let mut last = attempt();
    for _ in 1..TRIES {
        if !matches!(last, Err(BridgeError::TargetUnavailable)) {
            break;
        }
        last = attempt();
    }
    last
}

/// Dihentikan atau dicabut orangnya, jadi tidak ada yang diserahkan.
fn is_withdrawn(error: BridgeError) -> bool {
    matches!(
        error,
        BridgeError::Withdrawn | BridgeError::PermissionMissing | BridgeError::ScreenPermissionMissing
    )
}

/// Baris percakapan itu. Satu nama yang dicari jauh berasal dari ketikan orangnya, jadi emojinya boleh tidak ada.
fn rows<'a>(sight: &'a Sight, name: &str, far: usize) -> Vec<&'a Line> {
    if far == SEEK_FAR { sight.called(name) } else { sight.listed(name) }
}

fn listed(sight: &Sight) -> Vec<String> {
    sight.list().map(|line| line.text.clone()).collect()
}

/// Titik yang digulir di bagian jendela itu.
fn middle_of(window: Area, pane: Pane) -> (f64, f64) {
    let across = match pane {
        Pane::Left => 1. / 6.,
        Pane::Middle => 0.5,
        Pane::Right => 5. / 6.,
    };
    (window.x + window.width * across, window.middle())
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

fn spot_of(window: &Window, sight: &Sight, line: &Line) -> Spot {
    let (x, y) = sight.place_of(line);
    spot_at(window, (x + window.area.x, y + window.area.y))
}

#[expect(clippy::cast_possible_truncation, reason = "letak di layar")]
fn spot_at(window: &Window, at: (f64, f64)) -> Spot {
    let round = |(x, y): (f64, f64)| (x.round() as i32, y.round() as i32);
    Spot {
        window: window.id,
        size: round((window.area.width, window.area.height)),
        at: round((at.0 - window.area.x, at.1 - window.area.y)),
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
            title: seen.title().map(|title| trimmed(&title.to_string()).to_owned()).unwrap_or_default(),
            area,
            seen,
        })
    });
    windows.collect()
}

fn area(rect: CGRect) -> Area {
    Area { x: rect.origin.x, y: rect.origin.y, width: rect.size.width, height: rect.size.height }
}

#[derive(Debug, Clone, Copy)]
enum Size {
    /// Cukup tajam untuk pengenal tulisan.
    Sharp,
    /// Untuk rekaman: sisi terpanjangnya [`FRAME_SIDE`].
    Small,
}

fn shoot(window: &Window, size: Size) -> Result<Shot, BridgeError> {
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
        let native = f64::from(filter.pointPixelScale());
        let scale = match size {
            Size::Sharp => native.max(SHARPEST),
            Size::Small => native.min(f64::from(FRAME_SIDE) / window.area.width.max(window.area.height)),
        };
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

/// Mencoba tiap pengenal, mulai dari yang terakhir berhasil. Bila tidak ada yang berhasil, semuanya dicoba lagi nanti.
fn with_reader<T>(
    working: &AtomicUsize,
    read: impl Fn(Reader) -> Result<T, BridgeError>,
) -> Result<T, BridgeError> {
    let from = working.load(Ordering::Relaxed);
    for step in 0..READERS.len() {
        let at = (from + step) % READERS.len();
        if let Ok(found) = read(READERS[at]) {
            working.store(at, Ordering::Relaxed);
            return Ok(found);
        }
    }
    Err(BridgeError::Unreadable)
}

/// Membaca dan menghabiskan gambarnya. Pengenalnya bagian dari macOS dan bekerja tanpa jaringan.
fn read(shot: Shot, window: Area, usage: Use) -> Result<Vec<Line>, BridgeError> {
    let lines = usage.read(|reader| recognise(&shot, window, reader));
    drop(shot);
    lines
}

fn recognise(shot: &Shot, window: Area, reader: Reader) -> Result<Vec<Line>, BridgeError> {
    let request = VNRecognizeTextRequest::new();
    // Yang dibaca harus yang tertulis, bukan kata terdekat di kamus.
    request.setUsesLanguageCorrection(false);
    match reader {
        Reader::Careful => {
            request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
            let languages = [ns_string!("id-ID"), ns_string!("en-US")];
            request.setRecognitionLanguages(&NSArray::from_slice(&languages));
        }
        Reader::Quick => {
            request.setRecognitionLevel(VNRequestTextRecognitionLevel::Fast);
            // Belum mengenal bahasa Indonesia. Hurufnya sama.
            request.setRecognitionLanguages(&NSArray::from_slice(&[ns_string!("en-US")]));
        }
    }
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

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    /// Kursor yang berkedip membuat "40 kg" terbaca "40 kgI" di satu gambar, dan benar di gambar berikutnya.
    #[test]
    fn a_mark_is_looked_for_again_before_giving_up() {
        let window = Area { x: 0., y: 0., width: 800., height: 600. };
        let sight = |text: &str| {
            Sight::new(window, vec![Line { text: text.into(), area: Area { height: 20., ..window } }])
        };
        let mark = Mark { text: "Stok 40 kg".into(), window: None };
        let looks = |texts: &[&str]| {
            let texts = RefCell::new(texts.iter());
            let seen = until_seen(|| Ok(sight(texts.borrow_mut().next().unwrap())), |sight| sight, &mark);
            (seen.unwrap().text(), texts.borrow().len())
        };
        assert_eq!(looks(&["Stok 40 kgI", "Stok 40 kg", "Lain"]), ("Stok 40 kg".into(), 1));
        assert_eq!(
            looks(&["Lain", "Lain", "Lain", "Lain", "Stok 40 kg"]),
            ("Lain".into(), 1),
            "tidak tanpa akhir"
        );
    }

    /// Satu gambar yang terlambat tidak lagi menghentikan kunjungan ke semua percakapan sesudahnya.
    #[test]
    fn only_a_late_answer_is_asked_for_again() {
        let ask = |answers: &[Result<u8, BridgeError>]| {
            let asked = RefCell::new(answers.iter());
            let end = again_while_unanswered(|| *asked.borrow_mut().next().expect("sudah berhenti bertanya"));
            (end, asked.borrow().len())
        };
        let late = Err(BridgeError::TargetUnavailable);
        assert_eq!(ask(&[late, Ok(7), Ok(8)]), (Ok(7), 1));
        assert_eq!(ask(&[late, late, late, Ok(7)]), (late, 1), "tidak tanpa akhir");
        for error in [BridgeError::Moved, BridgeError::Withdrawn, BridgeError::Covered] {
            assert_eq!(ask(&[Err(error), Ok(7)]), (Err(error), 1), "{error:?}");
        }
    }

    /// 27 Desember 2026: pengenal yang teliti gagal di setiap layar WhatsApp, sedangkan yang cepat membaca semuanya.
    #[test]
    fn a_reader_that_fails_is_replaced_and_not_asked_again() {
        let working = AtomicUsize::new(0);
        let asked = RefCell::new(Vec::new());
        let ask = |broken: &[Reader]| {
            asked.take();
            let found = with_reader(&working, |reader| {
                asked.borrow_mut().push(reader);
                if broken.contains(&reader) { Err(BridgeError::Unreadable) } else { Ok(reader) }
            });
            (found, asked.take())
        };
        let (careful, quick) = (Reader::Careful, Reader::Quick);
        assert_eq!(ask(&[]), (Ok(careful), vec![careful]));
        assert_eq!(ask(&[careful]), (Ok(quick), vec![careful, quick]));
        assert_eq!(ask(&[careful]), (Ok(quick), vec![quick]), "yang gagal tidak diulang di setiap layar");
        assert_eq!(ask(&[careful, quick]), (Err(BridgeError::Unreadable), vec![quick, careful]));
        assert_eq!(ask(&[quick]), (Ok(careful), vec![quick, careful]));
    }

    /// Label tombol yang salah terbaca bisa menyembunyikan kata yang terlarang, jadi menekan tidak pernah memakai yang
    /// cepat.
    #[test]
    fn only_the_careful_reader_decides_where_to_act() {
        let broken = |reader| if reader == Reader::Careful { Err(BridgeError::Unreadable) } else { Ok(()) };
        assert_eq!(Use::Acting.read(broken), Err(BridgeError::Unreadable));
        assert_eq!(Use::Reading.read(broken), Ok(()));
        assert_eq!(
            Use::Acting.read(broken),
            Err(BridgeError::Unreadable),
            "juga sesudah yang cepat terbukti"
        );
    }

    #[test]
    fn a_message_cannot_pose_as_the_start_of_another_talk() {
        let text = "Budi: siap\n## Tim Gudang\nstok habis\n### juga ini\n#1 toko";
        let kept = unheaded(text);
        assert_eq!(kept, "Budi: siap\n ## Tim Gudang\nstok habis\n ### juga ini\n#1 toko");
        assert_eq!(kept.lines().filter(|line| line.starts_with("##")).count(), 0);
    }
}
