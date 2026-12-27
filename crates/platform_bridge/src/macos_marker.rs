//! Yang digambar COSMUS di atas aplikasi lain: bingkai mode penunjuk dan panel melayangnya. Keduanya jendela milik COSMUS
//! sendiri. Bingkainya tidak bisa diklik, dan panelnya menyingkir dari tempat yang akan ditekan COSMUS.
#![expect(unsafe_code, reason = "membuat jendela AppKit hanya tersedia sebagai fungsi unsafe")]

use std::cell::RefCell;

use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSBox, NSBoxType, NSColor, NSFont, NSStatusWindowLevel,
    NSTextAlignment, NSTextField, NSTitlePosition, NSView, NSWindow, NSWindowCollectionBehavior,
    NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

use crate::{
    PANEL,
    macos_hand::{from_below, on_main},
    sight::Area,
};

/// Jarak bingkainya dari yang ditandai.
const AROUND: f64 = 6.;
const LINE: f64 = 3.;
const CORNER: f64 = 8.;
const LABEL: NSSize = NSSize { width: 132., height: 24. };
const TEXT_SIZE: f64 = 13.;
/// Jarak panelnya dari tepi layar sesudah menyingkir.
const EDGE: f64 = 16.;

thread_local! {
    /// Dipakai ulang dan tidak pernah ditutup, jadi AppKit tidak pernah melepasnya sendiri.
    static MARKER: RefCell<Option<Marker>> = const { RefCell::new(None) };
}

struct Marker {
    window: Retained<NSWindow>,
    frame: Retained<NSBox>,
    plate: Retained<NSBox>,
    label: Retained<NSTextField>,
}

/// Menandai `area`, dalam titik layar yang dihitung dari atas.
pub fn show(area: Area, words: &'static str) -> bool {
    let shown = on_main(move |mtm| {
        MARKER.with_borrow_mut(|marker| marker.get_or_insert_with(|| Marker::new(mtm)).show(area, words));
    });
    shown.is_some()
}

pub fn hide() {
    let _ = on_main(|_| {
        MARKER.with_borrow(|marker| {
            if let Some(marker) = marker {
                marker.window.orderOut(None);
            }
        });
    });
}

impl Marker {
    fn new(mtm: MainThreadMarker) -> Self {
        let nowhere = NSRect::new(NSPoint::new(0., 0.), LABEL);
        // SAFETY: jendelanya baru dibuat, dan `show` tidak pernah menutupnya, jadi tidak dilepas dua kali.
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                nowhere,
                NSWindowStyleMask::Borderless,
                NSBackingStoreType::Buffered,
                true,
            )
        };
        window.setOpaque(false);
        window.setBackgroundColor(Some(&NSColor::clearColor()));
        window.setHasShadow(false);
        window.setIgnoresMouseEvents(true);
        window.setCanHide(false);
        window.setLevel(NSStatusWindowLevel);
        window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );

        let ink = NSColor::colorWithSRGBRed_green_blue_alpha(0.059, 0.42, 0.376, 1.);
        let frame = plain_box(mtm);
        frame.setBorderWidth(LINE);
        frame.setBorderColor(&ink);
        frame.setCornerRadius(CORNER);
        frame.setFillColor(&NSColor::clearColor());
        let plate = plain_box(mtm);
        plate.setBorderWidth(0.);
        plate.setCornerRadius(LABEL.height / 2.);
        plate.setFillColor(&ink);
        let label = NSTextField::labelWithString(&NSString::new(), mtm);
        label.setTextColor(Some(&NSColor::whiteColor()));
        label.setFont(Some(&NSFont::boldSystemFontOfSize(TEXT_SIZE)));
        label.setAlignment(NSTextAlignment::Center);
        label.setFrame(NSRect::new(NSPoint::new(0., 3.), NSSize::new(LABEL.width, LABEL.height - 6.)));
        plate.addSubview(&label);
        let content = NSView::new(mtm);
        content.addSubview(&frame);
        content.addSubview(&plate);
        window.setContentView(Some(&content));
        Self { window, frame, plate, label }
    }

    fn show(&self, area: Area, words: &'static str) {
        let Placed { window, frame, plate } = placed(area);
        let origin = from_below((window.x, window.y + window.height));
        self.window.setFrame_display(NSRect::new(origin, NSSize::new(window.width, window.height)), false);
        let inside = |area: Area| {
            let below = window.height - area.y - area.height;
            NSRect::new(NSPoint::new(area.x, below), NSSize::new(area.width, area.height))
        };
        self.frame.setFrame(inside(frame));
        self.plate.setFrame(inside(plate));
        self.label.setStringValue(&NSString::from_str(words));
        self.window.orderFrontRegardless();
    }
}

fn plain_box(mtm: MainThreadMarker) -> Retained<NSBox> {
    let shape = NSBox::new(mtm);
    shape.setBoxType(NSBoxType::Custom);
    shape.setTitlePosition(NSTitlePosition::NoTitle);
    shape.setContentViewMargins(NSSize::new(0., 0.));
    shape
}

/// Letak jendelanya di layar, lalu letak bingkai dan tulisannya di dalam jendela itu. Semuanya dihitung dari atas.
#[derive(Debug, PartialEq)]
struct Placed {
    window: Area,
    frame: Area,
    plate: Area,
}

/// Tulisannya di atas bingkai, atau di bawahnya bila di atas tidak ada tempat.
fn placed(area: Area) -> Placed {
    let (width, height) = (area.width + 2. * AROUND, area.height + 2. * AROUND);
    let room = LABEL.height + AROUND;
    let is_above = area.y - AROUND >= room;
    let top = if is_above { area.y - AROUND - room } else { area.y - AROUND };
    Placed {
        window: Area { x: area.x - AROUND, y: top, width: width.max(LABEL.width), height: height + room },
        frame: Area { x: 0., y: if is_above { room } else { 0. }, width, height },
        plate: Area {
            x: 0.,
            y: if is_above { 0. } else { height + AROUND },
            width: LABEL.width,
            height: LABEL.height,
        },
    }
}

fn panels(mtm: MainThreadMarker) -> impl Iterator<Item = Retained<NSWindow>> {
    let windows = NSApplication::sharedApplication(mtm).windows();
    windows.iter().filter(|window| window.title().to_string() == PANEL).collect::<Vec<_>>().into_iter()
}

/// Panel melayangnya tetap terlihat saat COSMUS disembunyikan. Hanya berlaku dari thread utama.
pub fn keep_panel() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    for panel in panels(mtm) {
        panel.setCanHide(false);
        panel.setHidesOnDeactivate(false);
    }
}

/// Bila yang menutupi `at` adalah panel COSMUS sendiri, panelnya pindah ke sisi layar yang lain. `at` dihitung dari bawah,
/// seperti di AppKit. `false` bila yang menutupinya bukan panel itu.
pub fn step_aside(number: isize, at: NSPoint, mtm: MainThreadMarker) -> bool {
    let Some(panel) = panels(mtm).find(|panel| panel.windowNumber() == number) else { return false };
    let Some(screen) = panel.screen() else { return false };
    let (room, size) = (screen.visibleFrame(), panel.frame().size);
    panel.setFrameOrigin(across(room, size, at));
    true
}

/// Sudut atas di sisi yang tidak memuat `at`.
fn across(room: NSRect, size: NSSize, at: NSPoint) -> NSPoint {
    let is_left = at.x < room.origin.x + room.size.width / 2.;
    let x = if is_left { room.origin.x + room.size.width - size.width - EDGE } else { room.origin.x + EDGE };
    NSPoint::new(x, room.origin.y + room.size.height - size.height - EDGE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn within(outer: Area, inner: Area) -> bool {
        inner.x >= 0.
            && inner.y >= 0.
            && inner.x + inner.width <= outer.width
            && inner.y + inner.height <= outer.height
    }

    #[test]
    fn the_frame_surrounds_the_target_and_the_words_stay_beside_it() {
        for y in [0., 20., 400.] {
            let target = Area { x: 300., y, width: 80., height: 24. };
            let Placed { window, frame, plate } = placed(target);
            assert!(within(window, frame) && within(window, plate), "{y}");
            let left_on_screen = window.x + frame.x;
            let top_on_screen = window.y + frame.y;
            assert_eq!((left_on_screen, top_on_screen), (target.x - AROUND, target.y - AROUND));
            // Tulisannya tidak menutupi yang ditandai.
            assert!(plate.y + plate.height <= frame.y || plate.y >= frame.y + frame.height, "{y}");
        }
    }

    #[test]
    fn the_panel_always_leaves_the_point_it_covered() {
        let room = NSRect::new(NSPoint::new(0., 0.), NSSize::new(1440., 875.));
        let size = NSSize::new(320., 150.);
        for at in [NSPoint::new(1300., 800.), NSPoint::new(100., 800.), NSPoint::new(719., 860.)] {
            let to = across(room, size, at);
            let covers =
                at.x >= to.x && at.x <= to.x + size.width && at.y >= to.y && at.y <= to.y + size.height;
            assert!(!covers, "{at:?} {to:?}");
            assert!(to.x >= 0. && to.x + size.width <= room.size.width);
        }
    }
}
