//! Desktop macOS yang sebenarnya. Tiap langkah memeriksa ulang aplikasinya sendiri, tanpa memercayai pemanggil.

use std::time::{Duration, Instant};

use cosmus_approval::{
    Action, App, ApprovedStep, Control, Document, Mark, Place, SeenApp, SeenElement, Signer, Standing,
    StartedStep, Way, is_same_page, is_same_site, standing,
};
use objc2::rc::autoreleasepool;

use crate::{
    BridgeError, Clarity, Desktop, FoundApp, OsSession, Outcome, Permission, is_same_file, macos,
    macos_apps as apps,
    macos_ax::{self, Screen, comes_true_within},
    macos_marker,
    macos_screen::{self, Eye, Reach},
};

#[derive(Debug, Default, Clone)]
pub struct NativeDesktop {
    /// Hanya diisi tes: identitas untuk proses bernomor itu, dan penanda tangan yang terlihat di OS.
    own: Option<(App, Signer, i32)>,
}

impl NativeDesktop {
    /// Desktop yang hanya mengenal jendela milik proses ini sendiri, dengan identitas `app` yang sekarang ditandatangani
    /// `signer`.
    #[cfg(feature = "test-support")]
    pub fn for_own_window(app: App, signer: Signer) -> Self {
        Self::for_process(app, signer, std::process::id())
    }

    /// Desktop yang hanya mengenal satu proses. Proses lain dibaca dan diklik seperti aplikasi sungguhan, dengan izin
    /// macOS yang sebenarnya.
    #[cfg(feature = "test-support")]
    pub fn for_process(app: App, signer: Signer, pid: u32) -> Self {
        Self { own: i32::try_from(pid).ok().map(|pid| (app, signer, pid)) }
    }

    #[cfg(feature = "test-support")]
    pub fn prefer_quick_reader(&self) {
        macos_screen::prefer_quick_reader();
    }

    /// Klik dan tombol yang sudah dihitung OS.
    #[cfg(feature = "test-support")]
    pub fn counted_input(&self) -> (u32, u32) {
        crate::macos_hand::counted()
    }

    /// Seolah orangnya menekan satu tombol. Tidak ada yang dikirim ke mana pun.
    #[cfg(feature = "test-support")]
    pub fn pretend_a_key(&self) {
        crate::macos_hand::pretend_a_key();
    }

    /// Jendelanya milik proses ini sendiri, jadi tidak butuh izin macOS.
    fn is_own_window(&self) -> bool {
        self.own.as_ref().is_some_and(|(.., pid)| u32::try_from(*pid) == Ok(std::process::id()))
    }

    fn look(&self, app: &App) -> Option<(SeenApp, Option<i32>)> {
        let Some((own, signer, pid)) = &self.own else { return apps::look(app) };
        let seen = SeenApp { signer: Some(signer.clone()), copies: 1, is_developer_tool: false };
        (own == app).then_some((seen, Some(*pid)))
    }

    /// PID aplikasi yang tepat satu, dari penanda tangan yang sama, dan tidak terlarang untuk aksi ini.
    fn verified(&self, app: &App, allows: impl Fn(Standing) -> bool) -> Result<i32, BridgeError> {
        let (seen, pid) = self.look(app).ok_or(BridgeError::AppChanged)?;
        if !allows(standing(app, seen.is_developer_tool)) {
            return Err(BridgeError::Forbidden);
        }
        if seen.copies > 1 {
            return Err(BridgeError::Ambiguous);
        }
        pid.filter(|_| seen.signer.as_ref() == Some(&app.signer)).ok_or(BridgeError::AppChanged)
    }

    fn screen(&self, app: &App, allows: impl Fn(Standing) -> bool) -> Result<Screen, BridgeError> {
        let pid = self.verified(app, allows)?;
        if self.permission() == Permission::Missing {
            return Err(BridgeError::PermissionMissing);
        }
        Screen::of(pid, self.reach(), standing(app, false) == Standing::Browser)
    }

    fn eye(&self, app: &App, allows: impl Fn(Standing) -> bool) -> Result<Eye, BridgeError> {
        let pid = self.verified(app, &allows)?;
        if self.screen_permission() == Permission::Missing {
            return Err(BridgeError::ScreenPermissionMissing);
        }
        Ok(Eye { pid, reach: self.reach(), screen: self.screen(app, allows).ok() })
    }

    fn reach(&self) -> Reach {
        #[cfg(feature = "test-support")]
        if self.is_own_window() {
            return Reach::OwnProcess;
        }
        Reach::Apps
    }

    fn act(&self, step: &StartedStep, may_go_on: &dyn Fn() -> bool) -> Result<Outcome, BridgeError> {
        let (app, action) = (&step.scope().step.target.app, &step.scope().step.action);
        let allows = |standing: Standing| standing.lets(action);
        match action {
            Action::OpenFile { file } => return self.open(app, file, may_go_on),
            Action::OpenUrl { address } => return self.open_page(app, address, may_go_on),
            _ => {}
        }
        if matches!(action, Action::Launch) {
            return match self.look(app) {
                Some((seen, _)) if seen.copies == 0 => {
                    if standing(app, seen.is_developer_tool) != Standing::Allowed {
                        return Err(BridgeError::Forbidden);
                    }
                    apps::launch(app, may_go_on)
                }
                // Sudah terbuka. Tidak ada yang perlu dilakukan.
                _ => self.verified(app, allows).map(|_| Outcome::Verified),
            };
        }
        let before = || {
            // Selama mencari kontrolnya, aplikasi itu bisa diganti dengan yang lain.
            self.verified(app, allows)?;
            if may_go_on() { Ok(()) } else { Err(BridgeError::Withdrawn) }
        };
        if action.is_on_screen() {
            self.eye(app, allows)?.act(action, step.spot(), &before)
        } else {
            self.screen(app, allows)?.act(action, &before)
        }
    }

    /// Terbukti bila sebuah jendela aplikasinya menyebut berkas itu sebagai dokumennya.
    fn open(&self, app: &App, file: &Document, may_go_on: &dyn Fn() -> bool) -> Result<Outcome, BridgeError> {
        let (seen, _) = self.look(app).ok_or(BridgeError::AppChanged)?;
        if standing(app, seen.is_developer_tool) != Standing::Allowed {
            return Err(BridgeError::Forbidden);
        }
        if seen.copies > 1 {
            return Err(BridgeError::Ambiguous);
        }
        let (outcome, pid) = apps::open_file(app, file, may_go_on)?;
        let Some(pid) = pid else { return Ok(outcome) };
        let screen = Screen::of(pid, self.reach(), false).ok();
        let is_shown = screen.is_some_and(|screen| comes_true_within(SHOWN, || screen.shows(&file.path)));
        Ok(if is_shown { Outcome::Verified } else { Outcome::Uncertain })
    }

    /// Terbukti bila sebuah jendela browsernya menampilkan alamat itu. Browser yang belum berjalan ikut dibuka.
    fn open_page(
        &self,
        app: &App,
        address: &str,
        may_go_on: &dyn Fn() -> bool,
    ) -> Result<Outcome, BridgeError> {
        let (seen, pid) = self.look(app).ok_or(BridgeError::AppChanged)?;
        if standing(app, seen.is_developer_tool) != Standing::Browser {
            return Err(BridgeError::Forbidden);
        }
        if seen.copies > 1 {
            return Err(BridgeError::Ambiguous);
        }
        let pages = |pid| {
            let screen = Screen::of(pid, self.reach(), true).ok();
            screen.map(|screen| screen.pages()).unwrap_or_default()
        };
        let before = pid.map(pages).unwrap_or_default();
        let (outcome, pid) = apps::open_page(app, address, may_go_on)?;
        let Some(pid) = pid else { return Ok(outcome) };
        let is_shown = comes_true_within(SHOWN, || has_arrived(address, &before, &pages(pid)));
        Ok(if is_shown { Outcome::Verified } else { Outcome::Uncertain })
    }
}

/// Alamatnya tampil, atau dialihkan ke halaman lain di situs yang sama. Halaman yang sudah tampil sebelumnya tidak
/// membuktikan pengalihan.
fn has_arrived(address: &str, before: &[String], now: &[String]) -> bool {
    now.iter().any(|page| {
        is_same_page(address, page) || (is_same_site(address, page) && !before.iter().any(|old| old == page))
    })
}

/// Dokumen besar bisa lama terbuka. Lewat dari ini hasilnya tidak pasti.
const SHOWN: Duration = Duration::from_secs(15);

const fn anyone(standing: Standing) -> bool {
    !matches!(standing, Standing::Blocked)
}

impl Desktop for NativeDesktop {
    fn permission(&self) -> Permission {
        if self.is_own_window() { Permission::Granted } else { macos_ax::permission() }
    }

    fn request_permission(&self) {
        macos_ax::request_permission();
    }

    fn screen_permission(&self) -> Permission {
        if self.is_own_window() { Permission::Granted } else { macos_screen::permission() }
    }

    fn request_screen_permission(&self) {
        macos_screen::request_permission();
    }

    fn input_permission(&self) -> Permission {
        if self.is_own_window() { Permission::Granted } else { crate::macos_hand::permission() }
    }

    fn check_reader(&self) -> Result<Clarity, BridgeError> {
        autoreleasepool(|_| macos_screen::check_reader())
    }

    fn session(&self) -> OsSession {
        macos::os_session()
    }

    fn running(&self) -> Vec<FoundApp> {
        autoreleasepool(|_| apps::running())
    }

    fn app(&self, app: &App) -> Option<SeenApp> {
        autoreleasepool(|_| self.look(app).map(|(seen, _)| seen))
    }

    fn element(&self, app: &App, action: &Action) -> Option<SeenElement> {
        if let Action::OpenFile { file } = action {
            return Some(SeenElement { matches: 1, can_do: is_same_file(file), ..SeenElement::default() });
        }
        let allows = |standing: Standing| standing.lets(action);
        autoreleasepool(|_| {
            if action.is_on_screen() {
                self.eye(app, allows).ok()?.see(action).ok()
            } else {
                self.screen(app, allows).ok()?.see(action).ok()
            }
        })
    }

    fn controls(&self, app: &App) -> Result<Vec<Control>, BridgeError> {
        autoreleasepool(|_| self.screen(app, anyone)?.controls())
    }

    fn marks(&self, app: &App) -> Result<Vec<Mark>, BridgeError> {
        autoreleasepool(|_| self.eye(app, anyone)?.marks())
    }

    fn talks(&self, app: &App) -> Result<Vec<Mark>, BridgeError> {
        autoreleasepool(|_| self.eye(app, anyone)?.talks())
    }

    fn picture(&self, app: &App) -> Result<Vec<u8>, BridgeError> {
        autoreleasepool(|_| {
            let eye = self.eye(app, anyone)?;
            // Halaman web di dalam aplikasi biasa juga bisa memuat kolom rahasia, jadi isinya ikut diperiksa.
            let screen = Screen::of(eye.pid, self.reach(), true)?;
            Eye { screen: Some(screen), ..eye }.picture()
        })
    }

    fn point(&self, app: &App, action: &Action) -> Result<(), BridgeError> {
        macos_marker::hide();
        let words = match action {
            Action::Invoke { .. } | Action::ScreenPress { .. } => "Tekan ini",
            Action::SetText { .. } => "Isi ini",
            Action::ScreenType { place: Place::On, .. } => "Isi di sini",
            Action::ScreenType { place: Place::Right, .. } => "Isi di kanannya",
            Action::ScreenType { place: Place::Below, .. } => "Isi di bawahnya",
            Action::ScreenScroll { way: Way::Up, .. } => "Gulir ke atas",
            Action::ScreenScroll { way: Way::Down, .. } => "Gulir ke bawah",
            _ => return Err(BridgeError::Unsupported),
        };
        let area = autoreleasepool(|_| match action.control() {
            Some(control) => self.screen(app, |standing| standing.lets(action))?.area_of(control),
            None => self.eye(app, |standing| standing.lets(action))?.area_of(action),
        })?;
        if macos_marker::show(area, words) { Ok(()) } else { Err(BridgeError::TargetUnavailable) }
    }

    fn unpoint(&self) {
        macos_marker::hide();
    }

    fn perform(&self, step: ApprovedStep, may_go_on: &dyn Fn() -> bool) -> Outcome {
        let Some(step) = step.start(Instant::now()) else {
            return Outcome::NotDone(BridgeError::Withdrawn);
        };
        let may_go_on =
            || step.is_current_at(Instant::now()) && self.session() == OsSession::Interactive && may_go_on();
        if !may_go_on() {
            return Outcome::NotDone(BridgeError::Withdrawn);
        }
        autoreleasepool(|_| self.act(&step, &may_go_on).unwrap_or_else(Outcome::NotDone))
    }
}

#[cfg(test)]
mod tests {
    use super::has_arrived;

    /// T154: halaman yang sudah tampil sebelumnya tidak membuktikan bahwa alamatnya baru saja terbuka.
    #[test]
    fn a_redirect_is_proven_only_by_a_page_that_was_not_there() {
        let asked = "https://toko.contoh.id/masuk";
        let pages = |pages: &[&str]| pages.iter().map(|page| (*page).to_owned()).collect::<Vec<_>>();
        let (home, bank) = ("https://www.toko.contoh.id/beranda", "https://bank.contoh.id/");
        for (before, now, is_shown) in [
            (pages(&[]), pages(&[asked]), true),
            (pages(&[asked]), pages(&[asked]), true),
            (pages(&[bank]), pages(&[bank, home]), true),
            (pages(&[home]), pages(&[home]), false),
            (pages(&[]), pages(&[bank]), false),
            (pages(&[]), pages(&[]), false),
        ] {
            assert_eq!(has_arrived(asked, &before, &now), is_shown, "{before:?} {now:?}");
        }
    }
}
