//! Memotong teks yang dibaca dari aplikasi supaya muat di modelnya. Yang dipotong selalu disebut, kepada model dan kepada
//! orang yang membaca hasilnya.

use std::borrow::Cow;

use cosmus_platform_bridge::unread_reason;
use cosmus_storage_sqlite::{Input, InputKind, Job};

/// Tempat untuk teks yang dibaca di satu run cloud, dalam byte. Sisanya untuk permintaan, peran, dan bahan lain.
pub(crate) const CLOUD_ROOM: usize = 104_000;
/// Di bawah ini tidak ada lagi yang bisa dilaporkan.
const LEAST_ROOM: usize = 400;

/// Isi tiap bahan menurut urutannya. Hanya yang dibaca dari aplikasi yang bisa berubah.
pub(crate) fn fitted(job: &Job, room: usize) -> Vec<Cow<'_, str>> {
    let lengths: Vec<_> = readings(job).map(|input| input.text.len()).collect();
    let mut shares = shares(&lengths, room).into_iter();
    job.inputs
        .iter()
        .map(|input| match input.kind {
            InputKind::Reading { is_cut, ends_newest } => {
                kept(&input.text, shares.next().unwrap_or_default(), is_cut, ends_newest)
            }
            _ => Cow::Borrowed(&*input.text),
        })
        .collect()
}

/// Tempat berikutnya yang dicoba setelah `tokens` ternyata melewati `limit`. `None` bila yang dibaca sudah habis
/// dipotong atau memang bukan penyebabnya.
pub(crate) fn less_room(job: &Job, room: usize, tokens: i64, limit: i64) -> Option<usize> {
    let used = readings(job).map(|input| input.text.len()).sum::<usize>().min(room);
    let (tokens, limit) = (u64::try_from(tokens).ok()?, u64::try_from(limit).ok()?);
    // Sedikit lebih kecil dari perbandingannya, supaya tidak berputar di sekitar batasnya.
    let less = u64::try_from(used).ok()?.checked_mul(limit)?.checked_div(tokens)? * 9 / 10;
    usize::try_from(less).ok().filter(|less| *less >= LEAST_ROOM && *less < used)
}

/// Menambahkan catatan COSMUS bila ada yang dipotong atau tidak terbaca, supaya pembacanya tahu tanpa bergantung pada
/// modelnya.
pub(crate) fn with_note(text: String, job: &Job, room: usize) -> String {
    let lengths: Vec<_> = readings(job).map(|input| input.text.len()).collect();
    let cut = readings(job).zip(shares(&lengths, room)).filter(|(input, share)| {
        matches!(input.kind, InputKind::Reading { is_cut: true, .. }) || *share < input.text.len()
    });
    let names: Vec<_> = cut.map(|(input, _)| input.label.as_str()).collect();
    let unread: Vec<_> = readings(job)
        .filter_map(|input| Some(format!("\n- {}: {}", input.label, unread_reason(&input.text)?)))
        .collect();
    let all = lengths.len();
    let mut noted = text;
    if !names.is_empty() {
        noted += &format!(
            "\n\nCatatan COSMUS: {} dari {all} bacaan terlalu panjang dan hanya sebagian yang dilaporkan: {}.",
            names.len(),
            names.join(", ")
        );
    }
    if !unread.is_empty() {
        noted += &format!(
            "\n\nCatatan COSMUS: {} dari {all} bacaan tidak terbaca, jadi tidak ada di laporan ini:{}",
            unread.len(),
            unread.concat()
        );
    }
    noted
}

fn readings(job: &Job) -> impl Iterator<Item = &Input> {
    job.inputs.iter().filter(|input| matches!(input.kind, InputKind::Reading { .. }))
}

/// Membagi `room` sama rata. Yang lebih pendek dari jatahnya menyerahkan sisanya kepada yang panjang.
fn shares(lengths: &[usize], room: usize) -> Vec<usize> {
    let mut order: Vec<_> = (0..lengths.len()).collect();
    order.sort_by_key(|at| lengths[*at]);
    let (mut shares, mut left) = (vec![0; lengths.len()], room);
    for (done, at) in order.into_iter().enumerate() {
        shares[at] = lengths[at].min(left / (lengths.len() - done));
        left -= shares[at];
    }
    shares
}

fn kept(text: &str, bytes: usize, is_cut: bool, ends_newest: bool) -> Cow<'_, str> {
    if text.len() <= bytes {
        return match is_cut {
            true => Cow::Owned(format!("[Dibaca sebagian: isinya lebih panjang dari batas COSMUS.]\n{text}")),
            false => Cow::Borrowed(text),
        };
    }
    if ends_newest {
        let from =
            (text.len() - bytes..=text.len()).find(|at| text.is_char_boundary(*at)).unwrap_or(text.len());
        Cow::Owned(format!(
            "[Dipotong supaya muat: bagian yang lebih lama tidak ada di sini.]\n{}",
            &text[from..]
        ))
    } else {
        let to = (0..=bytes).rev().find(|at| text.is_char_boundary(*at)).unwrap_or_default();
        Cow::Owned(format!("{}\n[Dipotong supaya muat: sisanya tidak ada di sini.]", &text[..to]))
    }
}

#[cfg(test)]
mod tests {
    use super::{kept, shares};

    #[test]
    fn a_short_reading_gives_its_share_away() {
        assert_eq!(shares(&[10, 100, 100], 110), [10, 50, 50]);
        assert_eq!(shares(&[10, 20], usize::MAX), [10, 20]);
        assert_eq!(shares(&[90, 90, 90], 30), [10, 10, 10]);
        assert!(shares(&[], 30).is_empty());
    }

    #[test]
    fn what_is_cut_is_the_oldest_and_it_is_said() {
        let chat = "lama ☕☕ baru";
        assert_eq!(kept(chat, 100, false, true), chat);
        let cut = kept(chat, 7, false, true);
        assert!(cut.starts_with("[Dipotong") && cut.ends_with("di sini.]\n baru"), "{cut}");
        let cut = kept(chat, 7, false, false);
        assert!(cut.starts_with("lama \n[Dipotong") && !cut.contains("baru"), "{cut}");
        assert!(kept(chat, 100, true, true).starts_with("[Dibaca sebagian"));
    }
}
