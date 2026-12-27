//! COSMUS menolak bertindak selama layarnya terkunci, jadi jendela asli tidak bisa diuji saat itu. Tesnya menyebut
//! dirinya dilewati, dan di mesin CI itu kegagalan.

use cosmus_platform_bridge::{OsSession, os_session};

pub fn is_open(test: &str) -> bool {
    let is_open = os_session() == OsSession::Interactive;
    if !is_open {
        assert!(std::env::var_os("CI").is_none(), "layarnya terkunci di mesin CI");
        println!("{test}: DILEWATI, karena layarnya terkunci");
    }
    is_open
}
