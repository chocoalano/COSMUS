//! Acara Kalender dan Pengingat di Mac ini lewat EventKit. Hanya dibaca, dan yang diambil hanya ID, judul, dan
//! waktunya. Catatan, lokasi, tautan, dan peserta tidak pernah disentuh.
#![expect(unsafe_code, reason = "EventKit hanya tersedia lewat Objective-C")]

use std::{ops::Range, sync::mpsc, time::Duration};

use block2::RcBlock;
use objc2::{
    rc::{Retained, autoreleasepool},
    runtime::Bool,
};
use objc2_event_kit::{
    EKAuthorizationStatus, EKCalendarItem, EKEntityType, EKEvent, EKEventStatus, EKEventStore, EKReminder,
};
use objc2_foundation::{NSArray, NSBundle, NSCalendar, NSDate, NSError, NSString, ns_string};

use crate::{Agenda, AgendaAccess, AgendaItem, AgendaKind, BridgeError};

const FETCH: Duration = Duration::from_secs(10);

#[derive(Debug, Default, Clone, Copy)]
pub struct NativeAgenda;

impl Agenda for NativeAgenda {
    fn access(&self, kind: AgendaKind) -> AgendaAccess {
        // SAFETY: metode kelas tanpa syarat.
        let status = unsafe { EKEventStore::authorizationStatusForEntityType(entity(kind)) };
        autoreleasepool(|_| access_of(status, explains(kind)))
    }

    fn request(&self, kind: AgendaKind) -> Result<(), BridgeError> {
        autoreleasepool(|_| request(kind))
    }

    fn between(&self, kind: AgendaKind, window: Range<i64>) -> Result<Vec<AgendaItem>, BridgeError> {
        autoreleasepool(|_| read(self.access(kind), kind, window))
    }
}

const fn entity(kind: AgendaKind) -> EKEntityType {
    match kind {
        AgendaKind::Events => EKEntityType::Event,
        AgendaKind::Reminders => EKEntityType::Reminder,
    }
}

/// Izin hanya-tulis tidak cukup untuk membaca, dan keadaan yang belum dikenal dianggap ditolak.
fn access_of(status: EKAuthorizationStatus, explains: bool) -> AgendaAccess {
    match status {
        EKAuthorizationStatus::FullAccess => AgendaAccess::Granted,
        _ if !explains => AgendaAccess::Unsupported,
        EKAuthorizationStatus::NotDetermined => AgendaAccess::NotAsked,
        _ => AgendaAccess::Refused,
    }
}

/// Alasan untuk dialog izinnya tertulis di Info.plist. Tanpa itu OS bisa menghentikan proses yang bertanya, jadi
/// COSMUS yang tidak dijalankan dari bundelnya tidak pernah bertanya.
fn explains(kind: AgendaKind) -> bool {
    NSBundle::mainBundle().objectForInfoDictionaryKey(reason(kind)).is_some()
}

fn reason(kind: AgendaKind) -> &'static NSString {
    match kind {
        AgendaKind::Events => ns_string!("NSCalendarsFullAccessUsageDescription"),
        AgendaKind::Reminders => ns_string!("NSRemindersFullAccessUsageDescription"),
    }
}

fn request(kind: AgendaKind) -> Result<(), BridgeError> {
    if !explains(kind) {
        return Err(BridgeError::Unsupported);
    }
    // SAFETY: konstruktor tanpa syarat.
    let store = unsafe { EKEventStore::new() };
    let asking = store.clone();
    // Store harus tetap hidup sampai pengguna menjawab. Jawabannya dibaca lewat `access`.
    let answered = RcBlock::new(move |_: Bool, _: *mut NSError| {
        let _ = &asking;
    });
    // SAFETY: blok disalin OS dan tetap sah sesudah fungsi ini selesai.
    unsafe {
        match kind {
            AgendaKind::Events => store.requestFullAccessToEventsWithCompletion(RcBlock::as_ptr(&answered)),
            AgendaKind::Reminders => {
                store.requestFullAccessToRemindersWithCompletion(RcBlock::as_ptr(&answered));
            }
        }
    }
    Ok(())
}

fn read(access: AgendaAccess, kind: AgendaKind, window: Range<i64>) -> Result<Vec<AgendaItem>, BridgeError> {
    if access != AgendaAccess::Granted {
        return Err(BridgeError::PermissionMissing);
    }
    // Store baru di tiap pembacaan, karena store lama tidak mengikuti izin yang berubah.
    // SAFETY: konstruktor tanpa syarat.
    let store = unsafe { EKEventStore::new() };
    match kind {
        AgendaKind::Events => Ok(events(&store, &window)),
        AgendaKind::Reminders => reminders(&store, window),
    }
}

fn events(store: &EKEventStore, window: &Range<i64>) -> Vec<AgendaItem> {
    // SAFETY: predikatnya dibuat store yang sama, seperti yang disyaratkan.
    let found = unsafe {
        let within = store.predicateForEventsWithStartDate_endDate_calendars(
            &date(window.start),
            &date(window.end),
            None,
        );
        store.eventsMatchingPredicate(&within)
    };
    found.iter().filter_map(|event| event_item(&event, window)).collect()
}

fn reminders(store: &EKEventStore, window: Range<i64>) -> Result<Vec<AgendaItem>, BridgeError> {
    let (send, receive) = mpsc::channel();
    let (from, until) = (date(window.start), date(window.end));
    let found = RcBlock::new(move |found: *mut NSArray<EKReminder>| {
        // SAFETY: kosong, atau larik yang sah selama blok ini berjalan.
        let found = unsafe { found.as_ref() };
        let items = found.map(|found| {
            found.iter().filter_map(|reminder| reminder_item(&reminder, &window)).collect::<Vec<_>>()
        });
        let _ = send.send(items);
    });
    // SAFETY: predikatnya dibuat store yang sama, dan blok disalin OS.
    let fetching = unsafe {
        let due = store.predicateForIncompleteRemindersWithDueDateStarting_ending_calendars(
            Some(&from),
            Some(&until),
            None,
        );
        store.fetchRemindersMatchingPredicate_completion(&due, &found)
    };
    receive.recv_timeout(FETCH).ok().flatten().ok_or_else(|| {
        // SAFETY: penanda dari permintaan di atas.
        unsafe { store.cancelFetchRequest(&fetching) };
        BridgeError::TargetUnavailable
    })
}

/// Acara yang dimulai di dalam jendela. Acara sepanjang hari tidak punya jam mulai.
fn event_item(event: &EKEvent, window: &Range<i64>) -> Option<AgendaItem> {
    // SAFETY: getter tanpa syarat.
    let (is_timed, start) =
        unsafe { (!event.isAllDay() && event.status() != EKEventStatus::Canceled, event.startDate()) };
    is_timed.then(|| item(event, &start)).filter(|item| window.contains(&item.at_ms))
}

fn reminder_item(reminder: &EKReminder, window: &Range<i64>) -> Option<AgendaItem> {
    // SAFETY: getter tanpa syarat.
    let due = unsafe { reminder.dueDateComponents() }?;
    let due = NSCalendar::currentCalendar().dateFromComponents(&due)?;
    Some(item(reminder, &due)).filter(|item| window.contains(&item.at_ms))
}

fn item(item: &EKCalendarItem, at: &NSDate) -> AgendaItem {
    // SAFETY: getter tanpa syarat.
    let (id, title) = unsafe { (item.calendarItemIdentifier(), item.title()) };
    AgendaItem {
        id: id.to_string(),
        title: title.to_string(),
        at_ms: (at.timeIntervalSince1970() * 1000.).round() as i64,
    }
}

fn date(at_ms: i64) -> Retained<NSDate> {
    NSDate::dateWithTimeIntervalSince1970(at_ms as f64 / 1000.)
}

#[cfg(test)]
mod tests {
    use objc2_foundation::NSDateComponents;

    use super::*;

    const START: i64 = 1_790_000_000_000;

    fn event(start_ms: i64) -> Retained<EKEvent> {
        // SAFETY: acara baru yang tidak pernah disimpan ke kalender mana pun.
        unsafe {
            let event = EKEvent::eventWithEventStore(&EKEventStore::new());
            event.setTitle(Some(&NSString::from_str("Rapat vendor")));
            event.setStartDate(Some(&date(start_ms)));
            event.setEndDate(Some(&date(start_ms + 3_600_000)));
            event
        }
    }

    fn reminder(due: Option<&NSDateComponents>) -> Retained<EKReminder> {
        // SAFETY: pengingat baru yang tidak pernah disimpan.
        unsafe {
            let reminder = EKReminder::reminderWithEventStore(&EKEventStore::new());
            reminder.setTitle(Some(&NSString::from_str("Bayar listrik")));
            reminder.setDueDateComponents(due);
            reminder
        }
    }

    #[test]
    fn only_full_access_can_read() {
        let seen = [
            (EKAuthorizationStatus::FullAccess, AgendaAccess::Granted),
            (EKAuthorizationStatus::NotDetermined, AgendaAccess::NotAsked),
            (EKAuthorizationStatus::Denied, AgendaAccess::Refused),
            (EKAuthorizationStatus::Restricted, AgendaAccess::Refused),
            (EKAuthorizationStatus::WriteOnly, AgendaAccess::Refused),
            (EKAuthorizationStatus(99), AgendaAccess::Refused),
        ];
        for (status, access) in seen {
            assert_eq!(access_of(status, true), access, "{status:?}");
        }
    }

    /// EventKit menghentikan proses yang bertanya tanpa menjelaskan alasannya di Info.plist.
    #[test]
    fn a_program_without_a_usage_description_never_asks() {
        assert_eq!(access_of(EKAuthorizationStatus::NotDetermined, false), AgendaAccess::Unsupported);
        assert_eq!(access_of(EKAuthorizationStatus::FullAccess, false), AgendaAccess::Granted);
        for kind in [AgendaKind::Events, AgendaKind::Reminders] {
            assert!(!explains(kind));
            assert_eq!(request(kind), Err(BridgeError::Unsupported));
        }
    }

    /// Bundel yang dirakit `scripts/jalankan.sh` memuat alasan untuk kedua izin.
    #[test]
    fn the_app_bundle_explains_both_permissions() {
        let bundle = include_str!("../../desktop/macos/Info.plist");
        for kind in [AgendaKind::Events, AgendaKind::Reminders] {
            let explained = format!("<key>{}</key>\n\t<string>COSMUS membaca", reason(kind));
            assert!(bundle.contains(&explained), "{explained}");
        }
    }

    #[test]
    fn nothing_is_read_without_the_permission() {
        for kind in [AgendaKind::Events, AgendaKind::Reminders] {
            for access in [AgendaAccess::NotAsked, AgendaAccess::Refused, AgendaAccess::Unsupported] {
                let read = read(access, kind, START..START + 1);
                assert_eq!(read.unwrap_err(), BridgeError::PermissionMissing);
            }
        }
    }

    #[test]
    fn an_event_gives_its_title_and_start_and_nothing_else() {
        let event = event(START);
        // SAFETY: acara milik tes ini.
        unsafe {
            event.setNotes(Some(&NSString::from_str("catatan pribadi")));
            event.setLocation(Some(&NSString::from_str("ruang rahasia")));
        }
        let item = event_item(&event, &(START..START + 1)).unwrap();
        assert_eq!((item.title.as_str(), item.at_ms), ("Rapat vendor", START));
        assert!(!item.id.is_empty());
        let shown = format!("{item:?}");
        assert!(!shown.contains("Rapat") && !shown.contains(&item.id), "{shown}");
    }

    #[test]
    fn events_outside_the_window_or_without_a_time_are_left_out() {
        // Acara yang sudah lama berjalan tetap dikembalikan OS karena masih beririsan dengan jendelanya.
        for start in [START - 1000, START + 5000] {
            assert_eq!(event_item(&event(start), &(START..START + 5000)), None);
        }
        let all_day = event(START);
        // SAFETY: acara milik tes ini.
        unsafe { all_day.setAllDay(true) };
        assert_eq!(event_item(&all_day, &(START - 90_000_000..START + 1)), None);
    }

    #[test]
    fn a_reminder_is_due_at_its_own_time() {
        let day = NSDateComponents::new();
        day.setYear(2026);
        day.setMonth(12);
        day.setDay(26);
        let midnight = reminder_item(&reminder(Some(&day)), &(0..i64::MAX)).unwrap();
        day.setHour(9);
        day.setMinute(30);
        let item = reminder_item(&reminder(Some(&day)), &(0..i64::MAX)).unwrap();
        assert_eq!(item.at_ms - midnight.at_ms, (9 * 60 + 30) * 60 * 1000);
        assert_eq!(item.title, "Bayar listrik");
        assert_eq!(reminder_item(&reminder(Some(&day)), &(0..item.at_ms)), None);
        assert_eq!(reminder_item(&reminder(None), &(0..i64::MAX)), None);
    }
}
