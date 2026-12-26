//! Kunci hanya dibuat untuk data yang memang belum ada, dan tidak pernah bocor lewat cetakan.

use std::{cell::RefCell, collections::HashMap, path::Path};

use cosmus_secure_store::{
    DataKey, KeyError, Vault, VaultError, Zeroizing, database_key, open_with_passphrase, put_key,
    seal_with_passphrase, stretch,
};

#[derive(Default)]
struct MemoryVault {
    entries: RefCell<HashMap<String, Vec<u8>>>,
    down: bool,
    forgets_writes: bool,
}

impl Vault for MemoryVault {
    fn read(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, VaultError> {
        if self.down {
            return Err(VaultError::Unavailable);
        }
        Ok(self.entries.borrow().get(name).cloned().map(Zeroizing::new))
    }
    fn write(&self, name: &str, secret: &[u8]) -> Result<(), VaultError> {
        if self.down {
            return Err(VaultError::Unavailable);
        }
        if !self.forgets_writes {
            self.entries.borrow_mut().insert(name.into(), secret.into());
        }
        Ok(())
    }
    fn delete(&self, name: &str) -> Result<(), VaultError> {
        self.entries.borrow_mut().remove(name);
        Ok(())
    }
}

const MISSING: &str = "/tidak/ada/registry.db";

fn key(vault: &MemoryVault, database: &str) -> Result<DataKey, KeyError> {
    database_key(vault, "registry", Path::new(database))
}

#[test]
fn a_new_database_gets_a_random_key_that_stays_the_same() {
    let vault = MemoryVault::default();
    let first = key(&vault, MISSING).unwrap();
    assert_eq!(first.expose(), key(&vault, MISSING).unwrap().expose());
    assert_ne!(first.expose(), key(&MemoryVault::default(), MISSING).unwrap().expose());
    assert_ne!(first.expose(), &[0; 32]);
}

#[test]
fn an_unavailable_vault_gives_no_key() {
    let vault = MemoryVault { down: true, ..Default::default() };
    assert!(matches!(key(&vault, MISSING), Err(KeyError::VaultUnavailable)));
}

#[test]
fn a_lost_key_is_reported_and_never_replaced() {
    let vault = MemoryVault::default();
    let existing = file!().rsplit_once("crates/secure_store/").map_or(file!(), |(_, tail)| tail);
    assert!(Path::new(existing).exists());
    assert!(matches!(key(&vault, existing), Err(KeyError::Lost)));
    assert!(vault.entries.borrow().is_empty(), "kunci baru akan menutup jalan pemulihan data lama");
}

#[test]
fn a_vault_that_drops_the_write_is_caught_before_data_depends_on_it() {
    let vault = MemoryVault { forgets_writes: true, ..Default::default() };
    assert!(matches!(key(&vault, MISSING), Err(KeyError::VaultUnavailable)));
}

#[test]
fn a_key_of_the_wrong_size_is_refused() {
    let vault = MemoryVault::default();
    vault.write("registry", &[1; 31]).unwrap();
    assert!(matches!(key(&vault, MISSING), Err(KeyError::Corrupt)));
}

#[test]
fn derived_keys_differ_by_purpose_and_from_their_parent() {
    let parent = DataKey::from_bytes([7; 32]);
    let audit = parent.derive("audit/v1");
    assert_eq!(audit.expose(), parent.derive("audit/v1").expose());
    assert_ne!(audit.expose(), parent.derive("artifact/1").expose());
    assert_ne!(audit.expose(), parent.expose());
}

#[test]
fn printing_a_key_shows_nothing() {
    assert_eq!(format!("{:?}", DataKey::from_bytes([0xAB; 32])), "DataKey(disensor)");
}

#[test]
fn a_passphrase_opens_only_what_it_sealed() {
    let sealed = seal_with_passphrase("kopi hujan lampu", b"COSMUSB1", b"isi").unwrap();
    assert_eq!(open_with_passphrase("kopi hujan lampu", b"COSMUSB1", &sealed).unwrap().as_slice(), b"isi");
    assert!(!sealed.windows(3).any(|part| part == b"isi"));
    assert!(open_with_passphrase("kopi hujan lampU", b"COSMUSB1", &sealed).is_err());
    assert!(open_with_passphrase("kopi hujan lampu", b"COSMUSB2", &sealed).is_err());
    for cut in [0, 15, 39, sealed.len() - 1] {
        assert!(open_with_passphrase("kopi hujan lampu", b"COSMUSB1", &sealed[..cut]).is_err());
    }
    let again = seal_with_passphrase("kopi hujan lampu", b"COSMUSB1", b"isi").unwrap();
    assert_ne!(sealed[..16], again[..16], "salt harus baru tiap kali");
    assert_ne!(sealed[16..40], again[16..40], "nonce harus baru tiap kali");
}

/// Nilai pembanding dari `openssl kdf` 3.6: ARGON2ID, 64 MiB, tiga putaran, satu jalur. Ongkos yang lebih murah
/// membuat passphrase cadangan lebih mudah ditebak, dan ongkos yang berbeda membuat cadangan lama tidak terbuka.
#[test]
fn guessing_a_passphrase_costs_the_agreed_amount() {
    let salt: Vec<u8> = (0..16).collect();
    let expected = "6f2079933a0250f99441047dd041c1e27a5325682062f5ef271781c241ba9119";
    let made: String =
        stretch("kopi hujan lampu", &salt).expose().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(made, expected);
}

#[test]
fn a_restored_key_never_replaces_a_different_one() {
    let vault = MemoryVault::default();
    let (first, second) = (DataKey::from_bytes([1; 32]), DataKey::from_bytes([2; 32]));
    put_key(&vault, "workspace/a", &first).unwrap();
    put_key(&vault, "workspace/a", &first).unwrap();
    assert!(matches!(put_key(&vault, "workspace/a", &second), Err(KeyError::Different)));
    assert_eq!(vault.entries.borrow()["workspace/a"], [1; 32]);
    let forgetful = MemoryVault { forgets_writes: true, ..Default::default() };
    assert!(matches!(put_key(&forgetful, "workspace/a", &first), Err(KeyError::VaultUnavailable)));
}
