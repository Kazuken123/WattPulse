//! Authorization for one application-requested S3 episode. Only native evidence
//! may advance it. Telemetry can veto the final request and never proves a wake.

#[cfg(windows)]
pub mod windows;

pub const GRACE_SEC: u64 = 120;
const START_WINDOW_MS: u64 = 8_000;
const WAKE_WINDOW_MS: u64 = 8_000;
const WAKE_SOURCE_WINDOW_MS: i64 = 3_000;
const CLOCK_TOLERANCE_MS: u64 = 1_000;
const PREFLIGHT_WINDOW_MS: u64 = 12_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cancel {
    Manual,
    Input,
    Settings,
    Lifecycle,
    EarlyWake,
    AmbiguousWake,
    Clock,
    NoSleep,
    Protection,
    WindowsUpdate,
    WindowsUpdateUnknown,
    WakePriority,
}

impl Cancel {
    pub fn message(self) -> &'static str {
        match self {
            Self::Manual => "Đã hủy hẹn giờ Ngủ → Tắt máy.",
            Self::Input => "Đã hủy hẹn giờ vì có thao tác hoặc thay đổi phiên người dùng.",
            Self::Settings => "Đã hủy hẹn giờ vì cấu hình đã thay đổi.",
            Self::Lifecycle => "Đã hủy hẹn giờ khi kết thúc phiên WattPulse.",
            Self::EarlyWake => "Đã hủy hẹn giờ vì máy thức dậy trước hạn.",
            Self::AmbiguousWake => {
                "Đã hủy hẹn giờ vì không xác nhận được bộ hẹn giờ của WattPulse đã đánh thức máy."
            }
            Self::Clock => "Đã hủy hẹn giờ vì thời gian hệ thống thay đổi hoặc không nhất quán.",
            Self::NoSleep => "Đã hủy hẹn giờ vì không xác nhận được máy đã vào chế độ Ngủ.",
            Self::Protection => "Đã hủy hẹn giờ vì điều kiện bảo vệ không được xác nhận.",
            Self::WindowsUpdate => {
                "Đã hủy hẹn giờ vì Windows Update đang cài đặt hoặc gỡ bản cập nhật."
            }
            Self::WindowsUpdateUnknown => {
                "Đã hủy hẹn giờ vì chưa xác nhận được trạng thái cài đặt của Windows Update."
            }
            Self::WakePriority => "Đã hủy hẹn giờ để ưu tiên lịch đánh thức.",
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Sample {
    utc_ms: i64,
    boot_ms: u64,
    awake_ms: u64,
    sleep_ms: u64,
    wake_ms: u64,
    input: u32,
    signaled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Arming,
    Requested,
    Suspending {
        utc_ms: i64,
        boot_ms: u64,
    },
    Verifying {
        sleep_utc_ms: i64,
        resumed: i64,
        awake_ms: u64,
        wake_ms: u64,
    },
    Grace {
        resumed: i64,
        awake_ms: u64,
        wake_ms: u64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    Inactive,
    Armed,
    Verifying,
    Grace { id: u64, remaining_sec: u64 },
    Ready { id: u64, resumed_utc_ms: i64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DispatchResult {
    Revoked,
    Requested,
    Failed,
}

struct Episode {
    id: u64,
    start: Sample,
    deadline: i64,
    phase: Phase,
    sleep_succeeded: bool,
    wake_verified: bool,
}

impl Episode {
    fn new(id: u64, start: Sample, deadline: i64) -> Self {
        Self {
            id,
            start,
            deadline,
            phase: Phase::Arming,
            sleep_succeeded: false,
            wake_verified: false,
        }
    }

    fn check(&self, now: Sample) -> Result<(), Cancel> {
        if now.input != self.start.input {
            return Err(Cancel::Input);
        }
        let Some(boot_delta) = now.boot_ms.checked_sub(self.start.boot_ms) else {
            return Err(Cancel::Clock);
        };
        let Some(awake_delta) = now.awake_ms.checked_sub(self.start.awake_ms) else {
            return Err(Cancel::Clock);
        };
        let utc_delta = now.utc_ms.saturating_sub(self.start.utc_ms);
        if utc_delta < 0 || (utc_delta as u64).abs_diff(boot_delta) > CLOCK_TOLERANCE_MS {
            return Err(Cancel::Clock);
        }

        match self.phase {
            Phase::Arming | Phase::Requested => {
                if awake_delta > START_WINDOW_MS
                    || now.signaled
                    || now.wake_ms != self.start.wake_ms
                {
                    return Err(Cancel::NoSleep);
                }
            }
            Phase::Suspending { boot_ms, .. } => {
                if now.wake_ms == self.start.wake_ms {
                    if awake_delta > START_WINDOW_MS || now.signaled {
                        return Err(Cancel::NoSleep);
                    }
                } else {
                    // Kernel wake time can be available before the resume message.
                    // It can only veto or bound the wait for that message.
                    let wake_utc = self.check_kernel_wake(now, boot_ms)?;
                    if wake_utc < self.deadline {
                        return Err(Cancel::EarlyWake);
                    }
                }
            }
            Phase::Verifying {
                awake_ms, wake_ms, ..
            } => {
                if now.wake_ms != wake_ms || now.awake_ms.saturating_sub(awake_ms) > WAKE_WINDOW_MS
                {
                    return Err(Cancel::AmbiguousWake);
                }
            }
            Phase::Grace {
                awake_ms, wake_ms, ..
            } => {
                if now.wake_ms != wake_ms
                    || now.awake_ms.saturating_sub(awake_ms)
                        > GRACE_SEC * 1_000 + PREFLIGHT_WINDOW_MS
                {
                    return Err(Cancel::AmbiguousWake);
                }
            }
        }
        Ok(())
    }

    fn check_kernel_wake(&self, now: Sample, suspend_boot_ms: u64) -> Result<i64, Cancel> {
        let delay = now
            .boot_ms
            .checked_sub(now.wake_ms)
            .ok_or(Cancel::AmbiguousWake)?;
        if delay > WAKE_WINDOW_MS
            || now.sleep_ms <= self.start.sleep_ms
            || now.sleep_ms < self.start.boot_ms
            || now.sleep_ms.saturating_add(CLOCK_TOLERANCE_MS) < suspend_boot_ms
            || now.wake_ms <= now.sleep_ms
            || now.wake_ms <= self.start.wake_ms
        {
            return Err(Cancel::AmbiguousWake);
        }
        Ok(now.utc_ms.saturating_sub(delay as i64))
    }

    fn request(&mut self, now: Sample) -> Result<(), Cancel> {
        self.check(now)?;
        if self.phase != Phase::Arming {
            return Err(Cancel::NoSleep);
        }
        self.phase = Phase::Requested;
        Ok(())
    }

    fn suspend(&mut self, now: Sample) -> Result<(), Cancel> {
        self.check(now)?;
        if self.phase != Phase::Requested {
            return Err(Cancel::AmbiguousWake);
        }
        self.phase = Phase::Suspending {
            utc_ms: now.utc_ms,
            boot_ms: now.boot_ms,
        };
        Ok(())
    }

    fn resume(&mut self, now: Sample) -> Result<(), Cancel> {
        if now.utc_ms < self.deadline {
            return Err(Cancel::EarlyWake);
        }
        self.check(now)?;
        let Phase::Suspending { utc_ms, boot_ms } = self.phase else {
            return Err(Cancel::AmbiguousWake);
        };
        self.check_kernel_wake(now, boot_ms)?;
        if !now.signaled || now.utc_ms > self.deadline.saturating_add(WAKE_WINDOW_MS as i64) {
            return Err(Cancel::AmbiguousWake);
        }
        self.phase = Phase::Verifying {
            sleep_utc_ms: utc_ms,
            resumed: now.utc_ms,
            awake_ms: now.awake_ms,
            wake_ms: now.wake_ms,
        };
        Ok(())
    }

    fn verify_wake(&mut self, sleep: i64, wake: i64, now: Sample) -> Result<(), Cancel> {
        self.check(now)?;
        let Phase::Verifying {
            sleep_utc_ms,
            resumed,
            ..
        } = self.phase
        else {
            return Err(Cancel::AmbiguousWake);
        };
        if wake < self.deadline {
            return Err(Cancel::EarlyWake);
        }
        if sleep < self.start.utc_ms
            || sleep.abs_diff(sleep_utc_ms) > WAKE_WINDOW_MS
            || sleep >= wake
            || wake > resumed
            || wake > self.deadline.saturating_add(WAKE_SOURCE_WINDOW_MS)
        {
            return Err(Cancel::AmbiguousWake);
        }
        self.wake_verified = true;
        self.maybe_enter_grace(now);
        Ok(())
    }

    fn sleep_returned(&mut self, succeeded: bool, now: Sample) -> Result<(), Cancel> {
        self.check(now)?;
        if !succeeded || self.phase == Phase::Arming {
            return Err(Cancel::NoSleep);
        }
        self.sleep_succeeded = true;
        self.maybe_enter_grace(now);
        Ok(())
    }

    fn maybe_enter_grace(&mut self, now: Sample) {
        if let Phase::Verifying {
            resumed, wake_ms, ..
        } = self.phase
        {
            if self.sleep_succeeded && self.wake_verified {
                self.phase = Phase::Grace {
                    resumed,
                    awake_ms: now.awake_ms,
                    wake_ms,
                };
            }
        }
    }

    fn progress(&self, now: Sample) -> Progress {
        match self.phase {
            Phase::Arming | Phase::Requested | Phase::Suspending { .. } => Progress::Armed,
            Phase::Verifying { .. } => Progress::Verifying,
            Phase::Grace {
                resumed, awake_ms, ..
            } => {
                let left =
                    (GRACE_SEC * 1_000).saturating_sub(now.awake_ms.saturating_sub(awake_ms));
                if left == 0 {
                    Progress::Ready {
                        id: self.id,
                        resumed_utc_ms: resumed,
                    }
                } else {
                    Progress::Grace {
                        id: self.id,
                        remaining_sec: left.div_ceil(1_000),
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartResult {
    Queued,
    OrdinarySleep,
    Cancelled,
}

impl Episode {
    fn dispatch(
        self,
        id: u64,
        now: Sample,
        request: impl FnOnce() -> Option<()>,
    ) -> DispatchResult {
        if self.id != id
            || self.check(now).is_err()
            || !matches!(self.progress(now), Progress::Ready { .. })
        {
            return DispatchResult::Revoked;
        }
        if request().is_some() {
            DispatchResult::Requested
        } else {
            DispatchResult::Failed
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    const START: Sample = Sample {
        utc_ms: 1_800_000_000_000,
        boot_ms: 100_000,
        awake_ms: 80_000,
        sleep_ms: 10_000,
        wake_ms: 30_000,
        input: 42,
        signaled: false,
    };
    const ID: u64 = 4;
    const DEADLINE: i64 = START.utc_ms + 60_000;

    fn suspended() -> Episode {
        let mut episode = Episode::new(ID, START, DEADLINE);
        episode.request(START).unwrap();
        episode
            .suspend(Sample {
                utc_ms: START.utc_ms + 120,
                boot_ms: START.boot_ms + 120,
                awake_ms: START.awake_ms + 120,
                ..START
            })
            .unwrap();
        episode
    }

    fn wake(at_ms: i64) -> Sample {
        Sample {
            utc_ms: DEADLINE + at_ms + 20,
            boot_ms: (START.boot_ms as i64 + 60_000 + at_ms + 20) as u64,
            awake_ms: START.awake_ms + 320,
            sleep_ms: START.boot_ms + 150,
            wake_ms: (START.boot_ms as i64 + 60_000 + at_ms) as u64,
            signaled: true,
            ..START
        }
    }

    fn after(now: Sample, elapsed: u64) -> Sample {
        Sample {
            utc_ms: now.utc_ms + elapsed as i64,
            boot_ms: now.boot_ms + elapsed,
            awake_ms: now.awake_ms + elapsed,
            signaled: false,
            ..now
        }
    }

    #[test]
    fn the_attributed_s3_wake_requires_a_full_awake_grace_and_the_same_generation() {
        let now = wake(0);
        for sleep_returned_first in [true, false] {
            let mut episode = suspended();
            if sleep_returned_first {
                episode.sleep_returned(true, now).unwrap();
            }
            episode.resume(now).unwrap();
            assert_eq!(episode.progress(now), Progress::Verifying);
            episode
                .verify_wake(START.utc_ms + 150, DEADLINE, now)
                .unwrap();
            if !sleep_returned_first {
                assert_eq!(episode.progress(now), Progress::Verifying);
                episode.sleep_returned(true, now).unwrap();
            }
            assert_eq!(
                episode.progress(now),
                Progress::Grace {
                    id: ID,
                    remaining_sec: GRACE_SEC
                }
            );
            let calls = Cell::new(0);
            let request = || {
                calls.set(calls.get() + 1);
                Some(())
            };
            assert_eq!(
                episode.dispatch(ID, after(now, 120_000), request),
                DispatchResult::Requested
            );
            assert_eq!(calls.get(), 1);
        }
        for (id, elapsed) in [(ID + 1, 120_000), (ID, 119_999), (ID, 133_000)] {
            let mut episode = suspended();
            episode.resume(now).unwrap();
            episode.sleep_returned(true, now).unwrap();
            episode
                .verify_wake(START.utc_ms + 150, DEADLINE, now)
                .unwrap();
            assert_eq!(
                episode.dispatch(id, after(now, elapsed), || panic!("revoked shutdown")),
                DispatchResult::Revoked
            );
        }
    }

    #[test]
    fn early_automatic_resume_vetoes_even_without_input_and_even_if_callback_is_late() {
        for offset in [-5_000, -1] {
            let mut episode = suspended();
            assert_eq!(episode.resume(wake(offset)), Err(Cancel::EarlyWake));
        }
    }

    #[test]
    fn missing_or_ambiguous_native_evidence_never_reaches_dispatch() {
        let now = wake(0);
        for event in [
            Sample {
                signaled: false,
                ..now
            },
            Sample {
                wake_ms: START.wake_ms,
                ..now
            },
            Sample {
                sleep_ms: START.sleep_ms,
                ..now
            },
            Sample {
                input: START.input + 1,
                ..now
            },
            Sample {
                utc_ms: now.utc_ms + 2_000,
                ..now
            },
            wake(9_000),
        ] {
            let mut episode = suspended();
            assert!(episode.resume(event).is_err());
            assert_eq!(
                episode.dispatch(ID, after(event, 120_000), || panic!("ambiguous shutdown")),
                DispatchResult::Revoked
            );
        }

        let mut no_suspend = Episode::new(ID, START, DEADLINE);
        no_suspend.request(START).unwrap();
        assert!(no_suspend.resume(now).is_err());
        assert_eq!(
            no_suspend.dispatch(ID, after(now, 120_000), || panic!("wake without suspend")),
            DispatchResult::Revoked
        );
        let mut no_resume = suspended();
        assert!(no_resume.sleep_returned(false, now).is_err());
        assert_eq!(
            no_resume.dispatch(ID, after(now, 120_000), || panic!("suspend failed")),
            DispatchResult::Revoked
        );

        let mut no_source = suspended();
        no_source.resume(now).unwrap();
        no_source.sleep_returned(true, now).unwrap();
        assert_eq!(
            no_source.dispatch(ID, after(now, 120_000), || panic!("missing wake source")),
            DispatchResult::Revoked
        );
    }

    #[test]
    fn awake_timer_signal_clock_changes_and_resuspension_cannot_trigger_shutdown() {
        let mut awake = Episode::new(ID, START, DEADLINE);
        awake.request(START).unwrap();
        assert_eq!(
            awake.check(Sample {
                signaled: true,
                ..after(START, 60_000)
            }),
            Err(Cancel::NoSleep)
        );

        for veto in [
            Sample {
                input: START.input + 1,
                ..after(wake(0), 120_000)
            },
            Sample {
                utc_ms: DEADLINE - 5_000,
                ..after(wake(0), 120_000)
            },
            Sample {
                wake_ms: START.boot_ms + 70_000,
                ..after(wake(0), 120_000)
            },
        ] {
            let mut episode = suspended();
            episode.resume(wake(0)).unwrap();
            episode.sleep_returned(true, wake(0)).unwrap();
            episode
                .verify_wake(START.utc_ms + 150, DEADLINE, wake(0))
                .unwrap();
            assert!(episode.suspend(after(wake(0), 3_000)).is_err());
            assert_eq!(
                episode.dispatch(ID, veto, || panic!("guarded shutdown")),
                DispatchResult::Revoked
            );
        }
    }
}
