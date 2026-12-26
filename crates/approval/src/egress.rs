use crate::Denied;

/// Isi yang akan dikirim ke provider cloud untuk satu run. `digest` adalah `egress_digest` di
/// `docs/03-database.md`.
#[derive(Debug)]
pub struct EgressScope {
    pub run_id: String,
    pub digest: [u8; 32],
}

type EgressGate<'a> = &'a dyn Fn(&EgressScope) -> Result<(), Denied>;

/// Semua field wajib. Gerbang yang terlupa gagal dikompilasi.
pub struct EgressGates<'a> {
    /// ESAS baru saja membenarkan sesinya.
    pub session: EgressGate<'a>,
    /// Terakhir: mencocokkan persetujuan, hak, koneksi, dan izin cloud, lalu menandai panggilannya terkirim, dalam
    /// satu transaksi.
    pub dispatch: EgressGate<'a>,
}

/// Izin untuk satu pengiriman. Field privat dan tanpa `Clone`.
#[derive(Debug)]
#[must_use = "izin yang tidak dipakai berarti panggilannya sudah tercatat terkirim tanpa dikirim"]
pub struct EgressPermit {
    scope: EgressScope,
}

impl EgressPermit {
    pub fn digest(&self) -> &[u8; 32] {
        &self.scope.digest
    }
}

/// Satu-satunya jalan untuk memperoleh [`EgressPermit`].
pub fn authorize_egress(gates: &EgressGates<'_>, scope: EgressScope) -> Result<EgressPermit, Denied> {
    (gates.session)(&scope)?;
    (gates.dispatch)(&scope)?;
    Ok(EgressPermit { scope })
}
