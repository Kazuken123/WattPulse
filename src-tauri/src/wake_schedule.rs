use chrono::{DateTime, Utc};
#[cfg(any(test, windows))]
use chrono::{NaiveDateTime, TimeDelta, TimeZone};
use serde::Serialize;

#[cfg(windows)]
pub mod windows;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WakeScheduleStatus {
    pub state: &'static str,
    pub due_ts: Option<i64>,
    pub message_vi: String,
    pub can_arm: bool,
    pub can_disable: bool,
}

impl WakeScheduleStatus {
    pub fn unavailable(message: &str) -> Self {
        Self::new("unavailable", None, message, false, false)
    }

    fn new(
        state: &'static str,
        due: Option<DateTime<Utc>>,
        message: &str,
        can_arm: bool,
        can_disable: bool,
    ) -> Self {
        Self {
            state,
            due_ts: due.map(|time| time.timestamp_millis()),
            message_vi: message.into(),
            can_arm,
            can_disable,
        }
    }
}

#[cfg(any(test, windows))]
const MIN_LEAD: TimeDelta = TimeDelta::minutes(1);
#[cfg(any(test, windows))]
const MAX_LEAD: TimeDelta = TimeDelta::days(30);
#[cfg(any(test, windows))]
const END_WINDOW: TimeDelta = TimeDelta::minutes(1);

#[cfg(any(test, windows))]
fn local_deadline<Zone: TimeZone>(
    zone: &Zone,
    local: &str,
    now: DateTime<Utc>,
) -> Result<DateTime<Utc>, &'static str> {
    let time = NaiveDateTime::parse_from_str(local, "%Y-%m-%dT%H:%M")
        .map_err(|_| "Nhập ngày và giờ đánh thức hợp lệ.")?;
    if time.format("%Y-%m-%dT%H:%M").to_string() != local {
        return Err("Nhập ngày và giờ đánh thức hợp lệ.");
    }
    let due = zone
        .from_local_datetime(&time)
        .single()
        .ok_or("Giờ này bị lặp hoặc không tồn tại khi đổi giờ địa phương. Hãy chọn giờ khác.")?
        .with_timezone(&Utc);
    if !(MIN_LEAD..=MAX_LEAD).contains(&(due - now)) {
        return Err("Chọn thời điểm cách hiện tại từ 1 phút đến 30 ngày.");
    }
    Ok(due)
}

#[cfg(any(test, windows))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Registration {
    due: DateTime<Utc>,
    enabled: bool,
    has_run: bool,
    next_run: bool,
}

#[cfg(any(test, windows))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WakeState {
    Off,
    Pending(DateTime<Utc>),
    Elapsed(DateTime<Utc>),
    Unconfirmed,
}

#[cfg(any(test, windows))]
impl WakeState {
    fn blocks_shutdown(self) -> bool {
        matches!(self, Self::Pending(_) | Self::Unconfirmed)
    }

    fn status(self, available: bool, reason_vi: &str) -> WakeScheduleStatus {
        let (state, due, message, can_disable) = match self {
            Self::Off if available => ("off", None, "Chưa có lịch đánh thức.", false),
            Self::Off => ("off", None, reason_vi, false),
            Self::Pending(due) if available => (
                "armed",
                Some(due),
                "Windows đã xác nhận lịch đánh thức.",
                true,
            ),
            Self::Pending(due) => ("limited", Some(due), reason_vi, true),
            Self::Elapsed(due) => (
                "elapsed",
                Some(due),
                "Lịch đã qua. Windows sẽ không chạy bù.",
                true,
            ),
            Self::Unconfirmed => (
                "unconfirmed",
                None,
                "Không xác nhận được lịch trong Windows Task Scheduler.",
                true,
            ),
        };
        WakeScheduleStatus::new(
            state,
            due,
            message,
            available && self != Self::Unconfirmed,
            can_disable,
        )
    }
}

#[cfg(any(test, windows))]
trait Scheduler {
    fn read(&self) -> Result<Option<Registration>, String>;
    fn validate(&self, due: DateTime<Utc>) -> Result<(), String>;
    fn create(&self, due: DateTime<Utc>) -> Result<(), String>;
    fn remove_owned(&self, due: DateTime<Utc>) -> Result<(), String>;
}

#[cfg(any(test, windows))]
fn state(scheduler: &impl Scheduler, now: DateTime<Utc>) -> WakeState {
    match scheduler.read() {
        Ok(None) => WakeState::Off,
        Ok(Some(task)) if !task.enabled => WakeState::Off,
        Ok(Some(task)) if task.has_run || task.due <= now => WakeState::Elapsed(task.due),
        Ok(Some(task)) if task.next_run => WakeState::Pending(task.due),
        Ok(Some(_)) | Err(_) => WakeState::Unconfirmed,
    }
}

#[cfg(any(test, windows))]
fn arm(
    scheduler: &impl Scheduler,
    zone: &impl TimeZone,
    local: &str,
    now: impl Fn() -> DateTime<Utc>,
) -> Result<(), String> {
    let due = local_deadline(zone, local, now())?;
    scheduler.validate(due)?;
    let existing = scheduler.read()?;
    if local_deadline(zone, local, now())? != due {
        return Err("Múi giờ đã đổi khi lưu. Hãy kiểm tra ngày và giờ rồi thử lại.".into());
    }
    if existing
        .is_some_and(|task| task.due == due && task.enabled && !task.has_run && task.next_run)
    {
        return Ok(());
    }
    if let Some(task) = existing {
        scheduler.remove_owned(task.due)?;
    }
    scheduler.create(due).map_err(|error| {
        if existing.is_some() {
            format!("Đã xóa lịch cũ. Không tạo được lịch thay thế. {error}")
        } else {
            error
        }
    })?;
    if state(scheduler, now()) == WakeState::Pending(due) {
        return Ok(());
    }
    scheduler.remove_owned(due)?;
    Err("Windows chưa xác nhận lịch mới. WattPulse đã xóa lịch chưa xác nhận.".into())
}

#[cfg(any(test, windows))]
fn disable(scheduler: &impl Scheduler) -> Result<(), String> {
    if let Some(task) = scheduler.read()? {
        scheduler.remove_owned(task.due)?;
    }
    if scheduler.read()?.is_some() {
        return Err("Windows chưa xác nhận đã tắt lịch đánh thức.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{FixedOffset, MappedLocalTime, NaiveDate};
    use std::cell::{Cell, RefCell};

    fn instant(time: &str) -> DateTime<Utc> {
        time.parse().unwrap()
    }

    #[derive(Default)]
    struct FakeScheduler {
        task: Cell<Option<Registration>>,
        operations: RefCell<Vec<&'static str>>,
        conflict: Cell<bool>,
        fail_create: Cell<bool>,
        fail_remove: Cell<bool>,
        delay_verification: Cell<bool>,
    }

    impl Scheduler for FakeScheduler {
        fn read(&self) -> Result<Option<Registration>, String> {
            if self.conflict.get() {
                return Err("foreign or unreadable task".into());
            }
            Ok(self.task.get())
        }

        fn validate(&self, _: DateTime<Utc>) -> Result<(), String> {
            self.operations.borrow_mut().push("validate");
            Ok(())
        }

        fn create(&self, due: DateTime<Utc>) -> Result<(), String> {
            self.operations.borrow_mut().push("create");
            if self.task.get().is_some() || self.fail_create.get() {
                return Err("create failed".into());
            }
            self.task.set(Some(Registration {
                due,
                enabled: true,
                has_run: false,
                next_run: !self.delay_verification.get(),
            }));
            Ok(())
        }

        fn remove_owned(&self, due: DateTime<Utc>) -> Result<(), String> {
            self.operations.borrow_mut().push("remove");
            if self.fail_remove.get() || self.task.get().is_some_and(|task| task.due != due) {
                return Err("remove failed".into());
            }
            self.task.set(None);
            Ok(())
        }
    }

    #[test]
    fn task_survives_reopens_and_early_sleep_cycles_with_the_same_deadline() {
        let backend = FakeScheduler::default();
        let now = instant("2027-01-01T11:00:00Z");
        let due = instant("2027-01-01T12:00:00Z");
        arm(&backend, &Utc, "2027-01-01T12:00", || now).unwrap();
        for minutes in [1, 21, 40, 58, 59] {
            let at = now + TimeDelta::minutes(minutes);
            assert_eq!(state(&backend, at), WakeState::Pending(due));
            assert!(state(&backend, at).blocks_shutdown());
        }
        assert_eq!(&*backend.operations.borrow(), &["validate", "create"]);
        assert_eq!(state(&backend, due), WakeState::Elapsed(due));
        assert!(!state(&backend, due + TimeDelta::days(1)).blocks_shutdown());

        // Windows can report an action run even if the machine was already awake.
        let mut consumed = backend.task.get().unwrap();
        consumed.has_run = true;
        consumed.next_run = false;
        backend.task.set(Some(consumed));
        assert_eq!(state(&backend, now), WakeState::Elapsed(due));
        backend.task.set(None);
        assert_eq!(state(&backend, due + TimeDelta::days(1)), WakeState::Off);
        assert_eq!(&*backend.operations.borrow(), &["validate", "create"]);
    }

    #[test]
    fn edits_are_explicit_and_fail_closed_on_conflicts_or_unverified_readback() {
        let backend = FakeScheduler::default();
        let now = || instant("2027-01-01T11:00:00Z");
        let original = instant("2027-01-01T12:00:00Z");
        arm(&backend, &Utc, "2027-01-01T12:00", now).unwrap();
        arm(&backend, &Utc, "2027-01-01T12:00", now).unwrap();
        assert!(arm(&backend, &Utc, "2027-01-01T10:00", now).is_err());
        assert_eq!(backend.task.get().unwrap().due, original);
        assert_eq!(
            &*backend.operations.borrow(),
            &["validate", "create", "validate"]
        );

        backend.conflict.set(true);
        assert!(arm(&backend, &Utc, "2027-01-01T12:30", now).is_err());
        assert!(disable(&backend).is_err());
        assert!(state(&backend, now()).blocks_shutdown());
        assert_eq!(backend.task.get().unwrap().due, original);

        backend.conflict.set(false);
        backend.fail_remove.set(true);
        assert!(arm(&backend, &Utc, "2027-01-01T12:30", now).is_err());
        assert_eq!(state(&backend, now()), WakeState::Pending(original));
        backend.fail_remove.set(false);
        backend.delay_verification.set(true);
        assert!(arm(&backend, &Utc, "2027-01-01T12:30", now).is_err());
        assert_eq!(state(&backend, now()), WakeState::Off);
        backend.delay_verification.set(false);

        arm(&backend, &Utc, "2027-01-01T12:40", now).unwrap();
        backend.fail_create.set(true);
        assert!(arm(&backend, &Utc, "2027-01-01T12:50", now).is_err());
        assert_eq!(state(&backend, now()), WakeState::Off);
        backend.fail_create.set(false);
        arm(&backend, &Utc, "2027-01-01T12:50", now).unwrap();
        disable(&backend).unwrap();
        disable(&backend).unwrap();
        assert_eq!(state(&backend, now()), WakeState::Off);
    }

    #[test]
    fn live_registration_readback_controls_priority_independently_of_power_source() {
        let backend = FakeScheduler::default();
        let now = || instant("2027-01-01T11:00:00Z");
        arm(&backend, &Utc, "2027-01-01T12:00", now).unwrap();
        let armed = state(&backend, now());
        for (available, expected) in [(true, "armed"), (false, "limited"), (true, "armed")] {
            assert_eq!(
                armed.status(available, "DC wake timers disabled").state,
                expected
            );
            assert!(armed.blocks_shutdown());
        }
        assert_eq!(&*backend.operations.borrow(), &["validate", "create"]);
        let mut task = backend.task.get().unwrap();
        task.next_run = false;
        backend.task.set(Some(task));
        assert_eq!(state(&backend, now()), WakeState::Unconfirmed);
        assert!(state(&backend, now()).blocks_shutdown());
        assert!(!state(&backend, now()).status(true, "").can_arm);
        task.enabled = false;
        backend.task.set(Some(task));
        assert!(!state(&backend, now()).blocks_shutdown());
    }

    #[derive(Clone)]
    struct TransitionZone;

    impl TimeZone for TransitionZone {
        type Offset = FixedOffset;

        fn from_offset(_: &Self::Offset) -> Self {
            Self
        }

        fn offset_from_local_date(&self, _: &NaiveDate) -> MappedLocalTime<Self::Offset> {
            unreachable!("tests resolve local date and time together")
        }

        fn offset_from_local_datetime(
            &self,
            time: &NaiveDateTime,
        ) -> MappedLocalTime<Self::Offset> {
            let standard = FixedOffset::west_opt(5 * 3600).unwrap();
            let daylight = FixedOffset::west_opt(4 * 3600).unwrap();
            match time.format("%m-%dT%H").to_string().as_str() {
                "03-14T02" => MappedLocalTime::None,
                "11-07T01" => MappedLocalTime::Ambiguous(daylight, standard),
                "03-14T03" => MappedLocalTime::Single(daylight),
                _ => MappedLocalTime::Single(standard),
            }
        }

        fn offset_from_utc_date(&self, _: &NaiveDate) -> Self::Offset {
            unreachable!("tests start from a civil time")
        }

        fn offset_from_utc_datetime(&self, _: &NaiveDateTime) -> Self::Offset {
            unreachable!("tests start from a civil time")
        }
    }

    #[test]
    fn local_dst_gap_and_fold_are_rejected_and_the_saved_instant_survives_zone_change() {
        let zone = TransitionZone;
        let backend = FakeScheduler::default();
        let before_spring = || instant("2027-03-13T17:00:00Z");
        let before_fall = instant("2027-11-06T17:00:00Z");
        assert!(arm(&backend, &zone, "2027-03-14T02:30", before_spring).is_err());
        assert!(local_deadline(&zone, "2027-11-07T01:30", before_fall).is_err());
        arm(&backend, &zone, "2027-03-14T03:30", before_spring).unwrap();
        let due = instant("2027-03-14T07:30:00Z");
        assert_eq!(backend.task.get().unwrap().due, due);
        let other_zone = FixedOffset::east_opt(7 * 3600).unwrap();
        assert_eq!(
            due.with_timezone(&other_zone).format("%H:%M").to_string(),
            "14:30"
        );
        assert_eq!(state(&backend, before_spring()), WakeState::Pending(due));
    }

    #[test]
    fn clock_change_during_validation_cannot_replace_a_schedule_with_a_past_trigger() {
        let backend = FakeScheduler::default();
        let now = Cell::new(instant("2027-01-01T11:00:00Z"));
        let due = instant("2027-01-01T12:00:00Z");
        arm(&backend, &Utc, "2027-01-01T12:00", || now.get()).unwrap();
        assert!(arm(&backend, &Utc, "2027-01-01T13:00", || now
            .replace(instant("2027-01-01T13:00:01Z")))
        .is_err());
        assert_eq!(backend.task.get().unwrap().due, due);
        assert!(local_deadline(&Utc, "2027-02-01T11:00", instant("2027-01-01T11:00:00Z")).is_err());
    }
}
