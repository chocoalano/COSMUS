use crate::Denied;

/// Satu pesan yang akan dikirim bot Telegram. `digest` mencakup chat, teks, dan tombolnya.
#[derive(Debug)]
pub struct RelayScope {
    pub message_id: String,
    pub digest: [u8; 32],
}

type RelayGate<'a> = &'a dyn Fn(&RelayScope) -> Result<(), Denied>;

/// Semua field wajib. Gerbang yang terlupa gagal dikompilasi.
pub struct RelayGates<'a> {
    /// ESAS baru saja membenarkan sesinya.
    pub session: RelayGate<'a>,
    /// Terakhir: mencocokkan pairing dan koneksinya, lalu menandai pesannya sedang dikirim, dalam satu transaksi.
    pub dispatch: RelayGate<'a>,
}

/// Izin untuk satu pesan. Field privat dan tanpa `Clone`.
#[derive(Debug)]
#[must_use = "izin yang tidak dipakai berarti pesannya sudah tercatat terkirim tanpa dikirim"]
pub struct RelayPermit {
    scope: RelayScope,
}

impl RelayPermit {
    pub fn digest(&self) -> &[u8; 32] {
        &self.scope.digest
    }
}

/// Satu-satunya jalan untuk memperoleh [`RelayPermit`].
pub fn authorize_relay(gates: &RelayGates<'_>, scope: RelayScope) -> Result<RelayPermit, Denied> {
    (gates.session)(&scope)?;
    (gates.dispatch)(&scope)?;
    Ok(RelayPermit { scope })
}
