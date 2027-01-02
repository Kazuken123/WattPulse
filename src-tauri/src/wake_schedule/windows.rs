//! Local Task Scheduler adapter. All task contents are supplied by WattPulse.
use super::*;
use ::windows::{
    core::{Error, Interface, Result as WinResult, BSTR, HRESULT, PCWSTR, PWSTR, VARIANT},
    Win32::{
        Foundation::{
            CloseHandle, LocalFree, ERROR_FILE_NOT_FOUND, E_FAIL, HANDLE, HLOCAL,
            RPC_E_CHANGED_MODE, SCHED_S_TASK_HAS_NOT_RUN, SYSTEMTIME, VARIANT_FALSE, VARIANT_TRUE,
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
                ProcessIdToSessionId, WTSDomainName, WTSEnumerateSessionsW, WTSFreeMemory,
                WTSListen, WTSQuerySessionInformationW, WTSUserName, WTS_CURRENT_SERVER_HANDLE,
                WTS_CURRENT_SESSION, WTS_INFO_CLASS, WTS_SESSION_INFOW,
            },
            SystemInformation::GetSystemDirectoryW,
            TaskScheduler::*,
            Threading::{
                CreateMutexW, GetCurrentProcess, OpenProcessToken, ReleaseMutex,
                WaitForSingleObject,
            },
            Variant::VariantTimeToSystemTime,
        },
    },
};
use chrono::{Local, SecondsFormat};
use std::{
    fs, io,
    path::PathBuf,
    sync::{mpsc, Mutex},
    thread,
    time::{Duration, Instant},
};

const PREFIX: &str = "WattPulse.WakeOnce.v1.";
const SOURCE: &str = "com.wattpulse.pcenergy/wake-once/v1";
const RECURRING_SOURCE: &str = "com.wattpulse.pcenergy/wake-recurring/v1";
const NO_OP_ARGS: &str = "/D /Q /C exit 0";
const EXECUTION_LIMIT: &str = "PT1M";
const EXPIRY_DELAY: &str = "PT0S";
// Task Scheduler exposes 1999-11-30 as the DATE for a task that has never run.
const NEVER_RUN_DATE: f64 = 36_494.0;
const FAILED: &str = "Không xác nhận được lịch trong Windows Task Scheduler.";
const CONFLICT: &str =
    "Lịch trùng tên hoặc đã bị thay đổi bên ngoài WattPulse. Lịch này chưa được xác nhận.";
const SESSION_UNKNOWN: &str = "Không xác nhận được tài khoản đang đăng nhập vào Windows.";
const EDIT_UNCERTAIN: &str = "Không xác nhận được lịch sau khi thay đổi. Hãy đặt lại hoặc tắt lịch.";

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

fn session_string(session: u32, class: WTS_INFO_CLASS) -> WinResult<String> {
    let mut buffer = PWSTR::null();
    let mut bytes = 0;
    unsafe {
        WTSQuerySessionInformationW(
            WTS_CURRENT_SERVER_HANDLE,
            session,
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
    let user = session_string(WTS_CURRENT_SESSION, WTSUserName)?;
    let domain = session_string(WTS_CURRENT_SESSION, WTSDomainName)?;
    if user.is_empty() || domain.is_empty() {
        return Err(invalid());
    }
    check(account_sid(&format!("{domain}\\{user}"))? == process_sid)
}

fn only_current_interactive_session(sid: &str) -> WinResult<bool> {
    verify_interactive_sid(sid)?;
    let mut current = 0;
    let mut sessions = std::ptr::null_mut();
    let mut count = 0;
    unsafe {
        ProcessIdToSessionId(std::process::id(), &mut current)?;
        WTSEnumerateSessionsW(WTS_CURRENT_SERVER_HANDLE, 0, 1, &mut sessions, &mut count)?;
        if sessions.is_null() {
            return Err(invalid());
        }
        let rows = std::slice::from_raw_parts(sessions, count as usize);
        let result = no_other_interactive_session(current, rows, |session| {
            session_string(session, WTSUserName).map(|user| !user.is_empty())
        });
        WTSFreeMemory(sessions.cast());
        // A session can be absent from the WTS list if the caller lacks its
        // Query Information permission. Corroborate with the kernel inventory.
        result.map(|only_current| only_current
            && crate::sensors::no_processes_in_other_interactive_sessions(current))
    }
}

fn no_other_interactive_session(
    current: u32,
    sessions: &[WTS_SESSION_INFOW],
    signed_in: impl Fn(u32) -> WinResult<bool>,
) -> WinResult<bool> {
    if current == 0 || !sessions.iter().any(|row| row.SessionId == current && row.State != WTSListen) {
        return Err(invalid());
    }
    for row in sessions {
        if row.SessionId != 0 && row.SessionId != current && row.State != WTSListen
            && signed_in(row.SessionId)?
        {
            return Ok(false);
        }
    }
    Ok(true)
}

// Remember an in-flight or unconfirmed write across app restarts. All access
// is under the scheduler's per-user lock and uses a dedicated empty marker.
struct EditMarker(PathBuf);

impl EditMarker {
    fn for_current_user() -> Result<Self, String> {
        std::env::var_os("APPDATA").filter(|path| !path.is_empty())
            .ok_or_else(|| EDIT_UNCERTAIN.to_string())?;
        Ok(Self(crate::wattpulse_data_dir().join("wake-edit-pending")))
    }

    fn pending(&self) -> Result<bool, String> {
        match fs::symlink_metadata(&self.0) {
            Ok(metadata) if metadata.file_type().is_file() => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            _ => Err(EDIT_UNCERTAIN.into()),
        }
    }

    fn mark(&self) -> Result<(), String> {
        if !self.pending()? {
            fs::File::options().write(true).create_new(true).open(&self.0)
                .and_then(|file| file.sync_all()).map_err(|_| EDIT_UNCERTAIN.to_string())?;
        }
        Ok(())
    }

    fn clear(&self) -> Result<(), String> {
        if self.pending()? {
            fs::remove_file(&self.0).map_err(|_| EDIT_UNCERTAIN.to_string())?;
        }
        Ok(())
    }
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

    fn definition(&self, plan: &Plan) -> WinResult<ITaskDefinition> {
        unsafe {
            let def = self.service.NewTask(0)?;
            let info = def.RegistrationInfo()?;
            info.SetSource(&BSTR::from(match plan {
                Plan::Once(_) => SOURCE,
                Plan::Recurring(dates) => {
                    let signature = recurrence_signature(dates);
                    check_recurrence(dates, &signature)?;
                    info.SetDescription(&BSTR::from(signature))?;
                    RECURRING_SOURCE
                }
            }))?;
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

            let triggers = def.Triggers()?;
            for &due in plan.dates() {
                let trigger = triggers.Create(TASK_TRIGGER_TIME)?;
                trigger.SetEnabled(VARIANT_TRUE)?;
                trigger.SetStartBoundary(&boundary(due))?;
                trigger.SetEndBoundary(&boundary(due + END_WINDOW))?;
            }

            let action: IExecAction = def.Actions()?.Create(TASK_ACTION_EXEC)?.cast()?;
            action.SetPath(&BSTR::from(&self.action))?;
            action.SetArguments(&BSTR::from(NO_OP_ARGS))?;
            action.SetWorkingDirectory(&BSTR::from(&self.directory))?;
            Ok(def)
        }
    }

    fn owned(&self, task: &IRegisteredTask) -> WinResult<Plan> {
        unsafe {
            check(task.Path()?.to_string().eq_ignore_ascii_case(&self.path))?;
            let def = task.Definition()?;
            let info = def.RegistrationInfo()?;
            let source = string(|s| info.Source(s))?;
            check(matches!(source.as_str(), SOURCE | RECURRING_SOURCE))?;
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
            let count = property(|v| triggers.Count(v))?;
            check((1..=(RECURRENCE_DAYS as i32 + 1)).contains(&count))?;
            let mut dates = Vec::with_capacity(count as usize);
            for index in 1..=count {
                dates.push(read_trigger(&triggers.get_Item(index)?)?);
            }
            let plan = if source == SOURCE {
                check(count == 1)?;
                Plan::Once(dates[0])
            } else {
                check_recurrence(&dates, &string(|s| info.Description(s))?)?;
                Plan::Recurring(dates)
            };

            let actions = def.Actions()?;
            check(property(|v| actions.Count(v))? == 1)?;
            let action: IExecAction = actions.get_Item(1)?.cast()?;
            check(string(|v| action.Path(v))?.eq_ignore_ascii_case(&self.action))?;
            check(string(|v| action.Arguments(v))? == NO_OP_ARGS)?;
            check(string(|v| action.WorkingDirectory(v))?.eq_ignore_ascii_case(&self.directory))?;
            Ok(plan)
        }
    }

    fn register(&self, plan: &Plan, mode: TASK_CREATION) -> WinResult<()> {
        unsafe {
            let user = VARIANT::from(BSTR::from(&self.sid));
            let empty = VARIANT::default();
            let definition = self.definition(plan)?;
            check(plan.dates()[0] > Utc::now())?;
            self.folder.RegisterTaskDefinition(
                &self.name,
                &definition,
                mode.0,
                &user,
                &empty,
                TASK_LOGON_INTERACTIVE_TOKEN,
                &empty,
            )?;
        }
        Ok(())
    }
}

fn read_trigger(trigger: &ITrigger) -> WinResult<DateTime<Utc>> {
    unsafe {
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
        Ok(due)
    }
}

// Duplicate the UTC boundaries in the owner metadata so a changed trigger
// cannot be mistaken for the registration we read before editing or deleting.
fn recurrence_signature(dates: &[DateTime<Utc>]) -> String {
    dates
        .iter()
        .map(|due| due.timestamp().to_string())
        .collect::<Vec<_>>()
        .join(",")
}

fn check_recurrence(dates: &[DateTime<Utc>], signature: &str) -> WinResult<()> {
    check(
        !dates.is_empty()
            && dates.len() <= RECURRENCE_DAYS as usize + 1
            && dates.windows(2).all(|pair| pair[1] - pair[0] >= END_WINDOW)
            && dates[dates.len() - 1] - dates[0] <= MAX_LEAD
            && recurrence_signature(dates) == signature,
    )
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

// NextRunTime is the local OLE Automation DATE. Compare against the expected
// UTC trigger projected into Windows local time, even in a repeated hour.
fn matches_local_run_time(expected: NaiveDateTime, reported: f64) -> bool {
    let mut time = SYSTEMTIME::default();
    if !reported.is_finite() || unsafe { VariantTimeToSystemTime(reported, &mut time) } == 0 {
        return false;
    }
    chrono::NaiveDate::from_ymd_opt(time.wYear.into(), time.wMonth.into(), time.wDay.into())
        .and_then(|date| {
            date.and_hms_opt(time.wHour.into(), time.wMinute.into(), time.wSecond.into())
        })
        == Some(expected)
}

impl Scheduler for WindowsScheduler {
    fn read(&self) -> Result<Option<Registration>, String> {
        let Some(task) = self.lookup().map_err(failed)? else {
            return Ok(None);
        };
        let plan = self.owned(&task).map_err(|_| CONFLICT.to_string())?;
        unsafe {
            let enabled = task.Enabled().map_err(failed)? == VARIANT_TRUE;
            let next = plan.next(Utc::now());
            let (has_run, next_run) = if !enabled {
                (false, None)
            } else if matches!(&plan, Plan::Once(_)) {
                let never_ran =
                    task.LastTaskResult().map_err(failed)? == SCHED_S_TASK_HAS_NOT_RUN.0;
                let has_run = !never_ran && task.LastRunTime().map_err(failed)? > NEVER_RUN_DATE;
                let next_run = if let Some(due) = next {
                    (never_ran && task.State().map_err(failed)? == TASK_STATE_READY
                        && matches_local_run_time(
                            due.with_timezone(&Local).naive_local(),
                            task.NextRunTime().map_err(failed)?,
                        )).then_some(due)
                } else {
                    None
                };
                (has_run, next_run)
            } else if let Some(due) = next {
                let ready = matches!(
                    task.State().map_err(failed)?,
                    TASK_STATE_READY | TASK_STATE_RUNNING | TASK_STATE_QUEUED
                );
                let verified = ready
                    && matches_local_run_time(
                        due.with_timezone(&Local).naive_local(),
                        task.NextRunTime().map_err(failed)?,
                    );
                (false, verified.then_some(due))
            } else {
                (false, None)
            };
            Ok(Some(Registration {
                plan,
                enabled,
                has_run,
                next_run,
            }))
        }
    }

    fn validate(&self, plan: &Plan) -> Result<(), String> {
        self.definition(plan).map(|_| ()).map_err(failed)
    }

    fn mark_edit_pending(&self) -> Result<(), String> {
        EditMarker::for_current_user()?.mark()
    }

    fn create(&self, plan: &Plan) -> Result<(), String> {
        self.register(plan, TASK_CREATE).map_err(failed)
    }

    fn replace_owned(&self, previous: &Plan, plan: &Plan) -> Result<(), String> {
        let task = self.lookup().map_err(failed)?.ok_or_else(|| CONFLICT.to_string())?;
        if &self.owned(&task).map_err(|_| CONFLICT.to_string())? != previous {
            return Err(CONFLICT.into());
        }
        self.register(plan, TASK_UPDATE).map_err(failed)
    }

    fn remove_owned(&self, plan: &Plan) -> Result<(), String> {
        let Some(task) = self.lookup().map_err(failed)? else {
            return Ok(());
        };
        if &self.owned(&task).map_err(|_| CONFLICT.to_string())? != plan {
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
    if !matches!(EditMarker::for_current_user().and_then(|marker| marker.pending()), Ok(false)) {
        return WakeScheduleStatus::new(
            "unconfirmed", None,
            EDIT_UNCERTAIN,
            capability.supported && verify_interactive_sid(&scheduler.sid).is_ok(),
            true,
        );
    }
    if verify_interactive_sid(&scheduler.sid).is_err() {
        wake.status(false, SESSION_UNKNOWN)
    } else {
        wake.status(capability.supported, &capability.reason_vi)
    }
}

pub fn set(local: &str, weekdays: Option<u8>) -> Result<(), String> {
    let capability = crate::sleep_shutdown::windows::probe_capability();
    if !capability.supported {
        return Err(capability.reason_vi);
    }
    let scheduler = WindowsScheduler::open().map_err(failed)?;
    verify_interactive_sid(&scheduler.sid).map_err(|_| SESSION_UNKNOWN.to_string())?;
    let marker = EditMarker::for_current_user()?;
    let was_pending = marker.pending()?;
    let result = arm(
        &scheduler,
        |now| match weekdays {
            Some(days) => recurrence(&Local, local, days, now),
            None => local_deadline(&Local, local, now).map(Plan::Once),
        },
        Utc::now,
    );
    match result {
        Ok(()) => marker.clear(),
        Err(failure) => {
            if !was_pending && !matches!(failure, ArmFailure::Unchanged(_)) && !failure.uncertainty() {
                marker.clear()?;
            }
            Err(failure.message())
        }
    }
}

pub fn clear() -> Result<(), String> {
    let scheduler = WindowsScheduler::open().map_err(failed)?;
    // A different administrator may see an absent task under their own SID.
    // Verify ownership even for the absent-task success path before touching
    // the edit marker or reporting cleanup success to the uninstaller.
    after_verified_owner(
        || verify_interactive_sid(&scheduler.sid).map_err(|_| SESSION_UNKNOWN.to_string()),
        || {
            let marker = EditMarker::for_current_user()?;
            if scheduler.lookup().map_err(failed)?.is_some() {
                marker.mark()?;
                disable(&scheduler)?;
            }
            marker.clear()
        },
    )
}

fn after_verified_owner<T>(
    verify: impl FnOnce() -> Result<(), String>,
    cleanup: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    verify()?;
    cleanup()
}

pub fn blocks_shutdown() -> bool {
    with_no_pending_wake(true, || false)
}

/// Hold the same cross-process lock as edit/disable until dispatch completes.
pub fn with_no_pending_wake<T>(blocked: T, run: impl FnOnce() -> T) -> T {
    let Ok(scheduler) = WindowsScheduler::open() else {
        return blocked;
    };
    after_wake_checks(
        blocked,
        || !matches!(EditMarker::for_current_user().and_then(|marker| marker.pending()), Ok(false))
            || state(&scheduler, Utc::now()).blocks_shutdown(),
        || only_current_interactive_session(&scheduler.sid).unwrap_or(false),
        run,
    )
}

fn after_wake_checks<T>(
    blocked: T,
    pending_wake: impl FnOnce() -> bool,
    only_current_session: impl FnOnce() -> bool,
    run: impl FnOnce() -> T,
) -> T {
    if pending_wake() || !only_current_session() {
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
    fn recurring_metadata_rejects_changed_duplicated_or_reordered_triggers() {
        let first = "2027-01-01T17:00:00Z".parse::<DateTime<Utc>>().unwrap();
        let dates = [first, first + TimeDelta::days(1)];
        let signature = recurrence_signature(&dates);
        assert!(check_recurrence(&dates, &signature).is_ok());
        for changed in [
            [dates[0], dates[1] + END_WINDOW],
            [dates[0]; 2],
            [dates[1], dates[0]],
        ] {
            assert!(check_recurrence(&changed, &signature).is_err());
        }
        assert!(check_recurrence(&[dates[0]; 2], &recurrence_signature(&[dates[0]; 2])).is_err());
        assert!(parse_boundary("2027-01-01T17:00:00").is_err());
        assert_eq!(parse_boundary(&boundary(first).to_string()).unwrap(), first);
    }

    #[test]
    fn uncertain_edit_survives_a_reopen_until_explicitly_resolved() {
        let id = unsafe { ::windows::Win32::System::Com::CoCreateGuid() }.unwrap();
        let dir = std::env::temp_dir().join(format!("wattpulse-wake-edit-{id:?}"));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("wake-edit-pending");
        let marker = EditMarker(path.clone());
        assert!(!marker.pending().unwrap());
        marker.mark().unwrap();
        let reopened = EditMarker(path);
        assert!(reopened.pending().unwrap());
        reopened.mark().unwrap();
        reopened.clear().unwrap();
        assert!(!marker.pending().unwrap());
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn absent_task_cleanup_requires_verified_interactive_owner() {
        for uncertain in ["different administrator", "unknown interactive owner"] {
            assert_eq!(after_verified_owner(|| Err(uncertain.into()), || {
                panic!("wrong owner's absent task must not report successful cleanup")
            }), Err::<(), _>(uncertain.into()));
        }
        assert_eq!(after_verified_owner(|| Ok(()), || Ok("confirmed absent")), Ok("confirmed absent"));
    }

    #[test]
    fn both_shutdowns_are_blocked_by_disconnected_sessions_or_unknown_enumeration() {
        use ::windows::Win32::System::RemoteDesktop::{WTSActive, WTSDisconnected};

        for timed in [false, true] {
            let rows = [
                WTS_SESSION_INFOW { SessionId: 1, State: WTSActive, ..Default::default() },
                WTS_SESSION_INFOW { SessionId: 2, State: WTSDisconnected, ..Default::default() },
            ];
            for enumerate_ok in [true, false] {
                let only_current = || no_other_interactive_session(1, &rows, |_| {
                    if enumerate_ok { Ok(true) } else { Err(invalid()) }
                }).unwrap_or(false);
                assert!(!after_wake_checks(false, || false, only_current, || {
                    panic!("shutdown dispatch reached, timed={timed}");
                }));
            }
            assert!(after_wake_checks(false, || false, || {
                no_other_interactive_session(1, &rows, |_| Ok(false)).unwrap()
            }, || true));
            assert!(no_other_interactive_session(3, &rows, |_| Ok(false)).is_err());
        }
    }

    #[test]
    fn installer_becoming_busy_during_scheduler_read_blocks_both_shutdowns() {
        use crate::automation::UpdateInstallationCheck::Busy;
        use crate::windows_update::WindowsUpdateProbe;
        use std::sync::{atomic::{AtomicBool, Ordering}, Arc};

        for timed in [false, true] {
            let installer_busy = Arc::new(AtomicBool::new(false));
            let (entered, reading) = mpsc::channel();
            let (release, paused) = mpsc::channel();
            let busy = installer_busy.clone();
            let result = thread::spawn(move || {
                after_wake_checks(Ok(false), || {
                    entered.send(()).unwrap();
                    paused.recv().unwrap();
                    false
                }, || true, || {
                    let probe = WindowsUpdateProbe::default();
                    let evidence = probe.fresh_clear_with(Some(7), move || Some(busy.load(Ordering::Acquire)))?;
                    if evidence.current(Some(7)) {
                        panic!("shutdown dispatch reached, timed={timed}");
                    }
                    Ok(false)
                })
            });
            reading.recv().unwrap();
            installer_busy.store(true, Ordering::Release);
            release.send(()).unwrap();
            assert_eq!(result.join().unwrap(), Err(Busy));
        }
    }

    #[test]
    fn next_run_readback_requires_the_exact_expected_civil_time() {
        use ::windows::Win32::System::Variant::SystemTimeToVariantTime;

        let time = SYSTEMTIME {
            wYear: 2027,
            wMonth: 1,
            wDay: 2,
            ..Default::default()
        };
        let mut reported = 0.0;
        assert_ne!(unsafe { SystemTimeToVariantTime(&time, &mut reported) }, 0);
        let expected = "2027-01-02T00:00:00".parse::<NaiveDateTime>().unwrap();
        assert!(matches_local_run_time(expected, reported));
        assert!(reported > 0.0);
        assert!(!matches_local_run_time(expected + END_WINDOW, reported));
        assert!(!matches_local_run_time(expected + TimeDelta::days(1), reported));
        assert!(!matches_local_run_time(expected, f64::NAN));
    }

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
