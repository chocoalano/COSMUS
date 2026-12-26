//! Hujan digital di belakang perkenalan sistem.
//!
//! Setiap huruf dihitung langsung dari waktu, tanpa keadaan dan tanpa angka acak. Satu waktu selalu menghasilkan satu
//! gambar, sehingga hujannya bisa diam saat gerakan dikurangi.

use gpui::{
    Bounds, FontId, GlyphId, IntoElement, Pixels, Rgba, Styled, TextRun, Window, canvas, font, point, px,
};

use crate::theme;

/// Lebar kolom dan tinggi baris, sama dengan ukuran hurufnya.
const CELL: f32 = 16.;
const SIGNS: &str = "アァカサタナハマヤャラワガザダバパイィキシチニヒミリギジヂビピウゥクスツヌフムユュルグズブヅプエェケセテネヘメレゲゼデベペ\
                     ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
/// Hujannya memudar mulai bagian ini sampai tepi bawah.
const FADE_FROM: f32 = 0.6;
/// Yang lebih redup dari ini tidak digambar.
const FAINTEST: f32 = 0.025;

/// Bagian yang diredupkan supaya tulisan di atasnya terbaca: pusat dan jari-jari, sebagai bagian dari layar.
#[derive(Debug, Clone, Copy)]
pub struct Calm {
    pub center: [f32; 2],
    pub reach: [f32; 2],
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Stream {
    head: i32,
    length: i32,
    /// Bertambah setiap kali alirannya mulai lagi dari atas.
    round: u32,
}

/// `seconds` sejak hujannya mulai. `strength` 0 sampai 1.
pub fn rain(seconds: f32, strength: f32, calm: Option<Calm>) -> impl IntoElement {
    canvas(|_, _, _| (), move |bounds, (), window, _| paint(bounds, seconds, strength, calm, window))
        .absolute()
        .top_0()
        .left_0()
        .size_full()
}

fn paint(bounds: Bounds<Pixels>, seconds: f32, strength: f32, calm: Option<Calm>, window: &mut Window) {
    let palette = theme::now();
    let (signs, ascent) = signs(window);
    if signs.is_empty() {
        return;
    }
    let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let (columns, rows) = ((width / CELL).ceil() as u32, (height / CELL).ceil() as i32);
    // Satu lapis untuk semuanya, karena hurufnya tidak pernah bertumpuk.
    window.paint_layer(|window| {
        for column in 0..columns {
            let streams = [0, 1].map(|which| stream(column, which, rows, seconds));
            for row in 0..rows {
                let Some((light, stream)) = brightest(streams, row) else { continue };
                let [x, y] = [column as f32 * CELL, row as f32 * CELL];
                let place = [(x + CELL / 2.) / width, (y + CELL / 2.) / height];
                let alpha = light * fade(place[1]) * quiet(place, calm) * strength;
                if alpha < FAINTEST {
                    continue;
                }
                let is_head = row == stream.head;
                let color = if is_head { Rgba { r: 0.8, b: 0.86, ..palette.focus } } else { palette.focus };
                let (font, glyph) = signs[sign(column, row, stream.round, seconds) as usize % signs.len()];
                let at = bounds.origin + point(px(x), px(y) + ascent);
                // Huruf yang gagal digambar hanya meninggalkan satu kotak kosong di hiasan ini.
                let _ = window.paint_glyph(at, font, glyph, px(CELL), Rgba { a: alpha, ..color }.into());
            }
        }
    });
}

/// Huruf yang dimiliki font perangkat ini. Yang tidak ada dilewati, supaya tidak tampil sebagai kotak.
fn signs(window: &Window) -> (Vec<(FontId, GlyphId)>, Pixels) {
    let run = TextRun {
        len: SIGNS.len(),
        font: font(theme::MONO),
        color: theme::now().focus.into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window.text_system().layout_line(SIGNS, px(CELL), &[run], None);
    let found = line.runs.iter().flat_map(|run| {
        run.glyphs.iter().filter(|glyph| glyph.id != GlyphId(0)).map(|glyph| (run.font_id, glyph.id))
    });
    (found.collect(), line.ascent)
}

fn stream(column: u32, which: u32, rows: i32, seconds: f32) -> Stream {
    let part = |salt| unit(hash([column, which, salt]));
    let length = 10 + (part(1) * 22.) as i32;
    let speed = 9. + part(2) * 15.;
    // Jeda sebelum alirannya jatuh lagi, supaya layarnya tidak penuh.
    let span = (rows + length) as f32 + part(3) * rows as f32;
    let fallen = seconds * speed + part(4) * span;
    Stream { head: (fallen % span) as i32, length, round: (fallen / span) as u32 }
}

/// Sebagian huruf berganti di tempatnya, seperti di layar aslinya.
fn sign(column: u32, row: i32, round: u32, seconds: f32) -> u32 {
    let still = hash([column, row as u32, round]);
    if still.is_multiple_of(6) { hash([still, (seconds * 5. + unit(still)) as u32, 7]) } else { still }
}

fn trail(behind: i32, length: i32) -> f32 {
    (1. - behind as f32 / length as f32).powf(1.4)
}

/// Dua aliran bisa bertemu di kolom yang sama. Yang lebih terang menang, supaya hurufnya tidak saling menimpa.
fn brightest(streams: [Stream; 2], row: i32) -> Option<(f32, Stream)> {
    let lights = streams.into_iter().filter_map(|stream| {
        let behind = stream.head - row;
        (0..stream.length).contains(&behind).then(|| (trail(behind, stream.length), stream))
    });
    lights.max_by(|(one, _), (other, _)| one.total_cmp(other))
}

fn fade(down: f32) -> f32 {
    1. - ((down - FADE_FROM) / (1. - FADE_FROM)).clamp(0., 1.)
}

fn quiet(place: [f32; 2], calm: Option<Calm>) -> f32 {
    const LEAST: f32 = 0.12;
    let Some(Calm { center, reach }) = calm else { return 1. };
    let [x, y] = [0, 1].map(|axis| (place[axis] - center[axis]) / reach[axis]);
    let away = ((x.hypot(y) - 0.55) / 0.45).clamp(0., 1.);
    LEAST + (1. - LEAST) * away * away * (3. - 2. * away)
}

/// Pengaduk bilangan bulat dari MurmurHash3. Bukan untuk keamanan.
pub fn hash(parts: [u32; 3]) -> u32 {
    parts.into_iter().fold(0x9E37_79B9, |mixed, part| {
        let mut value = (mixed ^ part).wrapping_mul(0x85EB_CA6B);
        value ^= value >> 13;
        value = value.wrapping_mul(0xC2B2_AE35);
        value ^ (value >> 16)
    })
}

fn unit(hash: u32) -> f32 {
    (hash >> 8) as f32 / 16_777_216.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_only_moves_down_until_it_starts_again() {
        for column in 0..80 {
            let mut before = stream(column, 0, 50, 0.);
            for tick in 1..900 {
                let now = stream(column, 0, 50, tick as f32 / 30.);
                assert_eq!(now.length, before.length);
                assert!(now.round > before.round || now.head >= before.head, "{before:?} lalu {now:?}");
                before = now;
            }
            assert!(before.round > 0, "kolom {column} tidak pernah jatuh lagi");
        }
    }

    #[test]
    fn the_same_moment_is_the_same_picture() {
        let picture = |seconds| -> Vec<_> {
            (0..80).map(|column| (stream(column, 1, 50, seconds), sign(column, 9, 2, seconds))).collect()
        };
        assert_eq!(picture(7.), picture(7.));
        assert_ne!(picture(7.), picture(8.));
    }

    #[test]
    fn two_streams_never_share_a_cell() {
        let [short, long] = [(9, 10), (12, 20)].map(|(head, length)| Stream { head, length, round: 0 });
        assert_eq!(brightest([short, long], 9), Some((1., short)));
        assert_eq!(brightest([short, long], 11).map(|(_, stream)| stream), Some(long));
        assert_eq!(brightest([short, long], 0).map(|(_, stream)| stream), Some(long));
        assert_eq!(brightest([short, long], 13), None);
    }

    #[test]
    fn the_rain_is_gone_at_the_bottom_and_quiet_behind_the_title() {
        assert_eq!((fade(0.3), fade(1.)), (1., 0.));
        let calm = Some(Calm { center: [0.5, 0.45], reach: [0.4, 0.3] });
        assert!(quiet([0.5, 0.45], calm) < 0.15);
        assert_eq!((quiet([0., 0.], calm), quiet([0.5, 0.45], None)), (1., 1.));
    }
}
