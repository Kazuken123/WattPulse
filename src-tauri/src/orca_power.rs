use crate::system_power_request::{last_wake_time, SystemPowerRequest};
use crate::types::OrcaPowerStatus;
use serde::Deserialize;
use std::collections::HashMap;
use std::io::Read;
use std::os::windows::{fs::MetadataExt, io::AsRawHandle, process::CommandExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Pipes::PeekNamedPipe;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetProcessTimes, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW,
    CREATE_NO_WINDOW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::System::WindowsProgramming::{
    QueryInterruptTimePrecise, QueryUnbiasedInterruptTimePrecise,
};
use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

const TURN_FRESHNESS: Duration = Duration::from_secs(15 * 60);
const POLL_INTERVAL: Duration = Duration::from_secs(8);
const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
const WATCHDOG_SLICE: Duration = Duration::from_secs(15);
const MAX_OUTPUT: usize = 256 * 1024;
const MAX_TRACKED_TURNS: usize = 2048;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    orca_session_id: Option<String>,
    pane_key: Option<String>,
    agent: String,
    kind: String,
    host_id: String,
    state: Option<String>,
    main_agent_state: Option<String>,
    updated_at: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Response {
    ok: bool,
    #[serde(rename = "_meta")]
    meta: Meta,
    result: AgentList,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Meta {
    runtime_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AgentList {
    truncated: bool,
    host_scope: HostScope,
    agents: Vec<Row>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HostScope {
    host_ids: Vec<String>,
}

struct Snapshot {
    runtime: String,
    working: HashMap<String, i64>,
}

impl Snapshot {
    fn parse(data: &[u8]) -> Option<Self> {
        let response: Response = serde_json::from_slice(data).ok()?;
        if !response.ok
            || response.meta.runtime_id.is_empty()
            || response.result.truncated
            || response.result.host_scope.host_ids != ["local"]
        {
            return None;
        }
        let mut working = HashMap::new();
        for row in response.result.agents {
            if row.kind != "chat"
                || row.host_id != "local"
                || !matches!(row.agent.as_str(), "codex" | "antigravity")
                || row.state.as_deref() != Some("working")
                || row.main_agent_state.as_deref() != Some("working")
            {
                continue;
            }
            let (Some(id), Some(pane), Some(at)) =
                (row.orca_session_id, row.pane_key, row.updated_at)
            else {
                continue;
            };
            let prefix = format!("structured-agent-session-{id}:");
            if !id.is_empty() && pane.starts_with(&prefix) && pane.len() > prefix.len() && at > 0 {
                working
                    .entry(pane)
                    .and_modify(|last: &mut i64| *last = (*last).max(at))
                    .or_insert(at);
            }
        }
        Some(Self {
            runtime: response.meta.runtime_id,
            working,
        })
    }
}

struct Turn {
    updated_at: i64,
    expires: Duration,
    completed_at: Option<i64>,
}

#[derive(Default)]
struct Turns {
    runtime: Option<String>,
    floor: i64,
    latest_wall: i64,
    known: HashMap<String, Turn>,
}

impl Turns {
    fn invalidate(&mut self, floor: i64) {
        self.floor = self.floor.max(floor);
        for turn in self.known.values_mut() {
            turn.completed_at = Some(
                turn.completed_at
                    .unwrap_or(0)
                    .max(self.floor)
                    .max(turn.updated_at),
            );
        }
    }

    fn observe(&mut self, snapshot: Snapshot, wall: i64, now: Duration) -> Vec<Duration> {
        if self
            .runtime
            .as_ref()
            .is_some_and(|runtime| *runtime != snapshot.runtime)
        {
            self.invalidate(wall);
        }
        self.runtime = Some(snapshot.runtime);
        self.latest_wall = self.latest_wall.max(wall);
        for (pane, turn) in &mut self.known {
            if !snapshot.working.contains_key(pane) {
                turn.completed_at
                    .get_or_insert(self.latest_wall.max(turn.updated_at));
            }
        }
        self.known.retain(|_, turn| {
            remaining_freshness(
                self.latest_wall,
                turn.completed_at.unwrap_or(turn.updated_at),
            )
            .is_some()
        });
        let mut active = Vec::new();
        for (pane, updated_at) in snapshot.working {
            let already_observed = self
                .known
                .get(&pane)
                .is_some_and(|turn| turn.updated_at == updated_at);
            if updated_at <= self.floor || (updated_at > wall && !already_observed) {
                continue;
            }
            let Some(remaining) = remaining_freshness(self.latest_wall, updated_at) else {
                continue;
            };
            if self.known.len() >= MAX_TRACKED_TURNS && !self.known.contains_key(&pane) {
                continue;
            }
            let turn = self.known.entry(pane).or_insert(Turn {
                updated_at,
                expires: now + remaining,
                completed_at: None,
            });
            if turn
                .completed_at
                .is_some_and(|completed| updated_at <= completed)
            {
                continue;
            }
            if updated_at > turn.updated_at {
                *turn = Turn {
                    updated_at,
                    expires: now + remaining,
                    completed_at: None,
                };
            }
            if updated_at == turn.updated_at && turn.completed_at.is_none() && turn.expires > now {
                active.push(turn.expires);
            }
        }
        active
    }
}

fn remaining_freshness(wall: i64, updated_at: i64) -> Option<Duration> {
    let age = u64::try_from(wall.checked_sub(updated_at)?).ok()?;
    TURN_FRESHNESS
        .checked_sub(Duration::from_millis(age))
        .filter(|remaining| !remaining.is_zero())
}

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn unelevated() -> Option<()> {
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()? };
    let token = OwnedHandle(token);
    let mut elevation = TOKEN_ELEVATION::default();
    let mut size = 0;
    unsafe {
        GetTokenInformation(
            token.0,
            TokenElevation,
            Some((&mut elevation as *mut TOKEN_ELEVATION).cast()),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        )
        .ok()?;
    }
    (elevation.TokenIsElevated == 0).then_some(())
}

fn orca_paths() -> Option<(PathBuf, PathBuf)> {
    unelevated()?;
    let path = unsafe { SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None).ok()? };
    let local_app_data = unsafe { PathBuf::from(path.to_string().ok().unwrap_or_default()) };
    unsafe { CoTaskMemFree(Some(path.0.cast())) };
    if !local_app_data.is_absolute() {
        return None;
    }
    let local_app_data = local_app_data.canonicalize().ok()?;
    let app = pinned_executable(&local_app_data, &["Programs", "orca", "Orca.exe"])?;
    let cli = pinned_executable(
        &local_app_data,
        &["Programs", "orca", "resources", "bin", "orca.exe"],
    )?;
    Some((app, cli))
}

fn pinned_executable(root: &Path, segments: &[&str]) -> Option<PathBuf> {
    let mut expected = root.to_owned();
    for segment in segments {
        expected.push(segment);
        if expected.symlink_metadata().ok()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
        {
            return None;
        }
    }
    let path = expected.canonicalize().ok()?;
    (path.is_file() && path.as_os_str().eq_ignore_ascii_case(expected.as_os_str())).then_some(path)
}

fn session_id(pid: u32) -> Option<u32> {
    let mut id = 0;
    unsafe { ProcessIdToSessionId(pid, &mut id).ok()? };
    Some(id)
}

fn orca_instance(app: &Path) -> Option<(u32, u64)> {
    let session = session_id(std::process::id())?;
    let processes = OwnedHandle(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()? });
    let mut row = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    unsafe { Process32FirstW(processes.0, &mut row).ok()? };
    let mut oldest = None;
    loop {
        let name = String::from_utf16_lossy(
            &row.szExeFile[..row
                .szExeFile
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(row.szExeFile.len())],
        );
        if name.eq_ignore_ascii_case("orca.exe") && session_id(row.th32ProcessID) == Some(session) {
            if let Some(created) = matching_process_creation(row.th32ProcessID, app) {
                if oldest.is_none_or(|(_, previous)| created < previous) {
                    oldest = Some((row.th32ProcessID, created));
                }
            }
        }
        if unsafe { Process32NextW(processes.0, &mut row) }.is_err() {
            break;
        }
    }
    oldest
}

fn matching_process_creation(pid: u32, app: &Path) -> Option<u64> {
    let process =
        OwnedHandle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()? });
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .ok()?
    };
    let path = PathBuf::from(String::from_utf16(&buf[..len as usize]).ok()?)
        .canonicalize()
        .ok()?;
    if !path.as_os_str().eq_ignore_ascii_case(app.as_os_str()) {
        return None;
    }
    let (mut creation, mut exit, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    unsafe { GetProcessTimes(process.0, &mut creation, &mut exit, &mut kernel, &mut user).ok()? };
    Some((u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime))
}

fn probe(cli: &Path, stop: &mpsc::Receiver<()>) -> Option<Snapshot> {
    let mut cmd = Command::new(cli);
    cmd.args([
        "agent",
        "list",
        "--environment",
        "local",
        "--state",
        "working",
        "--json",
    ])
    .current_dir(cli.parent()?)
    .creation_flags(CREATE_NO_WINDOW.0)
    .stdin(Stdio::null())
    .stderr(Stdio::null())
    .stdout(Stdio::piped());
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("ORCA_")
        {
            cmd.env_remove(key);
        }
    }
    let mut child = cmd.spawn().ok()?;
    let res = (|| {
        let mut pipe = child.stdout.take()?;
        let handle = HANDLE(pipe.as_raw_handle());
        let start = Instant::now();
        let mut captured = Vec::new();
        let mut buffer = [0u8; 8192];
        while start.elapsed() < PROBE_TIMEOUT {
            let mut available = 0;
            let _ = unsafe { PeekNamedPipe(handle, None, 0, None, Some(&mut available), None) };
            if available > 0 {
                let take = buffer.len().min(available as usize);
                let n = pipe.read(&mut buffer[..take]).ok()?;
                captured.extend_from_slice(&buffer[..n]);
                if captured.len() > MAX_OUTPUT {
                    return None;
                }
            } else if let Some(status) = child.try_wait().ok()? {
                // Drain bytes written between the last Peek and process exit.
                let _ = unsafe { PeekNamedPipe(handle, None, 0, None, Some(&mut available), None) };
                if available == 0 {
                    return status
                        .success()
                        .then(|| Snapshot::parse(&captured))
                        .flatten();
                }
            } else if !matches!(
                stop.recv_timeout(Duration::from_millis(20)),
                Err(mpsc::RecvTimeoutError::Timeout)
            ) {
                return None;
            }
        }
        None
    })();
    if res.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    res
}

fn on_ac() -> bool {
    let mut power = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut power).is_ok() && power.ACLineStatus == 1 }
}

fn wall_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn active_clock() -> Duration {
    Duration::from_nanos(unsafe { QueryUnbiasedInterruptTimePrecise() }.saturating_mul(100))
}

fn wake_floor(epoch: u64) -> i64 {
    if epoch == 0 {
        return 0;
    }
    let elapsed = unsafe { QueryInterruptTimePrecise() }.checked_sub(epoch);
    let now = wall_ms();
    elapsed.map_or(now, |ticks| now.saturating_sub((ticks / 10_000) as i64))
}

fn serve(
    stop: mpsc::Receiver<()>,
    request: Arc<SystemPowerRequest>,
    status: Arc<Mutex<OrcaPowerStatus>>,
) {
    let mut turns = Turns::default();
    let mut epoch = None;
    let mut instance = None;
    loop {
        let observed_epoch = last_wake_time();
        if epoch != observed_epoch {
            request.update_orca(observed_epoch, None);
            turns.invalidate(observed_epoch.map_or_else(wall_ms, wake_floor));
            epoch = observed_epoch;
        }
        let apply = (|| {
            if !on_ac() {
                return OrcaPowerStatus::Battery;
            }
            if epoch.is_none() {
                return OrcaPowerStatus::Unavailable;
            }
            let Some((app, cli)) = orca_paths() else {
                return OrcaPowerStatus::Unavailable;
            };
            let Some(current) = orca_instance(&app) else {
                return OrcaPowerStatus::Unavailable;
            };
            // FILETIME and Orca timestamps use different epochs. A retained chat must
            // report work from this Orca desktop lifetime before it can hold Windows.
            if instance.is_none() {
                let windows_epoch_ms = current.1 / 10_000;
                let since_unix_epoch = windows_epoch_ms.saturating_sub(11_644_473_600_000);
                turns.invalidate(since_unix_epoch as i64);
            }
            if instance.is_some_and(|previous| previous != current) {
                request.update_orca(epoch, None);
                turns.invalidate(wall_ms());
            }
            instance = Some(current);
            let Some(snapshot) = probe(&cli, &stop) else {
                return OrcaPowerStatus::Unavailable;
            };
            if last_wake_time() != epoch || orca_instance(&app) != Some(current) || !on_ac() {
                return OrcaPowerStatus::Unavailable;
            }
            if turns
                .runtime
                .as_ref()
                .is_some_and(|previous| *previous != snapshot.runtime)
            {
                request.update_orca(epoch, None);
            }
            let now = active_clock();
            let active = turns.observe(snapshot, wall_ms(), now);
            let Some(last) = active.into_iter().max() else {
                return OrcaPowerStatus::Idle;
            };
            let deadline = Instant::now() + (last - now).min(WATCHDOG_SLICE);
            if request.update_orca(epoch, Some(deadline)) {
                OrcaPowerStatus::Holding
            } else {
                OrcaPowerStatus::RequestFailed
            }
        })();
        if apply != OrcaPowerStatus::Holding {
            request.update_orca(epoch, None);
        }
        if let Ok(mut status) = status.lock() {
            *status = apply;
        }
        if !matches!(
            stop.recv_timeout(POLL_INTERVAL),
            Err(mpsc::RecvTimeoutError::Timeout)
        ) {
            break;
        }
    }
    request.update_orca(None, None);
}

pub struct OrcaPower {
    stop: mpsc::Sender<()>,
    thread: JoinHandle<()>,
    status: Arc<Mutex<OrcaPowerStatus>>,
}

impl OrcaPower {
    pub fn start(request: Arc<SystemPowerRequest>) -> Option<Self> {
        let (stop, receive) = mpsc::channel();
        let status = Arc::new(Mutex::new(OrcaPowerStatus::Starting));
        let worker_status = status.clone();
        let thread = thread::Builder::new()
            .name("wattpulse-orca-power".into())
            .spawn(move || serve(receive, request, worker_status))
            .ok()?;
        Some(Self {
            stop,
            thread,
            status,
        })
    }

    pub fn status(&self) -> OrcaPowerStatus {
        self.status
            .lock()
            .map(|status| *status)
            .unwrap_or(OrcaPowerStatus::Unavailable)
    }

    pub fn stop(self) {
        // Disconnect also wakes a probe that is waiting for output.
        drop(self.stop);
        let _ = self.thread.join();
    }
}

#[cfg(test)]
#[path = "orca_power_tests.rs"]
mod tests;
