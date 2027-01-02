use super::*;
use crate::media_activity::classify_power_capabilities;
use crate::types::{SleepShutdownTimerStatus, SleepToShutdownCapability};
use ::windows::core::{w, GUID, PCWSTR};
use ::windows::Win32::Foundation::*;
use ::windows::Win32::Security::*;
use ::windows::Win32::System::Com::CoCreateGuid;
use ::windows::Win32::System::EventLog::*;
use ::windows::Win32::System::LibraryLoader::GetModuleHandleW;
use ::windows::Win32::System::Power::*;
use ::windows::Win32::System::ProcessStatus::GetProcessImageFileNameW;
use ::windows::Win32::System::RemoteDesktop::*;
use ::windows::Win32::System::Shutdown::*;
use ::windows::Win32::System::SystemServices::{
    GUID_ACDC_POWER_SOURCE, GUID_ACTIVE_POWERSCHEME, GUID_ALLOW_RTC_WAKE, GUID_SLEEP_SUBGROUP,
};
use ::windows::Win32::System::Threading::*;
use ::windows::Win32::System::WindowsProgramming::{
    QueryInterruptTimePrecise, QueryUnbiasedInterruptTimePrecise,
};
use ::windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use ::windows::Win32::UI::Input::*;
use ::windows::Win32::UI::WindowsAndMessaging::*;
use chrono::{DateTime, Utc};
use std::mem::size_of;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

const FILETIME_UNIX_EPOCH_MS: i64 = 11_644_473_600_000;
const TICKS_PER_MS: u64 = 10_000;
const MAX_EVENT_XML_UNITS: usize = 16_384;
const STOP_WATCH: u32 = WM_APP + 0x1A7;

fn unavailable(code: &str, reason: &str) -> SleepToShutdownCapability {
    SleepToShutdownCapability {
        supported: false,
        code: code.into(),
        reason_vi: reason.into(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PowerContext {
    scheme: GUID,
    on_ac: bool,
}

fn on_ac() -> Option<bool> {
    let mut status = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut status).ok()? };
    match status.ACLineStatus {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

fn power_context() -> Option<PowerContext> {
    let on_ac = on_ac()?;
    let mut scheme = std::ptr::null_mut();
    unsafe {
        PowerGetActiveScheme(None, &mut scheme).ok().ok()?;
        let value = *scheme.as_ref()?;
        let _ = LocalFree(HLOCAL(scheme.cast()));
        Some(PowerContext {
            scheme: value,
            on_ac,
        })
    }
}

fn capability() -> Result<PowerContext, SleepToShutdownCapability> {
    let mut caps = SYSTEM_POWER_CAPABILITIES::default();
    let status = unsafe {
        CallNtPowerInformation(
            SystemPowerCapabilities,
            None,
            0,
            Some((&mut caps as *mut SYSTEM_POWER_CAPABILITIES).cast()),
            size_of::<SYSTEM_POWER_CAPABILITIES>() as u32,
        )
    };
    if status.0 != 0 {
        return Err(unavailable(
            "unsupported_platform",
            "Không đọc được khả năng Ngủ S3 của Windows.",
        ));
    }
    let rtc = (PowerSystemSleeping3.0..=PowerSystemHibernate.0).contains(&caps.RtcWake.0);
    let classification =
        classify_power_capabilities(caps.AoAc.as_bool(), caps.SystemS3.as_bool(), rtc, true);
    if !classification.supported {
        return Err(classification);
    }
    let context = power_context().ok_or_else(|| {
        unavailable(
            "unsupported_wake_policy_unknown",
            "Không xác định được nguồn điện hoặc chế độ nguồn hiện tại của Windows.",
        )
    })?;
    let wake_index = |ac| {
        let mut value = 0;
        let ok = unsafe {
            if ac {
                PowerReadACValueIndex(
                    None,
                    Some(&context.scheme),
                    Some(&GUID_SLEEP_SUBGROUP),
                    Some(&GUID_ALLOW_RTC_WAKE),
                    &mut value,
                )
                .0 == 0
            } else {
                PowerReadDCValueIndex(
                    None,
                    Some(&context.scheme),
                    Some(&GUID_SLEEP_SUBGROUP),
                    Some(&GUID_ALLOW_RTC_WAKE),
                    &mut value,
                ) == 0
            }
        };
        ok.then_some(value)
    };
    match wake_index(context.on_ac) {
        Some(1) => Ok(context),
        Some(0 | 2) => Err(unavailable(
            "unsupported_wake_timers_disabled",
            if context.on_ac {
                "Windows không cho phép bộ hẹn giờ của WattPulse khi cắm điện."
            } else {
                "Windows không cho phép bộ hẹn giờ của WattPulse khi dùng pin."
            },
        )),
        _ => Err(unavailable(
            "unsupported_wake_policy_unknown",
            "Không xác nhận được quyền hẹn giờ đánh thức cho nguồn điện hiện tại.",
        )),
    }
}

pub fn probe_capability() -> SleepToShutdownCapability {
    match capability() {
        Ok(_) => SleepToShutdownCapability {
            supported: true,
            code: "supported_s3_rtc".into(),
            reason_vi: "Windows báo có Ngủ S3 và cho phép hẹn giờ đánh thức với nguồn điện hiện tại. WattPulse kiểm tra lại khi đặt hẹn giờ.".into(),
        },
        Err(capability) => capability,
    }
}

struct Timer(usize);

impl Timer {
    fn handle(&self) -> HANDLE {
        HANDLE(self.0 as *mut _)
    }

    fn arm(deadline: i64) -> Result<Self, i32> {
        let due_time = (deadline + FILETIME_UNIX_EPOCH_MS) * TICKS_PER_MS as i64;
        unsafe {
            let handle =
                CreateWaitableTimerW(None, true, PCWSTR::null()).map_err(|error| error.code().0)?;
            let timer = Self(handle.0 as usize);
            SetLastError(ERROR_SUCCESS);
            let result = SetWaitableTimer(handle, &due_time, 0, None, None, true);
            let last_error = GetLastError();
            arm_result(result, last_error).map(|()| timer)
        }
    }

    fn signaled(&self) -> Option<bool> {
        match unsafe { WaitForSingleObject(self.handle(), 0) } {
            WAIT_OBJECT_0 => Some(true),
            WAIT_TIMEOUT => Some(false),
            _ => None,
        }
    }
}

fn arm_result(result: ::windows::core::Result<()>, last_error: WIN32_ERROR) -> Result<(), i32> {
    if last_error != ERROR_SUCCESS {
        Err(last_error.to_hresult().0)
    } else {
        result.map_err(|error| error.code().0)
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        unsafe {
            let _ = CancelWaitableTimer(self.handle());
            let _ = CloseHandle(self.handle());
        }
    }
}

fn sample(timer: Option<&Timer>) -> Option<Sample> {
    let mut sleep = 0u64;
    let mut input = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    unsafe {
        if !GetLastInputInfo(&mut input).as_bool()
            || CallNtPowerInformation(
                LastSleepTime,
                None,
                0,
                Some((&mut sleep as *mut u64).cast()),
                size_of::<u64>() as u32,
            )
            .0 != 0
        {
            return None;
        }
        Some(Sample {
            utc_ms: Utc::now().timestamp_millis(),
            boot_ms: QueryInterruptTimePrecise() / TICKS_PER_MS,
            awake_ms: QueryUnbiasedInterruptTimePrecise() / TICKS_PER_MS,
            sleep_ms: sleep / TICKS_PER_MS,
            wake_ms: crate::system_power_request::last_wake_time()? / TICKS_PER_MS,
            input: input.dwTime,
            signaled: match timer {
                Some(timer) => timer.signaled()?,
                None => false,
            },
        })
    }
}

// An even generation is eligible, its odd counterpart is explicitly cancelled,
// and zero means the permit was consumed or the episode ended.
#[derive(Clone, Default)]
struct CommitGate(Arc<AtomicU64>);

impl CommitGate {
    fn cancel(&self, id: u64) -> bool {
        id != 0 && id & 1 == 0 && self.transition(id, id | 1)
    }

    fn transition(&self, from: u64, to: u64) -> bool {
        self.0.compare_exchange(from, to, Ordering::AcqRel, Ordering::Acquire).is_ok()
    }

    fn cancelled(&self, id: u64) -> bool {
        self.0.load(Ordering::Acquire) == (id | 1)
    }
}

struct Permit {
    id: u64,
    gate: CommitGate,
}

impl Drop for Permit {
    fn drop(&mut self) {
        if !self.gate.transition(self.id, 0) {
            self.gate.transition(self.id | 1, 0);
        }
    }
}

// Dropping an active native sleep reservation revokes its pre-sleep
// countdown token if it has not already been cancelled or committed.
struct IdleSleepVeto(Arc<crate::automation::IdleCountdownGate>, u64);
impl Drop for IdleSleepVeto {
    fn drop(&mut self) { self.0.revoke(self.1); }
}

struct Active {
    _idle_sleep_veto: IdleSleepVeto,
    episode: Episode,
    permit: Permit,
    context: PowerContext,
    timer: Option<Timer>,
    controllers: [Option<crate::sensors::XInputSnapshot>; 4],
    proof: Option<mpsc::Receiver<Option<(i64, i64)>>>,
    veto_epoch: u64,
    grace_hold: Option<crate::system_power_request::ShutdownGraceHold>,
}

#[derive(Default)]
struct State {
    active: Option<Active>,
    status: Option<SleepShutdownTimerStatus>,
    exiting: bool,
    session_ending: bool,
    sleep_worker: Option<u64>,
    last_watch_ms: Option<u64>,
}

impl State {
    fn cancel(&mut self, reason: Cancel) -> bool {
        if self.active.take().is_none() {
            return reason == Cancel::Manual
                && self
                    .status
                    .as_ref()
                    .is_some_and(|status| status.state == "cancelled");
        }
        self.status = Some(SleepShutdownTimerStatus {
            state: "cancelled".into(),
            message_vi: reason.message().into(),
            ..Default::default()
        });
        true
    }

    fn failure(&mut self, message_vi: String) {
        self.active = None;
        self.status = Some(SleepShutdownTimerStatus {
            state: "error".into(),
            message_vi,
            ..Default::default()
        });
    }

    fn checked_sample(&mut self) -> Option<Sample> {
        let active = self.active.as_ref()?;
        if active.permit.gate.cancelled(active.episode.id) {
            self.cancel(Cancel::Manual);
            return None;
        }
        let Some(now) = sample(active.timer.as_ref()) else {
            self.cancel(Cancel::Protection);
            return None;
        };
        if let Err(reason) = active.episode.check(now) {
            self.cancel(reason);
            return None;
        }
        let gamepad_input = active.controllers.iter().enumerate().any(|(index, old)| {
            match (old.as_ref(), crate::sensors::read_xinput(index as u32)) {
                (Some(previous), Some(current)) => {
                    crate::sensors::is_meaningful_xinput_change(Some(previous), &current)
                }
                (None, None) => false,
                _ => true,
            }
        });
        if gamepad_input {
            self.cancel(Cancel::Input);
            return None;
        }
        Some(now)
    }

    fn progress(&mut self) -> Progress {
        self.checked_sample()
            .and_then(|now| {
                self.active
                    .as_ref()
                    .map(|active| active.episode.progress(now))
            })
            .unwrap_or(Progress::Inactive)
    }

    fn status(&mut self) -> Option<SleepShutdownTimerStatus> {
        let progress = self.progress();
        let active = match self.active.as_ref() {
            Some(active) => active,
            None => return self.status.clone(),
        };
        let (state, text, remaining_sec) = match progress {
            Progress::Armed => ("armed", "Đã đặt hẹn giờ đánh thức cho lần Ngủ này.", None),
            Progress::Verifying => (
                "verifying",
                "Đang xác nhận nguồn đánh thức từ Ngủ S3.",
                None,
            ),
            Progress::Grace { remaining_sec, .. } => (
                "grace",
                "Đã xác nhận lần đánh thức. Thao tác hoặc chọn Hủy để dừng tắt máy.",
                Some(remaining_sec),
            ),
            Progress::Ready { .. } => (
                "checking",
                "Đang kiểm tra lần cuối trước khi yêu cầu Windows tắt máy.",
                None,
            ),
            Progress::Inactive => return self.status.clone(),
        };
        Some(SleepShutdownTimerStatus {
            state: state.into(),
            message_vi: text.into(),
            can_cancel: true,
            generation: Some(active.episode.id.to_string()),
            deadline_ts: Some(active.episode.deadline),
            remaining_sec,
        })
    }
}

#[derive(Default)]
struct Shared {
    inner: Mutex<State>,
    native_veto: AtomicU64,
    commit: CommitGate,
}

impl Shared {
    fn lock(&self) -> std::sync::LockResult<std::sync::MutexGuard<'_, State>> {
        self.inner.lock()
    }
}

#[derive(Clone, Default)]
pub struct SleepShutdownCancel(Arc<Shared>);

impl SleepShutdownCancel {
    pub fn cancel(&self, generation: &str, publish_status: impl FnOnce()) -> bool {
        let Ok(id) = generation.parse() else { return false };
        if !self.0.commit.cancel(id) {
            return false;
        }
        if let Ok(mut state) = self.0.lock() {
            if state.active.as_ref().is_some_and(|active| active.episode.id == id) {
                state.cancel(Cancel::Manual);
            }
        }
        publish_status();
        true
    }
}

#[cfg(test)]
#[test]
fn explicit_cancel_wins_during_preflight_and_rejects_stale_or_committed_generations() {
    let handle = SleepShutdownCancel::default();
    let gate = handle.0.commit.clone();
    let core = Mutex::new(());
    gate.0.store(10, Ordering::Release);
    thread::scope(|scope| {
        let telemetry = core.lock().unwrap();
        let (entered, handler_at_core) = mpsc::channel();
        let (handle, core) = (&handle, &core);
        scope.spawn(move || {
            assert!(handle.cancel("10", || {
                entered.send(()).unwrap();
                drop(core.lock().unwrap());
            }));
        });
        handler_at_core.recv().unwrap();
        // The telemetry owner resumes from the paused scheduler after the handler
        // has reached its app-core refresh, without any simulated native input.
        assert!(!gate.transition(10, 0));
        drop(telemetry);
    });
    gate.0.store(12, Ordering::Release);
    assert!(!handle.cancel("10", || panic!("stale generation")));
    assert!(gate.transition(12, 0));
    assert!(!handle.cancel("12", || panic!("already committed")));
}

/// A private, unnamed timer and a native message pump owned by this process.
#[derive(Default)]
pub struct SleepShutdown {
    state: Arc<Shared>,
    watcher: Mutex<Option<usize>>,
}

impl SleepShutdown {
    pub fn cancel_handle(&self) -> SleepShutdownCancel {
        SleepShutdownCancel(self.state.clone())
    }

    fn ensure_watcher(&self) -> bool {
        let Ok(mut watcher) = self.watcher.lock() else {
            return false;
        };
        if watcher.is_some() {
            return true;
        }
        let (send, receive) = mpsc::channel();
        let state = self.state.clone();
        if thread::Builder::new()
            .name("wattpulse-s3-events".into())
            .spawn(move || watch(state, send))
            .is_err()
        {
            return false;
        }
        *watcher = receive.recv_timeout(Duration::from_secs(1)).ok();
        watcher.is_some()
    }

    pub fn begin(
        &self,
        minutes: u32,
        expected_idle_sec: f64,
        idle_countdown_gate: Arc<crate::automation::IdleCountdownGate>,
        idle_countdown_generation: u64,
        clear_for_sleep: impl FnOnce() -> bool + Send + 'static,
    ) -> StartResult {
        let initial = sample(None);
        let veto_epoch = self.state.native_veto.load(Ordering::Acquire);
        if !self.ensure_watcher() {
            if let Ok(mut state) = self.state.lock() {
                state.failure("Không đăng ký được sự kiện nguồn và thao tác của Windows.".into());
            }
            return StartResult::OrdinarySleep;
        }
        let Ok(mut state) = self.state.lock() else {
            return StartResult::Cancelled;
        };
        if state.exiting
            || state.session_ending
            || state.active.is_some()
            || state.sleep_worker.is_some()
        {
            return StartResult::Cancelled;
        }
        let context = match capability() {
            Ok(context) => context,
            Err(error) => {
                state.failure(error.reason_vi);
                return StartResult::OrdinarySleep;
            }
        };
        let (Some(initial), Some(start)) = (initial, sample(None)) else {
            state.failure(
                "Không đọc được trạng thái ngủ, đồng hồ hoặc thao tác của Windows.".into(),
            );
            return StartResult::OrdinarySleep;
        };
        if initial.input != start.input
            || initial.wake_ms != start.wake_ms
            || veto_epoch != self.state.native_veto.load(Ordering::Acquire)
            || crate::sensors::read_idle_sec() < expected_idle_sec.max(3.0) - 0.25
        {
            return StartResult::Cancelled;
        }
        let deadline = start.utc_ms + i64::from(minutes) * 60_000;
        let timer = match Timer::arm(deadline) {
            Ok(timer) => timer,
            Err(code) => {
                let message = if code == ERROR_NOT_SUPPORTED.to_hresult().0 {
                    "Windows không hỗ trợ đánh thức bằng bộ hẹn giờ này."
                } else {
                    "Windows từ chối đặt hẹn giờ đánh thức."
                };
                state.failure(format!("{message} (0x{:08X})", code as u32));
                return StartResult::OrdinarySleep;
            }
        };
        // Toasts can outlive this process, so each generation is unique across launches.
        let id = unsafe { CoCreateGuid() }.ok().map(|guid| u64::from_ne_bytes(guid.data4) & !1);
        let Some(id) = id.filter(|id| *id != 0) else {
            state.failure("Không tạo được mã hẹn giờ.".into());
            return StartResult::OrdinarySleep;
        };
        let gate = self.state.commit.clone();
        gate.0.store(id, Ordering::Release);
        state.active = Some(Active {
            _idle_sleep_veto: IdleSleepVeto(idle_countdown_gate.clone(), idle_countdown_generation),
            episode: Episode::new(id, start, deadline),
            permit: Permit { id, gate },
            context,
            timer: Some(timer),
            controllers: std::array::from_fn(|index| crate::sensors::read_xinput(index as u32)),
            proof: None,
            veto_epoch,
            grace_hold: None,
        });
        state.status = None;
        state.sleep_worker = Some(id);
        let shared = self.state.clone();
        if thread::Builder::new()
            .name("wattpulse-s3-sleep".into())
            .spawn(move || request_sleep(&shared, id, idle_countdown_gate, idle_countdown_generation, clear_for_sleep))
            .is_err()
        {
            state.sleep_worker = None;
            state.failure("Không thể gửi yêu cầu Ngủ có hẹn giờ.".into());
            // Active's drop revokes the old token. Do not fall through to a
            // second, ordinary sleep after the native handoff failed.
            return StartResult::Cancelled;
        }
        StartResult::Queued
    }

    pub fn cancel(&self, reason: Cancel) -> bool {
        self.state.native_veto.fetch_add(1, Ordering::AcqRel);
        self.state.lock().is_ok_and(|mut state| {
            state.exiting |= reason == Cancel::Lifecycle;
            state.cancel(reason)
        })
    }

    pub fn progress(&self) -> Progress {
        self.state
            .lock()
            .map_or(Progress::Inactive, |mut state| state.progress())
    }

    pub fn status(&self) -> Option<SleepShutdownTimerStatus> {
        self.state.lock().ok()?.status()
    }

    pub fn dispatch(&self, id: u64, clear_for_shutdown: impl FnOnce() -> bool) -> DispatchResult {
        let Ok(mut state) = self.state.lock() else {
            return DispatchResult::Revoked;
        };
        if state
            .active
            .as_ref()
            .is_none_or(|active| active.episode.id != id)
        {
            return DispatchResult::Revoked;
        }
        // Acquire the privilege on this thread only. Read the vetoes again
        // with the generation lock held just before the nonforced Win32 request.
        let granted = ShutdownPrivilege::acquire();
        let same_policy = state
            .active
            .as_ref()
            .is_some_and(|active| capability().ok() == Some(active.context));
        if !same_policy {
            state.cancel(Cancel::Protection);
            return DispatchResult::Revoked;
        }
        let Some(now) = state.checked_sample() else {
            return DispatchResult::Revoked;
        };
        let watching = state
            .last_watch_ms
            .and_then(|time| now.boot_ms.checked_sub(time))
            .is_some_and(|delay| delay < 1_000);
        if !watching
            || state
                .active
                .as_ref()
                .is_none_or(|active| active.grace_hold.is_none())
        {
            state.cancel(Cancel::Protection);
            return DispatchResult::Revoked;
        }
        if !clear_for_shutdown() {
            state.cancel(Cancel::Protection);
            return DispatchResult::Revoked;
        }
        let veto_epoch = state.active.as_ref().map(|active| active.veto_epoch);
        if veto_epoch != Some(self.state.native_veto.load(Ordering::Acquire)) {
            state.cancel(Cancel::Input);
            return DispatchResult::Revoked;
        }
        if !self.state.commit.transition(id, 0) {
            state.cancel(Cancel::Manual);
            return DispatchResult::Revoked;
        }
        let Some(active) = state.active.take() else {
            return DispatchResult::Revoked;
        };
        let _grace_hold = active.grace_hold;
        let result = active.episode.dispatch(id, now, || {
            let _privilege = granted?;
            unsafe {
                InitiateSystemShutdownExW(
                    PCWSTR::null(),
                    PCWSTR::null(),
                    0,
                    false,
                    false,
                    SHUTDOWN_REASON(SHTDN_REASON_MAJOR_APPLICATION.0 | SHTDN_REASON_FLAG_PLANNED.0),
                )
            }
            .ok()
        });
        match result {
            DispatchResult::Requested => {
                state.status = Some(SleepShutdownTimerStatus {
                    state: "requested".into(),
                    message_vi:
                        "Windows đã nhận yêu cầu tắt máy. Ứng dụng đang mở có thể chặn yêu cầu."
                            .into(),
                    ..Default::default()
                })
            }
            DispatchResult::Failed => {
                state.failure("Windows không nhận yêu cầu tắt máy tự động.".into())
            }
            DispatchResult::Revoked => state.failure(Cancel::Protection.message().into()),
        }
        result
    }
}

impl Drop for SleepShutdown {
    fn drop(&mut self) {
        self.cancel(Cancel::Lifecycle);
        if let Ok(watcher) = self.watcher.get_mut() {
            if let Some(hwnd) = watcher.take() {
                unsafe {
                    let _ = PostMessageW(
                        HWND(hwnd as *mut _),
                        STOP_WATCH,
                        WPARAM(0),
                        LPARAM(Arc::as_ptr(&self.state) as isize),
                    );
                }
            }
        }
    }
}

fn request_sleep(
    shared: &Shared,
    id: u64,
    idle_countdown_gate: Arc<crate::automation::IdleCountdownGate>,
    idle_countdown_generation: u64,
    clear_for_sleep: impl FnOnce() -> bool,
) {
    // If any native preflight exits without a handoff, retire the old token.
    // Revoke never overwrites a winning explicit cancellation or commit.
    struct RetireOnExit(Arc<crate::automation::IdleCountdownGate>, u64);
    impl Drop for RetireOnExit {
        fn drop(&mut self) { self.0.revoke(self.1); }
    }
    let _retire = RetireOnExit(idle_countdown_gate.clone(), idle_countdown_generation);
    // Task Scheduler lookup takes the scheduler mutex. Keep it outside the
    // native timer lock, as final shutdown dispatch acquires the locks in that order.
    let scheduled_wake = crate::wake_schedule::windows::blocks_shutdown();
    let veto_epoch = {
        let Ok(mut state) = shared.lock() else { return };
        let result = (|| {
            let active = state
                .active
                .as_ref()
                .filter(|active| active.episode.id == id)
                .ok_or(Cancel::Protection)?;
            if scheduled_wake || capability().ok() != Some(active.context) || !clear_for_sleep() {
                return Err(Cancel::Protection);
            }
            let now = state.checked_sample().ok_or(Cancel::Protection)?;
            let active = state.active.as_mut().ok_or(Cancel::Protection)?;
            active.episode.request(now)?;
            Ok(active.veto_epoch)
        })();
        match result {
            Ok(epoch) => epoch,
            Err(reason) => {
                state.cancel(reason);
                state.sleep_worker = None;
                return;
            }
        }
    };
    // SetSuspendState may wait for resume. The Windows message pump and Cancel
    // remain independent of both this thread and the app's telemetry lock.
    let succeeded =
        veto_epoch == shared.native_veto.load(Ordering::Acquire)
            && shared.commit.0.load(Ordering::Acquire) == id
            // Separate timer shutdown gate remains untouched. Only the old
            // pre-sleep countdown races this native SetSuspendState handoff.
            && idle_countdown_gate.commit(idle_countdown_generation)
            && crate::sensors::ctl_sleep();
    let Ok(mut state) = shared.lock() else { return };
    state.sleep_worker = None;
    if state
        .active
        .as_ref()
        .is_some_and(|active| active.episode.id == id)
    {
        if let Some(now) = state.checked_sample() {
            if let Some(active) = state.active.as_mut() {
                if let Err(reason) = active.episode.sleep_returned(succeeded, now) {
                    state.cancel(reason);
                }
            }
        }
    }
}

struct ShutdownPrivilege;

impl ShutdownPrivilege {
    fn acquire() -> Option<Self> {
        unsafe {
            ImpersonateSelf(SecurityImpersonation).ok()?;
            let privilege = Self;
            let mut token = HANDLE::default();
            OpenThreadToken(
                GetCurrentThread(),
                TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
                true,
                &mut token,
            )
            .ok()?;
            let result = (|| {
                let mut luid = LUID::default();
                LookupPrivilegeValueW(PCWSTR::null(), SE_SHUTDOWN_NAME, &mut luid).ok()?;
                let privileges = TOKEN_PRIVILEGES {
                    PrivilegeCount: 1,
                    Privileges: [LUID_AND_ATTRIBUTES {
                        Luid: luid,
                        Attributes: SE_PRIVILEGE_ENABLED,
                    }],
                };
                SetLastError(ERROR_SUCCESS);
                AdjustTokenPrivileges(token, false, Some(&privileges), 0, None, None).ok()?;
                (GetLastError() == ERROR_SUCCESS).then_some(())
            })();
            let _ = CloseHandle(token);
            result.map(|_| privilege)
        }
    }
}

impl Drop for ShutdownPrivilege {
    fn drop(&mut self) {
        unsafe {
            let _ = RevertToSelf();
        }
    }
}

fn watch(shared: Arc<Shared>, ready: mpsc::Sender<usize>) {
    let mut listening = false;
    unsafe {
        let Ok(instance) = GetModuleHandleW(None) else {
            return;
        };
        let name = w!("WattPulseS3Events");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: HINSTANCE(instance.0),
            lpszClassName: name,
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return;
        }
        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            name,
            PCWSTR::null(),
            WINDOW_STYLE::default(),
            0,
            0,
            0,
            0,
            None,
            None,
            wc.hInstance,
            None,
        ) else {
            return;
        };
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Arc::as_ptr(&shared) as isize);
        if let Ok(subscription) =
            RegisterSuspendResumeNotification(hwnd, DEVICE_NOTIFY_WINDOW_HANDLE)
        {
            let inputs = [2, 6].map(|usage| RAWINPUTDEVICE {
                usUsagePage: 1,
                usUsage: usage,
                dwFlags: RIDEV_INPUTSINK,
                hwndTarget: hwnd,
            });
            let ac = RegisterPowerSettingNotification(
                hwnd,
                &GUID_ACDC_POWER_SOURCE,
                DEVICE_NOTIFY_WINDOW_HANDLE,
            );
            let scheme = RegisterPowerSettingNotification(
                hwnd,
                &GUID_ACTIVE_POWERSCHEME,
                DEVICE_NOTIFY_WINDOW_HANDLE,
            );
            let session = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
            // The watchdog detects missing notifications; only WM_POWERBROADCAST
            // can advance a sleep episode. WM_INPUT and session changes veto it.
            if ac.is_ok()
                && scheme.is_ok()
                && session.is_ok()
                && RegisterRawInputDevices(&inputs, size_of::<RAWINPUTDEVICE>() as u32).is_ok()
                && SetTimer(hwnd, 1, 125, None) != 0
                && ready.send(hwnd.0 as usize).is_ok()
            {
                listening = true;
                let mut message = MSG::default();
                while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                    DispatchMessageW(&message);
                }
            }
            if session.is_ok() {
                let _ = WTSUnRegisterSessionNotification(hwnd);
            }
            for handle in [ac, scheme].into_iter().flatten() {
                let _ = UnregisterPowerSettingNotification(handle);
            }
            let _ = UnregisterSuspendResumeNotification(subscription);
        }
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        let _ = DestroyWindow(hwnd);
        let _ = UnregisterClassW(name, wc.hInstance);
    }
    if listening {
        if let Ok(mut state) = shared.lock() {
            state.exiting = true;
            state.cancel(Cancel::Lifecycle);
        }
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == STOP_WATCH {
        if lparam.0 != 0 && lparam.0 == GetWindowLongPtrW(hwnd, GWLP_USERDATA) {
            PostQuitMessage(0);
        }
        return LRESULT(0);
    }
    if message == WM_DESTROY {
        PostQuitMessage(0);
        return LRESULT(0);
    }
    if matches!(
        message,
        WM_INPUT
            | WM_WTSSESSION_CHANGE
            | WM_QUERYENDSESSION
            | WM_ENDSESSION
            | WM_TIMECHANGE
            | WM_TIMER
            | WM_POWERBROADCAST
    ) {
        let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Shared;
        if let Some(shared) = pointer.as_ref() {
            // Publish a veto before waiting for the generation lock. A queued
            // input or session message can race the final protection checks.
            if matches!(
                message,
                WM_INPUT
                    | WM_WTSSESSION_CHANGE
                    | WM_QUERYENDSESSION
                    | WM_ENDSESSION
                    | WM_TIMECHANGE
            ) || (message == WM_POWERBROADCAST
                && matches!(
                    wparam.0 as u32,
                    PBT_APMRESUMESUSPEND | PBT_APMRESUMECRITICAL
                ))
            {
                shared.native_veto.fetch_add(1, Ordering::AcqRel);
            }
            if let Ok(mut state) = shared.lock() {
                match message {
                    WM_INPUT | WM_WTSSESSION_CHANGE => {
                        state.cancel(Cancel::Input);
                    }
                    WM_QUERYENDSESSION => {
                        state.session_ending = true;
                        state.cancel(Cancel::Lifecycle);
                    }
                    WM_ENDSESSION => {
                        state.session_ending = wparam.0 != 0;
                        state.cancel(Cancel::Lifecycle);
                    }
                    WM_TIMECHANGE => {
                        state.cancel(Cancel::Clock);
                    }
                    WM_TIMER => state.watchdog(),
                    WM_POWERBROADCAST => state.power_event(wparam.0 as u32),
                    _ => {}
                }
            }
        }
        if message == WM_QUERYENDSESSION {
            return LRESULT(1);
        }
    }
    DefWindowProcW(hwnd, message, wparam, lparam)
}

impl State {
    fn watchdog(&mut self) {
        let Some(now) = self.checked_sample() else {
            return;
        };
        self.last_watch_ms = Some(now.boot_ms);
        let Some(active) = self.active.as_mut() else {
            return;
        };
        if let Some(proof) = active.proof.as_ref() {
            match proof.try_recv() {
                Ok(Some((sleep, wake))) => {
                    active.proof = None;
                    if let Err(reason) = active.episode.verify_wake(sleep, wake, now) {
                        self.cancel(reason);
                        return;
                    }
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.cancel(Cancel::AmbiguousWake);
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(active) = self.active.as_mut() {
            if matches!(active.episode.phase, Phase::Grace { .. }) && active.grace_hold.is_none() {
                active.grace_hold = crate::system_power_request::ShutdownGraceHold::acquire();
                if active.grace_hold.is_none() {
                    self.failure(
                        "Windows không xác nhận được yêu cầu giữ máy thức trong thời gian chờ hủy."
                            .into(),
                    );
                }
            }
        }
    }

    fn power_event(&mut self, event: u32) {
        if self.active.is_none() {
            return;
        }
        match event {
            PBT_APMRESUMESUSPEND => {
                self.cancel(Cancel::Input);
            }
            PBT_APMRESUMECRITICAL => {
                self.cancel(Cancel::AmbiguousWake);
            }
            PBT_APMPOWERSTATUSCHANGE | PBT_POWERSETTINGCHANGE => {
                if self
                    .active
                    .as_ref()
                    .is_some_and(|active| capability().ok() != Some(active.context))
                {
                    self.cancel(Cancel::Protection);
                }
            }
            PBT_APMSUSPEND | PBT_APMRESUMEAUTOMATIC => {
                // Sample the one-shot signal on receipt of the native notification.
                let Some(now) = self.checked_sample() else {
                    return;
                };
                let Some(active) = self.active.as_mut() else {
                    return;
                };
                let result = if event == PBT_APMSUSPEND {
                    active.episode.suspend(now)
                } else {
                    active.episode.resume(now)
                };
                if let Err(reason) = result {
                    self.cancel(reason);
                } else if event == PBT_APMRESUMEAUTOMATIC {
                    active.timer = None;
                    active.proof = read_wake_evidence(active.episode.start.utc_ms);
                    if active.proof.is_none() {
                        self.cancel(Cancel::AmbiguousWake);
                    }
                }
            }
            _ => {}
        }
    }
}

fn process_image() -> Option<String> {
    let mut path = vec![0u16; 32_768];
    let length = unsafe { GetProcessImageFileNameW(GetCurrentProcess(), &mut path) } as usize;
    if length == 0 || length >= path.len() {
        return None;
    }
    String::from_utf16(&path[..length]).ok()
}

fn read_wake_evidence(after: i64) -> Option<mpsc::Receiver<Option<(i64, i64)>>> {
    let owner = process_image()?;
    let (send, receive) = mpsc::channel();
    thread::Builder::new()
        .name("wattpulse-s3-wake-evidence".into())
        .spawn(move || {
            // Event 1 can arrive after WM_POWERBROADCAST. Read only the newest OS
            // wake record. Device, task and unattributed wakes are all vetoes.
            for _ in 0..6 {
                if let Some(xml) = latest_wake() {
                    let field = |key| crate::srum::extract_event_data_field(&xml, key);
                    let timestamp = |key| {
                        DateTime::parse_from_rfc3339(&field(key)?)
                            .ok()
                            .map(|dt| dt.timestamp_millis())
                    };
                    if timestamp("WakeTime").is_some_and(|wake| wake >= after) {
                        let _ = send.send(wake_record(&xml, &owner));
                        return;
                    }
                }
                thread::sleep(Duration::from_millis(500));
            }
            let _ = send.send(None);
        })
        .ok()?;
    Some(receive)
}

struct EventHandle(EVT_HANDLE);

impl Drop for EventHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = EvtClose(self.0);
        }
    }
}

fn latest_wake() -> Option<String> {
    unsafe {
        let query = EventHandle(EvtQuery(
            EVT_HANDLE(0), w!("System"), w!("*[System[Provider[@Name='Microsoft-Windows-Power-Troubleshooter'] and EventID=1]]"),
            EvtQueryChannelPath.0 | EvtQueryReverseDirection.0,
        ).ok()?);
        let mut events = [0];
        let mut returned = 0;
        EvtNext(query.0, &mut events, 250, 0, &mut returned).ok()?;
        if returned != 1 {
            return None;
        }
        let event = EventHandle(EVT_HANDLE(events[0]));
        let mut data = vec![0u16; MAX_EVENT_XML_UNITS];
        let mut used = 0;
        let mut count = 0;
        EvtRender(
            EVT_HANDLE(0),
            event.0,
            EvtRenderEventXml.0,
            (data.len() * size_of::<u16>()) as u32,
            Some(data.as_mut_ptr().cast()),
            &mut used,
            &mut count,
        )
        .ok()?;
        let units = used as usize / size_of::<u16>();
        let data = data.get(..units)?;
        String::from_utf16(data.strip_suffix(&[0]).unwrap_or(data)).ok()
    }
}

fn wake_record(xml: &str, owner: &str) -> Option<(i64, i64)> {
    let field = |key| crate::srum::extract_event_data_field(xml, key);
    // EffectiveState=4 is S3. WakeSourceType=6 is a timer. Require the
    // exact native process image (no basename, localized text or task match).
    if field("TargetState")?.as_str() != "4"
        || field("EffectiveState")?.as_str() != "4"
        || field("WakeSourceType")?.as_str() != "6"
        || !field("WakeTimerOwner")?.eq_ignore_ascii_case(owner)
    {
        return None;
    }
    let timestamp = |key| {
        DateTime::parse_from_rfc3339(&field(key)?)
            .ok()
            .map(|dt| dt.timestamp_millis())
    };
    Some((timestamp("SleepTime")?, timestamp("WakeTime")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn success_with_not_supported_does_not_confirm_a_wake_timer() {
        assert_eq!(arm_result(Ok(()), ERROR_SUCCESS), Ok(()));
        assert_eq!(
            arm_result(Ok(()), ERROR_NOT_SUPPORTED),
            Err(ERROR_NOT_SUPPORTED.to_hresult().0)
        );
        assert!(arm_result(Ok(()), ERROR_ACCESS_DENIED).is_err());
    }

    #[test]
    fn wake_evidence_requires_s3_timer_and_exact_native_image() {
        let owner = r"\Device\HarddiskVolume4\WattPulse\wattpulse.exe";
        let xml = format!(
            r#"<EventData>
            <Data Name="TargetState">4</Data><Data Name="EffectiveState">4</Data>
            <Data Name="WakeSourceType">6</Data><Data Name="WakeTimerOwner">{owner}</Data>
            <Data Name="SleepTime">2027-01-01T01:00:00.0000000Z</Data>
            <Data Name="WakeTime">2027-01-01T01:10:00.0000000Z</Data>
        </EventData>"#
        );
        let times = wake_record(&xml, owner).expect("matching timer evidence");
        assert_eq!(times.1 - times.0, 600_000);
        assert!(wake_record(&xml, "wattpulse.exe").is_none());
        assert!(wake_record(&xml.replace("Type\">6", "Type\">5"), owner).is_none());
        assert!(wake_record(
            &xml.replace("EffectiveState\">4", "EffectiveState\">5"),
            owner
        )
        .is_none());
        assert!(wake_record(
            &xml.replace(owner, r"\Device\HarddiskVolume2\Other\wattpulse.exe"),
            owner
        )
        .is_none());
        assert!(wake_record(&xml.replace("WakeTimerOwner", "WakeSourceText"), owner).is_none());
    }
}
