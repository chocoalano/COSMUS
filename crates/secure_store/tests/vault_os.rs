//! Memakai vault OS sungguhan, jadi hanya dijalankan bila diminta:
//! `cargo test -p cosmus-secure-store --test vault_os -- --ignored`

use cosmus_secure_store::{OsVault, Vault};

struct Cleanup<'a>(&'a OsVault, &'a str);
impl Drop for Cleanup<'_> {
    fn drop(&mut self) {
        let _ = self.0.delete(self.1);
    }
}

#[test]
#[ignore = "menulis ke vault OS"]
fn a_secret_survives_a_round_trip_and_disappears_after_delete() {
    let vault = OsVault::new("id.cosmus.desktop.uji");
    let name = format!("uji-{}", std::process::id());
    let secret: Vec<u8> = (0..=255).collect();

    assert!(vault.read(&name).unwrap().is_none());
    let cleanup = Cleanup(&vault, &name);
    vault.write(&name, &secret).unwrap();
    assert_eq!(vault.read(&name).unwrap().unwrap().as_slice(), secret);
    vault.write(&name, b"baru").unwrap();
    assert_eq!(vault.read(&name).unwrap().unwrap().as_slice(), b"baru");
    drop(cleanup);
    assert!(vault.read(&name).unwrap().is_none());
    vault.delete(&name).expect("menghapus yang sudah tidak ada bukan kesalahan");
}
