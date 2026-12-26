//! Karakter pixel-art, digambar dari persegi berwarna pada kisi 24×32. Bentuk depannya berasal dari prototipe.

use cosmus_office_sim::Facing;
use gpui::{Bounds, IntoElement, Rgba, Styled, canvas, fill, point, px, rgb, rgba, size};

/// Lebar kisi. Kaki berdiri di baris [`FEET`].
pub const WIDTH: f32 = 24.;
pub const HEIGHT: f32 = 32.;
pub const FEET: f32 = 29.;

/// Karakter yang bisa dipilih, semuanya digambar COSMUS sendiri.
pub const CHARACTERS: [(&str, &str); 10] = [
    ("raka", "Rambut pendek cokelat, baju biru muda"),
    ("mira", "Rambut panjang gelap, baju hijau muda"),
    ("nara", "Rambut pendek gelap, baju hijau"),
    ("dito", "Rambut pendek cokelat, baju biru"),
    ("sari", "Rambut panjang cokelat, baju ungu"),
    ("tessa", "Rambut panjang terang, baju toska"),
    ("aruna", "Rambut panjang ungu, baju merah muda"),
    ("bayu", "Rambut pendek gelap, baju daun"),
    ("piko", "Robot biru"),
    ("luma", "Robot jingga"),
];

const LINE: u32 = 0x252737;
const TROUSERS: u32 = 0x293447;

#[derive(Debug, Clone, Copy)]
pub enum Look {
    Person { skin: u32, hair: u32, shirt: u32, has_long_hair: bool },
    Robot { shell: u32 },
}

impl Look {
    /// Penampilan menurut `sprite_id`. Yang tidak dikenal tampil sebagai robot abu-abu.
    pub fn of(sprite: &str) -> Self {
        let person = |skin, hair, shirt, has_long_hair| Self::Person { skin, hair, shirt, has_long_hair };
        match sprite {
            "raka" => person(0xEDBA8A, 0x54352E, 0x6AAACB, false),
            "mira" => person(0xC98C68, 0x323042, 0xA6C879, true),
            "nara" => person(0xE9B58D, 0x323044, 0x70A48A, false),
            "dito" => person(0xBC825E, 0x633F2E, 0x729ABE, false),
            "sari" => person(0xE8AD83, 0x603D31, 0xAD89CC, true),
            "tessa" => person(0xF1C5A1, 0xB77546, 0x60A8A6, true),
            "aruna" => person(0xD99875, 0x50406A, 0xD2849E, true),
            "bayu" => person(0x9B684D, 0x2B3540, 0x89B66F, false),
            "piko" => Self::Robot { shell: 0xB1C6D4 },
            "luma" => Self::Robot { shell: 0xE6C1A2 },
            _ => Self::Robot { shell: 0xB5B5B5 },
        }
    }
}

/// Persegi di kisi: warna, x, y, lebar, tinggi.
type Patch = (Rgba, f32, f32, f32, f32);

/// `step` adalah pose melangkah 0 sampai 3, atau `None` saat berdiri. `unit` adalah besar satu kotak kisi.
pub fn sprite(look: Look, facing: Facing, step: Option<u8>, unit: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            for (color, x, y, width, height) in patches(look, facing, step) {
                let origin = bounds.origin + point(px(x * unit), px(y * unit));
                window
                    .paint_quad(fill(Bounds::new(origin, size(px(width * unit), px(height * unit))), color));
            }
        },
    )
    .w(px(WIDTH * unit))
    .h(px(HEIGHT * unit))
}

fn patches(look: Look, facing: Facing, step: Option<u8>) -> Vec<Patch> {
    // Kaki kiri dan kanan bergantian maju. Badan turun satu kotak saat kaki terbuka.
    let stride = [1., 0., -1., 0.][usize::from(step.unwrap_or(1)) % 4];
    let dip = f32::abs(stride);
    let mut all = vec![(rgba(0x1E263745), 4., 28., 16., 2.)];
    let side = matches!(facing, Facing::Left | Facing::Right);
    match look {
        Look::Person { skin, hair, shirt, has_long_hair } => {
            let colors = [skin, hair, shirt].map(rgb);
            if side {
                person_side(&mut all, colors, has_long_hair, stride, dip);
            } else {
                person(&mut all, colors, has_long_hair, stride, dip, facing == Facing::Up);
            }
        }
        Look::Robot { shell } if side => robot_side(&mut all, rgb(shell), stride, dip),
        Look::Robot { shell } => robot(&mut all, rgb(shell), stride, dip, facing == Facing::Up),
    }
    if facing == Facing::Left {
        for (_, x, _, width, _) in &mut all {
            *x = WIDTH - *x - *width;
        }
    }
    all
}

/// Dari depan atau belakang.
fn person(
    all: &mut Vec<Patch>,
    [skin, hair, shirt]: [Rgba; 3],
    long: bool,
    stride: f32,
    dip: f32,
    back: bool,
) {
    let line = rgb(LINE);
    let y = 3. + dip;
    all.extend([
        (line, 8., y, 8., 2.),
        (line, 5., y + 2., 14., 8.),
        (line, 6., y + 8., 12., if long { 10. } else { 7. }),
        (hair, 8., y + 1., 8., 2.),
        (hair, 6., y + 3., 12., if long { 11. } else { 7. }),
        (rgba(0xFFF0C31E), 8., y + 3., 7., 1.),
    ]);
    if !back {
        let white = rgb(0xFFF1CA);
        all.extend([
            (skin, 8., y + 6., 8., 7.),
            (skin, 7., y + 8., 10., 3.),
            (rgba(0x633D3428), 8., y + 11., 8., 2.),
            (hair, 7., y + 5., 3., 2.),
            (hair, 15., y + 5., 2., 2.),
            (white, 9., y + 8., 2., 2.),
            (white, 13., y + 8., 2., 2.),
            (line, 10., y + 8., 1., 1.),
            (line, 13., y + 8., 1., 1.),
            (rgb(0x7F4A3F), 11., y + 11., 2., 1.),
        ]);
    } else if !long {
        all.push((skin, 9., y + 10., 6., 3.));
    }
    all.extend([
        (line, 7., y + 13., 10., 9.),
        (line, 5., y + 15., 14., 5.),
        (shirt, 8., y + 14., 8., 7.),
        (shirt, 6., y + 15., 2., 3.),
        (shirt, 16., y + 15., 2., 3.),
        (skin, 6., y + 18., 2., 2.),
        (skin, 16., y + 18., 2., 2.),
    ]);
    if back && long {
        all.push((hair, 7., y + 10., 10., 6.));
    } else if !back {
        all.push((rgba(0xF3FFFF5C), 10., y + 14., 4., 1.));
    }
    all.push((rgb(TROUSERS), 8., y + 21., 8., 3.));
    legs(all, stride);
}

fn legs(all: &mut Vec<Patch>, stride: f32) {
    for (x, lift) in [(8., f32::max(stride, 0.)), (13., f32::max(-stride, 0.))] {
        all.push((rgb(TROUSERS), x, 25., 3., 3. - lift));
        all.push((rgb(LINE), x, 28. - lift, 3., 1.));
    }
}

/// Menghadap kanan.
fn person_side(all: &mut Vec<Patch>, [skin, hair, shirt]: [Rgba; 3], long: bool, stride: f32, dip: f32) {
    let line = rgb(LINE);
    let y = 3. + dip;
    all.extend([
        (line, 8., y, 8., 2.),
        (line, 5., y + 2., 13., 9.),
        (line, 7., y + 10., 10., 4.),
        (hair, 8., y + 1., 8., 2.),
        (hair, 6., y + 3., 11., 6.),
        (hair, 6., y + 9., 4., if long { 7. } else { 2. }),
        (rgba(0xFFF0C31E), 8., y + 3., 7., 1.),
        (skin, 10., y + 6., 7., 7.),
        (skin, 17., y + 8., 1., 2.),
        (hair, 10., y + 5., 5., 2.),
        (skin, 9., y + 8., 2., 2.),
        (rgb(0xFFF1CA), 14., y + 8., 2., 2.),
        (line, 15., y + 8., 1., 1.),
        (rgb(0x7F4A3F), 15., y + 11., 2., 1.),
        (rgba(0x633D3428), 10., y + 12., 6., 1.),
        (line, 8., y + 13., 9., 9.),
        (shirt, 9., y + 14., 7., 7.),
        (rgb(TROUSERS), 9., y + 21., 7., 3.),
    ]);
    // Lengan dan kaki yang jauh digambar lebih dulu. Lengan berayun berlawanan dengan kaki.
    for (swing, color) in [(-stride, 0x1D2636), (stride, TROUSERS)] {
        let x = 11. + 2. * swing;
        all.push((rgb(color), x, 25., 3., 3.));
        all.push((line, x, 28., 4., 1.));
    }
    let arm = 11. - 2. * stride;
    all.extend([
        (line, arm - 1., y + 14., 5., 7.),
        (shirt, arm, y + 15., 3., 4.),
        (skin, arm, y + 19., 3., 1.),
    ]);
    if long {
        all.push((hair, 6., y + 9., 3., 7.));
    }
}

fn robot(all: &mut Vec<Patch>, shell: Rgba, stride: f32, dip: f32, back: bool) {
    let line = rgb(LINE);
    let limb = rgb(0x333A49);
    all.extend([
        (line, 10., 3. + dip, 4., 5.),
        (rgb(0x93D8D2), 11., 2. + dip, 2., 2.),
        (line, 4., 7. + dip, 16., 11.),
        (shell, 5., 8. + dip, 14., 8.),
        (rgb(0xE7F4F1), 6., 8. + dip, 11., 2.),
    ]);
    if back {
        all.extend([(line, 9., 11. + dip, 6., 1.), (line, 9., 13. + dip, 6., 1.)]);
    } else {
        let eye = rgb(0x88F3E4);
        all.extend([
            (rgb(0x243247), 7., 11. + dip, 10., 4.),
            (eye, 8., 12. + dip, 2., 1.),
            (eye, 14., 12. + dip, 2., 1.),
        ]);
    }
    all.extend([
        (line, 7., 18. + dip, 10., 8.),
        (shell, 8., 19. + dip, 8., 6. - dip),
        (rgb(0x6D9F9E), 11., 20. + dip, 2., 3.),
        (limb, 5., 20. + dip, 2., 4.),
        (limb, 17., 20. + dip, 2., 4.),
        (line, 8., 26., 3., 3. - f32::max(stride, 0.)),
        (line, 13., 26., 3., 3. - f32::max(-stride, 0.)),
    ]);
}

/// Menghadap kanan.
fn robot_side(all: &mut Vec<Patch>, shell: Rgba, stride: f32, dip: f32) {
    let line = rgb(LINE);
    all.extend([
        (line, 9., 3. + dip, 4., 5.),
        (rgb(0x93D8D2), 10., 2. + dip, 2., 2.),
        (line, 5., 7. + dip, 14., 11.),
        (shell, 6., 8. + dip, 12., 8.),
        (rgb(0xE7F4F1), 7., 8. + dip, 9., 2.),
        (rgb(0x243247), 12., 11. + dip, 7., 4.),
        (rgb(0x88F3E4), 16., 12. + dip, 2., 1.),
        (line, 8., 18. + dip, 8., 8.),
        (shell, 9., 19. + dip, 6., 6. - dip),
        (line, 11. - 2. * stride, 26., 3., 3.),
        (line, 11. + 2. * stride, 26., 3., 3.),
        (rgb(0x333A49), 11. - stride, 20. + dip, 2., 4.),
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pose_stays_inside_its_grid_and_stands_on_its_feet() {
        for name in ["raka", "mira", "piko", "tidak dikenal"] {
            for facing in [Facing::Up, Facing::Down, Facing::Left, Facing::Right] {
                for step in [None, Some(0), Some(1), Some(2), Some(3)] {
                    let all = patches(Look::of(name), facing, step);
                    for (_, x, y, width, height) in &all {
                        let is_inside = *x >= 0. && *y >= 0. && x + width <= WIDTH && y + height <= HEIGHT;
                        assert!(is_inside, "{name} {facing:?} {step:?}: {x},{y} {width}×{height}");
                    }
                    let lowest = all[1..].iter().map(|(_, _, y, _, height)| y + height).fold(0., f32::max);
                    assert_eq!(lowest, FEET, "{name} {facing:?} {step:?}");
                }
            }
        }
    }

    #[test]
    fn walking_and_turning_change_the_picture() {
        for name in ["raka", "mira", "piko"] {
            let look = Look::of(name);
            for facing in [Facing::Up, Facing::Down, Facing::Left, Facing::Right] {
                let poses: Vec<_> = (0..3).map(|step| patches(look, facing, Some(step))).collect();
                assert!(poses[0] != poses[1] && poses[1] != poses[2] && poses[0] != poses[2], "{name}");
            }
            let front = patches(look, Facing::Down, None);
            assert_ne!(front, patches(look, Facing::Up, None));
            assert_ne!(patches(look, Facing::Left, None), patches(look, Facing::Right, None));
        }
    }
}
