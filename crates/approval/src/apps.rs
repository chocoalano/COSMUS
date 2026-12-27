//! Aplikasi yang tidak pernah boleh dikendalikan. Tertanam di program dan tidak bisa dibuka lewat pengaturan.

use cosmus_domain::automation::{ActionKey, Platform};

use crate::{Action, App};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Allowed,
    /// Isinya boleh dibaca, dan satu alamat boleh dibuka. Yang diisi atau ditekan harus berada di dalam satu situs yang
    /// disebut di langkahnya.
    Browser,
    Blocked,
}

impl Standing {
    pub fn lets(self, action: &Action) -> bool {
        match self {
            Self::Allowed => !matches!(action, Action::OpenUrl { .. }),
            Self::Browser => {
                action.risk().is_read_only()
                    || action.is_on_site()
                    || matches!(action, Action::OpenUrl { .. })
            }
            Self::Blocked => false,
        }
    }

    /// Yang bisa diizinkan pada aplikasinya.
    pub const fn grantable(self) -> &'static [ActionKey] {
        match self {
            Self::Allowed => ActionKey::PLANNABLE,
            Self::Browser => ActionKey::IN_BROWSER,
            Self::Blocked => &[],
        }
    }
}

/// Bundle ID ini dan semua turunannya, misalnya `com.google.Chrome` dan `com.google.Chrome.beta`.
const BROWSERS: &[&str] = &[
    "com.apple.safari",
    "com.apple.safaritechnologypreview",
    "com.google.chrome",
    "org.chromium.chromium",
    "org.mozilla.firefox",
    "org.mozilla.firefoxdeveloperedition",
    "org.mozilla.nightly",
    "com.microsoft.edgemac",
    "com.brave.browser",
    "com.operasoftware.opera",
    "com.operasoftware.operagx",
    "com.vivaldi.vivaldi",
    "company.thebrowser.browser",
    "company.thebrowser.dia",
    "com.duckduckgo.macos.browser",
    "com.kagi.kagimacos",
    "app.zen-browser.zen",
    "net.waterfox.waterfox",
    "org.torproject.torbrowser",
    "ai.perplexity.comet",
    "com.openai.atlas",
];

const BLOCKED: &[&str] = &[
    // COSMUS
    "id.cosmus",
    // Terminal, shell, dan penjalan skrip atau otomasi
    "com.apple.terminal",
    "com.googlecode.iterm2",
    "dev.warp",
    "com.mitchellh.ghostty",
    "net.kovidgoyal.kitty",
    "org.alacritty",
    "io.alacritty",
    "com.github.wez.wezterm",
    "co.zeit.hyper",
    "org.tabby",
    "com.raphaelamorim.rio",
    "dev.commandline.waveterm",
    "com.panic.prompt",
    "com.termius",
    "org.xquartz",
    "com.apple.scripteditor2",
    "com.apple.automator",
    "com.apple.shortcuts",
    "com.apple.systemevents",
    "com.stairways.keyboardmaestro",
    "org.hammerspoon.hammerspoon",
    "com.hegenberg.bettertouchtool",
    "com.runningwithcrayons.alfred",
    "com.raycast.macos",
    "at.obdev.launchbar",
    // IDE dan editor dengan terminal
    "com.apple.dt",
    "com.microsoft.vscode",
    "com.microsoft.vscodeinsiders",
    "com.vscodium",
    "com.todesktop.230313mzl4w4u92",
    "com.exafunction.windsurf",
    "com.google.antigravity",
    "com.google.android.studio",
    "com.jetbrains",
    "dev.zed",
    "dev.kiro",
    "com.sublimetext",
    "com.panic.nova",
    "org.gnu.emacs",
    "org.vim.macvim",
    "org.eclipse",
    "org.jupyter",
    "com.docker.docker",
    // Pengelola password dan vault
    "com.1password",
    "com.agilebits",
    "com.bitwarden",
    "com.lastpass",
    "com.dashlane",
    "com.callpod.keepermac",
    "org.keepassxc",
    "in.sinew.enpass-desktop",
    "me.proton.pass",
    "com.nordpass",
    "com.apple.passwords",
    "com.apple.keychainaccess",
    "com.markmcguill.strongbox",
    // Pengaturan sistem, dialog izin, dan layar masuk
    "com.apple.systempreferences",
    "com.apple.securityagent",
    "com.apple.loginwindow",
    "com.apple.localauthentication",
    "com.apple.authorizationhost",
    "com.apple.coreservices.uiagent",
    "com.apple.usernotificationcenter",
    "com.apple.notificationcenterui",
    "com.apple.controlcenter",
    "com.apple.systemuiserver",
    "com.apple.accessibility",
    "com.apple.universalaccessauthwarn",
    "com.apple.screensaver",
    "com.apple.wallet",
    // Installer, toko aplikasi, dan migrasi
    "com.apple.installer",
    "com.apple.appstore",
    "com.apple.softwareupdate",
    "com.apple.migrateassistant",
    "com.apple.bootcampassistant",
    // Desktop jarak jauh dan mesin virtual
    "com.apple.screensharing",
    "com.apple.remotedesktop",
    "com.microsoft.rdc",
    "com.teamviewer",
    "com.philandro.anydesk",
    "com.carriez.rustdesk",
    "com.realvnc",
    "com.splashtop",
    "com.google.chromeremotedesktop",
    "com.parallels",
    "com.vmware",
    "com.utmapp",
    "org.virtualbox",
    "com.citrix",
    // Pengelola file dan alat sistem
    "com.apple.finder",
    "com.apple.dock",
    "com.apple.spotlight",
    "com.apple.diskutility",
    "com.apple.activitymonitor",
    "com.apple.console",
    "com.apple.archiveutility",
    "com.cocoatech.pathfinder",
    "com.binarynights.forklift",
    "com.panic.transmit",
    // Asisten yang bisa menjalankan perintah
    "com.anthropic",
    "com.openai",
    "com.ollama",
    "ai.elementlabs.lmstudio",
];

/// `is_developer_tool` berasal dari kategori yang ditulis aplikasinya sendiri. Ia hanya bisa memperketat.
pub fn standing(app: &App, is_developer_tool: bool) -> Standing {
    if app.platform != Platform::MacOs {
        // Belum ada daftar untuk platform ini.
        return Standing::Blocked;
    }
    let id = app.id.to_ascii_lowercase();
    let is_in = |list: &[&str]| {
        list.iter().any(|entry| id.strip_prefix(entry).is_some_and(|rest| rest.is_empty() || is_child(rest)))
    };
    if is_in(BROWSERS) {
        Standing::Browser
    } else if is_developer_tool || is_in(BLOCKED) {
        Standing::Blocked
    } else {
        Standing::Allowed
    }
}

/// Vendor memberi varian akhiran titik, tanda hubung, atau angka versi.
fn is_child(rest: &str) -> bool {
    rest.starts_with(['.', '-', '_']) || rest.bytes().all(|c| c.is_ascii_digit())
}
