use chrono::{DateTime, Utc};
#[cfg(any(test, windows))]
use chrono::{Datelike, NaiveDateTime, NaiveTime, TimeDelta, TimeZone};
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
    pub recurring_until_ts: Option<i64>,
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
            recurring_until_ts: None,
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
const ALL_WEEKDAYS: u8 = 0x7f;
#[cfg(any(test, windows))]
const RECURRENCE_DAYS: u64 = 30;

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
#[derive(Clone, Debug, PartialEq, Eq)]
enum Plan {
    Once(DateTime<Utc>),
    Recurring(Vec<DateTime<Utc>>),
}

#[cfg(any(test, windows))]
impl Plan {
    fn dates(&self) -> &[DateTime<Utc>] {
        match self {
            Self::Once(due) => std::slice::from_ref(due),
            Self::Recurring(dates) => dates,
        }
    }

    fn next(&self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        self.dates().iter().copied().find(|due| *due > now)
    }

    fn last(&self) -> DateTime<Utc> {
        *self
            .dates()
            .last()
            .expect("plans have at least one trigger")
    }
}

#[cfg(any(test, windows))]
fn recurrence(
    zone: &impl TimeZone,
    local: &str,
    weekdays: u8,
    now: DateTime<Utc>,
) -> Result<Plan, &'static str> {
    let time = NaiveTime::parse_from_str(local, "%H:%M")
        .ok()
        .filter(|time| time.format("%H:%M").to_string() == local)
        .ok_or("Nhập giờ đánh thức hợp lệ.")?;
    if weekdays == 0 || weekdays & !ALL_WEEKDAYS != 0 {
        return Err("Chọn ít nhất một ngày trong tuần.");
    }
    let today = now.with_timezone(zone).date_naive();
    // Resolve each civil date separately. Only a single unambiguous instant
    // becomes a one-time trigger, even across a change in the UTC offset.
    let dates: Vec<_> = (0..=RECURRENCE_DAYS)
        .filter_map(|offset| today.checked_add_days(chrono::Days::new(offset)))
        .filter(|date| weekdays & (1 << date.weekday().num_days_from_monday()) != 0)
        .filter_map(|date| zone.from_local_datetime(&date.and_time(time)).single())
        .map(|due| due.with_timezone(&Utc))
        .filter(|due| (MIN_LEAD..=MAX_LEAD).contains(&(*due - now)))
        .collect();
    if dates.is_empty() {
        return Err("Không có thời điểm hợp lệ trong 30 ngày tới.");
    }
    Ok(Plan::Recurring(dates))
}

#[cfg(any(test, windows))]
#[derive(Clone, Debug, PartialEq, Eq)]
struct Registration {
    plan: Plan,
    enabled: bool,
    has_run: bool,
    next_run: Option<DateTime<Utc>>,
}

#[cfg(any(test, windows))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WakeState {
    Off,
    Pending(DateTime<Utc>),
    Recurring(DateTime<Utc>, DateTime<Utc>),
    Elapsed(DateTime<Utc>),
    Unconfirmed,
}

#[cfg(any(test, windows))]
impl WakeState {
    fn blocks_shutdown(self) -> bool {
        matches!(
            self,
            Self::Pending(_) | Self::Recurring(..) | Self::Unconfirmed
        )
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
            Self::Recurring(next, _) if available => (
                "armed",
                Some(next),
                "Windows đã xác nhận lịch lặp. Lần tiếp theo",
                true,
            ),
            Self::Recurring(next, _) => ("limited", Some(next), reason_vi, true),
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
        let mut status = WakeScheduleStatus::new(
            state,
            due,
            message,
            available && self != Self::Unconfirmed,
            can_disable,
        );
        if let Self::Recurring(_, last) = self {
            status.recurring_until_ts = Some(last.timestamp_millis());
        }
        status
    }
}

#[cfg(any(test, windows))]
trait Scheduler {
    fn read(&self) -> Result<Option<Registration>, String>;
    fn validate(&self, plan: &Plan) -> Result<(), String>;
    fn mark_edit_pending(&self) -> Result<(), String> { Ok(()) }
    fn create(&self, plan: &Plan) -> Result<(), String>;
    fn replace_owned(&self, previous: &Plan, plan: &Plan) -> Result<(), String>;
    fn remove_owned(&self, plan: &Plan) -> Result<(), String>;
}

#[cfg(any(test, windows))]
#[derive(Debug, PartialEq, Eq)]
enum ArmFailure {
    Unchanged(String),
    OldRetained(String),
    NoConfirmedAlarm { message: String, uncertain: bool },
}

#[cfg(any(test, windows))]
impl ArmFailure {
    fn uncertainty(&self) -> bool {
        matches!(self, Self::NoConfirmedAlarm { uncertain: true, .. })
    }

    fn message(self) -> String {
        match self {
            Self::Unchanged(message) => message,
            Self::OldRetained(message) => format!("Đã giữ lịch đánh thức trước đó. {message}"),
            Self::NoConfirmedAlarm { message, uncertain: false } => {
                format!("Chưa có lịch đánh thức được xác nhận. {message}")
            }
            Self::NoConfirmedAlarm { message, uncertain: true } => {
                format!("Chưa xác nhận được lịch đánh thức. Hãy đặt lại hoặc tắt lịch để xác nhận. {message}")
            }
        }
    }
}

#[cfg(any(test, windows))]
fn state(scheduler: &impl Scheduler, now: DateTime<Utc>) -> WakeState {
    match scheduler.read() {
        Ok(None) => WakeState::Off,
        Ok(Some(task)) if !task.enabled => WakeState::Off,
        Ok(Some(task)) => registration_state(&task, now),
        Err(_) => WakeState::Unconfirmed,
    }
}

#[cfg(any(test, windows))]
fn registration_state(task: &Registration, now: DateTime<Utc>) -> WakeState {
    match (&task.plan, task.plan.next(now), task.next_run) {
        (Plan::Once(due), _, _) if task.has_run => WakeState::Elapsed(*due),
        (_, None, _) => WakeState::Elapsed(task.plan.last()),
        (Plan::Once(_), Some(expected), Some(next)) if expected == next => WakeState::Pending(next),
        (Plan::Recurring(_), Some(expected), Some(next)) if expected == next => {
            WakeState::Recurring(next, task.plan.last())
        }
        _ => WakeState::Unconfirmed,
    }
}

#[cfg(any(test, windows))]
fn arm(
    scheduler: &impl Scheduler,
    resolve: impl Fn(DateTime<Utc>) -> Result<Plan, &'static str>,
    now: impl Fn() -> DateTime<Utc>,
) -> Result<(), ArmFailure> {
    let resolved_at = now();
    let plan = resolve(resolved_at).map_err(|message| ArmFailure::Unchanged(message.into()))?;
    scheduler.validate(&plan).map_err(ArmFailure::Unchanged)?;
    let existing = scheduler.read().map_err(ArmFailure::Unchanged)?;
    let checked_at = now();
    if checked_at < resolved_at || resolve(checked_at).ok().as_ref() != Some(&plan) {
        return Err(ArmFailure::Unchanged(
            "Giờ hoặc múi giờ đã đổi khi lưu. Hãy kiểm tra lịch rồi thử lại.".into(),
        ));
    }
    let old = existing.as_ref().filter(|task| task.enabled && confirmed(task, checked_at));
    if old.is_some_and(|task| task.plan == plan) {
        return Ok(());
    }

    scheduler.mark_edit_pending().map_err(ArmFailure::Unchanged)?;
    // Use the same task name throughout. Inspect native state even if the write
    // reported failure because Task Scheduler does not guarantee rollback.
    let write = match &existing {
        Some(task) => scheduler.replace_owned(&task.plan, &plan),
        None => scheduler.create(&plan),
    };
    let observed = scheduler.read();
    let observed_at = now();
    let live = observed.as_ref().ok().and_then(Option::as_ref);
    if same_future_alarm(live, &plan, checked_at, observed_at) {
        return Ok(());
    }
    let message = write.err().unwrap_or_else(|| "Windows chưa xác nhận lịch mới.".into());
    if let Some(old) = old {
        // The original recurring registration remains valid when an occurrence
        // passes, provided Windows confirms its next future occurrence.
        if retained_alarm(live, &old.plan, checked_at, observed_at) {
            return Err(ArmFailure::OldRetained(message));
        }

        // Track every sampled instant. A later wall-clock regression must not
        // restore an occurrence already observed as elapsed during this edit.
        let rollback_at = now().max(checked_at).max(observed_at);
        if let Some(restore) = future_alarm(&old.plan, checked_at, rollback_at) {
            match observed {
                Ok(None) => { let _ = scheduler.create(&restore); }
                Ok(Some(task)) if task.plan == old.plan => {
                    let _ = scheduler.replace_owned(&old.plan, &restore);
                }
                // The scheduler independently revalidates ownership of the candidate.
                _ => { let _ = scheduler.replace_owned(&plan, &restore); }
            }
            let restored = scheduler.read();
            let restored_at = now();
            if retained_alarm(
                restored.as_ref().ok().and_then(Option::as_ref), &restore, rollback_at, restored_at,
            ) {
                return Err(ArmFailure::OldRetained(message));
            }
            // If a one-time rollback crossed its deadline, do not keep or rearm it.
            if matches!(restore, Plan::Once(_)) && restore.next(now().max(restored_at).max(rollback_at)).is_none() {
                let _ = scheduler.remove_owned(&restore);
            }
        }
    }

    // An unverified candidate must never accumulate alongside the previous alarm.
    // If ownership cannot be re-established, leave the task alone and veto shutdown.
    let removed = if existing.as_ref().is_some_and(|task| task.plan == plan) {
        false
    } else {
        scheduler.remove_owned(&plan).is_ok()
    };
    let absent = removed && matches!(scheduler.read(), Ok(None));
    Err(ArmFailure::NoConfirmedAlarm {
        message,
        uncertain: old.is_some() || !absent,
    })
}

#[cfg(any(test, windows))]
fn same_future_alarm(
    observed: Option<&Registration>,
    plan: &Plan,
    before: DateTime<Utc>,
    after: DateTime<Utc>,
) -> bool {
    after >= before && plan.next(before) == plan.next(after)
        && observed.is_some_and(|task| task.enabled && &task.plan == plan && confirmed(task, after))
}

#[cfg(any(test, windows))]
fn retained_alarm(observed: Option<&Registration>, plan: &Plan, before: DateTime<Utc>, after: DateTime<Utc>) -> bool {
    if after < before {
        return false;
    }
    match plan {
        Plan::Once(_) => same_future_alarm(observed, plan, before, after),
        Plan::Recurring(_) => observed.is_some_and(|task| task.enabled && &task.plan == plan && confirmed(task, after)),
    }
}

#[cfg(any(test, windows))]
fn future_alarm(plan: &Plan, before: DateTime<Utc>, now: DateTime<Utc>) -> Option<Plan> {
    // Never resurrect a consumed occurrence if the clock regresses. Recurring
    // rollback may cross an occurrence; restore only its genuinely future tail.
    let cutoff = before.max(now);
    plan.next(cutoff)?;
    Some(match plan {
        Plan::Once(due) => Plan::Once(*due),
        Plan::Recurring(dates) => Plan::Recurring(dates.iter().copied().filter(|due| *due > cutoff).collect()),
    })
}

#[cfg(any(test, windows))]
fn confirmed(task: &Registration, now: DateTime<Utc>) -> bool {
    matches!(
        registration_state(task, now),
        WakeState::Pending(_) | WakeState::Recurring(..)
    )
}

#[cfg(any(test, windows))]
fn disable(scheduler: &impl Scheduler) -> Result<(), String> {
    if let Some(task) = scheduler.read()? {
        scheduler.remove_owned(&task.plan)?;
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

    fn arm(
        scheduler: &impl Scheduler,
        zone: &impl TimeZone,
        local: &str,
        now: impl Fn() -> DateTime<Utc>,
    ) -> Result<(), ArmFailure> {
        super::arm(
            scheduler,
            |at| local_deadline(zone, local, at).map(Plan::Once),
            now,
        )
    }

    #[derive(Default)]
    struct FakeScheduler {
        task: RefCell<Option<Registration>>,
        operations: RefCell<Vec<&'static str>>,
        conflict: Cell<bool>,
        fail_create: Cell<bool>,
        fail_remove: Cell<bool>,
        fail_replace: Cell<bool>,
        delay_verification: Cell<bool>,
        error_after_write: Cell<bool>,
        read_error_after_write: Cell<bool>,
        read_error: Cell<bool>,
        lose_task_on_replace: Cell<bool>,
    }

    impl Scheduler for FakeScheduler {
        fn read(&self) -> Result<Option<Registration>, String> {
            if self.conflict.get() || self.read_error.replace(false) {
                return Err("foreign or unreadable task".into());
            }
            Ok(self.task.borrow().clone())
        }

        fn validate(&self, _: &Plan) -> Result<(), String> {
            self.operations.borrow_mut().push("validate");
            Ok(())
        }

        fn create(&self, plan: &Plan) -> Result<(), String> {
            self.operations.borrow_mut().push("create");
            if self.task.borrow().is_some() || self.fail_create.get() {
                return Err("create failed".into());
            }
            self.task.replace(Some(Registration {
                plan: plan.clone(),
                enabled: true,
                has_run: false,
                next_run: (!self.delay_verification.get()).then_some(plan.dates()[0]),
            }));
            Ok(())
        }

        fn replace_owned(&self, previous: &Plan, plan: &Plan) -> Result<(), String> {
            self.operations.borrow_mut().push("replace");
            let mut task = self.task.borrow_mut();
            if self.fail_replace.get() || task.as_ref().is_none_or(|task| &task.plan != previous) {
                return Err("replace failed".into());
            }
            if self.lose_task_on_replace.replace(false) {
                *task = None;
                return Err("task missing after replace".into());
            }
            *task = Some(Registration {
                plan: plan.clone(),
                enabled: true,
                has_run: false,
                next_run: (!self.delay_verification.replace(false)).then_some(plan.dates()[0]),
            });
            self.read_error.set(self.read_error_after_write.replace(false));
            if self.error_after_write.replace(false) {
                return Err("scheduler returned an error after writing".into());
            }
            Ok(())
        }

        fn remove_owned(&self, plan: &Plan) -> Result<(), String> {
            self.operations.borrow_mut().push("remove");
            if self.fail_remove.get()
                || self
                    .task
                    .borrow()
                    .as_ref()
                    .is_some_and(|task| &task.plan != plan)
            {
                return Err("remove failed".into());
            }
            self.task.replace(None);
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
        let mut consumed = backend.read().unwrap().unwrap();
        consumed.has_run = true;
        consumed.next_run = None;
        backend.task.replace(Some(consumed));
        assert_eq!(state(&backend, now), WakeState::Elapsed(due));
        backend.task.replace(None);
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
        assert_eq!(backend.read().unwrap().unwrap().plan, Plan::Once(original));
        assert_eq!(
            &*backend.operations.borrow(),
            &["validate", "create", "validate"]
        );

        backend.conflict.set(true);
        assert!(arm(&backend, &Utc, "2027-01-01T12:30", now).is_err());
        assert!(disable(&backend).is_err());
        assert!(state(&backend, now()).blocks_shutdown());
        assert_eq!(
            backend.task.borrow().as_ref().unwrap().plan,
            Plan::Once(original)
        );

        backend.conflict.set(false);
        backend.fail_replace.set(true);
        assert!(arm(&backend, &Utc, "2027-01-01T12:30", now).is_err());
        assert_eq!(state(&backend, now()), WakeState::Pending(original));
        backend.fail_replace.set(false);
        backend.delay_verification.set(true);
        assert!(arm(&backend, &Utc, "2027-01-01T12:30", now).is_err());
        assert_eq!(state(&backend, now()), WakeState::Pending(original));
        backend.delay_verification.set(false);

        arm(&backend, &Utc, "2027-01-01T12:40", now).unwrap();
        backend.fail_replace.set(true);
        assert!(arm(&backend, &Utc, "2027-01-01T12:50", now).is_err());
        assert_eq!(state(&backend, now()), WakeState::Pending(instant("2027-01-01T12:40:00Z")));
        backend.fail_replace.set(false);
        arm(&backend, &Utc, "2027-01-01T12:50", now).unwrap();
        disable(&backend).unwrap();
        disable(&backend).unwrap();
        assert_eq!(state(&backend, now()), WakeState::Off);
    }

    #[test]
    fn failed_replacement_verifies_native_state_and_never_rearms_a_due_alarm() {
        let original = instant("2027-01-01T12:00:00Z");
        let replacement = instant("2027-01-01T12:30:00Z");
        let earlier = instant("2027-01-01T11:00:00Z");
        for scenario in ["write then error", "readback error", "restore create error", "due before restore", "due during restore"] {
            let backend = FakeScheduler::default();
            arm(&backend, &Utc, "2027-01-01T12:00", || earlier).unwrap();
            match scenario {
                "write then error" => backend.error_after_write.set(true),
                "readback error" => backend.read_error_after_write.set(true),
                "restore create error" => {
                    backend.lose_task_on_replace.set(true);
                    backend.fail_create.set(true);
                }
                _ => backend.delay_verification.set(true),
            }
            let result = arm(&backend, &Utc, "2027-01-01T12:30", || {
                let operations = backend.operations.borrow();
                let writes = operations.iter().filter(|op| **op == "replace").count();
                let reads = backend.task.borrow();
                if (scenario == "due before restore" && writes == 1 && reads.as_ref().is_some_and(|row| row.plan == Plan::Once(replacement)))
                    || (scenario == "due during restore" && writes >= 2)
                {
                    original
                } else {
                    earlier
                }
            });
            match scenario {
                "write then error" => {
                    result.unwrap();
                    assert_eq!(state(&backend, earlier), WakeState::Pending(replacement));
                }
                "readback error" => {
                    assert!(matches!(result, Err(ArmFailure::OldRetained(_))));
                    assert_eq!(state(&backend, earlier), WakeState::Pending(original));
                }
                _ => {
                    assert!(result.unwrap_err().uncertainty());
                    assert!(backend.read().unwrap().is_none());
                    if scenario == "due before restore" {
                        assert_eq!(backend.operations.borrow().iter().filter(|op| **op == "replace").count(), 1);
                    }
                }
            }
        }
    }

    #[test]
    fn failed_recurring_edit_across_occurrence_restores_only_future_tail() {
        let earlier = instant("2027-01-01T11:00:00Z");
        let due = instant("2027-01-01T12:00:00Z");
        let next = instant("2027-01-02T12:00:00Z");
        let last = instant("2027-01-03T12:00:00Z");
        let original = Plan::Recurring(vec![due, next, last]);
        let replacement = Plan::Once(instant("2027-01-01T13:00:00Z"));
        for lose_task in [false, true] {
            let backend = FakeScheduler::default();
            super::arm(&backend, |_| Ok(original.clone()), || earlier).unwrap();
            if lose_task { backend.lose_task_on_replace.set(true); }
            else { backend.delay_verification.set(true); }
            let result = super::arm(&backend, |_| Ok(replacement.clone()), || {
                if backend.operations.borrow().contains(&"replace") { due } else { earlier }
            });
            assert!(matches!(result, Err(ArmFailure::OldRetained(_))));
            assert_eq!(backend.read().unwrap().unwrap().plan, Plan::Recurring(vec![next, last]));
            assert_eq!(state(&backend, due), WakeState::Recurring(next, last));
        }
        assert_eq!(future_alarm(&original, due, earlier), Some(Plan::Recurring(vec![next, last])));
        assert_eq!(future_alarm(&original, earlier, last), None);
    }

    #[test]
    fn observed_elapsed_occurrence_is_never_restored_after_clock_regression() {
        let earlier = instant("2027-01-01T11:00:00Z");
        let due = instant("2027-01-01T12:00:00Z");
        let observed = instant("2027-01-01T12:01:00Z");
        let regressed = instant("2027-01-01T11:30:00Z");
        let next = instant("2027-01-02T12:00:00Z");
        let original = Plan::Recurring(vec![due, next]);
        let replacement = Plan::Once(instant("2027-01-01T13:00:00Z"));
        for scenario in ["candidate present", "candidate absent", "original present"] {
            let backend = FakeScheduler::default();
            super::arm(&backend, |_| Ok(original.clone()), || earlier).unwrap();
            match scenario {
                "candidate absent" => backend.lose_task_on_replace.set(true),
                "original present" => backend.fail_replace.set(true),
                _ => backend.delay_verification.set(true),
            }
            let read_clock = Cell::new(0);
            let result = super::arm(&backend, |_| Ok(replacement.clone()), || {
                let sample = read_clock.get(); read_clock.set(sample + 1);
                match sample { 0 | 1 => earlier, 2 => observed, _ => regressed }
            });
            assert!(result.unwrap_err().uncertainty());
            // Clock regression cannot prove restoration, but the future tail
            // remains registered and wake priority stays fail-closed.
            if scenario == "original present" {
                // A failed update did not re-register the original. It remains
                // untouched; uncertainty blocks automatic shutdown.
                assert_eq!(backend.read().unwrap().unwrap().plan, original);
                assert_eq!(backend.operations.borrow().iter().filter(|op| **op == "create").count(), 1);
            } else {
                assert_eq!(backend.read().unwrap().unwrap().plan, Plan::Recurring(vec![next]));
                assert!(!backend.read().unwrap().unwrap().plan.dates().contains(&due));
            }
        }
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
        let mut task = backend.read().unwrap().unwrap();
        task.next_run = None;
        backend.task.replace(Some(task.clone()));
        assert_eq!(state(&backend, now()), WakeState::Unconfirmed);
        assert!(state(&backend, now()).blocks_shutdown());
        assert!(!state(&backend, now()).status(true, "").can_arm);
        task.enabled = false;
        backend.task.replace(Some(task));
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
                hour if ("03-14T03".."11-07T01").contains(&hour) => {
                    MappedLocalTime::Single(daylight)
                }
                _ => MappedLocalTime::Single(standard),
            }
        }

        fn offset_from_utc_date(&self, _: &NaiveDate) -> Self::Offset {
            unreachable!("tests start from a civil time")
        }

        fn offset_from_utc_datetime(&self, time: &NaiveDateTime) -> Self::Offset {
            let spring = instant("2027-03-14T07:00:00Z").naive_utc();
            let fall = instant("2027-11-07T06:00:00Z").naive_utc();
            FixedOffset::west_opt(if (spring..fall).contains(time) { 4 } else { 5 } * 3600).unwrap()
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
        assert_eq!(backend.read().unwrap().unwrap().plan, Plan::Once(due));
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
        assert_eq!(backend.read().unwrap().unwrap().plan, Plan::Once(due));
        assert!(local_deadline(&Utc, "2027-02-01T11:00", instant("2027-01-01T11:00:00Z")).is_err());
    }

    #[test]
    fn recurrence_uses_selected_local_days_and_skips_missing_or_repeated_minutes() {
        let zone = FixedOffset::east_opt(7 * 3600).unwrap();
        let now = instant("2027-01-03T16:58:00Z"); // Sunday, 23:58 locally
        let monday_and_sunday = 0b1000001;
        let daily = recurrence(&zone, "00:00", ALL_WEEKDAYS, now).unwrap();
        let selected = recurrence(&zone, "00:00", monday_and_sunday, now).unwrap();
        assert_eq!(daily.dates().len(), 30);
        assert_eq!(
            selected.dates()[..3],
            [
                instant("2027-01-03T17:00:00Z"),
                instant("2027-01-09T17:00:00Z"),
                instant("2027-01-10T17:00:00Z"),
            ]
        );
        for (time, days) in [
            ("24:00", 1),
            ("1:00", 1),
            ("00:00:01", 1),
            ("00:00", 0),
            ("00:00", 128),
        ] {
            assert!(recurrence(&zone, time, days, now).is_err());
        }
        let spring = recurrence(
            &TransitionZone,
            "02:30",
            ALL_WEEKDAYS,
            instant("2027-03-13T17:00:00Z"),
        )
        .unwrap();
        assert_eq!(spring.dates()[0], instant("2027-03-15T06:30:00Z"));
        let fall = recurrence(
            &TransitionZone,
            "01:30",
            ALL_WEEKDAYS,
            instant("2027-11-06T17:00:00Z"),
        )
        .unwrap();
        assert_eq!(fall.dates()[0], instant("2027-11-08T06:30:00Z"));
        assert!(fall.dates().windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn recurrence_remains_owned_after_exit_and_never_rearms_elapsed_occurrences() {
        let backend = FakeScheduler::default();
        let now = instant("2027-01-01T11:00:00Z");
        let daily = |at| recurrence(&Utc, "12:00", ALL_WEEKDAYS, at);
        super::arm(&backend, daily, || now).unwrap();
        super::arm(&backend, daily, || now).unwrap();
        let saved = backend.read().unwrap().unwrap().plan;
        let first = saved.dates()[0];
        let last = saved.last();
        for at in [
            now,
            first - TimeDelta::minutes(2),
            first - TimeDelta::minutes(1),
        ] {
            assert_eq!(state(&backend, at), WakeState::Recurring(first, last));
            assert!(state(&backend, at).blocks_shutdown());
        }

        // Windows reports the next registered time after a missed run or reboot.
        // The app reads the same task without rescheduling any missed time.
        let after_reboot = instant("2027-01-05T11:00:00Z");
        let next = saved.next(after_reboot).unwrap();
        backend.task.borrow_mut().as_mut().unwrap().next_run = Some(next);
        assert_eq!(
            state(&backend, after_reboot),
            WakeState::Recurring(next, last)
        );
        assert_eq!(state(&backend, now), WakeState::Unconfirmed); // clock rolled back
        assert_eq!(state(&backend, last), WakeState::Elapsed(last));
        assert!(!state(&backend, last).blocks_shutdown());
        assert_eq!(
            &*backend.operations.borrow(),
            &["validate", "create", "validate"]
        );

        let replacement = |at| recurrence(&Utc, "00:00", 0b1000001, at);
        let clock = Cell::new(after_reboot);
        assert!(super::arm(&backend, replacement, || clock.replace(last)).is_err());
        assert_eq!(backend.read().unwrap().unwrap().plan, saved);

        backend.fail_replace.set(true);
        assert!(super::arm(&backend, replacement, || after_reboot).is_err());
        assert_eq!(backend.read().unwrap().unwrap().plan, saved);
        backend.fail_replace.set(false);
        super::arm(&backend, replacement, || after_reboot).unwrap();
        assert_eq!(
            backend.read().unwrap().unwrap().plan,
            replacement(after_reboot).unwrap()
        );
        assert!(backend.remove_owned(&saved).is_err());
        disable(&backend).unwrap();
        assert_eq!(state(&backend, after_reboot), WakeState::Off);

        backend.delay_verification.set(true);
        assert!(super::arm(&backend, daily, || after_reboot).is_err());
        assert_eq!(state(&backend, after_reboot), WakeState::Off);
    }
}
