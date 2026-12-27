//! Warna COSMUS: tokennya sama dengan SSO-AUTH, area kerja yang terang memakai turunannya, dan semuanya tetap terbaca.
//! AC-13.

use std::collections::HashMap;

use cosmus_app_core::Theme;
use cosmus_desktop::theme::{
    self, DARK, GLASS_DARK, GLASS_LIGHT, LIGHT, NEON, PILOT_DARK, PILOT_LIGHT, Palette, SOLID_LIGHT,
};
use gpui::{Rgba, WindowAppearance, rgb};

fn channels(color: Rgba) -> [u8; 4] {
    [color.r, color.g, color.b, color.a].map(|part| (part * 255.).round() as u8)
}

/// Warna di atas latar, seperti yang sampai ke mata.
fn over(color: Rgba, below: Rgba) -> Rgba {
    let mix = |top: f32, bottom: f32| top * color.a + bottom * (1. - color.a);
    Rgba { r: mix(color.r, below.r), g: mix(color.g, below.g), b: mix(color.b, below.b), a: 1. }
}

fn contrast(a: Rgba, b: Rgba) -> f32 {
    let light = |color: Rgba| {
        let [r, g, b] = [color.r, color.g, color.b]
            .map(|part| if part <= 0.04045 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Nilai acuan dari browser: `getComputedStyle` untuk warna oklch yang sama.
#[test]
fn oklch_becomes_the_same_colour_as_in_a_browser() {
    assert_eq!(channels(LIGHT.background), channels(rgb(0xFFFFFF)));
    assert_eq!(channels(LIGHT.foreground), channels(rgb(0x0A0A0A)));
    assert_eq!(channels(LIGHT.muted_foreground), channels(rgb(0x737373)));
    assert_eq!(channels(DARK.card), channels(rgb(0x171717)));
    let near = |found: Rgba, wanted: u32| {
        let pairs = channels(found).into_iter().zip(channels(rgb(wanted)));
        pairs.map(|(a, b)| a.abs_diff(b)).max().unwrap() <= 1
    };
    assert!(near(LIGHT.primary, 0x007A55), "{:?}", channels(LIGHT.primary));
    assert!(near(DARK.primary, 0x006045), "{:?}", channels(DARK.primary));
    assert!(near(LIGHT.destructive, 0xE7000B), "{:?}", channels(LIGHT.destructive));
}

#[test]
fn everything_written_can_be_read() {
    let all = [
        ("token terang", &*LIGHT),
        ("terang", &*SOLID_LIGHT),
        ("gelap", &*DARK),
        ("uji coba terang", &*PILOT_LIGHT),
        ("uji coba gelap", &*PILOT_DARK),
    ];
    for (name, p) in all {
        let check = |what: &str, color: Rgba, below: Rgba, least: f32| {
            let found = contrast(over(color, below), below);
            assert!(found >= least, "{name}, {what}: {found:.2}");
        };
        let places = [
            ("latar", p.background),
            ("kartu", p.card),
            ("awal latar", p.sidebar),
            ("halaman", p.page),
            ("bilah", p.bar),
            ("yang melayang", p.raised),
            ("pilihan", p.tint),
            ("yang menunggu", p.caution),
        ];
        for (where_, below) in places {
            check(&format!("teks di {where_}"), p.foreground, below, 4.5);
            check(&format!("keterangan di {where_}"), p.muted_foreground, below, 4.5);
            check(&format!("fokus di {where_}"), p.focus, below, 3.);
        }
        check("teks di bidang redup", p.foreground, p.muted, 4.5);
        check("teks saat disentuh", p.foreground, p.hovered, 4.5);
        check("tombol utama", p.primary_foreground, p.primary, 4.5);
        check("tombol utama saat disentuh", p.primary_foreground, p.primary_hover, 4.5);
        for (tone, color) in [("baik", p.success), ("perhatian", p.warning), ("bahaya", p.destructive)] {
            check(&format!("titik {tone}"), color, p.card, 3.);
        }
        // Yang ini hanya ada di area kerja. Token terang SSO-AUTH sampai ke sana lewat turunannya.
        if name != "token terang" {
            check("keterangan di bidang redup", p.muted_foreground, p.muted, 4.5);
            check("kata perhatian", p.warning, p.card, 4.5);
            check("kata bahaya", p.destructive, p.card, 4.5);
            check("kata utama", p.focus, p.card, 4.5);
        }
    }
}

/// Desktop terlihat di belakang jendela, dan wallpapernya bisa apa saja. Hitam dan putih adalah batasnya.
#[test]
fn glass_can_be_read_over_any_wallpaper() {
    for (name, p) in [("terang", &*GLASS_LIGHT), ("gelap", &*GLASS_DARK)] {
        for wallpaper in [rgb(0x000000), rgb(0xFFFFFF)] {
            for is_lit in [false, true] {
                for (end, wash) in [("awal", p.sidebar), ("akhir", p.page)] {
                    // Latarnya memudar dari satu warna ke warna lain, jadi kedua ujungnya diperiksa.
                    let wash = over(wash, wallpaper);
                    let page = if is_lit { over(p.aurora, wash) } else { wash };
                    let bar = over(p.bar, over(p.shade, page));
                    let card = over(p.card, over(p.shade, page));
                    let places = [
                        ("halaman", page),
                        ("bilah", bar),
                        ("kartu", card),
                        ("menu terpilih", over(p.tint, bar)),
                        ("yang menunggu", over(p.caution, card)),
                    ];
                    for (place, below) in places {
                        let check = |what: &str, color: Rgba, below: Rgba, least: f32| {
                            let found = contrast(over(color, below), below);
                            assert!(
                                found >= least,
                                "{name}, {what} di {place} {end}, {wallpaper:?}: {found:.2}"
                            );
                        };
                        let chosen = over(p.muted, below);
                        for (state, below) in [("", below), (" terpilih", chosen)] {
                            check(&format!("teks{state}"), p.foreground, below, 4.5);
                            check(&format!("keterangan{state}"), p.muted_foreground, below, 4.5);
                            for (tone, color) in [
                                ("fokus", p.focus),
                                ("baik", p.success),
                                ("perhatian", p.warning),
                                ("bahaya", p.destructive),
                            ] {
                                check(&format!("{tone}{state}"), color, below, 3.);
                            }
                        }
                        check("teks tombol", p.foreground, over(p.background, below), 4.5);
                        check("ikon menu terpilih", p.focus, over(p.background, below), 3.);
                        check("teks saat disentuh", p.foreground, over(p.hovered, below), 4.5);
                    }
                    for (word, color) in
                        [("perhatian", p.warning), ("bahaya", p.destructive), ("utama", p.focus)]
                    {
                        let found = contrast(color, card);
                        assert!(
                            found >= 4.5,
                            "{name}, kata {word} di kartu {end}, {wallpaper:?}: {found:.2}"
                        );
                    }
                }
            }
        }
        assert_eq!((p.raised.a, p.primary.a), (1., 1.), "{name}: yang melayang dan aksi utama selalu solid");
        check_same_family(p, if p.is_dark { &DARK } else { &SOLID_LIGHT });
    }
}

/// Kaca hanya mengubah kepekatan dan penanda, bukan aksi utamanya.
fn check_same_family(glass: &Palette, solid: &Palette) {
    assert_eq!(channels(glass.primary), channels(solid.primary));
    assert_eq!(channels(glass.primary_foreground), channels(solid.primary_foreground));
    assert_eq!(channels(glass.foreground), channels(solid.foreground));
}

/// Uji coba memakai warna perkenalan apa adanya, dan tidak pernah tembus pandang.
#[test]
fn the_trial_looks_like_the_introduction() {
    let (dark, neon) = (&*PILOT_DARK, &*NEON);
    for (found, wanted) in [
        (dark.focus, neon.focus),
        (dark.primary, neon.primary),
        (dark.muted_foreground, neon.muted_foreground),
        (dark.success, neon.success),
    ] {
        assert_eq!(channels(found), channels(wanted));
    }
    for p in [dark, &*PILOT_LIGHT] {
        assert!(p.is_solid && p.is_terminal);
        for color in
            [p.background, p.card, p.muted, p.page, p.sidebar, p.raised, p.hovered, p.bar, p.tint, p.caution]
        {
            assert_eq!(color.a, 1.);
        }
    }
}

#[test]
fn the_introduction_can_be_read_over_its_rain() {
    let p = &*NEON;
    let card = over(p.card, p.page);
    for (place, below) in [("latar", p.page), ("kartu", card), ("tombol", over(p.background, p.page))] {
        for (what, color) in [("teks", p.foreground), ("keterangan", p.muted_foreground), ("neon", p.focus)] {
            let found = contrast(over(color, below), below);
            assert!(found >= 4.5, "{what} di {place}: {found:.2}");
        }
    }
    // Huruf hujan paling terang di balik isi babak, sesudah hujannya mundur.
    let drop = over(Rgba { a: 0.2, ..p.focus }, p.page);
    assert!(contrast(p.muted_foreground, drop) >= 4.5, "{:.2}", contrast(p.muted_foreground, drop));
}

/// Yang harus dibaca sebelum disetujui disusun tanpa kaca, lalu temanya kembali seperti semula.
#[test]
fn approvals_are_never_drawn_on_glass() {
    for (glass, solid) in [(&*GLASS_LIGHT, &*SOLID_LIGHT), (&*GLASS_DARK, &*DARK)] {
        theme::apply(glass);
        let inside = theme::solidly(theme::now);
        for color in [inside.background, inside.card, inside.muted] {
            assert_eq!(color.a, 1.);
        }
        assert_eq!(channels(inside.muted), channels(solid.muted));
        assert_eq!(channels(theme::now().background), channels(glass.background));
    }
}

#[test]
fn the_choice_wins_over_the_system() {
    let is_dark = |choice, appearance| theme::palette(choice, appearance, false).is_dark;
    for (choice, light, dark) in
        [(Theme::System, false, true), (Theme::Light, false, false), (Theme::Dark, true, true)]
    {
        assert_eq!(is_dark(choice, WindowAppearance::Light), light, "{choice:?}");
        assert_eq!(is_dark(choice, WindowAppearance::VibrantLight), light, "{choice:?}");
        assert_eq!(is_dark(choice, WindowAppearance::Dark), dark, "{choice:?}");
        assert_eq!(is_dark(choice, WindowAppearance::VibrantDark), dark, "{choice:?}");
    }
}

/// Dijalankan bila folder SSO-AUTH ada di sebelah COMUS: `cargo test -p cosmus-desktop --test tema -- --ignored`.
#[test]
#[ignore = "membaca folder SSO-AUTH"]
fn every_token_still_matches_sso_auth() {
    let css = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../SSO-AUTH/resources/css/app.css");
    let css = std::fs::read_to_string(css).unwrap();
    for (selector, palette) in [("\n:root {", &*LIGHT), ("\n.dark {", &*DARK)] {
        let block = css.split_once(selector).unwrap().1.split_once('}').unwrap().0;
        let tokens: HashMap<&str, [f32; 4]> = block
            .lines()
            .filter_map(|line| line.trim().strip_prefix("--")?.split_once(": oklch("))
            .map(|(name, value)| {
                let value = value.trim_end_matches(");").replace('/', " ");
                let mut parts = value.split_whitespace().map(|part| match part.strip_suffix('%') {
                    Some(percent) => percent.parse::<f32>().unwrap() / 100.,
                    None => part.parse().unwrap(),
                });
                let mut next = || parts.next();
                (name, [next().unwrap(), next().unwrap(), next().unwrap(), next().unwrap_or(1.)])
            })
            .collect();
        let compare = |name: &str, found: Rgba| {
            let [l, c, h, a] = tokens[name];
            assert_eq!(channels(found), channels(theme::oklch(l, c, h, a)), "{selector} {name}");
        };
        let p: &Palette = palette;
        compare("background", p.background);
        compare("foreground", p.foreground);
        compare("card", p.card);
        compare("primary", p.primary);
        compare("primary-foreground", p.primary_foreground);
        compare("muted", p.muted);
        compare("muted-foreground", p.muted_foreground);
        compare("destructive", p.destructive);
        compare("border", p.border);
        compare("input", p.input);
        compare("sidebar", p.sidebar);
        compare("sidebar-primary", p.focus);
    }
}
