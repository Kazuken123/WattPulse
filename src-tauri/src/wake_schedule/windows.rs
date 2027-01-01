//! Local Task Scheduler adapter. All task contents are supplied by WattPulse.
use super::*;
use ::windows::{
    core::{Error, Interface, Result as WinResult, BSTR, HRESULT, PCWSTR, PWSTR, VARIANT},
    Win32::{
        Foundation::{
            CloseHandle, LocalFree, ERROR_FILE_NOT_FOUND, E_FAIL, HANDLE, HLOCAL,
            RPC_E_CHANGED_MODE, SCHED_S_TASK_HAS_NOT_RUN, VARIANT_FALSE, VARIANT_TRUE,
            WAIT_ABANDONED, WAIT_OBJECT_0,
        },
        Security::{
            Authorization::ConvertSidToStringSidW, GetTokenInformation, LookupAccountNameW,
            TokenUser, PSID, SID_NAME_USE, TOKEN_QUERY, TOKEN_USER,
        },
        System::{
            Com::{
                CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
                COINIT_MULTITHREADED,
            },
            RemoteDesktop::{
                WTSDomainName, WTSFreeMemory, WTSQuerySessionInformationW, WTSUserName,
                WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTS_INFO_CLASS,
            },
            SystemInformation::GetSystemDirectoryW,
            TaskScheduler::*,
            Threading::{
                CreateMutexW, GetCurrentProcess, OpenProcessToken, ReleaseMutex,
                WaitForSingleObject,
            },
        },
    },
};
use chrono::{Local, SecondsFormat};
use std::{
    sync::{mpsc, Mutex},
    thread,
    time::{Duration, Instant},
};

const PREFIX: &str = "WattPulse.WakeOnce.v1.";
const SOURCE: &str = "com.wattpulse.pcenergy/wake-once/v1";
const NO_OP_ARGS: &str = "/D /Q /C exit 0";
const EXECUTION_LIMIT: &str = "PT1M";
const EXPIRY_DELAY: &str = "PT0S";
// Task Scheduler exposes 1999-11-30 as the DATE for a task that has never run.
const NEVER_RUN_DATE: f64 = 36_494.0;
const FAILED: &str = "Không xác nhận được lịch trong Windows Task Scheduler.";
const CONFLICT: &str =
    "Lịch trùng tên hoặc đã bị thay đổi bên ngoài WattPulse. Lịch này chưa được xác nhận.";
const SESSION_UNKNOWN: &str = "Không xác nhận được tài khoản đang đăng nhập vào Windows.";

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

struct SchedulerLock {
    mutex: Handle,
}

impl Drop for SchedulerLock {
    fn drop(&mut self) {
        let _ = unsafe { ReleaseMutex(self.mutex.0) };
    }
}

struct Apartment(bool);

impl Apartment {
    fn enter() -> WinResult<Self> {
        let status = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if status == RPC_E_CHANGED_MODE {
            return Ok(Self(false));
        }
        status.ok()?;
        Ok(Self(true))
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

struct WindowsScheduler {
    folder: ITaskFolder,
    service: ITaskService,
    name: BSTR,
    path: String,
    sid: String,
    action: String,
    directory: String,
    _apartment: Apartment,
    _lock: SchedulerLock,
}

fn failed(error: Error) -> String {
    format!("{FAILED} ({:#010x})", error.code().0 as u32)
}

fn invalid() -> Error {
    Error::new(E_FAIL, CONFLICT)
}

fn session_string(class: WTS_INFO_CLASS) -> WinResult<String> {
    let mut buffer = PWSTR::null();
    let mut bytes = 0;
    unsafe {
        WTSQuerySessionInformationW(
            WTS_CURRENT_SERVER_HANDLE,
            WTS_CURRENT_SESSION,
            class,
            &mut buffer,
            &mut bytes,
        )?;
        let value = if buffer.is_null() || bytes < 2 {
            Err(invalid())
        } else {
            buffer.to_string().map_err(|_| invalid())
        };
        WTSFreeMemory(buffer.0.cast());
        value
    }
}

fn sid_string(sid: PSID) -> WinResult<String> {
    let mut string = PWSTR::null();
    unsafe {
        ConvertSidToStringSidW(sid, &mut string)?;
        let value = string.to_string().map_err(|_| invalid());
        LocalFree(HLOCAL(string.0.cast()));
        value
    }
}

fn account_sid(account: &str) -> WinResult<String> {
    if account.is_empty() || account.contains('\0') {
        return Err(invalid());
    }
    if account.starts_with("S-1-") {
        return Ok(account.into());
    }
    let name: Vec<u16> = account.encode_utf16().chain([0]).collect();
    // A Windows SID fits in SECURITY_MAX_SID_SIZE (68 bytes). Keep it aligned.
    let mut sid = [0u32; 17];
    let mut sid_size = std::mem::size_of_val(&sid) as u32;
    let mut domain = [0u16; 256];
    let mut domain_size = domain.len() as u32;
    let mut kind = SID_NAME_USE::default();
    let sid = PSID(sid.as_mut_ptr().cast());
    unsafe {
        LookupAccountNameW(
            PCWSTR::null(),
            PCWSTR(name.as_ptr()),
            sid,
            &mut sid_size,
            PWSTR(domain.as_mut_ptr()),
            &mut domain_size,
            &mut kind,
        )?;
    }
    sid_string(sid)
}

fn verify_interactive_sid(process_sid: &str) -> WinResult<()> {
    let user = session_string(WTSUserName)?;
    let domain = session_string(WTSDomainName)?;
    if user.is_empty() || domain.is_empty() {
        return Err(invalid());
    }
    check(account_sid(&format!("{domain}\\{user}"))? == process_sid)
}

fn process_sid() -> WinResult<String> {
    let mut token = HANDLE::default();
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let token = Handle(token);
        // TOKEN_USER contains a pointer to a SID within the same output buffer.
        let mut storage = [0usize; 32];
        let mut actual = 0;
        GetTokenInformation(
            token.0,
            TokenUser,
            Some(storage.as_mut_ptr().cast()),
            std::mem::size_of_val(&storage) as u32,
            &mut actual,
        )?;
        sid_string((*storage.as_ptr().cast::<TOKEN_USER>()).User.Sid)
    }
}

fn scheduler_lock(sid: &str) -> WinResult<SchedulerLock> {
    let name: Vec<u16> = format!("Global\\{PREFIX}{sid}")
        .encode_utf16()
        .chain([0])
        .collect();
    let mutex = Handle(unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr()))? });
    match unsafe { WaitForSingleObject(mutex.0, 1_000) } {
        WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(SchedulerLock { mutex }),
        _ => Err(invalid()),
    }
}

impl WindowsScheduler {
    fn open() -> WinResult<Self> {
        let sid = process_sid()?;
        let lock = scheduler_lock(&sid)?;
        let mut directory = [0u16; 260];
        let count = unsafe { GetSystemDirectoryW(Some(&mut directory)) } as usize;
        if count == 0 || count >= directory.len() {
            return Err(invalid());
        }
        let directory = String::from_utf16(&directory[..count]).map_err(|_| invalid())?;
        let name = format!("{PREFIX}{sid}");
        let apartment = Apartment::enter()?;
        unsafe {
            let service: ITaskService =
                CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
            let empty = VARIANT::default();
            service.Connect(&empty, &empty, &empty, &empty)?;
            Ok(Self {
                folder: service.GetFolder(&BSTR::from("\\"))?,
                service,
                path: format!("\\{name}"),
                name: BSTR::from(name),
                sid,
                action: format!("{directory}\\cmd.exe"),
                directory,
                _apartment: apartment,
                _lock: lock,
            })
        }
    }

    fn lookup(&self) -> WinResult<Option<IRegisteredTask>> {
        match unsafe { self.folder.GetTask(&self.name) } {
            Ok(task) => Ok(Some(task)),
            Err(error) if error.code() == HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn definition(&self, due: DateTime<Utc>) -> WinResult<ITaskDefinition> {
        unsafe {
            let def = self.service.NewTask(0)?;
            let info = def.RegistrationInfo()?;
            info.SetSource(&BSTR::from(SOURCE))?;
            info.SetURI(&BSTR::from(&self.path))?;
            let principal = def.Principal()?;
            principal.SetUserId(&BSTR::from(&self.sid))?;
            principal.SetLogonType(TASK_LOGON_INTERACTIVE_TOKEN)?;
            principal.SetRunLevel(TASK_RUNLEVEL_LUA)?;

            let settings = def.Settings()?;
            settings.SetCompatibility(TASK_COMPATIBILITY_V2)?;
            settings.SetEnabled(VARIANT_TRUE)?;
            settings.SetWakeToRun(VARIANT_TRUE)?;
            settings.SetStartWhenAvailable(VARIANT_FALSE)?;
            settings.SetAllowDemandStart(VARIANT_FALSE)?;
            settings.SetDisallowStartIfOnBatteries(VARIANT_FALSE)?;
            settings.SetStopIfGoingOnBatteries(VARIANT_FALSE)?;
            settings.SetRunOnlyIfIdle(VARIANT_FALSE)?;
            settings.SetRunOnlyIfNetworkAvailable(VARIANT_FALSE)?;
            settings.SetMultipleInstances(TASK_INSTANCES_IGNORE_NEW)?;
            settings.SetExecutionTimeLimit(&BSTR::from(EXECUTION_LIMIT))?;
            settings.SetDeleteExpiredTaskAfter(&BSTR::from(EXPIRY_DELAY))?;

            let trigger = def.Triggers()?.Create(TASK_TRIGGER_TIME)?;
            trigger.SetEnabled(VARIANT_TRUE)?;
            trigger.SetStartBoundary(&boundary(due))?;
            trigger.SetEndBoundary(&boundary(due + END_WINDOW))?;

            let action: IExecAction = def.Actions()?.Create(TASK_ACTION_EXEC)?.cast()?;
            action.SetPath(&BSTR::from(&self.action))?;
            action.SetArguments(&BSTR::from(NO_OP_ARGS))?;
            action.SetWorkingDirectory(&BSTR::from(&self.directory))?;
            Ok(def)
        }
    }

    fn owned(&self, task: &IRegisteredTask) -> WinResult<DateTime<Utc>> {
        unsafe {
            check(task.Path()?.to_string().eq_ignore_ascii_case(&self.path))?;
            let def = task.Definition()?;
            let info = def.RegistrationInfo()?;
            check(string(|s| info.Source(s))? == SOURCE)?;
            check(string(|s| info.URI(s))?.eq_ignore_ascii_case(&self.path))?;
            let principal = def.Principal()?;
            check(account_sid(&string(|s| principal.UserId(s))?)? == self.sid)?;
            check(string(|s| principal.GroupId(s))?.is_empty())?;
            check(property(|v| principal.LogonType(v))? == TASK_LOGON_INTERACTIVE_TOKEN)?;
            check(property(|v| principal.RunLevel(v))? == TASK_RUNLEVEL_LUA)?;
            let principal: IPrincipal2 = principal.cast()?;
            check(property(|v| principal.RequiredPrivilegeCount(v))? == 0)?;

            let settings = def.Settings()?;
            let extended: ITaskSettings3 = settings.cast()?;
            check(property(|v| extended.Volatile(v))? == VARIANT_FALSE)?;
            check(property(|v| settings.WakeToRun(v))? == VARIANT_TRUE)?;
            check(property(|v| settings.StartWhenAvailable(v))? == VARIANT_FALSE)?;
            check(property(|v| settings.AllowDemandStart(v))? == VARIANT_FALSE)?;
            check(property(|v| settings.DisallowStartIfOnBatteries(v))? == VARIANT_FALSE)?;
            check(property(|v| settings.StopIfGoingOnBatteries(v))? == VARIANT_FALSE)?;
            check(property(|v| settings.RunOnlyIfIdle(v))? == VARIANT_FALSE)?;
            check(property(|v| settings.RunOnlyIfNetworkAvailable(v))? == VARIANT_FALSE)?;
            check(property(|v| settings.RestartCount(v))? == 0)?;
            check(property(|v| settings.MultipleInstances(v))? == TASK_INSTANCES_IGNORE_NEW)?;
            check(matches!(
                string(|v| settings.ExecutionTimeLimit(v))?.as_str(),
                EXECUTION_LIMIT | "PT60S"
            ))?;
            check(matches!(
                string(|v| settings.DeleteExpiredTaskAfter(v))?.as_str(),
                EXPIRY_DELAY | "PT0M"
            ))?;

            let triggers = def.Triggers()?;
            check(property(|v| triggers.Count(v))? == 1)?;
            let trigger = triggers.get_Item(1)?;
            check(property(|v| trigger.Type(v))? == TASK_TRIGGER_TIME)?;
            check(property(|v| trigger.Enabled(v))? == VARIANT_TRUE)?;
            let time: ITimeTrigger = trigger.cast()?;
            check(no_interval(&string(|v| time.RandomDelay(v))?))?;
            let repetition = trigger.Repetition()?;
            check(no_interval(&string(|v| repetition.Interval(v))?))?;
            check(no_interval(&string(|v| repetition.Duration(v))?))?;
            let due = parse_boundary(&string(|v| trigger.StartBoundary(v))?)?;
            let end = parse_boundary(&string(|v| trigger.EndBoundary(v))?)?;
            check(due.checked_add_signed(END_WINDOW) == Some(end))?;

            let actions = def.Actions()?;
            check(property(|v| actions.Count(v))? == 1)?;
            let action: IExecAction = actions.get_Item(1)?.cast()?;
            check(string(|v| action.Path(v))?.eq_ignore_ascii_case(&self.action))?;
            check(string(|v| action.Arguments(v))? == NO_OP_ARGS)?;
            check(string(|v| action.WorkingDirectory(v))?.eq_ignore_ascii_case(&self.directory))?;
            Ok(due)
        }
    }

    fn register(&self, due: DateTime<Utc>, flags: TASK_CREATION) -> WinResult<()> {
        unsafe {
            let user = VARIANT::from(BSTR::from(&self.sid));
            let empty = VARIANT::default();
            self.folder.RegisterTaskDefinition(
                &self.name,
                &self.definition(due)?,
                flags.0,
                &user,
                &empty,
                TASK_LOGON_INTERACTIVE_TOKEN,
                &empty,
            )?;
        }
        Ok(())
    }
}

fn boundary(utc: DateTime<Utc>) -> BSTR {
    BSTR::from(utc.to_rfc3339_opts(SecondsFormat::Secs, false))
}

fn parse_boundary(value: &str) -> WinResult<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .map(|time| time.with_timezone(&Utc))
        .map_err(|_| invalid())
}

fn property<T: Default>(get: impl FnOnce(*mut T) -> WinResult<()>) -> WinResult<T> {
    let mut result = T::default();
    get(&mut result)?;
    Ok(result)
}

fn string(get: impl FnOnce(*mut BSTR) -> WinResult<()>) -> WinResult<String> {
    Ok(property(get)?.to_string())
}

fn check(ok: bool) -> WinResult<()> {
    if ok {
        Ok(())
    } else {
        Err(invalid())
    }
}

fn no_interval(value: &str) -> bool {
    matches!(value, "" | "PT0S" | "PT0M")
}

impl Scheduler for WindowsScheduler {
    fn read(&self) -> Result<Option<Registration>, String> {
        let Some(task) = self.lookup().map_err(failed)? else {
            return Ok(None);
        };
        let due = self.owned(&task).map_err(|_| CONFLICT.to_string())?;
        unsafe {
            let enabled = task.Enabled().map_err(failed)? == VARIANT_TRUE;
            let never_ran =
                enabled && task.LastTaskResult().map_err(failed)? == SCHED_S_TASK_HAS_NOT_RUN.0;
            let has_run =
                enabled && !never_ran && task.LastRunTime().map_err(failed)? > NEVER_RUN_DATE;
            let next_run = enabled
                && never_ran
                && due > Utc::now()
                && task.State().map_err(failed)? == TASK_STATE_READY
                && task.NextRunTime().map_err(failed)? > 0.0;
            Ok(Some(Registration {
                due,
                enabled,
                has_run,
                next_run,
            }))
        }
    }

    fn validate(&self, due: DateTime<Utc>) -> Result<(), String> {
        self.definition(due).map(|_| ()).map_err(failed)
    }

    fn create(&self, due: DateTime<Utc>) -> Result<(), String> {
        self.register(due, TASK_CREATE).map_err(failed)
    }

    fn remove_owned(&self, due: DateTime<Utc>) -> Result<(), String> {
        let Some(task) = self.lookup().map_err(failed)? else {
            return Ok(());
        };
        if self.owned(&task).map_err(|_| CONFLICT.to_string())? != due {
            return Err(CONFLICT.into());
        }
        match unsafe { self.folder.DeleteTask(&self.name, 0) } {
            Ok(()) => Ok(()),
            Err(error) if error.code() == HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0) => Ok(()),
            Err(error) => Err(failed(error)),
        }
    }
}

pub fn status() -> WakeScheduleStatus {
    let capability = crate::sleep_shutdown::windows::probe_capability();
    let Ok(scheduler) = WindowsScheduler::open() else {
        return WakeScheduleStatus::unavailable(FAILED);
    };
    let wake = state(&scheduler, Utc::now());
    if verify_interactive_sid(&scheduler.sid).is_err() {
        wake.status(false, SESSION_UNKNOWN)
    } else {
        wake.status(capability.supported, &capability.reason_vi)
    }
}

pub fn set(local: &str) -> Result<(), String> {
    let capability = crate::sleep_shutdown::windows::probe_capability();
    if !capability.supported {
        return Err(capability.reason_vi);
    }
    let scheduler = WindowsScheduler::open().map_err(failed)?;
    verify_interactive_sid(&scheduler.sid).map_err(|_| SESSION_UNKNOWN.to_string())?;
    arm(&scheduler, &Local, local, Utc::now)
}

pub fn clear() -> Result<(), String> {
    let scheduler = WindowsScheduler::open().map_err(failed)?;
    if scheduler.lookup().map_err(failed)?.is_none() {
        return Ok(());
    }
    verify_interactive_sid(&scheduler.sid).map_err(|_| SESSION_UNKNOWN.to_string())?;
    disable(&scheduler)
}

pub fn blocks_shutdown() -> bool {
    WindowsScheduler::open().map_or(true, |scheduler| {
        state(&scheduler, Utc::now()).blocks_shutdown()
    })
}

/// Hold the same cross-process lock as edit/disable until dispatch completes.
pub fn with_no_pending_wake<T>(blocked: T, run: impl FnOnce() -> T) -> T {
    let Ok(scheduler) = WindowsScheduler::open() else {
        return blocked;
    };
    if state(&scheduler, Utc::now()).blocks_shutdown() {
        return blocked;
    }
    run()
}

const REFRESH_AFTER: Duration = Duration::from_secs(2);
const EXPIRE_AFTER: Duration = Duration::from_secs(5);

struct PendingRead {
    reply: mpsc::Receiver<bool>,
    generation: u64,
    started: Instant,
}

#[derive(Default)]
struct ProbeState {
    pending: Option<PendingRead>,
    last: Option<(bool, Instant)>,
    generation: u64,
}

impl ProbeState {
    fn receive(&mut self) {
        let Some(read) = self.pending.as_ref() else {
            return;
        };
        match read.reply.try_recv() {
            Ok(blocked) => {
                if read.generation == self.generation && read.started.elapsed() < EXPIRE_AFTER {
                    self.last = Some((blocked, read.started));
                }
                self.pending = None;
            }
            Err(mpsc::TryRecvError::Disconnected) => self.pending = None,
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }
}

/// The telemetry thread must keep renewing work holds even if COM stalls.
/// Final shutdown dispatch always performs its own locked Task Scheduler read.
#[derive(Default)]
pub struct WakePriorityProbe(Mutex<ProbeState>);

impl WakePriorityProbe {
    pub fn priority(&self) -> bool {
        let Ok(mut probe) = self.0.lock() else {
            return true;
        };
        probe.receive();
        if probe.pending.is_none()
            && probe
                .last
                .is_none_or(|(_, start)| start.elapsed() >= REFRESH_AFTER)
        {
            let (send, reply) = mpsc::channel();
            let started = Instant::now();
            if thread::Builder::new()
                .name("wattpulse-wake-schedule".into())
                .spawn(move || {
                    let _ = send.send(blocks_shutdown());
                })
                .is_ok()
            {
                probe.pending = Some(PendingRead {
                    reply,
                    started,
                    generation: probe.generation,
                });
            }
        }
        probe
            .last
            .is_none_or(|(blocked, start)| blocked || start.elapsed() >= EXPIRE_AFTER)
    }

    pub fn invalidate(&self) {
        if let Ok(mut probe) = self.0.lock() {
            probe.last = None;
            probe.generation = probe.generation.wrapping_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn priority_probe_ignores_readback_from_before_an_edit_or_a_stalled_query() {
        for (age, generation, accepted) in [
            (Duration::ZERO, 4, true),
            (Duration::ZERO, 3, false),
            (EXPIRE_AFTER, 4, false),
        ] {
            let (send, reply) = mpsc::channel();
            let mut probe = ProbeState {
                pending: Some(PendingRead {
                    reply,
                    generation,
                    started: Instant::now() - age,
                }),
                generation: 4,
                ..Default::default()
            };
            send.send(false).unwrap();
            probe.receive();
            assert!(probe.pending.is_none());
            assert_eq!(
                probe.last.map(|(blocked, _)| blocked),
                accepted.then_some(false)
            );
        }
    }
}
