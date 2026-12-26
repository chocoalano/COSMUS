//! Warna dan ukuran dari SSO-AUTH, `resources/css/app.css`. Nilainya ditulis sama seperti di sana, dalam oklch.
//!
//! [`LIGHT`] dan [`DARK`] adalah token itu sendiri, dan dipakai utuh saat jendelanya solid. Di atas jendela tembus
//! pandang dipakai [`GLASS_LIGHT`] dan [`GLASS_DARK`], yang kepekatannya dipilih supaya teksnya tetap terbaca di atas
//! wallpaper hitam maupun putih. `tests/tema.rs` menghitungnya.
//!
//! Profil uji coba memakai [`PILOT_DARK`] dan [`PILOT_LIGHT`], yang diturunkan dari layar perkenalan.

use std::{cell::Cell, sync::LazyLock};

use cosmus_app_core::Theme;
use gpui::{BoxShadow, Hsla, Rgba, WindowAppearance, px};

/// Tombol dan kolom isian, `--radius-md`.
pub const RADIUS_BUTTON: f32 = 12.;
/// Pesan dan bidang di dalam kartu, `--radius-lg`.
pub const RADIUS_INSET: f32 = 14.;
/// Kartu, `--radius-xl`.
pub const RADIUS_PANEL: f32 = 18.;

#[cfg(target_os = "macos")]
pub const MONO: &str = "Menlo";
#[cfg(target_os = "windows")]
pub const MONO: &str = "Consolas";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub const MONO: &str = "DejaVu Sans Mono";

/// Nama field mengikuti nama token di SSO-AUTH, kecuali yang diberi keterangan.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub is_dark: bool,
    /// Bidangnya sudah pekat, jadi yang harus dibaca sebelum disetujui tidak perlu palet lain.
    pub is_solid: bool,
    /// Tombol berbentuk pil dengan huruf terminal, seperti di layar perkenalan.
    pub is_terminal: bool,
    pub background: Rgba,
    pub foreground: Rgba,
    pub card: Rgba,
    pub primary: Rgba,
    /// `chart-5` di tema terang dan `chart-4` di tema gelap. `primary/80` milik SSO-AUTH membuat teksnya kurang
    /// terbaca.
    pub primary_hover: Rgba,
    pub primary_foreground: Rgba,
    pub muted: Rgba,
    pub muted_foreground: Rgba,
    pub destructive: Rgba,
    pub border: Rgba,
    pub input: Rgba,
    pub sidebar: Rgba,
    /// `sidebar-primary`. Token `ring` terlalu pucat untuk satu-satunya penanda fokus.
    pub focus: Rgba,
    /// `emerald-600` dan `emerald-500` dari Tailwind.
    pub success: Rgba,
    /// `amber-600` dan `amber-500` dari Tailwind.
    pub warning: Rgba,
    /// Latar tombol dan baris saat disentuh.
    pub hovered: Rgba,
    /// Lembar isi halaman, di atas `sidebar` yang melapisi seluruh jendela.
    pub page: Rgba,
    /// Selalu solid. Untuk yang melayang di atas isi lain, karena GPUI tidak bisa mengaburkan yang di bawahnya.
    pub raised: Rgba,
    /// Pantulan cahaya di tepi atas kaca.
    pub rim: Rgba,
    pub shade: Rgba,
    /// Cahaya di belakang kartu.
    pub aurora: Rgba,
}

const CLEAR: Rgba = Rgba { r: 0., g: 0., b: 0., a: 0. };

const fn black(alpha: f32) -> Rgba {
    Rgba { a: alpha, ..CLEAR }
}

const fn white(alpha: f32) -> Rgba {
    Rgba { r: 1., g: 1., b: 1., a: alpha }
}

pub static LIGHT: LazyLock<Palette> = LazyLock::new(|| Palette {
    is_dark: false,
    is_solid: true,
    is_terminal: false,
    background: oklch(1., 0., 0., 1.),
    foreground: oklch(0.145, 0., 0., 1.),
    card: oklch(1., 0., 0., 1.),
    primary: oklch(0.508, 0.118, 165.612, 1.),
    primary_hover: oklch(0.432, 0.095, 166.913, 1.),
    primary_foreground: oklch(0.979, 0.021, 166.113, 1.),
    muted: oklch(0.97, 0., 0., 1.),
    muted_foreground: oklch(0.556, 0., 0., 1.),
    destructive: oklch(0.577, 0.245, 27.325, 1.),
    border: oklch(0.922, 0., 0., 1.),
    input: oklch(0.922, 0., 0., 1.),
    sidebar: oklch(0.985, 0., 0., 1.),
    focus: oklch(0.596, 0.145, 163.225, 1.),
    success: oklch(0.596, 0.145, 163.225, 1.),
    warning: oklch(0.666, 0.179, 58.318, 1.),
    hovered: oklch(0.97, 0., 0., 1.),
    page: oklch(1., 0., 0., 1.),
    raised: oklch(1., 0., 0., 1.),
    rim: CLEAR,
    shade: black(0.04),
    aurora: CLEAR,
});

pub static DARK: LazyLock<Palette> = LazyLock::new(|| Palette {
    is_dark: true,
    is_solid: true,
    is_terminal: false,
    background: oklch(0.145, 0., 0., 1.),
    foreground: oklch(0.985, 0., 0., 1.),
    card: oklch(0.205, 0., 0., 1.),
    primary: oklch(0.432, 0.095, 166.913, 1.),
    primary_hover: oklch(0.508, 0.118, 165.612, 1.),
    primary_foreground: oklch(0.979, 0.021, 166.113, 1.),
    muted: oklch(0.269, 0., 0., 1.),
    muted_foreground: oklch(0.708, 0., 0., 1.),
    destructive: oklch(0.704, 0.191, 22.216, 1.),
    border: oklch(1., 0., 0., 0.1),
    input: oklch(1., 0., 0., 0.15),
    sidebar: oklch(0.205, 0., 0., 1.),
    focus: oklch(0.696, 0.17, 162.48, 1.),
    success: oklch(0.696, 0.17, 162.48, 1.),
    warning: oklch(0.769, 0.188, 70.08, 1.),
    hovered: oklch(0.269, 0., 0., 1.),
    page: oklch(0.145, 0., 0., 1.),
    raised: oklch(0.205, 0., 0., 1.),
    rim: CLEAR,
    shade: black(0.2),
    aurora: CLEAR,
});

/// Teks dan penandanya lebih gelap daripada di [`LIGHT`], karena wallpaper gelap ikut terlihat di belakangnya.
/// Nilainya dari Tailwind: `neutral-700`, `emerald-800`, `amber-800`, dan `red-700`.
pub static GLASS_LIGHT: LazyLock<Palette> = LazyLock::new(|| Palette {
    is_solid: false,
    background: white(0.6),
    card: white(0.58),
    muted: black(0.045),
    muted_foreground: oklch(0.371, 0., 0., 1.),
    destructive: oklch(0.505, 0.213, 27.518, 1.),
    border: black(0.09),
    input: black(0.13),
    sidebar: oklch(0.985, 0., 0., 0.76),
    focus: oklch(0.432, 0.095, 166.913, 1.),
    success: oklch(0.432, 0.095, 166.913, 1.),
    warning: oklch(0.473, 0.137, 46.201, 1.),
    hovered: black(0.08),
    page: white(0.46),
    rim: white(0.9),
    shade: black(0.05),
    aurora: oklch(0.596, 0.145, 163.225, 0.1),
    ..*LIGHT
});

/// `neutral-300`, `emerald-400`, `amber-400`, dan `red-300`.
pub static GLASS_DARK: LazyLock<Palette> = LazyLock::new(|| Palette {
    is_solid: false,
    background: white(0.07),
    card: oklch(0.269, 0., 0., 0.5),
    muted: white(0.07),
    muted_foreground: oklch(0.87, 0., 0., 1.),
    destructive: oklch(0.808, 0.114, 19.571, 1.),
    border: white(0.1),
    input: white(0.16),
    sidebar: oklch(0.175, 0., 0., 0.78),
    focus: oklch(0.765, 0.177, 163.223, 1.),
    success: oklch(0.765, 0.177, 163.223, 1.),
    warning: oklch(0.828, 0.189, 84.429, 1.),
    hovered: white(0.13),
    page: oklch(0.145, 0., 0., 0.5),
    rim: white(0.14),
    shade: black(0.22),
    aurora: oklch(0.696, 0.17, 162.48, 0.1),
    ..*DARK
});

/// Hanya untuk perkenalan sistem. Tidak berasal dari SSO-AUTH, dan tidak dipakai di area kerja.
pub static NEON: LazyLock<Palette> = LazyLock::new(|| {
    let green = Rgba { r: 0., g: 1., b: 65. / 255., a: 1. };
    let deep = Rgba { r: 5. / 255., g: 5. / 255., b: 5. / 255., a: 1. };
    Palette {
        is_solid: false,
        background: white(0.05),
        foreground: white(1.),
        card: Rgba { r: 0.02, g: 0.055, b: 0.03, a: 0.84 },
        primary: green,
        primary_hover: Rgba { r: 77. / 255., g: 1., b: 121. / 255., a: 1. },
        primary_foreground: deep,
        muted: white(0.08),
        muted_foreground: Rgba { r: 160. / 255., g: 210. / 255., b: 171. / 255., a: 1. },
        border: Rgba { a: 0.3, ..green },
        input: white(0.14),
        sidebar: deep,
        focus: green,
        success: green,
        hovered: white(0.1),
        page: deep,
        raised: deep,
        rim: white(0.12),
        shade: black(0.4),
        aurora: Rgba { a: 0.05, ..green },
        ..*DARK
    }
});

/// Layar perkenalan untuk dibaca lama: hijau yang sama di atas bidang yang pekat, tanpa hujan di belakangnya.
pub static PILOT_DARK: LazyLock<Palette> = LazyLock::new(|| Palette {
    is_solid: true,
    is_terminal: true,
    background: solid(0x0B150F),
    foreground: solid(0xF1FAF3),
    card: solid(0x08100B),
    muted: solid(0x102016),
    border: Rgba { a: 0.24, ..NEON.focus },
    input: Rgba { a: 0.34, ..NEON.focus },
    hovered: solid(0x173021),
    page: solid(0x050505),
    sidebar: solid(0x060B08),
    raised: solid(0x0A140E),
    rim: CLEAR,
    shade: Rgba { a: 0.05, ..NEON.focus },
    ..*NEON
});

/// Pasangan terangnya, untuk ruangan yang terang. Hijaunya digelapkan sampai terbaca di atas putih.
pub static PILOT_LIGHT: LazyLock<Palette> = LazyLock::new(|| Palette {
    is_terminal: true,
    foreground: solid(0x08150D),
    primary: solid(0x007A2B),
    primary_hover: solid(0x00601F),
    primary_foreground: solid(0xF3FFF6),
    muted: solid(0xEAF4ED),
    muted_foreground: solid(0x46604F),
    border: Rgba { a: 0.2, ..solid(0x007A2B) },
    input: Rgba { a: 0.32, ..solid(0x007A2B) },
    sidebar: solid(0xF1F8F3),
    focus: solid(0x00862F),
    success: solid(0x00862F),
    hovered: solid(0xDDEEE2),
    page: solid(0xFAFDFB),
    shade: Rgba { a: 0.05, ..solid(0x007A2B) },
    aurora: CLEAR,
    ..*LIGHT
});

fn solid(hex: u32) -> Rgba {
    gpui::rgb(hex)
}

thread_local! {
    static CURRENT: Cell<Palette> = Cell::new(*LIGHT);
}

/// Warna yang sedang dipakai. Semua layar digambar di satu thread, sesudah [`apply`].
pub fn now() -> Palette {
    CURRENT.get()
}

pub fn apply(palette: &Palette) {
    CURRENT.set(*palette);
}

/// `is_glass` bila desktop terlihat di belakang jendelanya.
pub fn palette(choice: Theme, system: WindowAppearance, is_glass: bool) -> &'static Palette {
    let is_dark = match choice {
        Theme::Light => false,
        Theme::Dark => true,
        Theme::System => matches!(system, WindowAppearance::Dark | WindowAppearance::VibrantDark),
    };
    if cfg!(feature = "pilot") {
        return if is_dark { &PILOT_DARK } else { &PILOT_LIGHT };
    }
    match (is_dark, is_glass) {
        (false, false) => &LIGHT,
        (true, false) => &DARK,
        (false, true) => &GLASS_LIGHT,
        (true, true) => &GLASS_DARK,
    }
}

/// Menyusun bagian yang tidak boleh tembus pandang, yaitu yang harus dibaca sebelum disetujui.
pub fn solidly<T>(draw: impl FnOnce() -> T) -> T {
    let before = now();
    if before.is_solid {
        return draw();
    }
    apply(if before.is_dark { &DARK } else { &LIGHT });
    let drawn = draw();
    apply(&before);
    drawn
}

/// Bayangan lembut di bawah kaca, dan pantulan cahaya di tepi atasnya.
pub fn lift(drop: f32) -> Vec<BoxShadow> {
    let palette = now();
    let shade = BoxShadow::new(px(0.), px(drop / 3.), palette.shade.into()).blur_radius(px(drop));
    vec![shade, BoxShadow::new(px(0.), px(2.), palette.rim.into()).inset()]
}

pub fn glow(color: Rgba, alpha: f32, blur: f32) -> BoxShadow {
    let color: Hsla = Rgba { a: alpha, ..color }.into();
    BoxShadow::new(px(0.), px(0.), color).blur_radius(px(blur))
}

/// Rumus CSS Color 4. Warna di luar sRGB dipotong per kanal.
pub fn oklch(lightness: f32, chroma: f32, hue: f32, alpha: f32) -> Rgba {
    let (b, a) = hue.to_radians().sin_cos();
    let (a, b) = (chroma * a, chroma * b);
    let l = (lightness + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m = (lightness - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s = (lightness - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    let encode = |linear: f32| {
        let linear = linear.clamp(0., 1.);
        if linear <= 0.003_130_8 { linear * 12.92 } else { 1.055 * linear.powf(1. / 2.4) - 0.055 }
    };
    Rgba {
        r: encode(4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s),
        g: encode(-1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s),
        b: encode(-0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s),
        a: alpha,
    }
}
