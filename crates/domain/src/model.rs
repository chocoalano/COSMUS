//! Kebutuhan model lokal dan kecocokannya dengan perangkat. Hasilnya perkiraan. Uji load tetap yang menentukan.

/// Konteks terkecil yang ditawarkan saat memori kurang.
const CONTEXTS: [u32; 4] = [16_384, 8_192, 4_096, 2_048];
/// Penyangga komputasi dan tokenizer milik runtime.
const RUNTIME: u64 = 512 << 20;
const GIB: u64 = 1 << 30;

/// Yang terbaca dari perangkat. `None` berarti tidak bisa dibaca, dan tidak pernah ditebak.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Device {
    pub ram_total: Option<u64>,
    /// Yang bisa dipakai tanpa menekan aplikasi lain.
    pub ram_available: Option<u64>,
    /// Di volume tempat model disimpan.
    pub disk_free: Option<u64>,
    pub chip: Option<String>,
    /// GPU dan CPU memakai memori yang sama, jadi anggarannya satu.
    pub is_memory_shared: bool,
}

/// Ukuran yang menentukan pemakaian memori sebuah model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Needs {
    pub weights: u64,
    /// Memori konteks per token. Lapisan yang sebenarnya lebih hemat tetap dihitung penuh.
    pub kv_per_token: u64,
    pub max_context: u32,
}

impl Needs {
    pub const fn memory(&self, context: u32) -> u64 {
        self.kv_per_token.saturating_mul(context as u64).saturating_add(self.weights).saturating_add(RUNTIME)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Recommended,
    Adjust,
    NotCompatible,
    Unknown,
}

/// Semua angka dalam byte, kecuali konteks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Fits { needed: u64, available: u64 },
    CloseApps { needed: u64, available: u64 },
    SmallerContext { tokens: u32 },
    TooLarge { needed: u64, usable: u64 },
    Disk { needed: u64, free: u64 },
    DeviceUnknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fit {
    pub level: Level,
    /// Konteks yang disarankan.
    pub context: u32,
    /// Perkiraan memori pada konteks itu.
    pub needed: u64,
    pub has_disk: bool,
    pub reasons: Vec<Reason>,
}

/// Menilai satu model. `to_store` adalah byte yang masih harus ditulis ke disk, atau 0 bila sudah terpasang.
pub fn fit(needs: &Needs, device: &Device, wanted: u32, to_store: u64) -> Fit {
    let wanted = wanted.min(needs.max_context);
    let smaller = CONTEXTS.into_iter().filter(|context| *context < wanted);
    let mut contexts: Vec<u32> = std::iter::once(wanted).chain(smaller).collect();
    let usable = device.ram_total.map(|total| total.saturating_sub(reserve(total)));
    let fitting =
        contexts.iter().copied().find(|context| usable.is_none_or(|usable| needs.memory(*context) <= usable));
    let context = fitting.unwrap_or_else(|| contexts.pop().unwrap_or(wanted));
    let needed = needs.memory(context);

    let mut reasons = Vec::new();
    let mut level = Level::Recommended;
    let space = if to_store == 0 { 0 } else { to_store.saturating_add(GIB) };
    let has_disk = device.disk_free.map_or(to_store == 0, |free| space <= free);
    match (usable, device.ram_available) {
        (Some(usable), _) if needed > usable => {
            reasons.push(Reason::TooLarge { needed, usable });
            return Fit { level: Level::NotCompatible, context, needed, has_disk, reasons };
        }
        (Some(_), Some(available)) if needed > available => {
            reasons.push(Reason::CloseApps { needed, available });
            level = Level::Adjust;
        }
        (Some(_), Some(available)) => reasons.push(Reason::Fits { needed, available }),
        _ => reasons.push(Reason::DeviceUnknown),
    }
    if context < wanted {
        reasons.push(Reason::SmallerContext { tokens: context });
        level = Level::Adjust;
    }
    match device.disk_free {
        Some(free) if !has_disk => {
            reasons.push(Reason::Disk { needed: space, free });
            level = Level::Adjust;
        }
        None if to_store > 0 && !reasons.contains(&Reason::DeviceUnknown) => {
            reasons.push(Reason::DeviceUnknown);
        }
        _ => {}
    }
    if reasons.contains(&Reason::DeviceUnknown) {
        level = Level::Unknown;
    }
    Fit { level, context, needed, has_disk, reasons }
}

/// Batas yang membuat runtime dihentikan. Lebih longgar dari perkiraan, tetapi 1 GiB selalu tersisa.
pub fn memory_limit(needed: u64, device: &Device) -> u64 {
    let limit = needed.saturating_add(needed / 4).saturating_add(RUNTIME);
    device.ram_total.map_or(limit, |total| limit.min(total.saturating_sub(GIB)))
}

/// Yang disisakan untuk OS dan aplikasi lain.
const fn reserve(total: u64) -> u64 {
    if total / 4 > 2 * GIB { total / 4 } else { 2 * GIB }
}
