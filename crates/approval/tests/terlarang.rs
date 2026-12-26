//! Aplikasi yang tidak pernah boleh menjadi target. AC-36.

use cosmus_approval::{App, Signer, Standing, standing};
use cosmus_domain::automation::Platform;

fn of(id: &str) -> Standing {
    standing(&App { platform: Platform::MacOs, id: id.into(), signer: Signer::Apple }, false)
}

#[test]
fn every_kind_of_app_in_the_security_document_is_refused() {
    for id in [
        // COSMUS sendiri
        "id.cosmus.desktop",
        "id.cosmus.pengembangan",
        // Terminal, shell, dan penjalan skrip
        "com.apple.Terminal",
        "com.googlecode.iterm2",
        "dev.warp.Warp-Stable",
        "com.mitchellh.ghostty",
        "com.apple.ScriptEditor2",
        "com.apple.Automator",
        "com.apple.shortcuts",
        // IDE dengan terminal
        "com.microsoft.VSCode",
        "com.microsoft.VSCodeInsiders",
        "com.todesktop.230313mzl4w4u92",
        "com.jetbrains.intellij",
        "com.apple.dt.Xcode",
        "dev.zed.Zed",
        // Pengelola password
        "com.1password.1password",
        "com.agilebits.onepassword7",
        "com.bitwarden.desktop",
        "com.apple.Passwords",
        "com.apple.keychainaccess",
        // Pengaturan sistem, dialog izin, dan login
        "com.apple.systempreferences",
        "com.apple.SecurityAgent",
        "com.apple.loginwindow",
        "com.apple.LocalAuthentication.UIAgent",
        "com.apple.UserNotificationCenter",
        // Installer dan toko aplikasi
        "com.apple.installer",
        "com.apple.AppStore",
        // Desktop jarak jauh dan mesin virtual
        "com.apple.ScreenSharing",
        "com.microsoft.rdc.macos",
        "com.teamviewer.TeamViewer",
        "com.parallels.desktop.console",
        "com.utmapp.UTM",
        // Pengelola file
        "com.apple.finder",
        // Asisten yang bisa menjalankan perintah
        "com.anthropic.claudefordesktop",
    ] {
        assert_eq!(of(id), Standing::Blocked, "{id}");
        assert_eq!(of(&id.to_uppercase()), Standing::Blocked, "{id} dengan huruf besar");
    }
}

#[test]
fn a_browser_can_only_be_read() {
    for id in [
        "com.apple.Safari",
        "com.google.Chrome",
        "com.google.Chrome.beta",
        "org.mozilla.firefox",
        "com.microsoft.edgemac",
    ] {
        assert_eq!(of(id), Standing::ReadOnly, "{id}");
    }
}

#[test]
fn an_ordinary_app_is_allowed_unless_it_calls_itself_a_developer_tool() {
    for id in ["com.apple.TextEdit", "com.apple.Notes", "com.contoh.finderku", "com.apple.TerminalNotes"] {
        assert_eq!(of(id), Standing::Allowed, "{id}");
    }
    let app = App { platform: Platform::MacOs, id: "com.contoh.shell".into(), signer: Signer::Apple };
    assert_eq!(standing(&app, true), Standing::Blocked);
}

/// Daftarnya baru ada untuk macOS. Tanpa daftar, tidak ada yang boleh.
#[test]
fn a_platform_without_a_list_allows_nothing() {
    for platform in [Platform::Windows, Platform::Linux] {
        let app = App { platform, id: "notepad".into(), signer: Signer::Apple };
        assert_eq!(standing(&app, false), Standing::Blocked);
    }
}
