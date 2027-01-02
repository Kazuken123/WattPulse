use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use chrono::Local;
use libloading::Library;
use std::collections::{HashMap, HashSet};
use std::ffi::{c_void, OsString};
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::ptr::null_mut;
use std::time::Instant;

use windows::core::{GUID, PCWSTR, PWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiEnumDeviceInterfaces,
    SetupDiGetClassDevsW, SetupDiGetDeviceInstanceIdW, SetupDiGetDeviceInterfaceDetailW,
    SetupDiGetDevicePropertyW, DIGCF_ALLCLASSES, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT,
    SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W, SP_DEVINFO_DATA,
};
use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, PHYSICAL_MONITOR,
};
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_BusReportedDeviceDesc, DEVPKEY_Device_Class, DEVPKEY_Device_DeviceDesc,
    DEVPKEY_Device_FriendlyName, DEVPROPKEY, DEVPROPTYPE,
};
use windows::Win32::Foundation::{
    CloseHandle, BOOL, FILETIME, GENERIC_READ, GENERIC_WRITE, HANDLE, HMODULE, HWND,
    INVALID_HANDLE_VALUE, LPARAM, MAX_PATH, RECT, WPARAM,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
use windows::Win32::Graphics::Gdi::{
    ChangeDisplaySettingsExW, CreateCompatibleDC, DeleteDC, DeleteObject, EnumDisplayDevicesW,
    EnumDisplayMonitors, EnumDisplaySettingsW, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, CDS_UPDATEREGISTRY, DEVMODEW, DIB_RGB_COLORS, DISPLAY_DEVICEW,
    DISP_CHANGE_SUCCESSFUL, DM_DISPLAYFREQUENCY, ENUM_CURRENT_SETTINGS, ENUM_DISPLAY_SETTINGS_MODE,
    HDC, HMONITOR,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhGetFormattedCounterValue, PdhOpenQueryW, PDH_FMT_COUNTERVALUE, PDH_FMT_COUNTERVALUE_ITEM_W,
    PDH_FMT_DOUBLE,
};
use windows::Win32::System::Power::{
    GetSystemPowerStatus, PowerGetActiveScheme, PowerSetActiveScheme, SetSuspendState,
    SYSTEM_POWER_STATUS,
};
use windows::Win32::System::ProcessStatus::{
    EnumProcesses, GetProcessMemoryInfo, K32EmptyWorkingSet, PROCESS_MEMORY_COUNTERS,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumValueW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_READ, REG_VALUE_TYPE,
};
use windows::Win32::System::SystemInformation::{
    GetSystemTimePreciseAsFileTime, GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetProcessTimes, OpenProcess, ProcessPowerThrottling,
    QueryFullProcessImageNameW, SetPriorityClass, SetProcessInformation, TerminateProcess,
    BELOW_NORMAL_PRIORITY_CLASS, PROCESS_NAME_WIN32, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION, PROCESS_SUSPEND_RESUME,
    PROCESS_TERMINATE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::Input::XboxController::{XInputGetState, XINPUT_STATE};
use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetForegroundWindow, GetIconInfo, GetSystemMetrics, GetWindowRect,
    GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, PostMessageW, HICON,
    HWND_BROADCAST, ICONINFO, SC_MONITORPOWER, SM_CXSCREEN, SM_CYSCREEN, WM_SYSCOMMAND,
};

use crate::app_catalog::{
    canonicalize_app_identity, BehaviorObservation, RuntimeGameBehaviorDetector,
};
use crate::thermal::CpuTempReader;
use crate::types::{
    AppLiveMetric, BatteryTelemetry, ComputeProcessSample, CpuTempSource, ForegroundProcessActivity,
    GpuTempSource, GpuUtilSource, HardwareComponent, RawSensorTick,
};

const PDH_MORE_DATA: u32 = 0x800007D2;
const CREATE_NO_WINDOW: u32 = 0x08000000;

/// Strict non-forced shutdown arguments (`shutdown.exe /s /t 0`):
/// NO `/f` (never force-kill apps with unsaved work) and NO `/t N>0` (WattPulse owns the 120s cancellable UI countdown).
pub const NONFORCED_SHUTDOWN_ARGS: &[&str] = &["/s", "/t", "0"];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct XInputSnapshot {
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub thumb_lx: i16,
    pub thumb_ly: i16,
    pub thumb_rx: i16,
    pub thumb_ry: i16,
}

/// Evaluates whether a controller state change represents real human input vs resting stick/trigger jitter.
/// Returns `false` on first sighting (`prev == None`) so connecting/polling a resting gamepad never fakes activity.
pub fn is_meaningful_xinput_change(prev: Option<&XInputSnapshot>, cur: &XInputSnapshot) -> bool {
    let Some(p) = prev else {
        return false;
    };
    if cur.buttons != p.buttons {
        return true;
    }
    if cur.left_trigger.abs_diff(p.left_trigger) > 12
        || cur.right_trigger.abs_diff(p.right_trigger) > 12
    {
        return true;
    }
    let stick_changed = |c: i16, pv: i16| -> bool {
        let d = (c as i32 - pv as i32).abs();
        d >= 4500 || ((c as i32).abs() > 8000 && d >= 2500)
    };
    stick_changed(cur.thumb_lx, p.thumb_lx)
        || stick_changed(cur.thumb_ly, p.thumb_ly)
        || stick_changed(cur.thumb_rx, p.thumb_rx)
        || stick_changed(cur.thumb_ry, p.thumb_ry)
}

// Windows Battery Class Device Interface & IOCTLs (batclass.h)
const GUID_DEVICE_BATTERY: GUID = GUID::from_u128(0x72631e54_78a4_11d0_bcf7_00aa00b7b32a);
const IOCTL_BATTERY_QUERY_TAG: u32 = 0x0029_4040;
const IOCTL_BATTERY_QUERY_STATUS: u32 = 0x0029_404C;
const BATTERY_POWER_ON_LINE: u32 = 0x0000_0001;
const BATTERY_DISCHARGING: u32 = 0x0000_0002;
const BATTERY_CHARGING: u32 = 0x0000_0004;
const BATTERY_UNKNOWN_RATE: i32 = i32::MIN;

#[repr(C)]
struct WinBatteryWaitStatus {
    battery_tag: u32,
    timeout: u32,
    power_state: u32,
    low_capacity: u32,
    high_capacity: u32,
}

#[repr(C)]
struct WinBatteryStatus {
    power_state: u32,
    capacity: u32,
    voltage: u32,
    rate: i32,
}

/// Reads real Windows Laptop battery / AC adapter telemetry via `GetSystemPowerStatus`
/// + `IOCTL_BATTERY_QUERY_STATUS` (mW discharge & charge rates). Returns `None` on Desktop PCs.
fn read_windows_battery_telemetry() -> Option<BatteryTelemetry> {
    unsafe {
        let mut sps: SYSTEM_POWER_STATUS = zeroed();
        if GetSystemPowerStatus(&mut sps).is_err() {
            return None;
        }
        // BatteryFlag bit 7 (128) = No system battery; 255 = Unknown status
        if (sps.BatteryFlag & 128) != 0 || sps.BatteryFlag == 255 {
            return None;
        }

        let mut ac_online = sps.ACLineStatus == 1;
        let mut charging = (sps.BatteryFlag & 8) != 0;
        let percent = if sps.BatteryLifePercent <= 100 {
            Some(sps.BatteryLifePercent as i32)
        } else {
            None
        };

        let mut total_discharge_w = 0.0_f64;
        let mut total_charge_w = 0.0_f64;
        let mut total_remaining_wh = 0.0_f64;

        if let Ok(hdev) = SetupDiGetClassDevsW(
            Some(&GUID_DEVICE_BATTERY),
            PCWSTR::null(),
            HWND::default(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        ) {
            for idx in 0..4u32 {
                let mut if_data: SP_DEVICE_INTERFACE_DATA = zeroed();
                if_data.cbSize = size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
                if SetupDiEnumDeviceInterfaces(
                    hdev,
                    None,
                    &GUID_DEVICE_BATTERY,
                    idx,
                    &mut if_data,
                )
                .is_err()
                {
                    break;
                }

                let mut req_size = 0u32;
                let _ = SetupDiGetDeviceInterfaceDetailW(
                    hdev,
                    &if_data,
                    None,
                    0,
                    Some(&mut req_size),
                    None,
                );
                if req_size < size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32 {
                    continue;
                }

                let mut buf = vec![0u8; req_size as usize];
                let detail = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
                (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
                if SetupDiGetDeviceInterfaceDetailW(
                    hdev,
                    &if_data,
                    Some(detail),
                    req_size,
                    None,
                    None,
                )
                .is_err()
                {
                    continue;
                }

                let path_ptr = std::ptr::addr_of!((*detail).DevicePath) as *const u16;
                let Ok(handle) = CreateFileW(
                    PCWSTR(path_ptr),
                    GENERIC_READ.0 | GENERIC_WRITE.0,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    None,
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    HANDLE::default(),
                ) else {
                    continue;
                };
                if handle == INVALID_HANDLE_VALUE {
                    continue;
                }

                let wait_timeout = 0u32;
                let mut tag = 0u32;
                let mut out_bytes = 0u32;
                let tag_ok = DeviceIoControl(
                    handle,
                    IOCTL_BATTERY_QUERY_TAG,
                    Some(&wait_timeout as *const u32 as *const c_void),
                    size_of::<u32>() as u32,
                    Some(&mut tag as *mut u32 as *mut c_void),
                    size_of::<u32>() as u32,
                    Some(&mut out_bytes),
                    None,
                )
                .is_ok();

                if tag_ok && tag != 0 {
                    let bws = WinBatteryWaitStatus {
                        battery_tag: tag,
                        timeout: 0,
                        power_state: 0,
                        low_capacity: 0,
                        high_capacity: 0,
                    };
                    let mut bs: WinBatteryStatus = zeroed();
                    let status_ok = DeviceIoControl(
                        handle,
                        IOCTL_BATTERY_QUERY_STATUS,
                        Some(&bws as *const WinBatteryWaitStatus as *const c_void),
                        size_of::<WinBatteryWaitStatus>() as u32,
                        Some(&mut bs as *mut WinBatteryStatus as *mut c_void),
                        size_of::<WinBatteryStatus>() as u32,
                        Some(&mut out_bytes),
                        None,
                    )
                    .is_ok();

                    if status_ok {
                        if (bs.power_state & BATTERY_POWER_ON_LINE) != 0 {
                            ac_online = true;
                        }
                        if (bs.power_state & BATTERY_CHARGING) != 0 {
                            charging = true;
                        }
                        // IOCTL_BATTERY_QUERY_STATUS reports remaining capacity in mWh (unless 0xFFFF_FFFF = unknown)
                        if bs.capacity != u32::MAX && bs.capacity > 0 {
                            let wh = (bs.capacity as f64) / 1000.0;
                            if (0.1..=250.0).contains(&wh) {
                                total_remaining_wh += wh;
                            }
                        }
                        if bs.rate != BATTERY_UNKNOWN_RATE && bs.rate != 0 {
                            let watts = (bs.rate.unsigned_abs() as f64) / 1000.0;
                            if watts > 0.2 && watts < 350.0 {
                                if (bs.power_state & BATTERY_DISCHARGING) != 0 || bs.rate < 0 {
                                    total_discharge_w += watts;
                                } else if (bs.power_state & BATTERY_CHARGING) != 0 || bs.rate > 0 {
                                    total_charge_w += watts;
                                }
                            }
                        }
                    }
                }
                let _ = CloseHandle(handle);
            }
            let _ = SetupDiDestroyDeviceInfoList(hdev);
        }

        Some(BatteryTelemetry {
            present: true,
            ac_online,
            charging,
            percent,
            discharge_watts: if total_discharge_w > 0.2 {
                Some(round1(total_discharge_w))
            } else {
                None
            },
            charge_watts: if total_charge_w > 0.2 {
                Some(round1(total_charge_w))
            } else {
                None
            },
            system_input_watts: None,
            remaining_wh: if total_remaining_wh > 0.1 {
                Some((total_remaining_wh * 100.0).round() / 100.0)
            } else {
                None
            },
        })
    }
}

// Standard Windows Power Scheme GUIDs
const GUID_HIGH_PERF: GUID = GUID::from_u128(0x8c5e7fda_e8bf_4a96_9a85_a6e23a8c635c);
const GUID_BALANCED: GUID = GUID::from_u128(0x381b4222_f694_41f0_9685_ff5bb260df2e);
const GUID_POWER_SAVER: GUID = GUID::from_u128(0xa1841308_3541_4fab_bc81_f71556f20b4a);

// Bluetooth custom DEVPROPKEYs
const DEVPKEY_AEP_IS_CONNECTED: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x83da6326_97a6_4088_9453_a1923f573b29),
    pid: 15,
};
const DEVPKEY_BLUETOOTH_BATTERY: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5),
    pid: 2,
};

fn to_wide(s: &str) -> Vec<u16> {
    OsString::from(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn from_wide_slice(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    OsString::from_wide(&buf[..end]).to_string_lossy().into_owned()
}

/// Puts WattPulse itself into Windows 11 Efficiency Mode (EcoQoS) + Below Normal priority
/// so it runs on E-cores with minimal CPU/power footprint!
pub fn apply_self_eco_qos() {
    unsafe {
        let cur = GetCurrentProcess();
        let _ = SetPriorityClass(cur, BELOW_NORMAL_PRIORITY_CLASS);
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            StateMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        };
        let _ = SetProcessInformation(
            cur,
            ProcessPowerThrottling,
            &state as *const _ as *const c_void,
            size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        );
    }
}

pub fn trim_working_set() {
    unsafe {
        let _ = K32EmptyWorkingSet(GetCurrentProcess());
    }
}

#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum_length: u16,
    buffer: *const u16,
}

#[repr(C)]
struct SystemProcessInformation {
    next_entry_offset: u32,
    number_of_threads: u32,
    working_set_private_size: i64,
    hard_fault_count: u32,
    number_of_threads_high_watermark: u32,
    cycle_time: u64,
    create_time: i64,
    user_time: i64,
    kernel_time: i64,
    image_name: UnicodeString,
    base_priority: i32,
    unique_process_id: usize,
    inherited_from_unique_process_id: usize,
    handle_count: u32,
    session_id: u32,
    unique_process_key: usize,
    peak_virtual_size: usize,
    virtual_size: usize,
    page_fault_count: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
}

#[derive(Debug, Clone)]
struct SysProcEntry {
    pid: u32,
    ppid: u32,
    image_name: String,
    creation_filetime: Option<u64>,
    total_cpu_100ns: u64,
    ram_mb: f64,
}

type NtQuerySystemInfoFn = unsafe extern "system" fn(u32, *mut c_void, u32, *mut u32) -> i32;

const SYSTEM_PROCESS_INFORMATION_CLASS: u32 = 5;
const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC0000004u32 as i32;

/// Queries all running Windows processes (including protected OS processes such as
/// `dwm.exe`, `MsMpEng.exe`, and `System`) unelevated in a single `ntdll` syscall.
fn query_system_processes() -> HashMap<u32, SysProcEntry> {
    let mut out = HashMap::new();
    let nt_fn: Option<NtQuerySystemInfoFn> = unsafe {
        let ntdll = to_wide("ntdll.dll");
        GetModuleHandleW(PCWSTR(ntdll.as_ptr()))
            .ok()
            .and_then(|hmod: HMODULE| {
                let p = GetProcAddress(
                    hmod,
                    windows::core::PCSTR(b"NtQuerySystemInformation\0".as_ptr()),
                )?;
                Some(std::mem::transmute::<_, NtQuerySystemInfoFn>(p))
            })
    };
    let Some(nt_query_sys) = nt_fn else {
        return out;
    };

    let mut buf_len: usize = 512 * 1024;
    let mut buf: Vec<u8> = vec![0u8; buf_len];
    let mut ret_len: u32 = 0;

    let mut ok = false;
    for _ in 0..6 {
        let status = unsafe {
            nt_query_sys(
                SYSTEM_PROCESS_INFORMATION_CLASS,
                buf.as_mut_ptr() as *mut c_void,
                buf.len() as u32,
                &mut ret_len,
            )
        };
        if status == 0 {
            ok = true;
            break;
        }
        if status == STATUS_INFO_LENGTH_MISMATCH {
            buf_len = (ret_len as usize).saturating_add(128 * 1024).min(64 * 1024 * 1024);
            if buf_len <= buf.len() {
                buf_len = (buf.len() * 2).min(64 * 1024 * 1024);
            }
            buf.resize(buf_len, 0);
        } else {
            break;
        }
    }
    if !ok {
        return out;
    }

    let valid_len = if ret_len > 0 {
        (ret_len as usize).min(buf.len())
    } else {
        buf.len()
    };
    let mut offset = 0usize;
    let header_size = size_of::<SystemProcessInformation>();

    while offset + header_size <= valid_len {
        let entry = unsafe { &*(buf.as_ptr().add(offset) as *const SystemProcessInformation) };
        let pid = entry.unique_process_id as u32;
        if pid > 0 {
            let ppid = entry.inherited_from_unique_process_id as u32;
            let name = if !entry.image_name.buffer.is_null()
                && entry.image_name.length >= 2
                && (entry.image_name.length as usize) <= 1024
            {
                let u16_len = (entry.image_name.length as usize) / 2;
                let slice = unsafe { std::slice::from_raw_parts(entry.image_name.buffer, u16_len) };
                from_wide_slice(slice)
            } else if pid == 4 {
                "System".to_string()
            } else {
                String::new()
            };
            let user_100ns = entry.user_time.max(0) as u64;
            let kernel_100ns = entry.kernel_time.max(0) as u64;
            out.insert(
                pid,
                SysProcEntry {
                    pid,
                    ppid,
                    image_name: name,
                    creation_filetime: u64::try_from(entry.create_time)
                        .ok()
                        .filter(|&time| time != 0),
                    total_cpu_100ns: user_100ns.saturating_add(kernel_100ns),
                    ram_mb: entry.working_set_size as f64 / (1024.0 * 1024.0),
                },
            );
        }
        if entry.next_entry_offset == 0 {
            break;
        }
        let next_off = offset.saturating_add(entry.next_entry_offset as usize);
        if next_off <= offset || next_off >= valid_len {
            break;
        }
        offset = next_off;
    }

    out
}

#[repr(C)]
struct ProcessBasicInformation {
    reserved1: *mut c_void,
    peb_base_address: *mut c_void,
    reserved2: [*mut c_void; 2],
    unique_process_id: usize,
    inherited_from_unique_process_id: usize,
}

type NtQueryInfoProcFn =
    unsafe extern "system" fn(HANDLE, u32, *mut c_void, u32, *mut u32) -> i32;

fn get_nt_query_info_proc() -> Option<NtQueryInfoProcFn> {
    unsafe {
        let ntdll = to_wide("ntdll.dll");
        let hmod: HMODULE = GetModuleHandleW(PCWSTR(ntdll.as_ptr())).ok()?;
        let p = GetProcAddress(hmod, windows::core::PCSTR(b"NtQueryInformationProcess\0".as_ptr()))?;
        Some(std::mem::transmute::<_, NtQueryInfoProcFn>(p))
    }
}

unsafe fn query_parent_pid(nt_q: NtQueryInfoProcFn, h: HANDLE) -> Option<u32> {
    let mut pbi: ProcessBasicInformation = zeroed();
    let mut ret_len = 0u32;
    if nt_q(
        h,
        0, // ProcessBasicInformation
        &mut pbi as *mut _ as *mut c_void,
        size_of::<ProcessBasicInformation>() as u32,
        &mut ret_len,
    ) == 0
    {
        let ppid = pbi.inherited_from_unique_process_id as u32;
        if ppid > 0 {
            return Some(ppid);
        }
    }
    None
}

pub fn is_descendant_of(pid: u32, root_pid: u32, parent_map: &HashMap<u32, u32>) -> bool {
    let mut cur = pid;
    for _ in 0..8 {
        let Some(&ppid) = parent_map.get(&cur) else {
            return false;
        };
        if ppid == root_pid {
            return true;
        }
        if ppid == 0 || ppid == cur {
            return false;
        }
        cur = ppid;
    }
    false
}

/// Cleans up any lingering `msedgewebview2.exe` child/grandchild processes owned strictly by
/// THIS WattPulse process after the Dashboard window is destroyed to tray. Never touches
/// Microsoft Edge browser or any other application's WebView2 processes.
pub fn cleanup_own_webview2_children() -> usize {
    let Some(nt_q) = get_nt_query_info_proc() else {
        return 0;
    };
    let self_pid = std::process::id();
    let mut pids = vec![0u32; 2048];
    let mut returned = 0u32;
    unsafe {
        if EnumProcesses(pids.as_mut_ptr(), (pids.len() * size_of::<u32>()) as u32, &mut returned).is_err() {
            return 0;
        }
    }
    let count = (returned as usize) / size_of::<u32>();
    let mut parent_map: HashMap<u32, u32> = HashMap::with_capacity(count);
    let mut wv2_pids: Vec<u32> = Vec::new();

    for &pid in &pids[..count] {
        if pid <= 4 || pid == self_pid {
            continue;
        }
        unsafe {
            let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                continue;
            };
            if let Some(ppid) = query_parent_pid(nt_q, h) {
                parent_map.insert(pid, ppid);
            }
            let mut path_buf = [0u16; MAX_PATH as usize];
            let mut path_len = path_buf.len() as u32;
            if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(path_buf.as_mut_ptr()), &mut path_len).is_ok() {
                let p = from_wide_slice(&path_buf[..path_len as usize]).to_lowercase();
                if p.ends_with("\\msedgewebview2.exe") {
                    wv2_pids.push(pid);
                }
            }
            let _ = CloseHandle(h);
        }
    }

    let mut terminated = 0usize;
    for pid in wv2_pids {
        if is_descendant_of(pid, self_pid, &parent_map) {
            unsafe {
                if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                    if TerminateProcess(h, 0).is_ok() {
                        terminated += 1;
                    }
                    let _ = CloseHandle(h);
                }
            }
        }
    }
    trim_working_set();
    terminated
}

// ============================================================================
// NVML Dynamic GPU Reader (Zero SDK dependency — loads nvml.dll at runtime)
// ============================================================================

#[repr(C)]
struct NvmlUtilization {
    gpu: u32,
    memory: u32,
}

#[repr(C)]
struct NvmlMemory {
    total: u64,
    free: u64,
    used: u64,
}

#[repr(C)]
struct NvmlPciInfo {
    bus_id_legacy: [u8; 16],
    domain: u32,
    bus: u32,
    device: u32,
    pci_device_id: u32,
    pci_sub_system_id: u32,
    bus_id: [u8; 32],
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct NvmlSample {
    watts: Option<f64>,
    util_pct: Option<f64>,
    temp_c: Option<f64>,
    vram_used_mb: Option<f64>,
    vram_total_mb: Option<f64>,
    clock_mhz: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct NvmlDeviceCandidate {
    index: u32,
    name: String,
    vram_bytes: u64,
    vendor_id: u32,
    device_id: u32,
}

#[allow(clippy::too_many_arguments)]
fn assemble_nvml_sample(
    power_rc: i32,
    power_mw: u32,
    power_limit_w: f64,
    util_rc: i32,
    util_gpu: u32,
    temp_rc: i32,
    temp_c: u32,
    mem_rc: i32,
    mem_used_bytes: u64,
    mem_total_bytes: u64,
    clk_rc: i32,
    clk_mhz: u32,
) -> Option<NvmlSample> {
    let watts = if power_rc == 0 && power_mw >= 50 {
        let w = power_mw as f64 / 1000.0;
        if is_sane_nvml_gpu_watts(w, power_limit_w) {
            Some(w)
        } else {
            None
        }
    } else {
        None
    };

    let util_pct = if util_rc == 0 {
        Some((util_gpu as f64).clamp(0.0, 100.0))
    } else {
        None
    };

    let temp_c = if temp_rc == 0 && (1..=130).contains(&temp_c) {
        Some(temp_c as f64)
    } else {
        None
    };

    let (vram_used_mb, vram_total_mb) = if mem_rc == 0 && mem_total_bytes > 0 {
        (
            Some(mem_used_bytes as f64 / (1024.0 * 1024.0)),
            Some(mem_total_bytes as f64 / (1024.0 * 1024.0)),
        )
    } else {
        (None, None)
    };

    let clock_mhz = if clk_rc == 0 && clk_mhz > 0 {
        Some(clk_mhz as f64)
    } else {
        None
    };

    if watts.is_some() || util_pct.is_some() || temp_c.is_some() {
        Some(NvmlSample {
            watts,
            util_pct,
            temp_c,
            vram_used_mb,
            vram_total_mb,
            clock_mhz,
        })
    } else {
        None
    }
}

fn normalize_gpu_name(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn select_best_nvml_device_index(
    candidates: &[NvmlDeviceCandidate],
    primary_vendor_id: u32,
    primary_device_id: u32,
    primary_name: &str,
) -> Option<usize> {
    if candidates.is_empty() {
        return None;
    }
    let primary_norm = normalize_gpu_name(primary_name);
    let name_matches = |cand: &NvmlDeviceCandidate| -> bool {
        if primary_norm.is_empty() {
            return false;
        }
        let cn = normalize_gpu_name(&cand.name);
        !cn.is_empty() && (cn == primary_norm || cn.contains(&primary_norm) || primary_norm.contains(&cn))
    };

    // 1. Prefer exact NVIDIA PCI device ID match
    if primary_vendor_id == 0x10DE && primary_device_id != 0 {
        let mut pci_matches: Vec<(usize, &NvmlDeviceCandidate)> = candidates
            .iter()
            .enumerate()
            .filter(|(_, c)| c.vendor_id == 0x10DE && c.device_id == primary_device_id)
            .collect();
        if !pci_matches.is_empty() {
            pci_matches.sort_by(|(_, a), (_, b)| {
                name_matches(b)
                    .cmp(&name_matches(a))
                    .then_with(|| b.vram_bytes.cmp(&a.vram_bytes))
            });
            return Some(pci_matches[0].0);
        }
    }

    // 2. Fallback to normalized name match
    if !primary_norm.is_empty() {
        let mut by_name: Vec<(usize, &NvmlDeviceCandidate)> = candidates
            .iter()
            .enumerate()
            .filter(|(_, c)| name_matches(c))
            .collect();
        if !by_name.is_empty() {
            by_name.sort_by(|(_, a), (_, b)| b.vram_bytes.cmp(&a.vram_bytes));
            return Some(by_name[0].0);
        }
    }

    // 3. Fallback to highest VRAM (discrete GPU)
    candidates
        .iter()
        .enumerate()
        .max_by_key(|(_, c)| c.vram_bytes)
        .map(|(idx, _)| idx)
}

type NvmlInitFn = unsafe extern "C" fn() -> i32;
type NvmlShutdownFn = unsafe extern "C" fn() -> i32;
type NvmlGetCountFn = unsafe extern "C" fn(*mut u32) -> i32;
type NvmlGetHandleFn = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
type NvmlGetNameFn = unsafe extern "C" fn(*mut c_void, *mut u8, u32) -> i32;
type NvmlGetPowerFn = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;
type NvmlGetUtilFn = unsafe extern "C" fn(*mut c_void, *mut NvmlUtilization) -> i32;
type NvmlGetTempFn = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
type NvmlGetMemFn = unsafe extern "C" fn(*mut c_void, *mut NvmlMemory) -> i32;
type NvmlGetClockFn = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
type NvmlGetPciInfoFn = unsafe extern "C" fn(*mut c_void, *mut NvmlPciInfo) -> i32;

struct NvmlReader {
    _lib: Option<Library>,
    device: *mut c_void,
    pub available: bool,
    pub name: String,
    pub power_limit_w: f64,
}

unsafe impl Send for NvmlReader {}

impl NvmlReader {
    fn new_for_dxgi(dxgi: &DxgiGpuInfo) -> Self {
        let paths = [
            r"C:\Windows\System32\nvml.dll",
            r"C:\Program Files\NVIDIA Corporation\NVSMI\nvml.dll",
        ];
        let mut loaded: Option<Library> = None;
        for p in paths {
            if Path::new(p).exists() {
                if let Ok(lib) = unsafe { Library::new(p) } {
                    loaded = Some(lib);
                    break;
                }
            }
        }
        let Some(lib) = loaded else {
            return Self {
                _lib: None,
                device: null_mut(),
                available: false,
                name: String::new(),
                power_limit_w: 0.0,
            };
        };

        unsafe {
            let init_ok = lib
                .get::<NvmlInitFn>(b"nvmlInit_v2\0")
                .or_else(|_| lib.get::<NvmlInitFn>(b"nvmlInit\0"))
                .map(|f| f() == 0)
                .unwrap_or(false);
            if !init_ok {
                return Self {
                    _lib: Some(lib),
                    device: null_mut(),
                    available: false,
                    name: String::new(),
                    power_limit_w: 0.0,
                };
            }

            let mut count = 0u32;
            let count_ok = lib
                .get::<NvmlGetCountFn>(b"nvmlDeviceGetCount_v2\0")
                .map(|f| f(&mut count) == 0 && count > 0)
                .unwrap_or(false);
            let get_handle = lib
                .get::<NvmlGetHandleFn>(b"nvmlDeviceGetHandleByIndex_v2\0")
                .ok();
            let get_name = lib.get::<NvmlGetNameFn>(b"nvmlDeviceGetName\0").ok();
            let get_mem = lib.get::<NvmlGetMemFn>(b"nvmlDeviceGetMemoryInfo\0").ok();
            let get_pci = lib
                .get::<NvmlGetPciInfoFn>(b"nvmlDeviceGetPciInfo_v3\0")
                .or_else(|_| lib.get::<NvmlGetPciInfoFn>(b"nvmlDeviceGetPciInfo_v2\0"))
                .or_else(|_| lib.get::<NvmlGetPciInfoFn>(b"nvmlDeviceGetPciInfo\0"))
                .ok();

            let mut candidates: Vec<NvmlDeviceCandidate> = Vec::new();
            let mut handles: Vec<*mut c_void> = Vec::new();
            if count_ok {
                if let Some(ref gh) = get_handle {
                    for i in 0..count {
                        let mut dev: *mut c_void = null_mut();
                        if gh(i, &mut dev) != 0 || dev.is_null() {
                            continue;
                        }
                        let mut name_buf = [0u8; 96];
                        let name = if let Some(ref gn) = get_name {
                            if gn(dev, name_buf.as_mut_ptr(), 96) == 0 {
                                let end = name_buf.iter().position(|&b| b == 0).unwrap_or(96);
                                String::from_utf8_lossy(&name_buf[..end]).trim().to_string()
                            } else {
                                "NVIDIA GPU".into()
                            }
                        } else {
                            "NVIDIA GPU".into()
                        };

                        let mut mem = NvmlMemory { total: 0, free: 0, used: 0 };
                        let vram_bytes = if let Some(ref gm) = get_mem {
                            if gm(dev, &mut mem) == 0 { mem.total } else { 0 }
                        } else {
                            0
                        };

                        let mut pci: NvmlPciInfo = zeroed();
                        let (vendor_id, device_id) = if let Some(ref gp) = get_pci {
                            if gp(dev, &mut pci) == 0 {
                                (pci.pci_device_id & 0xFFFF, (pci.pci_device_id >> 16) & 0xFFFF)
                            } else {
                                (0, 0)
                            }
                        } else {
                            (0, 0)
                        };

                        candidates.push(NvmlDeviceCandidate {
                            index: i,
                            name,
                            vram_bytes,
                            vendor_id,
                            device_id,
                        });
                        handles.push(dev);
                    }
                }
            }

            let Some(chosen_pos) = select_best_nvml_device_index(
                &candidates,
                dxgi.primary_vendor_id,
                dxgi.primary_device_id,
                &dxgi.name,
            ) else {
                return Self {
                    _lib: Some(lib),
                    device: null_mut(),
                    available: false,
                    name: String::new(),
                    power_limit_w: 0.0,
                };
            };

            let dev = handles[chosen_pos];
            let name = candidates[chosen_pos].name.clone();

            let mut limit_mw = 0u32;
            let limit_w = lib
                .get::<NvmlGetPowerFn>(b"nvmlDeviceGetEnforcedPowerLimit\0")
                .or_else(|_| lib.get::<NvmlGetPowerFn>(b"nvmlDeviceGetPowerManagementLimit\0"))
                .ok()
                .and_then(|f| {
                    if f(dev, &mut limit_mw) == 0 {
                        Some(limit_mw as f64 / 1000.0)
                    } else {
                        None
                    }
                })
                .unwrap_or(170.0);

            Self {
                _lib: Some(lib),
                device: dev,
                available: true,
                name,
                power_limit_w: (limit_w * 10.0).round() / 10.0,
            }
        }
    }

    fn read(&self) -> Option<NvmlSample> {
        if !self.available || self.device.is_null() {
            return None;
        }
        let lib = self._lib.as_ref()?;
        unsafe {
            let mut power_mw = 0u32;
            let power_rc = lib
                .get::<NvmlGetPowerFn>(b"nvmlDeviceGetPowerUsage\0")
                .map(|f| f(self.device, &mut power_mw))
                .unwrap_or(-1);

            let mut util = NvmlUtilization { gpu: 0, memory: 0 };
            let util_rc = lib
                .get::<NvmlGetUtilFn>(b"nvmlDeviceGetUtilizationRates\0")
                .map(|f| f(self.device, &mut util))
                .unwrap_or(-1);

            let mut temp = 0u32;
            let temp_rc = lib
                .get::<NvmlGetTempFn>(b"nvmlDeviceGetTemperature\0")
                .map(|f| f(self.device, 0, &mut temp))
                .unwrap_or(-1);

            let mut mem = NvmlMemory { total: 0, free: 0, used: 0 };
            let mem_rc = lib
                .get::<NvmlGetMemFn>(b"nvmlDeviceGetMemoryInfo\0")
                .map(|f| f(self.device, &mut mem))
                .unwrap_or(-1);

            let mut clk = 0u32;
            let clk_rc = lib
                .get::<NvmlGetClockFn>(b"nvmlDeviceGetClockInfo\0")
                .map(|f| f(self.device, 0, &mut clk))
                .unwrap_or(-1);

            assemble_nvml_sample(
                power_rc,
                power_mw,
                self.power_limit_w,
                util_rc,
                util.gpu,
                temp_rc,
                temp,
                mem_rc,
                mem.used,
                mem.total,
                clk_rc,
                clk,
            )
        }
    }
}

impl Drop for NvmlReader {
    fn drop(&mut self) {
        if self.available {
            if let Some(ref lib) = self._lib {
                unsafe {
                    if let Ok(f) = lib.get::<NvmlShutdownFn>(b"nvmlShutdown\0") {
                        let _ = f();
                    }
                }
            }
        }
    }
}

// ============================================================================
// Universal DXGI Adapter Detection (NVIDIA + AMD Radeon + Intel Arc / iGPU)
// ============================================================================

#[derive(Debug, Clone, PartialEq)]
struct DxgiGpuInfo {
    name: String,
    vram_gb: f64,
    estimated_tdp_w: f64,
    primary_vendor_id: u32,
    primary_device_id: u32,
    primary_nvidia_luid: Option<String>,
    hardware_luids: HashSet<String>,
    nvidia_luids: HashSet<String>,
    software_luids: HashSet<String>,
}

const DXGI_ADAPTER_FLAG_SOFTWARE: u32 = 2;

fn format_adapter_luid(high: i32, low: u32) -> String {
    format!("luid_0x{:08x}_0x{:08x}", high as u32, low)
}

fn compute_monitored_gpu_luids(nvml_available: bool, dxgi: &DxgiGpuInfo) -> HashSet<String> {
    if nvml_available {
        if let Some(ref primary_nv) = dxgi.primary_nvidia_luid {
            let mut set = HashSet::with_capacity(1);
            set.insert(primary_nv.clone());
            return set;
        }
        if !dxgi.nvidia_luids.is_empty() {
            return dxgi.nvidia_luids.clone();
        }
    }
    dxgi.hardware_luids.clone()
}

fn detect_primary_dxgi_gpu() -> DxgiGpuInfo {
    let mut hardware_luids = HashSet::new();
    let mut nvidia_luids = HashSet::new();
    let mut software_luids = HashSet::new();

    unsafe {
        if let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() {
            let mut best: Option<(String, f64, f64, u32, u32)> = None;
            let mut best_nvidia: Option<(String, f64)> = None;
            let mut idx = 0u32;
            while let Ok(adapter) = factory.EnumAdapters1(idx) {
                idx += 1;
                if let Ok(desc) = adapter.GetDesc1() {
                    let luid_tag =
                        format_adapter_luid(desc.AdapterLuid.HighPart, desc.AdapterLuid.LowPart);
                    let is_software =
                        desc.VendorId == 0x1414 || (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE) != 0;
                    if is_software {
                        software_luids.insert(luid_tag);
                        continue;
                    }
                    hardware_luids.insert(luid_tag.clone());
                    let vram_gb = desc.DedicatedVideoMemory as f64 / (1024.0 * 1024.0 * 1024.0);
                    if desc.VendorId == 0x10DE {
                        nvidia_luids.insert(luid_tag.clone());
                        let replace_nv = match &best_nvidia {
                            None => true,
                            Some((_, nv_vram)) => vram_gb > *nv_vram,
                        };
                        if replace_nv {
                            best_nvidia = Some((luid_tag, vram_gb));
                        }
                    }

                    let name = from_wide_slice(&desc.Description).trim().to_string();
                    let tdp = estimate_gpu_tdp(&name, vram_gb, desc.VendorId);
                    // Prefer discrete GPU (highest dedicated VRAM)
                    let replace = match &best {
                        None => true,
                        Some((_, b_vram, _, _, _)) => vram_gb > *b_vram,
                    };
                    if replace {
                        best = Some((name, vram_gb, tdp, desc.VendorId, desc.DeviceId));
                    }
                }
            }
            if let Some((name, vram_gb, estimated_tdp_w, primary_vendor_id, primary_device_id)) = best {
                return DxgiGpuInfo {
                    name,
                    vram_gb,
                    estimated_tdp_w,
                    primary_vendor_id,
                    primary_device_id,
                    primary_nvidia_luid: best_nvidia.map(|(luid, _)| luid),
                    hardware_luids,
                    nvidia_luids,
                    software_luids,
                };
            }
        }
    }
    DxgiGpuInfo {
        name: "GPU".into(),
        vram_gb: 0.0,
        estimated_tdp_w: 65.0,
        primary_vendor_id: 0,
        primary_device_id: 0,
        primary_nvidia_luid: None,
        hardware_luids,
        nvidia_luids,
        software_luids,
    }
}

fn estimate_gpu_tdp(name: &str, vram_gb: f64, vendor_id: u32) -> f64 {
    let low = name.to_lowercase();
    if low.contains("4090") || low.contains("5090") {
        return 450.0;
    }
    if low.contains("4080") || low.contains("5080") || low.contains("7900 xtx") {
        return 340.0;
    }
    if low.contains("4070 ti") || low.contains("5070 ti") || low.contains("7900 xt") || low.contains("9070 xt") {
        return 285.0;
    }
    if low.contains("4070") || low.contains("5070") || low.contains("7800") || low.contains("9070") {
        return 220.0;
    }
    if low.contains("5060") || low.contains("4060") || low.contains("3060") || low.contains("7600") || low.contains("6600") || low.contains("b580") {
        return 150.0;
    }
    if low.contains("uhd") || low.contains("iris") || low.contains("radeon(tm) graphics") || vram_gb < 1.5 {
        return 20.0; // Integrated GPU
    }
    if vendor_id == 0x1002 || vendor_id == 0x10DE || vendor_id == 0x8086 {
        return if vram_gb >= 12.0 { 220.0 } else if vram_gb >= 6.0 { 150.0 } else { 75.0 };
    }
    65.0
}

// ============================================================================
// Windows PDH Telemetry (RAPL Intel+AMD EMI, CPU%, Disk%, GPU Engine per-PID + Video Encode/Decode!)
// ============================================================================

#[derive(Default)]
struct PdhSample {
    rapl_pkg_w: f64,
    rapl_dram_w: f64,
    cpu_util_pct: f64,
    cpu_time_pct: f64,
    disk_pct: f64,
    acpi_temp_c: f64,
    gpu_total_pct: Option<f64>,
    gpu_video_encode_pct: f64,
    gpu_video_decode_pct: f64,
    gpu_by_pid: HashMap<u32, f64>,
    gpu_3d_by_pid: HashMap<u32, f64>,
    gpu_video_decode_by_pid: HashMap<u32, f64>,
    gpu_compute_by_pid: HashMap<u32, f64>,
    gpu_encode_by_pid: HashMap<u32, f64>,
    compute_window_start: Option<u64>,
}

#[derive(Clone, Copy)]
struct PdhComputeBoundary {
    utc_filetime: u64,
    monotonic: Instant,
    wake_epoch: u64,
}

const PDH_COMPUTE_CLOCK_TOLERANCE_100NS: u64 = 2_500_000; // 250 ms

impl PdhComputeBoundary {
    fn capture() -> Option<Self> {
        let wake_epoch = crate::system_power_request::last_wake_time()?;
        let monotonic = Instant::now();
        let utc_filetime = ft_to_u64(unsafe { GetSystemTimePreciseAsFileTime() });
        Some(Self {
            utc_filetime,
            monotonic,
            wake_epoch,
        })
    }

    fn window_start(self, previous: Self) -> Option<u64> {
        // Read UTC before invoking PDH. The provider's counter timestamp can use
        // local time. Compare UTC FILETIME with FILETIME here, and use monotonic
        // elapsed time only to reject stale windows and wall-clock jumps.
        let wall_delta = self.utc_filetime.checked_sub(previous.utc_filetime)?;
        let elapsed = self.monotonic.checked_duration_since(previous.monotonic)?;
        let elapsed_limit = std::time::Duration::from_millis(
            crate::system_keep_awake::MAX_SAMPLE_GAP_MS as u64,
        );
        (self.wake_epoch == previous.wake_epoch
            && previous.utc_filetime != 0
            && wall_delta > 0
            && !elapsed.is_zero()
            && elapsed <= elapsed_limit
            && u128::from(wall_delta).abs_diff(elapsed.as_nanos() / 100)
                <= u128::from(PDH_COMPUTE_CLOCK_TOLERANCE_100NS))
            .then_some(previous.utc_filetime)
    }
}

fn compute_process_sample(
    process: &SysProcEntry,
    previous_creation: Option<u64>,
    cpu_pct: f64,
    pdh: &PdhSample,
) -> Option<ComputeProcessSample> {
    let creation = process.creation_filetime?;
    // CPU deltas are PID-indexed too. Both observations must describe the same lifetime.
    if creation == 0 || previous_creation != Some(creation) {
        return None;
    }
    // Leave the allowed clock drift as a margin before the start of the PDH interval.
    let gpu_fresh = pdh
        .compute_window_start
        .and_then(|start| start.checked_sub(PDH_COMPUTE_CLOCK_TOLERANCE_100NS))
        .is_some_and(|safe_start| creation < safe_start);
    let attributed_gpu = |by_pid: &HashMap<u32, f64>| {
        if gpu_fresh {
            by_pid.get(&process.pid).copied().unwrap_or_default()
        } else {
            0.0
        }
    };
    let sample = ComputeProcessSample {
        pid: process.pid,
        exe_name: process.image_name.to_ascii_lowercase(),
        creation_filetime: Some(format!("{creation:016x}")),
        cpu_pct,
        gpu_compute_pct: attributed_gpu(&pdh.gpu_compute_by_pid),
        gpu_encode_pct: attributed_gpu(&pdh.gpu_encode_by_pid),
    };
    crate::system_keep_awake::is_active(&sample).then_some(sample)
}

#[derive(Debug, Clone, Default, PartialEq)]
struct PdhGpuAggregation {
    gpu_total_pct: Option<f64>,
    gpu_video_encode_pct: f64,
    gpu_video_decode_pct: f64,
    gpu_by_pid: HashMap<u32, f64>,
    gpu_3d_by_pid: HashMap<u32, f64>,
    gpu_video_decode_by_pid: HashMap<u32, f64>,
    gpu_compute_by_pid: HashMap<u32, f64>,
    gpu_encode_by_pid: HashMap<u32, f64>,
}

#[derive(Debug, Clone, PartialEq)]
struct ResolvedGpuMetrics {
    watts: f64,
    sensor_real: bool,
    util_pct: Option<f64>,
    util_source: GpuUtilSource,
    temp_c: f64,
    temp_source: GpuTempSource,
    name: String,
    details: String,
    max_watts: f64,
}

#[derive(Debug, Clone)]
struct GpuAdapterBinding {
    dxgi: DxgiGpuInfo,
    nvml_available: bool,
    monitored_luids: HashSet<String>,
    pdh_valid_collects: u64,
}

impl GpuAdapterBinding {
    fn new(dxgi: DxgiGpuInfo, nvml_available: bool, initial_valid_collects: u64) -> Self {
        let monitored_luids = compute_monitored_gpu_luids(nvml_available, &dxgi);
        Self {
            dxgi,
            nvml_available,
            monitored_luids,
            pdh_valid_collects: initial_valid_collects,
        }
    }

    fn refresh_dxgi(&mut self, new_dxgi: DxgiGpuInfo, nvml_available: bool) -> bool {
        let changed = new_dxgi.primary_nvidia_luid != self.dxgi.primary_nvidia_luid
            || new_dxgi.primary_vendor_id != self.dxgi.primary_vendor_id
            || new_dxgi.primary_device_id != self.dxgi.primary_device_id
            || new_dxgi.hardware_luids != self.dxgi.hardware_luids
            || nvml_available != self.nvml_available;
        self.dxgi = new_dxgi;
        self.nvml_available = nvml_available;
        if changed {
            self.monitored_luids = compute_monitored_gpu_luids(self.nvml_available, &self.dxgi);
            self.pdh_valid_collects = 0;
        }
        changed
    }

    fn reset_pdh_warmup(&mut self) {
        self.pdh_valid_collects = 0;
    }

    fn record_pdh_collect(&mut self, ok: bool) -> bool {
        if ok {
            self.pdh_valid_collects = self.pdh_valid_collects.saturating_add(1);
        }
        self.pdh_valid_collects >= 2
    }
}

fn refresh_gpu_binding_and_sample_pdh<P, T, FDetect, FReinitNvml, FResetWarmup, FSample>(
    hw_refresh_due: bool,
    gpu_binding: &mut GpuAdapterBinding,
    nvml_available: &mut bool,
    pdh: &mut P,
    detect_dxgi: FDetect,
    reinit_nvml: FReinitNvml,
    reset_pdh_warmup: FResetWarmup,
    sample_pdh: FSample,
) -> (bool, T)
where
    FDetect: FnOnce(&mut P) -> DxgiGpuInfo,
    FReinitNvml: FnOnce(&mut P, &DxgiGpuInfo) -> bool,
    FResetWarmup: FnOnce(&mut P),
    FSample: FnOnce(&mut P, &HashSet<String>, &HashSet<String>) -> T,
{
    let mut refreshed_hw = false;
    if hw_refresh_due {
        refreshed_hw = true;
        let new_dxgi = detect_dxgi(pdh);
        let adapter_identity_changed = new_dxgi.primary_nvidia_luid
            != gpu_binding.dxgi.primary_nvidia_luid
            || new_dxgi.primary_vendor_id != gpu_binding.dxgi.primary_vendor_id
            || new_dxgi.primary_device_id != gpu_binding.dxgi.primary_device_id
            || new_dxgi.hardware_luids != gpu_binding.dxgi.hardware_luids;
        if adapter_identity_changed || (!*nvml_available && !new_dxgi.nvidia_luids.is_empty()) {
            *nvml_available = reinit_nvml(pdh, &new_dxgi);
        }
        if gpu_binding.refresh_dxgi(new_dxgi, *nvml_available) {
            reset_pdh_warmup(pdh);
        }
    }

    let sample = sample_pdh(pdh, &gpu_binding.monitored_luids, &gpu_binding.dxgi.software_luids);
    (refreshed_hw, sample)
}

fn resolve_gpu_metrics(
    nvml: Option<NvmlSample>,
    pdh_gpu_pct: Option<f64>,
    pdh_enc_pct: f64,
    nvml_name: &str,
    nvml_power_limit_w: f64,
    dxgi: &DxgiGpuInfo,
) -> ResolvedGpuMetrics {
    let (util_pct, util_source) = if let Some(u) = nvml.and_then(|s| s.util_pct) {
        (Some(u.clamp(0.0, 100.0)), GpuUtilSource::Nvml)
    } else if let Some(u) = pdh_gpu_pct {
        (Some(u.clamp(0.0, 100.0)), GpuUtilSource::PdhMatched)
    } else {
        (None, GpuUtilSource::Unavailable)
    };

    let (temp_c, temp_source) = if let Some(t) = nvml.and_then(|s| s.temp_c) {
        (t, GpuTempSource::Nvml)
    } else {
        (0.0, GpuTempSource::None)
    };

    let (watts, sensor_real) = if let Some(w) = nvml.and_then(|s| s.watts) {
        (w, true)
    } else {
        let est_u = util_pct.unwrap_or(0.0).max(pdh_enc_pct * 0.6).min(100.0);
        let tdp = if nvml.is_some() && nvml_power_limit_w > 0.0 {
            nvml_power_limit_w
        } else {
            dxgi.estimated_tdp_w
        };
        let idle_w = if tdp <= 25.0 {
            2.5
        } else {
            (tdp * 0.08).clamp(6.0, 22.0)
        };
        let est_w = idle_w + (tdp - idle_w) * (est_u / 100.0).powf(0.9);
        (est_w, false)
    };

    let (name, max_watts) = if nvml.is_some() && !nvml_name.is_empty() {
        (nvml_name.to_string(), nvml_power_limit_w.max(120.0))
    } else {
        (dxgi.name.clone(), dxgi.estimated_tdp_w)
    };

    let mut detail_parts: Vec<String> = Vec::with_capacity(5);
    if sensor_real {
        detail_parts.push("NVML".to_string());
    } else if nvml.is_some() {
        detail_parts.push("NVML (ước tính công suất)".to_string());
    } else {
        detail_parts.push("DXGI/PDH".to_string());
    }

    match util_source {
        GpuUtilSource::Nvml => {
            detail_parts.push(format!("{:.0}%", util_pct.unwrap_or(0.0)));
        }
        GpuUtilSource::PdhMatched => {
            detail_parts.push(format!("{:.0}% (PDH)", util_pct.unwrap_or(0.0)));
        }
        GpuUtilSource::Drm => {
            detail_parts.push(format!("{:.0}% (DRM)", util_pct.unwrap_or(0.0)));
        }
        GpuUtilSource::Unavailable => {
            detail_parts.push("tải chưa sẵn sàng".to_string());
        }
    }

    if temp_source == GpuTempSource::Nvml {
        detail_parts.push(format!("{:.0}°C", temp_c));
    }

    if let Some((v_used, v_tot)) = nvml.and_then(|s| s.vram_used_mb.zip(s.vram_total_mb)) {
        detail_parts.push(format!("{:.1}/{:.1} GB VRAM", v_used / 1024.0, v_tot / 1024.0));
    } else if dxgi.vram_gb > 0.0 {
        detail_parts.push(format!("{:.1} GB VRAM", dxgi.vram_gb));
    }

    if let Some(clk) = nvml.and_then(|s| s.clock_mhz) {
        detail_parts.push(format!("{:.0} MHz", clk));
    }

    ResolvedGpuMetrics {
        watts,
        sensor_real,
        util_pct,
        util_source,
        temp_c,
        temp_source,
        name,
        details: detail_parts.join(" · "),
        max_watts,
    }
}

struct PdhMonitor {
    query: isize,
    rapl_all: isize,
    cpu_util: isize,
    cpu_time: isize,
    disk_time: isize,
    gpu_engine: isize,
    thermal_hp: isize,
    thermal_std: isize,
    valid_collects: u64,
    previous_compute_boundary: Option<PdhComputeBoundary>,
}

impl PdhMonitor {
    fn new() -> Self {
        let mut query = 0isize;
        let mut rapl_all = 0isize;
        let mut cpu_util = 0isize;
        let mut cpu_time = 0isize;
        let mut disk_time = 0isize;
        let mut gpu_engine = 0isize;
        let mut thermal_hp = 0isize;
        let mut thermal_std = 0isize;
        let mut valid_collects = 0u64;

        unsafe {
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) == 0 {
                // Wildcard \Energy Meter(*)\Power covers Intel RAPL & AMD Ryzen EMI seamlessly!
                let p_emi = to_wide(r"\Energy Meter(*)\Power");
                let _ = PdhAddEnglishCounterW(query, PCWSTR(p_emi.as_ptr()), 0, &mut rapl_all);

                let p_cpu1 = to_wide(r"\Processor Information(_Total)\% Processor Utility");
                let p_cpu2 = to_wide(r"\Processor(_Total)\% Processor Time");
                let _ = PdhAddEnglishCounterW(query, PCWSTR(p_cpu2.as_ptr()), 0, &mut cpu_time);
                if PdhAddEnglishCounterW(query, PCWSTR(p_cpu1.as_ptr()), 0, &mut cpu_util) != 0 {
                    cpu_util = cpu_time;
                }

                let p_disk = to_wide(r"\PhysicalDisk(_Total)\% Disk Time");
                let _ = PdhAddEnglishCounterW(query, PCWSTR(p_disk.as_ptr()), 0, &mut disk_time);

                let p_gpu = to_wide(r"\GPU Engine(*)\Utilization Percentage");
                let _ = PdhAddEnglishCounterW(query, PCWSTR(p_gpu.as_ptr()), 0, &mut gpu_engine);

                let p_thp = to_wide(r"\Thermal Zone Information(*)\High Precision Temperature");
                let _ = PdhAddEnglishCounterW(query, PCWSTR(p_thp.as_ptr()), 0, &mut thermal_hp);

                let p_tstd = to_wide(r"\Thermal Zone Information(*)\Temperature");
                let _ = PdhAddEnglishCounterW(query, PCWSTR(p_tstd.as_ptr()), 0, &mut thermal_std);

                if PdhCollectQueryData(query) == 0 {
                    valid_collects = 1;
                }
            }
        }

        Self {
            query,
            rapl_all,
            cpu_util,
            cpu_time,
            disk_time,
            gpu_engine,
            thermal_hp,
            thermal_std,
            valid_collects,
            previous_compute_boundary: None,
        }
    }

    fn reset_warmup(&mut self) {
        self.valid_collects = 0;
        self.previous_compute_boundary = None;
    }

    fn read_single(counter: isize) -> Option<f64> {
        if counter == 0 {
            return None;
        }
        unsafe {
            let mut val: PDH_FMT_COUNTERVALUE = zeroed();
            if PdhGetFormattedCounterValue(counter, PDH_FMT_DOUBLE, None, &mut val) == 0
                && val.CStatus == 0
            {
                return Some(val.Anonymous.doubleValue);
            }
        }
        None
    }

    fn read_array(counter: isize, include_zero: bool) -> Vec<(String, f64)> {
        let mut out = Vec::new();
        if counter == 0 {
            return out;
        }
        unsafe {
            let mut buf_size = 0u32;
            let mut item_count = 0u32;
            let status = PdhGetFormattedCounterArrayW(
                counter,
                PDH_FMT_DOUBLE,
                &mut buf_size,
                &mut item_count,
                None,
            );
            if status != PDH_MORE_DATA || buf_size == 0 || item_count == 0 {
                return out;
            }
            let mut raw_buf = vec![0u8; buf_size as usize];
            let ptr = raw_buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
            if PdhGetFormattedCounterArrayW(
                counter,
                PDH_FMT_DOUBLE,
                &mut buf_size,
                &mut item_count,
                Some(ptr),
            ) != 0
            {
                return out;
            }
            let slice = std::slice::from_raw_parts(ptr, item_count as usize);
            for item in slice {
                if item.FmtValue.CStatus != 0 {
                    continue;
                }
                let v = item.FmtValue.Anonymous.doubleValue;
                if !v.is_finite() || (include_zero && v < 0.0) || (!include_zero && v <= 0.01) {
                    continue;
                }
                if !item.szName.is_null() {
                    if let Ok(name) = item.szName.to_string() {
                        out.push((name, v));
                    }
                }
            }
        }
        out
    }

    fn sample(
        &mut self,
        monitored_gpu_luids: &HashSet<String>,
        software_gpu_luids: &HashSet<String>,
        sample_compute: bool,
    ) -> PdhSample {
        let mut s = PdhSample::default();
        let previous_boundary = self.previous_compute_boundary.take();
        if self.query == 0 {
            return s;
        }
        let boundary = sample_compute.then(PdhComputeBoundary::capture).flatten();
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return s;
            }
        }
        self.previous_compute_boundary = boundary;
        s.compute_window_start = boundary
            .zip(previous_boundary)
            .and_then(|(current, previous)| current.window_start(previous));
        self.valid_collects = self.valid_collects.saturating_add(1);
        let query_warmed_up = self.valid_collects >= 2;

        // Parse EMI / RAPL counters (Intel RAPL_Package0_PKG / AMD CPU Package / DRAM)
        let mut pkg_w = 0.0_f64;
        let mut dram_w = 0.0_f64;
        for (name, mw) in Self::read_array(self.rapl_all, false) {
            let low = name.to_lowercase();
            let w = if mw > 100.0 { mw / 1000.0 } else { 0.0 }; // milliwatts -> watts
            if low.contains("_pkg") || low.contains("package") && !low.contains("dram") && !low.contains("pp0") && !low.contains("pp1") {
                pkg_w += w;
            } else if low.contains("dram") {
                dram_w += w;
            }
        }
        s.rapl_pkg_w = pkg_w;
        s.rapl_dram_w = dram_w;

        if let Some(v) = Self::read_single(self.cpu_util) {
            s.cpu_util_pct = v.clamp(0.0, 100.0);
        }
        s.cpu_time_pct = Self::read_single(self.cpu_time)
            .map(|v| v.clamp(0.0, 100.0))
            .unwrap_or(s.cpu_util_pct);
        if let Some(v) = Self::read_single(self.disk_time) {
            s.disk_pct = v.clamp(0.0, 100.0);
        }

        let mut max_acpi_c = 0.0_f64;
        for (_name, dk) in Self::read_array(self.thermal_hp, false) {
            let c = (dk / 10.0) - 273.15;
            if (15.0..=125.0).contains(&c) && c > max_acpi_c {
                max_acpi_c = c;
            }
        }
        if max_acpi_c <= 0.0 {
            for (_name, k) in Self::read_array(self.thermal_std, false) {
                let c = k - 273.15;
                if (15.0..=125.0).contains(&c) && c > max_acpi_c {
                    max_acpi_c = c;
                }
            }
        }
        s.acpi_temp_c = max_acpi_c;

        let gpu_items = Self::read_array(self.gpu_engine, true);
        let agg = aggregate_pdh_gpu_engines(
            &gpu_items,
            monitored_gpu_luids,
            software_gpu_luids,
            query_warmed_up,
        );
        s.gpu_total_pct = agg.gpu_total_pct;
        s.gpu_video_encode_pct = agg.gpu_video_encode_pct;
        s.gpu_video_decode_pct = agg.gpu_video_decode_pct;
        s.gpu_by_pid = agg.gpu_by_pid;
        s.gpu_3d_by_pid = agg.gpu_3d_by_pid;
        s.gpu_video_decode_by_pid = agg.gpu_video_decode_by_pid;
        s.gpu_compute_by_pid = agg.gpu_compute_by_pid;
        s.gpu_encode_by_pid = agg.gpu_encode_by_pid;

        s
    }
}

fn extract_token_after<'a>(low: &'a str, marker: &str) -> Option<&'a str> {
    let idx = low.find(marker)?;
    let rest = &low[idx + marker.len()..];
    let end = rest.find('_').unwrap_or(rest.len());
    Some(&rest[..end])
}

fn parse_gpu_engine_instance_key(low: &str) -> Option<(String, String, String, String)> {
    let luid = parse_luid_from_gpu_counter(low)?.to_string();
    let phys = extract_token_after(low, "phys_").unwrap_or("0").to_string();
    let eng = extract_token_after(low, "eng_").unwrap_or("0").to_string();
    let engtype = low
        .find("engtype_")
        .map(|i| low[i + 8..].to_string())
        .unwrap_or_default();
    Some((luid, phys, eng, engtype))
}

fn aggregate_pdh_gpu_engines(
    items: &[(String, f64)],
    monitored_luids: &HashSet<String>,
    software_luids: &HashSet<String>,
    query_warmed_up: bool,
) -> PdhGpuAggregation {
    let mut out = PdhGpuAggregation::default();
    if !query_warmed_up {
        return out;
    }

    let mut matched_3d_or_compute_seen = false;
    let mut engine_3d_compute: HashMap<(String, String, String, String), f64> = HashMap::new();
    let mut engine_encode: HashMap<(String, String, String, String), f64> = HashMap::new();
    let mut engine_decode: HashMap<(String, String, String, String), f64> = HashMap::new();

    for (name, raw_pct) in items {
        if !raw_pct.is_finite() || *raw_pct < 0.0 {
            continue;
        }
        let low = name.to_lowercase();
        // Game activity can come from a different hardware adapter than the one
        // used for power attribution. Keep valid zero readings distinct from missing ones.
        if low.contains("_engtype_3d") {
            let hardware_luid = parse_luid_from_gpu_counter(&low)
                .filter(|luid| !software_luids.contains(*luid));
            if let (Some(_), Some(pid)) = (hardware_luid, parse_pid_from_gpu_counter(&low)) {
                let busiest = out.gpu_3d_by_pid.entry(pid).or_insert(0.0);
                *busiest = busiest.max(raw_pct.min(100.0));
            }
        }
        // Reject Microsoft Basic Render Driver (WARP software rasterizer) and unmonitored GPUs
        // so CPU-based WebView2/WARP compositing or another adapter is never billed to the monitored GPU.
        if !is_monitored_gpu_counter(&low, monitored_luids, software_luids) {
            continue;
        }
        let Some((luid, phys, eng, engtype)) = parse_gpu_engine_instance_key(&low) else {
            continue;
        };
        let pct = raw_pct.clamp(0.0, 100.0);
        let key = (luid, phys, eng, engtype.clone());

        if engtype.starts_with("videoencode") || engtype.starts_with("videoprocessing") {
            let entry = engine_encode.entry(key).or_insert(0.0);
            *entry = (*entry + pct).min(100.0);
        } else if engtype.starts_with("videodecode") {
            let entry = engine_decode.entry(key).or_insert(0.0);
            *entry = (*entry + pct).min(100.0);
            if pct > 0.01 {
                if let Some(pid) = parse_pid_from_gpu_counter(&low) {
                    let dec_entry = out.gpu_video_decode_by_pid.entry(pid).or_insert(0.0);
                    *dec_entry = (*dec_entry + pct).min(100.0);
                }
            }
        } else if engtype.starts_with("3d") || engtype.starts_with("compute") {
            matched_3d_or_compute_seen = true;
            let entry = engine_3d_compute.entry(key).or_insert(0.0);
            *entry = (*entry + pct).min(100.0);
        }

        if pct > 0.01 {
            if let Some(pid) = parse_pid_from_gpu_counter(&low) {
                let entry = out.gpu_by_pid.entry(pid).or_insert(0.0);
                *entry = (*entry + pct).min(100.0);
                let compute_engine = if engtype == "cuda" || engtype.starts_with("compute") {
                    Some(&mut out.gpu_compute_by_pid)
                } else if engtype.starts_with("videoencode") {
                    Some(&mut out.gpu_encode_by_pid)
                } else {
                    None
                };
                if let Some(by_pid) = compute_engine {
                    let busiest = by_pid.entry(pid).or_insert(0.0);
                    *busiest = busiest.max(pct);
                }
            }
        }
    }

    out.gpu_total_pct = if matched_3d_or_compute_seen {
        Some(
            engine_3d_compute
                .values()
                .copied()
                .fold(0.0_f64, f64::max)
                .clamp(0.0, 100.0),
        )
    } else {
        None
    };
    out.gpu_video_encode_pct = engine_encode
        .values()
        .copied()
        .fold(0.0_f64, f64::max)
        .clamp(0.0, 100.0);
    out.gpu_video_decode_pct = engine_decode
        .values()
        .copied()
        .fold(0.0_f64, f64::max)
        .clamp(0.0, 100.0);

    out
}

impl Drop for PdhMonitor {
    fn drop(&mut self) {
        if self.query != 0 {
            unsafe {
                let _ = PdhCloseQuery(self.query);
            }
        }
    }
}

fn parse_pid_from_gpu_counter(low: &str) -> Option<u32> {
    let idx = low.find("pid_")?;
    let rest = &low[idx + 4..];
    let end = rest.find('_').unwrap_or(rest.len());
    rest[..end].parse::<u32>().ok()
}

fn parse_luid_from_gpu_counter(low: &str) -> Option<&str> {
    let idx = low.find("luid_")?;
    let rest = &low[idx + 5..];
    let first_sep = rest.find('_')?;
    let after_first = &rest[first_sep + 1..];
    let second_sep = after_first.find('_').unwrap_or(after_first.len());
    Some(&low[idx..idx + 5 + first_sep + 1 + second_sep])
}

fn is_monitored_gpu_counter(
    low: &str,
    monitored_luids: &HashSet<String>,
    software_luids: &HashSet<String>,
) -> bool {
    if let Some(luid) = parse_luid_from_gpu_counter(low) {
        if software_luids.contains(luid) {
            return false;
        }
        if !monitored_luids.is_empty() && !monitored_luids.contains(luid) {
            return false;
        }
    }
    true
}

const CPU_IDLE_EQUIV_PCT: f64 = 10.0;
const GPU_IDLE_EQUIV_PCT: f64 = 12.0;
const CPU_MAX_IDLE_WATTS: f64 = 8.0;
const GPU_MAX_IDLE_WATTS: f64 = 14.0;

#[derive(Debug, Clone)]
#[allow(dead_code)]
struct PowerAttributionContext {
    cpu_w: f64,
    gpu_w: f64,
    ram_w: f64,
    ram_total_mb: f64,
    total_cpu_time_pct: f64,
    total_gpu_pct: f64,
    is_fullscreen: bool,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
struct ProcAttributionInput {
    app_key: String,
    category: String,
    cpu_pct: f64,
    gpu_pct: f64,
    ram_mb: f64,
    is_fg: bool,
}

#[derive(Debug, Clone, Copy)]
struct AttributedAppWatts {
    total_w: f64,
    cpu_w: f64,
    gpu_w: f64,
}

fn is_anticheat_fallback_eligible(p: &ProcAttributionInput, is_fullscreen: bool) -> bool {
    if matches!(
        p.app_key.as_str(),
        "wattpulse" | "windows-system" | "explorer" | "webview2-runtime" | "wallpaper-engine"
    ) {
        return false;
    }
    if p.category == "game" {
        return true;
    }
    is_fullscreen && !matches!(p.category.as_str(), "browser" | "dev" | "media" | "system")
}

fn apply_anticheat_fallback(
    procs: &mut [ProcAttributionInput],
    ctx: &PowerAttributionContext,
) {
    let sum_proc_cpu: f64 = procs.iter().map(|p| p.cpu_pct.max(0.0)).sum();
    let sum_proc_gpu: f64 = procs.iter().map(|p| p.gpu_pct.max(0.0)).sum();
    if let Some(fg_entry) = procs.iter_mut().find(|p| p.is_fg) {
        if !is_anticheat_fallback_eligible(fg_entry, ctx.is_fullscreen) {
            return;
        }
        if fg_entry.cpu_pct < 2.0 && ctx.total_cpu_time_pct > sum_proc_cpu + 12.0 {
            fg_entry.cpu_pct += (ctx.total_cpu_time_pct - sum_proc_cpu) * 0.75;
        }
        if fg_entry.gpu_pct < 5.0 && ctx.total_gpu_pct > sum_proc_gpu + 18.0 {
            fg_entry.gpu_pct += (ctx.total_gpu_pct - sum_proc_gpu) * 0.85;
        }
    }
}

fn compute_attributed_watts(
    procs: &[ProcAttributionInput],
    ctx: &PowerAttributionContext,
) -> Vec<AttributedAppWatts> {
    let sum_cpu: f64 = procs.iter().map(|p| p.cpu_pct.max(0.0)).sum();
    let sum_gpu: f64 = procs.iter().map(|p| p.gpu_pct.max(0.0)).sum();

    // Physically separate static silicon idle baseline (capped at real idle board/package floor)
    // from dynamic active compute power so:
    //  1) Idle desktop apps never absorb static 14W GPU / 8W CPU idle floor.
    //  2) High-load games/compiles do not lose 20-25W to an unbounded % penalty.
    //  3) Strict conservation holds: sum(app.cpu_w) <= cpu_w, sum(app.gpu_w) <= gpu_w,
    //     and sum(app.total_w) <= cpu_w + gpu_w (RAM stays strictly inside category_watts.system).
    let active_cpu_pct = sum_cpu.max(ctx.total_cpu_time_pct.max(0.0));
    let active_gpu_pct = sum_gpu.max(ctx.total_gpu_pct.max(0.0));
    let cpu_w = ctx.cpu_w.max(0.0);
    let gpu_w = ctx.gpu_w.max(0.0);

    let cpu_idle_w = if active_cpu_pct > 0.01 {
        (cpu_w * (CPU_IDLE_EQUIV_PCT / (active_cpu_pct + CPU_IDLE_EQUIV_PCT))).min(CPU_MAX_IDLE_WATTS)
    } else {
        cpu_w
    };
    let gpu_idle_w = if active_gpu_pct > 0.05 {
        (gpu_w * (GPU_IDLE_EQUIV_PCT / (active_gpu_pct + GPU_IDLE_EQUIV_PCT))).min(GPU_MAX_IDLE_WATTS)
    } else {
        gpu_w
    };

    let cpu_dyn_w = (cpu_w - cpu_idle_w).max(0.0);
    let gpu_dyn_w = (gpu_w - gpu_idle_w).max(0.0);

    procs
        .iter()
        .map(|p| {
            let c_share = if active_cpu_pct > 0.01 && p.cpu_pct > 0.01 {
                (p.cpu_pct / active_cpu_pct).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let g_share = if active_gpu_pct > 0.05 && p.gpu_pct > 0.05 {
                (p.gpu_pct / active_gpu_pct).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let app_cpu_w = cpu_dyn_w * c_share;
            let app_gpu_w = gpu_dyn_w * g_share;
            AttributedAppWatts {
                total_w: app_cpu_w + app_gpu_w,
                cpu_w: app_cpu_w,
                gpu_w: app_gpu_w,
            }
        })
        .collect()
}

fn attribute_app_power(
    procs: &mut [ProcAttributionInput],
    ctx: &PowerAttributionContext,
) -> Vec<AttributedAppWatts> {
    apply_anticheat_fallback(procs, ctx);
    compute_attributed_watts(procs, ctx)
}

// ============================================================================
// Registry Hardware Metadata (Instant, zero WMI process overhead)
// ============================================================================

fn read_reg_string(root: HKEY, subkey: &str, value_name: &str) -> Option<String> {
    unsafe {
        let sub_w = to_wide(subkey);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(root, PCWSTR(sub_w.as_ptr()), 0, KEY_READ, &mut hkey).is_err() {
            return None;
        }
        let val_w = to_wide(value_name);
        let mut data_type = REG_VALUE_TYPE(0);
        let mut size = 0u32;
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(val_w.as_ptr()),
            None,
            Some(&mut data_type),
            None,
            Some(&mut size),
        )
        .is_ok();
        let res = if ok && size >= 2 {
            let mut buf = vec![0u16; (size as usize / 2) + 1];
            if RegQueryValueExW(
                hkey,
                PCWSTR(val_w.as_ptr()),
                None,
                Some(&mut data_type),
                Some(buf.as_mut_ptr() as *mut u8),
                Some(&mut size),
            )
            .is_ok()
            {
                let s = from_wide_slice(&buf).trim().to_string();
                if s.is_empty() { None } else { Some(s) }
            } else {
                None
            }
        } else {
            None
        };
        let _ = RegCloseKey(hkey);
        res
    }
}

fn estimate_cpu_tdp(cpu_name: &str, logical_cores: usize) -> f64 {
    let low = cpu_name.to_lowercase();
    if low.contains("i9-") || low.contains("ultra 9") || low.contains("ryzen 9") {
        125.0
    } else if low.contains("i7-") || low.contains("ultra 7") || low.contains("ryzen 7") {
        95.0
    } else if low.contains("u ") || low.ends_with('u') || low.contains("p ") {
        28.0 // Laptop ultrabook CPU
    } else if low.contains("h ") || low.contains("hx") || low.contains("hs") {
        55.0 // Laptop performance CPU
    } else if logical_cores >= 16 {
        95.0
    } else {
        65.0
    }
}

// ============================================================================
// Dynamic Monitor Detection (Any resolution, Any Hz, DDC/CI brightness)
// ============================================================================

#[derive(Debug, Clone)]
struct MonitorInfo {
    id: String,
    name: String,
    width: u32,
    height: u32,
    refresh_hz: u32,
    supported_rates: Vec<u32>,
    brightness_pct: Option<u32>,
    is_primary: bool,
}

fn detect_monitors() -> Vec<MonitorInfo> {
    let brightnesses = read_ddc_brightnesses();
    let mut monitors = Vec::new();
    unsafe {
        let mut dev_idx = 0u32;
        loop {
            let mut dd: DISPLAY_DEVICEW = zeroed();
            dd.cb = size_of::<DISPLAY_DEVICEW>() as u32;
            if !EnumDisplayDevicesW(PCWSTR::null(), dev_idx, &mut dd, 0).as_bool() {
                break;
            }
            dev_idx += 1;
            // DISPLAY_DEVICE_ACTIVE = 0x1, DISPLAY_DEVICE_PRIMARY_DEVICE = 0x4
            if (dd.StateFlags & 0x1) == 0 {
                continue;
            }
            let is_primary = (dd.StateFlags & 0x4) != 0;
            let dev_name = from_wide_slice(&dd.DeviceName);

            // Get monitor friendly description
            let mut mon_dd: DISPLAY_DEVICEW = zeroed();
            mon_dd.cb = size_of::<DISPLAY_DEVICEW>() as u32;
            let mon_name = if EnumDisplayDevicesW(
                PCWSTR(to_wide(&dev_name).as_ptr()),
                0,
                &mut mon_dd,
                0,
            )
            .as_bool()
            {
                let s = from_wide_slice(&mon_dd.DeviceString).trim().to_string();
                if s.is_empty() || s.eq_ignore_ascii_case("Generic PnP Monitor") {
                    format!("Màn hình #{}", monitors.len() + 1)
                } else {
                    s
                }
            } else {
                format!("Màn hình #{}", monitors.len() + 1)
            };

            let mut dm: DEVMODEW = zeroed();
            dm.dmSize = size_of::<DEVMODEW>() as u16;
            if !EnumDisplaySettingsW(
                PCWSTR(to_wide(&dev_name).as_ptr()),
                ENUM_CURRENT_SETTINGS,
                &mut dm,
            )
            .as_bool()
            {
                continue;
            }

            let cur_w = dm.dmPelsWidth;
            let cur_h = dm.dmPelsHeight;
            let cur_hz = dm.dmDisplayFrequency.max(60);

            // Enumerate all supported refresh rates at current resolution!
            let mut rates_set: HashSet<u32> = HashSet::new();
            rates_set.insert(cur_hz);
            let mut mode_idx = 0u32;
            loop {
                let mut m: DEVMODEW = zeroed();
                m.dmSize = size_of::<DEVMODEW>() as u16;
                if !EnumDisplaySettingsW(
                    PCWSTR(to_wide(&dev_name).as_ptr()),
                    ENUM_DISPLAY_SETTINGS_MODE(mode_idx),
                    &mut m,
                )
                .as_bool()
                {
                    break;
                }
                mode_idx += 1;
                if m.dmPelsWidth == cur_w && m.dmPelsHeight == cur_h && m.dmDisplayFrequency >= 48 {
                    rates_set.insert(m.dmDisplayFrequency);
                }
            }
            let mut supported_rates: Vec<u32> = rates_set.into_iter().collect();
            supported_rates.sort_unstable();

            let b_pct = brightnesses.get(monitors.len()).copied().flatten();
            monitors.push(MonitorInfo {
                id: format!("display-{}", monitors.len()),
                name: format!("{mon_name} ({cur_w}×{cur_h} {cur_hz}Hz)"),
                width: cur_w,
                height: cur_h,
                refresh_hz: cur_hz,
                supported_rates,
                brightness_pct: b_pct,
                is_primary,
            });
        }
    }
    monitors
}

unsafe extern "system" fn enum_mon_cb(
    hmon: HMONITOR,
    _: HDC,
    _: *mut RECT,
    data: LPARAM,
) -> BOOL {
    let vec = &mut *(data.0 as *mut Vec<Option<u32>>);
    let mut count = 0u32;
    if GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count).is_ok() && count > 0 {
        let mut phys = vec![zeroed::<PHYSICAL_MONITOR>(); count as usize];
        if GetPhysicalMonitorsFromHMONITOR(hmon, &mut phys).is_ok() {
            let mut min_b = 0u32;
            let mut cur_b = 0u32;
            let mut max_b = 0u32;
            let pct = if GetMonitorBrightness(phys[0].hPhysicalMonitor, &mut min_b, &mut cur_b, &mut max_b) != 0
                && max_b > min_b
            {
                Some(((cur_b.saturating_sub(min_b) as f64 / (max_b - min_b) as f64) * 100.0).round() as u32)
            } else {
                None
            };
            vec.push(pct);
            let _ = DestroyPhysicalMonitors(&phys);
            return BOOL(1);
        }
    }
    vec.push(None);
    BOOL(1)
}

fn read_ddc_brightnesses() -> Vec<Option<u32>> {
    let mut out: Vec<Option<u32>> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(enum_mon_cb),
            LPARAM(&mut out as *mut _ as isize),
        );
    }
    out
}

fn estimate_monitor_watts(m: &MonitorInfo) -> (f64, f64) {
    let pixels = (m.width as f64) * (m.height as f64);
    // Universal resolution/size baseline: 1080p ~24W, 1440p ~34W, 3440x1440 UW ~46W, 4K ~54W
    let base_60hz_w: f64 = if pixels >= 7_800_000.0 {
        54.0
    } else if pixels >= 4_600_000.0 {
        46.0
    } else if pixels >= 3_400_000.0 {
        35.0
    } else if pixels >= 2_000_000.0 {
        24.0
    } else {
        16.0
    };
    let hz_mult = if m.refresh_hz >= 240 {
        1.24
    } else if m.refresh_hz >= 165 {
        1.18
    } else if m.refresh_hz >= 120 {
        1.10
    } else {
        1.0
    };
    let bright_pct = m.brightness_pct.unwrap_or(75) as f64;
    let bright_mult = 0.45 + 0.55 * (bright_pct / 100.0);
    let max_w = (base_60hz_w * 1.24).round();
    let cur_w = ((base_60hz_w * hz_mult * bright_mult) * 10.0).round() / 10.0;
    (cur_w, max_w)
}

// ============================================================================
// Peripherals Enumeration (USB + Bluetooth + Battery + XInput Controllers)
// ============================================================================

fn read_dev_prop_string(hdev: windows::Win32::Devices::DeviceAndDriverInstallation::HDEVINFO, data: &SP_DEVINFO_DATA, key: &DEVPROPKEY) -> Option<String> {
    unsafe {
        let mut ptype = DEVPROPTYPE(0);
        let mut req = 0u32;
        let _ = SetupDiGetDevicePropertyW(hdev, data, key, &mut ptype, None, Some(&mut req), 0);
        if req < 2 || req > 4096 {
            return None;
        }
        let mut buf = vec![0u8; req as usize];
        if SetupDiGetDevicePropertyW(hdev, data, key, &mut ptype, Some(&mut buf), None, 0).is_ok() {
            let u16s: Vec<u16> = buf
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let s = from_wide_slice(&u16s).trim().to_string();
            if s.is_empty() { None } else { Some(s) }
        } else {
            None
        }
    }
}

fn read_dev_prop_byte(hdev: windows::Win32::Devices::DeviceAndDriverInstallation::HDEVINFO, data: &SP_DEVINFO_DATA, key: &DEVPROPKEY) -> Option<u8> {
    unsafe {
        let mut ptype = DEVPROPTYPE(0);
        let mut buf = [0u8; 4];
        if SetupDiGetDevicePropertyW(hdev, data, key, &mut ptype, Some(&mut buf), None, 0).is_ok() {
            Some(buf[0])
        } else {
            None
        }
    }
}

fn scan_peripherals(user_active: bool, xinput_active: bool) -> Vec<HardwareComponent> {
    let mut items = Vec::new();
    let mut seen = HashSet::new();

    unsafe {
        if let Ok(hdev) = SetupDiGetClassDevsW(None, PCWSTR::null(), HWND::default(), DIGCF_PRESENT | DIGCF_ALLCLASSES) {
            let mut idx = 0u32;
            loop {
                let mut dev_data: SP_DEVINFO_DATA = zeroed();
                dev_data.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;
                if SetupDiEnumDeviceInfo(hdev, idx, &mut dev_data).is_err() {
                    break;
                }
                idx += 1;

                let mut id_buf = [0u16; 260];
                if SetupDiGetDeviceInstanceIdW(hdev, &dev_data, Some(&mut id_buf), None).is_err() {
                    continue;
                }
                let inst_id = from_wide_slice(&id_buf);
                let up = inst_id.to_uppercase();
                let is_usb = up.starts_with("USB\\VID_") && !up.contains("&MI_");
                let is_bth = up.starts_with("BTHENUM\\") || up.starts_with("BTHLE\\");
                if !is_usb && !is_bth {
                    continue;
                }

                let bus_name = read_dev_prop_string(hdev, &dev_data, &DEVPKEY_Device_BusReportedDeviceDesc);
                let friendly = read_dev_prop_string(hdev, &dev_data, &DEVPKEY_Device_FriendlyName);
                let desc = read_dev_prop_string(hdev, &dev_data, &DEVPKEY_Device_DeviceDesc);
                let cls = read_dev_prop_string(hdev, &dev_data, &DEVPKEY_Device_Class).unwrap_or_default();

                let raw_name = bus_name
                    .or(friendly)
                    .or(desc)
                    .unwrap_or_default();
                let low = raw_name.to_lowercase();
                if raw_name.is_empty()
                    || low.contains("root hub")
                    || low.contains("generic usb hub")
                    || low.contains("composite device")
                    || low.contains("bluetooth enumerator")
                    || low.contains("rfcomm")
                {
                    continue;
                }

                if is_bth {
                    // Only show connected Bluetooth devices
                    if read_dev_prop_byte(hdev, &dev_data, &DEVPKEY_AEP_IS_CONNECTED) == Some(0) {
                        continue;
                    }
                }

                let (sub_type, act_w, idle_w, max_w) = if low.contains("controller")
                    || low.contains("gamepad")
                    || low.contains("xbox")
                    || low.contains("dualsense")
                    || low.contains("dualshock")
                    || low.contains("8bitdo")
                    || low.contains("flydigi")
                    || low.contains("gamesir")
                {
                    ("controller", if xinput_active { 1.8 } else { 0.8 }, 0.5, 2.5)
                } else if low.contains("keyboard") || cls.eq_ignore_ascii_case("Keyboard") {
                    ("keyboard", 1.8, 1.1, 2.5)
                } else if low.contains("mouse") || cls.eq_ignore_ascii_case("Mouse") {
                    ("mouse", 0.9, 0.35, 1.5)
                } else if low.contains("headset")
                    || low.contains("audio")
                    || low.contains("mic")
                    || low.contains("speaker")
                    || low.contains("dac")
                    || cls.eq_ignore_ascii_case("MEDIA")
                {
                    ("audio", 1.4, 0.6, 2.5)
                } else if low.contains("cam") || low.contains("webcam") || cls.eq_ignore_ascii_case("Camera") {
                    ("webcam", 1.2, 0.3, 2.5)
                } else if low.contains("rgb") || low.contains("aura") || low.contains("led") {
                    ("rgb", 2.2, 1.5, 4.5)
                } else if is_bth {
                    ("bluetooth", 0.4, 0.2, 1.0)
                } else {
                    ("hub", 0.9, 0.4, 2.5)
                };

                let dedup_key = format!("{sub_type}:{}", raw_name.to_lowercase());
                if !seen.insert(dedup_key) {
                    continue;
                }

                let battery = if is_bth {
                    read_dev_prop_byte(hdev, &dev_data, &DEVPKEY_BLUETOOTH_BATTERY).map(|b| b as i32)
                } else {
                    None
                };

                let w = if user_active { act_w } else { idle_w };
                let vid_pid = extract_vid_pid(&up);
                let conn_type = if is_bth { "Bluetooth" } else { "USB" };
                let details = match (&vid_pid, battery) {
                    (Some(vp), Some(b)) => format!("{vp} · Pin {b}%"),
                    (Some(vp), None) => vp.clone(),
                    (None, Some(b)) => format!("Bluetooth · Pin {b}%"),
                    _ => format!("Thiết bị {conn_type} đang kết nối"),
                };

                items.push(HardwareComponent {
                    id: format!("periph-{}", items.len()),
                    name: raw_name.chars().take(52).collect(),
                    category: "peripheral".into(),
                    sub_type: sub_type.into(),
                    connection_type: conn_type.into(),
                    watts: w,
                    base_watts: Some(w),
                    max_watts: max_w,
                    source: if is_usb { "usb-spec".into() } else { "estimated".into() },
                    status: if user_active { "active".into() } else { "idle".into() },
                    details,
                    vid_pid,
                    battery_pct: battery,
                    override_watts: None,
                    enabled: Some(true),
                });

                if items.len() >= 18 {
                    break;
                }
            }
            let _ = SetupDiDestroyDeviceInfoList(hdev);
        }
    }

    // Add XInput controller entry if active and not already listed
    if xinput_active && !items.iter().any(|i| i.sub_type == "controller") {
        items.push(HardwareComponent {
            id: "periph-xinput-0".into(),
            name: "Tay cầm chơi game (XInput)".into(),
            category: "peripheral".into(),
            sub_type: "controller".into(),
            connection_type: "USB / Wireless".into(),
            watts: 1.8,
            base_watts: Some(1.8),
            max_watts: 2.5,
            source: "sensor".into(),
            status: "active".into(),
            details: "Phát hiện tín hiệu XInput đang hoạt động".into(),
            vid_pid: None,
            battery_pct: None,
            override_watts: None,
            enabled: Some(true),
        });
    }

    items
}

fn extract_vid_pid(up: &str) -> Option<String> {
    let v_idx = up.find("VID_")?;
    let p_idx = up.find("PID_")?;
    let vid = up.get(v_idx..v_idx + 8)?;
    let pid = up.get(p_idx..p_idx + 8)?;
    Some(format!("{vid}&{pid}"))
}

// ============================================================================
// Pure Rust Win32 HICON -> 24x24 PNG Base64 Icon Extractor + MuiCache Harvester
// ============================================================================

fn extract_exe_icon_base64(exe_path: &str) -> Option<String> {
    if exe_path.is_empty() || !Path::new(exe_path).exists() {
        return None;
    }
    unsafe {
        let wide = to_wide(exe_path);
        let mut sfi: SHFILEINFOW = zeroed();
        let res = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut sfi),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_SMALLICON,
        );
        if res == 0 || sfi.hIcon.0.is_null() {
            return None;
        }
        let png_opt = hicon_to_png_base64(sfi.hIcon);
        let _ = DestroyIcon(sfi.hIcon);
        png_opt
    }
}

unsafe fn hicon_to_png_base64(hicon: HICON) -> Option<String> {
    let mut ii: ICONINFO = zeroed();
    if GetIconInfo(hicon, &mut ii).is_err() {
        return None;
    }
    let color_bmp = ii.hbmColor;
    let mask_bmp = ii.hbmMask;
    if color_bmp.0.is_null() {
        if !mask_bmp.0.is_null() {
            let _ = DeleteObject(mask_bmp);
        }
        return None;
    }

    let mut bm: BITMAP = zeroed();
    let got_bm = GetObjectW(color_bmp, size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut c_void));
    if got_bm == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 || bm.bmWidth > 256 || bm.bmHeight > 256 {
        let _ = DeleteObject(color_bmp);
        if !mask_bmp.0.is_null() {
            let _ = DeleteObject(mask_bmp);
        }
        return None;
    }

    let w = bm.bmWidth as u32;
    let h = bm.bmHeight as u32;
    let mut bi: BITMAPINFO = zeroed();
    bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = w as i32;
    bi.bmiHeader.biHeight = -(h as i32); // top-down
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    bi.bmiHeader.biCompression = BI_RGB.0;

    let mut bgra = vec![0u8; (w * h * 4) as usize];
    let hdc = CreateCompatibleDC(HDC::default());
    let rows = GetDIBits(
        hdc,
        color_bmp,
        0,
        h,
        Some(bgra.as_mut_ptr() as *mut c_void),
        &mut bi,
        DIB_RGB_COLORS,
    );
    let _ = DeleteDC(hdc);
    let _ = DeleteObject(color_bmp);
    if !mask_bmp.0.is_null() {
        let _ = DeleteObject(mask_bmp);
    }
    if rows == 0 {
        return None;
    }

    // Convert BGRA -> RGBA
    let mut has_alpha = false;
    for px in bgra.chunks_exact(4) {
        if px[3] != 0 {
            has_alpha = true;
            break;
        }
    }
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for (src, dst) in bgra.chunks_exact(4).zip(rgba.chunks_exact_mut(4)) {
        dst[0] = src[2];
        dst[1] = src[1];
        dst[2] = src[0];
        dst[3] = if has_alpha { src[3] } else { 255 };
    }

    let mut png_bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut png_bytes, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().ok()?;
        writer.write_image_data(&rgba).ok()?;
    }
    Some(format!("data:image/png;base64,{}", B64.encode(png_bytes)))
}

/// Harvests authentic icons from Windows MuiCache registry for recently played games/apps!
pub fn harvest_muicache_icons() -> HashMap<String, String> {
    let mut out = HashMap::new();
    let subkey = r"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache";
    unsafe {
        let sub_w = to_wide(subkey);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub_w.as_ptr()), 0, KEY_READ, &mut hkey).is_err() {
            return out;
        }
        let mut idx = 0u32;
        loop {
            let mut name_buf = [0u16; 512];
            let mut name_len = name_buf.len() as u32;
            if RegEnumValueW(
                hkey,
                idx,
                PWSTR(name_buf.as_mut_ptr()),
                &mut name_len,
                None,
                None,
                None,
                None,
            )
            .is_err()
            {
                break;
            }
            idx += 1;
            let raw_val = from_wide_slice(&name_buf[..name_len as usize]);
            let Some(exe_path) = raw_val.strip_suffix(".FriendlyAppName") else {
                continue;
            };
            if !exe_path.to_lowercase().ends_with(".exe") {
                continue;
            }
            let Some(canon) = canonicalize_app_identity(exe_path, None, None) else {
                continue;
            };
            if out.contains_key(&canon.app_key) {
                continue;
            }
            if let Some(icon) = extract_exe_icon_base64(exe_path) {
                out.insert(canon.app_key, icon);
                if out.len() >= 48 {
                    break;
                }
            }
        }
        let _ = RegCloseKey(hkey);
    }
    out
}

// ============================================================================
// System Control Primitives (Power Plan, Refresh Rate, EcoQoS, Freeze, Monitor Off, Sleep)
// ============================================================================

pub fn ctl_get_active_power_plan() -> String {
    unsafe {
        let mut ptr: *mut GUID = null_mut();
        if PowerGetActiveScheme(None, &mut ptr).is_ok() && !ptr.is_null() {
            let g = *ptr;
            // LocalFree
            let _ = windows::Win32::Foundation::LocalFree(windows::Win32::Foundation::HLOCAL(ptr as *mut c_void));
            if g == GUID_HIGH_PERF {
                return "high".into();
            }
            if g == GUID_POWER_SAVER {
                return "saver".into();
            }
        }
    }
    "balanced".into()
}

pub fn ctl_set_power_plan(plan: &str) -> bool {
    let guid = match plan {
        "high" => GUID_HIGH_PERF,
        "saver" => GUID_POWER_SAVER,
        _ => GUID_BALANCED,
    };
    unsafe { PowerSetActiveScheme(None, Some(&guid)).is_ok() }
}

pub fn ctl_set_refresh_rate(target_hz: u32) -> Option<u32> {
    unsafe {
        let mut dm: DEVMODEW = zeroed();
        dm.dmSize = size_of::<DEVMODEW>() as u16;
        if !EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut dm).as_bool() {
            return None;
        }
        let cur_w = dm.dmPelsWidth;
        let cur_h = dm.dmPelsHeight;
        let cur_bpp = dm.dmBitsPerPel;

        // Find closest supported frequency matching current resolution
        let mut best_mode: Option<DEVMODEW> = None;
        let mut best_diff = i32::MAX;
        let mut idx = 0u32;
        loop {
            let mut m: DEVMODEW = zeroed();
            m.dmSize = size_of::<DEVMODEW>() as u16;
            if !EnumDisplaySettingsW(PCWSTR::null(), ENUM_DISPLAY_SETTINGS_MODE(idx), &mut m).as_bool() {
                break;
            }
            idx += 1;
            if m.dmPelsWidth == cur_w && m.dmPelsHeight == cur_h && m.dmBitsPerPel == cur_bpp {
                let diff = (m.dmDisplayFrequency as i32 - target_hz as i32).abs();
                if diff < best_diff {
                    best_diff = diff;
                    best_mode = Some(m);
                }
            }
        }

        let mut chosen = best_mode?;
        chosen.dmFields = DM_DISPLAYFREQUENCY;
        let res = ChangeDisplaySettingsExW(
            PCWSTR::null(),
            Some(&chosen),
            HWND::default(),
            CDS_UPDATEREGISTRY,
            None,
        );
        if res == DISP_CHANGE_SUCCESSFUL {
            Some(chosen.dmDisplayFrequency)
        } else {
            None
        }
    }
}

fn find_pids_for_app_key(app_key: &str) -> Vec<u32> {
    let target = app_key.to_lowercase();
    let mut pids = vec![0u32; 2048];
    let mut returned = 0u32;
    let mut matched = Vec::new();
    unsafe {
        if EnumProcesses(pids.as_mut_ptr(), (pids.len() * size_of::<u32>()) as u32, &mut returned).is_err() {
            return matched;
        }
        let count = (returned as usize) / size_of::<u32>();
        let self_pid = std::process::id();
        for &pid in &pids[..count] {
            if pid <= 4 || pid == self_pid {
                continue;
            }
            if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                let mut buf = [0u16; MAX_PATH as usize];
                let mut len = buf.len() as u32;
                if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok() {
                    let path = from_wide_slice(&buf[..len as usize]);
                    if let Some(id) = canonicalize_app_identity(&path, None, None) {
                        if id.app_key.eq_ignore_ascii_case(&target) {
                            matched.push(pid);
                        }
                    }
                }
                let _ = CloseHandle(h);
            }
        }
    }
    matched
}

pub fn ctl_set_app_eco(app_key: &str, enable: bool) -> usize {
    let mut affected = 0;
    for pid in find_pids_for_app_key(app_key) {
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_SET_INFORMATION, false, pid) {
                let state = PROCESS_POWER_THROTTLING_STATE {
                    Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
                    ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
                    StateMask: if enable { PROCESS_POWER_THROTTLING_EXECUTION_SPEED } else { 0 },
                };
                if SetProcessInformation(
                    h,
                    ProcessPowerThrottling,
                    &state as *const _ as *const c_void,
                    size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
                )
                .is_ok()
                {
                    affected += 1;
                }
                let _ = CloseHandle(h);
            }
        }
    }
    affected
}

type NtSuspendResumeFn = unsafe extern "system" fn(HANDLE) -> i32;

pub fn ctl_set_app_freeze(app_key: &str, freeze: bool) -> usize {
    let fn_name = if freeze {
        b"NtSuspendProcess\0".as_slice()
    } else {
        b"NtResumeProcess\0".as_slice()
    };
    let proc_fn: Option<NtSuspendResumeFn> = unsafe {
        let ntdll = to_wide("ntdll.dll");
        GetModuleHandleW(PCWSTR(ntdll.as_ptr())).ok().and_then(|hmod: HMODULE| {
            let p = GetProcAddress(hmod, windows::core::PCSTR(fn_name.as_ptr()))?;
            Some(std::mem::transmute::<_, NtSuspendResumeFn>(p))
        })
    };
    let Some(nt_fn) = proc_fn else {
        return 0;
    };

    let mut affected = 0;
    for pid in find_pids_for_app_key(app_key) {
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_SUSPEND_RESUME, false, pid) {
                if nt_fn(h) == 0 {
                    affected += 1;
                }
                let _ = CloseHandle(h);
            }
        }
    }
    affected
}

pub fn ctl_monitor_off() -> bool {
    unsafe {
        PostMessageW(
            HWND_BROADCAST,
            WM_SYSCOMMAND,
            WPARAM(SC_MONITORPOWER as usize),
            LPARAM(2),
        )
        .is_ok()
    }
}

pub fn ctl_sleep() -> bool {
    unsafe { SetSuspendState(false, false, false).as_bool() }
}

pub fn ctl_shutdown_nonforced() -> bool {
    std::process::Command::new("shutdown.exe")
        .args(NONFORCED_SHUTDOWN_ARGS)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

// ============================================================================
// Main Telemetry Collector State (Pure Rust, zero external child process!)
// ============================================================================

pub struct TelemetryCollector {
    nvml: NvmlReader,
    gpu_binding: GpuAdapterBinding,
    pdh: PdhMonitor,
    cpu_temp: CpuTempReader,
    cpu_name: String,
    cpu_logical: usize,
    cpu_tdp_w: f64,
    board_name: String,
    ram_total_gb: f64,

    monitors: Vec<MonitorInfo>,
    cached_peripherals: Vec<HardwareComponent>,
    last_hw_refresh: Instant,
    last_mem_trim: Instant,

    prev_proc_cpu_100ns: HashMap<u32, (u64, Option<u64>)>,
    prev_proc_time: Instant,
    extracted_icon_paths: HashSet<String>,
    game_behavior: RuntimeGameBehaviorDetector,
    prev_xinput_states: [Option<XInputSnapshot>; 4],
    last_xinput_active: Instant,
    media_monitor: crate::media_activity::MediaActivityMonitor,
    display_watcher: crate::media_activity::DisplayStateWatcher,
    sleep_to_shutdown_cap: crate::types::SleepToShutdownCapability,
}

impl TelemetryCollector {
    pub fn new() -> Self {
        apply_self_eco_qos();
        let cpu_name = read_reg_string(
            HKEY_LOCAL_MACHINE,
            r"HARDWARE\DESCRIPTION\System\CentralProcessor\0",
            "ProcessorNameString",
        )
        .unwrap_or_else(|| "CPU".into());
        let cpu_logical = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(8);
        let cpu_tdp_w = estimate_cpu_tdp(&cpu_name, cpu_logical);

        let board_man = read_reg_string(
            HKEY_LOCAL_MACHINE,
            r"HARDWARE\DESCRIPTION\System\BIOS",
            "BaseBoardManufacturer",
        )
        .unwrap_or_default();
        let board_prod = read_reg_string(
            HKEY_LOCAL_MACHINE,
            r"HARDWARE\DESCRIPTION\System\BIOS",
            "BaseBoardProduct",
        )
        .unwrap_or_else(|| "Motherboard".into());
        let board_name = format!("{board_man} {board_prod}").trim().to_string();

        let ram_total_gb = read_memory_gb().1;
        let monitors = detect_monitors();
        let cached_peripherals = scan_peripherals(true, false);
        let display_watcher = crate::media_activity::DisplayStateWatcher::new();
        let sleep_to_shutdown_cap = if display_watcher.can_confirm_display_off() {
            crate::media_activity::probe_sleep_to_shutdown_capability()
        } else {
            crate::media_activity::unavailable_display_confirmation()
        };

        let dxgi_gpu = detect_primary_dxgi_gpu();
        let nvml = NvmlReader::new_for_dxgi(&dxgi_gpu);
        let pdh = PdhMonitor::new();
        let gpu_binding = GpuAdapterBinding::new(dxgi_gpu, nvml.available, pdh.valid_collects);

        Self {
            nvml,
            gpu_binding,
            pdh,
            cpu_temp: CpuTempReader::new(),
            cpu_name,
            cpu_logical,
            cpu_tdp_w,
            board_name,
            ram_total_gb,
            monitors,
            cached_peripherals,
            last_hw_refresh: Instant::now(),
            last_mem_trim: Instant::now(),
            prev_proc_cpu_100ns: HashMap::new(),
            prev_proc_time: Instant::now(),
            extracted_icon_paths: HashSet::new(),
            game_behavior: RuntimeGameBehaviorDetector::new(),
            prev_xinput_states: [None; 4],
            last_xinput_active: Instant::now() - std::time::Duration::from_secs(86_400),
            media_monitor: crate::media_activity::MediaActivityMonitor::new(),
            display_watcher,
            sleep_to_shutdown_cap,
        }
    }

    #[allow(dead_code)]
    fn monitored_gpu_luids(&self) -> &HashSet<String> {
        &self.gpu_binding.monitored_luids
    }

    pub fn collect_tick(&mut self, unsaved_work_app_keys: &[String], sample_compute: bool) -> RawSensorTick {
        let now_ms = Local::now().timestamp_millis();
        let (ram_used_gb, ram_total_gb) = read_memory_gb();
        self.ram_total_gb = ram_total_gb;

        // Check XInput controllers with analog deadzone filtering so resting stick drift never resets idle
        let mut xinput_now = false;
        unsafe {
            for i in 0..4u32 {
                let mut st: XINPUT_STATE = zeroed();
                if XInputGetState(i, &mut st) == 0 {
                    let gp = &st.Gamepad;
                    let cur_snap = XInputSnapshot {
                        buttons: gp.wButtons.0,
                        left_trigger: gp.bLeftTrigger,
                        right_trigger: gp.bRightTrigger,
                        thumb_lx: gp.sThumbLX,
                        thumb_ly: gp.sThumbLY,
                        thumb_rx: gp.sThumbRX,
                        thumb_ry: gp.sThumbRY,
                    };
                    if is_meaningful_xinput_change(
                        self.prev_xinput_states[i as usize].as_ref(),
                        &cur_snap,
                    ) {
                        self.last_xinput_active = Instant::now();
                    }
                    self.prev_xinput_states[i as usize] = Some(cur_snap);
                    if self.last_xinput_active.elapsed().as_secs() < 60 {
                        xinput_now = true;
                    }
                } else {
                    self.prev_xinput_states[i as usize] = None;
                }
            }
        }
        let raw_idle_sec = read_idle_sec();
        let idle_sec = raw_idle_sec.min(self.last_xinput_active.elapsed().as_secs_f64());
        let user_active = idle_sec < 60.0;

        // Refresh monitors, GPU LUIDs & peripherals every 12 seconds BEFORE sampling PDH so any
        // LUID/adapter reset immediately invalidates stale PDH warm-up on the same tick.
        let hw_refresh_due = self.last_hw_refresh.elapsed().as_secs() >= 12;
        if hw_refresh_due {
            self.monitors = detect_monitors();
        }
        // Trim working set every 5 minutes to keep background RAM ultra low
        if self.last_mem_trim.elapsed().as_secs() >= 300 {
            trim_working_set();
            self.last_mem_trim = Instant::now();
        }

        let mut nvml_available = self.nvml.available;
        let (refreshed_hw, pdh) = refresh_gpu_binding_and_sample_pdh(
            hw_refresh_due,
            &mut self.gpu_binding,
            &mut nvml_available,
            &mut self.pdh,
            |_| detect_primary_dxgi_gpu(),
            |_, new_dxgi| {
                self.nvml = NvmlReader::new_for_dxgi(new_dxgi);
                self.nvml.available
            },
            |pdh| pdh.reset_warmup(),
            |pdh, monitored_luids, software_luids| pdh.sample(monitored_luids, software_luids, sample_compute),
        );
        if refreshed_hw {
            self.cached_peripherals = scan_peripherals(user_active, xinput_now);
            self.last_hw_refresh = Instant::now();
        }
        self.gpu_binding.pdh_valid_collects = self.pdh.valid_collects;

        // 1. CPU Power (Real Intel/AMD RAPL EMI or TDP utilization fallback) & CPU Temperature
        let (cpu_w, cpu_real) = if pdh.rapl_pkg_w > 0.5 && pdh.rapl_pkg_w < 350.0 {
            (pdh.rapl_pkg_w, true)
        } else {
            let idle_floor = self.cpu_tdp_w * 0.14;
            let est = idle_floor + (self.cpu_tdp_w - idle_floor) * (pdh.cpu_util_pct / 100.0).powf(0.85);
            (est, false)
        };
        let cpu_temp_reading = self.cpu_temp.read_detailed(pdh.acpi_temp_c);
        let cpu_temp_c = cpu_temp_reading.temp_c;

        // 2. GPU Power (Real NVIDIA NVML OR universal DXGI + PDH for AMD Radeon / Intel Arc / iGPU!)
        let nvml_sample = self.nvml.read();
        let resolved_gpu = resolve_gpu_metrics(
            nvml_sample,
            pdh.gpu_total_pct,
            pdh.gpu_video_encode_pct,
            &self.nvml.name,
            self.nvml.power_limit_w,
            &self.gpu_binding.dxgi,
        );
        let gpu_w = resolved_gpu.watts;
        let gpu_real = resolved_gpu.sensor_real;
        let gpu_util = resolved_gpu.util_pct.unwrap_or(0.0);
        let gpu_temp = resolved_gpu.temp_c;
        let gpu_name = resolved_gpu.name;
        let gpu_details = resolved_gpu.details;
        let gpu_max_w = resolved_gpu.max_watts;

        // 3. Laptop battery / AC detection + RAM, Motherboard, Cooling & Storage
        let battery = read_windows_battery_telemetry();
        let is_laptop = battery.as_ref().map(|b| b.present).unwrap_or(false);

        let ram_w = if pdh.rapl_dram_w > 0.3 && pdh.rapl_dram_w < 30.0 {
            pdh.rapl_dram_w
        } else if is_laptop {
            ((self.ram_total_gb / 8.0).clamp(1.0, 8.0) * 0.9)
                + (ram_used_gb / self.ram_total_gb.max(1.0)) * 1.1
        } else {
            ((self.ram_total_gb / 8.0).clamp(1.0, 8.0) * 1.6)
                + (ram_used_gb / self.ram_total_gb.max(1.0)) * 2.4
        };
        let mb_w = if is_laptop {
            5.0 + (pdh.cpu_util_pct / 100.0) * 2.5
        } else {
            18.0 + (pdh.cpu_util_pct / 100.0) * 5.0
        };
        let storage_w = if is_laptop {
            1.2 + (pdh.disk_pct / 100.0) * 2.2
        } else {
            2.2 + (pdh.disk_pct / 100.0) * 3.8
        };
        let cooling_w = if is_laptop {
            0.8 + ((cpu_w + gpu_w) / 140.0).clamp(0.0, 1.0) * 2.6
        } else {
            4.0 + ((cpu_w + gpu_w) / 300.0).clamp(0.0, 1.0) * 6.5
        };

        // 4. Displays (dynamic across ALL monitors!)
        let mut display_w_total = 0.0_f64;
        let mut components: Vec<HardwareComponent> = Vec::with_capacity(28);

        let cpu_temp_detail = if cpu_temp_reading.source == CpuTempSource::AcpiZone && cpu_temp_c > 0.0 {
            format!(" · {:.0}°C (ACPI dự phòng · không phải gói CPU)", cpu_temp_c)
        } else if cpu_temp_reading.is_package() && cpu_temp_c > 0.0 {
            if cpu_temp_reading.is_aging() {
                format!(
                    " · {:.0}°C (cũ {:.1}s)",
                    cpu_temp_c,
                    cpu_temp_reading.age_ms.unwrap_or(0) as f64 / 1000.0
                )
            } else {
                format!(" · {:.0}°C", cpu_temp_c)
            }
        } else {
            String::new()
        };

        components.push(HardwareComponent {
            id: "cpu-0".into(),
            name: self.cpu_name.clone(),
            category: "compute".into(),
            sub_type: "cpu".into(),
            connection_type: "Socket".into(),
            watts: round1(cpu_w),
            base_watts: Some(round1(cpu_w)),
            max_watts: self.cpu_tdp_w * 1.4,
            source: if cpu_real { "sensor".into() } else { "estimated".into() },
            status: if pdh.cpu_util_pct >= 12.0 { "active".into() } else { "idle".into() },
            details: format!(
                "{} · {:.0}%{} ({} luồng)",
                if cpu_real { "RAPL / EMI thực" } else { "Ước tính TDP" },
                pdh.cpu_util_pct,
                cpu_temp_detail,
                self.cpu_logical
            ),
            ..Default::default()
        });

        components.push(HardwareComponent {
            id: "gpu-0".into(),
            name: gpu_name,
            category: "compute".into(),
            sub_type: "gpu".into(),
            connection_type: "PCIe".into(),
            watts: round1(gpu_w),
            base_watts: Some(round1(gpu_w)),
            max_watts: gpu_max_w,
            source: if gpu_real { "sensor".into() } else { "estimated".into() },
            status: if gpu_util >= 12.0 { "active".into() } else { "idle".into() },
            details: gpu_details,
            ..Default::default()
        });

        components.push(HardwareComponent {
            id: "ram-0".into(),
            name: format!("Bộ nhớ RAM ({:.0} GB)", ram_total_gb),
            category: "system".into(),
            sub_type: "ram".into(),
            connection_type: "DIMM".into(),
            watts: round1(ram_w),
            base_watts: Some(round1(ram_w)),
            max_watts: 18.0,
            source: if pdh.rapl_dram_w > 0.3 { "sensor".into() } else { "estimated".into() },
            status: "active".into(),
            details: format!("Đang dùng {:.1} / {:.0} GB", ram_used_gb, ram_total_gb),
            ..Default::default()
        });

        components.push(HardwareComponent {
            id: "mb-0".into(),
            name: self.board_name.clone(),
            category: "system".into(),
            sub_type: "motherboard".into(),
            connection_type: "ATX 24-pin".into(),
            watts: round1(mb_w),
            base_watts: Some(round1(mb_w)),
            max_watts: 35.0,
            source: "estimated".into(),
            status: "active".into(),
            details: "Chipset, VRM, Audio onboard & mạch điều khiển".into(),
            ..Default::default()
        });

        components.push(HardwareComponent {
            id: "storage-0".into(),
            name: "Ổ cứng SSD / NVMe".into(),
            category: "system".into(),
            sub_type: "storage".into(),
            connection_type: "NVMe / SATA".into(),
            watts: round1(storage_w),
            base_watts: Some(round1(storage_w)),
            max_watts: 10.0,
            source: "estimated".into(),
            status: if pdh.disk_pct >= 5.0 { "active".into() } else { "idle".into() },
            details: format!("Tải ổ đĩa {:.0}%", pdh.disk_pct),
            ..Default::default()
        });

        components.push(HardwareComponent {
            id: "cooling-0".into(),
            name: "Hệ thống quạt tản nhiệt / Case".into(),
            category: "system".into(),
            sub_type: "cooling".into(),
            connection_type: "PWM 4-pin".into(),
            watts: round1(cooling_w),
            base_watts: Some(round1(cooling_w)),
            max_watts: 18.0,
            source: "estimated".into(),
            status: "active".into(),
            details: "Quạt CPU, Case & bơm tản nhiệt".into(),
            ..Default::default()
        });

        let mut primary_hz = 60u32;
        let mut primary_rates: Vec<u32> = Vec::new();
        for (idx, m) in self.monitors.iter().enumerate() {
            let is_builtin_laptop = is_laptop && (m.is_primary || idx == 0) && m.brightness_pct.is_none();
            let (mw, mmax) = if is_builtin_laptop {
                let hz_mult = if m.refresh_hz >= 165 {
                    1.22
                } else if m.refresh_hz >= 120 {
                    1.12
                } else {
                    1.0
                };
                let cur = round1(4.8 * hz_mult);
                (cur, round1(9.0 * hz_mult))
            } else {
                estimate_monitor_watts(m)
            };
            display_w_total += mw;
            if m.is_primary || primary_rates.is_empty() {
                primary_hz = m.refresh_hz;
                primary_rates = m.supported_rates.clone();
            }
            let b_str = if is_builtin_laptop {
                "Màn hình tích hợp Laptop".into()
            } else {
                m.brightness_pct
                    .map(|b| format!("Độ sáng {b}% (DDC/CI)"))
                    .unwrap_or_else(|| "Độ sáng mặc định ~75%".into())
            };
            components.push(HardwareComponent {
                id: m.id.clone(),
                name: m.name.clone(),
                category: "display".into(),
                sub_type: "monitor".into(),
                connection_type: if is_builtin_laptop {
                    "Internal eDP (Laptop)".into()
                } else {
                    "DisplayPort / HDMI".into()
                },
                watts: mw,
                base_watts: Some(mw),
                max_watts: mmax,
                source: "estimated".into(),
                status: "active".into(),
                details: format!("{}×{} @ {}Hz · {}", m.width, m.height, m.refresh_hz, b_str),
                ..Default::default()
            });
        }

        for p in &self.cached_peripherals {
            components.push(p.clone());
        }

        // 5. Foreground window & Fullscreen detection + Per-process CPU & GPU attribution
        let (fg_pid, fg_title, is_fullscreen, fg_visible) = read_foreground_window_info();
        let (apps, fg_app_key, parent_map, exe_by_pid, compute_processes, fg_cpu_pct, fg_creation_filetime) =
            self.collect_live_apps(
                fg_pid,
                &fg_title,
                is_fullscreen,
                cpu_w,
                gpu_w,
                ram_w,
                ram_total_gb * 1024.0,
                pdh.cpu_time_pct,
                gpu_util,
                &pdh,
                unsaved_work_app_keys,
                sample_compute,
            );
        let (media_activity, presentation_mode_active) = self.media_monitor.sample(
            now_ms,
            &fg_app_key,
            &apps,
            &parent_map,
            &exe_by_pid,
            &pdh.gpu_video_decode_by_pid,
        );
        let display_off_confirmed = self.display_watcher.is_display_off_confirmed();

        let dc_internal = cpu_w + gpu_w + ram_w + mb_w + storage_w + cooling_w;
        let adapter = &self.gpu_binding.dxgi;
        RawSensorTick {
            foreground_process_activity: (fg_visible && fg_pid != 0).then(|| {
                ForegroundProcessActivity {
                    pid: fg_pid,
                    pid_creation_filetime: fg_creation_filetime,
                    cpu_pct: fg_cpu_pct,
                    gpu_3d_pct: pdh.gpu_3d_by_pid.get(&fg_pid).copied(),
                }
            }),
            thermal_ids: crate::types::ThermalIds {
                cpu: self.cpu_name.clone(),
                gpu: format!("{}:{}:{}:{}", adapter.primary_vendor_id, adapter.primary_device_id,
                    adapter.primary_nvidia_luid.as_deref().unwrap_or_default(), self.nvml.name),
            },
            ts: now_ms,
            cpu_watts: round1(cpu_w),
            cpu_sensor_real: cpu_real,
            cpu_util_pct: round1(pdh.cpu_util_pct),
            cpu_temp_c: round1(cpu_temp_c),
            cpu_temp_source: Some(cpu_temp_reading.source),
            cpu_temp_age_ms: cpu_temp_reading.age_ms,
            gpu_watts: round1(gpu_w),
            gpu_sensor_real: gpu_real,
            gpu_util_pct: round1(gpu_util),
            gpu_util_source: Some(resolved_gpu.util_source),
            gpu_video_encode_pct: round1(pdh.gpu_video_encode_pct),
            gpu_video_decode_pct: round1(pdh.gpu_video_decode_pct),
            gpu_temp_c: round1(gpu_temp),
            gpu_temp_source: Some(resolved_gpu.temp_source),
            ram_watts: round1(ram_w),
            ram_used_gb: round1(ram_used_gb),
            ram_total_gb: round1(ram_total_gb),
            disk_pct: round1(pdh.disk_pct),
            dc_internal_watts: round1(dc_internal),
            display_watts: round1(display_w_total),
            idle_sec,
            user_active,
            foreground_app_key: fg_app_key,
            foreground_title: fg_title,
            is_fullscreen_app: is_fullscreen,
            active_power_plan: ctl_get_active_power_plan(),
            current_refresh_hz: primary_hz,
            supported_refresh_rates: primary_rates,
            battery,
            display_off_confirmed,
            presentation_mode_active,
            media_activity,
            compute_processes,
            sleep_to_shutdown_capability: Some(self.sleep_to_shutdown_cap.clone()),
            components,
            apps,
        }
    }

    fn collect_live_apps(
        &mut self,
        fg_pid: u32,
        fg_title: &str,
        is_fullscreen: bool,
        cpu_w: f64,
        gpu_w: f64,
        ram_w: f64,
        ram_total_mb: f64,
        total_cpu_time_pct: f64,
        total_gpu_pct: f64,
        pdh: &PdhSample,
        unsaved_work_app_keys: &[String],
        sample_compute: bool,
    ) -> (
        Vec<AppLiveMetric>,
        String,
        HashMap<u32, u32>,
        HashMap<u32, String>,
        Vec<ComputeProcessSample>,
        Option<f64>,
        Option<u64>,
    ) {
        let elapsed_sec = self.prev_proc_time.elapsed().as_secs_f64().max(0.2);
        self.prev_proc_time = Instant::now();

        let sys_procs = query_system_processes();
        let pid_list: Vec<u32> = if !sys_procs.is_empty() {
            sys_procs.keys().copied().collect()
        } else {
            let mut pids = vec![0u32; 2048];
            let mut returned = 0u32;
            unsafe {
                if EnumProcesses(
                    pids.as_mut_ptr(),
                    (pids.len() * size_of::<u32>()) as u32,
                    &mut returned,
                )
                .is_err()
                {
                    return (Vec::new(), String::new(), HashMap::new(), HashMap::new(), Vec::new(), None, None);
                }
            }
            let count = (returned as usize) / size_of::<u32>();
            pids[..count].to_vec()
        };

        let mut next_cpu_map = HashMap::with_capacity(pid_list.len());
        let self_pid = std::process::id();
        let own_exe = std::env::current_exe()
            .ok()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "WattPulse.exe".into());
        let nt_q = get_nt_query_info_proc();

        struct RawProcEntry {
            pid: u32,
            exe_path: String,
            cpu_pct: f64,
            gpu_pct: f64,
            ram_mb: f64,
            is_fg: bool,
        }

        let mut parent_map: HashMap<u32, u32> = HashMap::with_capacity(pid_list.len());
        for sp in sys_procs.values() {
            if sp.ppid > 0 {
                parent_map.insert(sp.pid, sp.ppid);
            }
        }
        let mut exe_by_pid: HashMap<u32, String> = HashMap::with_capacity(pid_list.len());
        let mut raw_procs: Vec<RawProcEntry> = Vec::with_capacity(256);
        let mut compute_processes = Vec::new();
        let mut fg_cpu_pct = None;
        let mut fg_creation_filetime = None;
        let denom_100ns = elapsed_sec * 1e7 * (self.cpu_logical as f64);

        for pid in pid_list {
            if pid == 0 {
                continue;
            }
            let is_fg = pid == fg_pid;
            let gpu_p = pdh.gpu_by_pid.get(&pid).copied().unwrap_or_default();
            let sys_entry = sys_procs.get(&pid);

            let mut exe_path = String::new();
            let mut total_100ns_opt = sys_entry.map(|sp| sp.total_cpu_100ns);
            let mut ram_mb = sys_entry.map(|sp| sp.ram_mb).unwrap_or(0.0);

            if pid > 4 {
                unsafe {
                    if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                        if !parent_map.contains_key(&pid) {
                            if let Some(f) = nt_q {
                                if let Some(ppid) = query_parent_pid(f, h) {
                                    parent_map.insert(pid, ppid);
                                }
                            }
                        }
                        let mut path_buf = [0u16; MAX_PATH as usize];
                        let mut path_len = path_buf.len() as u32;
                        if QueryFullProcessImageNameW(
                            h,
                            PROCESS_NAME_WIN32,
                            PWSTR(path_buf.as_mut_ptr()),
                            &mut path_len,
                        )
                        .is_ok()
                        {
                            exe_path = from_wide_slice(&path_buf[..path_len as usize]);
                        }
                        if total_100ns_opt.is_none() {
                            let mut ct: FILETIME = zeroed();
                            let mut et: FILETIME = zeroed();
                            let mut kt: FILETIME = zeroed();
                            let mut ut: FILETIME = zeroed();
                            if GetProcessTimes(h, &mut ct, &mut et, &mut kt, &mut ut).is_ok() {
                                total_100ns_opt = Some(ft_to_u64(kt) + ft_to_u64(ut));
                            }
                        }
                        if sys_entry.is_none() {
                            let mut pmc: PROCESS_MEMORY_COUNTERS = zeroed();
                            pmc.cb = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
                            if GetProcessMemoryInfo(h, &mut pmc, pmc.cb).is_ok() {
                                ram_mb = pmc.WorkingSetSize as f64 / (1024.0 * 1024.0);
                            }
                        }
                        let _ = CloseHandle(h);
                    }
                }
            }

            // Retain protected OS processes (dwm.exe, MsMpEng.exe, System) via NtQuerySystemInformation
            // when OpenProcess returns ERROR_ACCESS_DENIED, so their GPU/CPU share never leaks to other apps.
            if exe_path.is_empty() {
                if let Some(sp) = sys_entry {
                    exe_path = sp.image_name.clone();
                }
            }
            if exe_path.is_empty() {
                continue;
            }

            let creation = sys_entry.and_then(|entry| entry.creation_filetime);
            if is_fg {
                fg_creation_filetime = creation;
            }
            let cpu_reading = total_100ns_opt.and_then(|total_100ns| {
                next_cpu_map.insert(pid, (total_100ns, creation));
                let &(prev, prev_creation) = self.prev_proc_cpu_100ns.get(&pid)?;
                let delta = total_100ns.checked_sub(prev)?;
                let pct = ((delta as f64 / denom_100ns) * 100.0).clamp(0.0, 100.0);
                if is_fg && creation.is_some() && creation == prev_creation {
                    fg_cpu_pct = Some(pct);
                }
                Some(pct)
            });
            let cpu_pct = cpu_reading.unwrap_or_default();

            exe_by_pid.insert(pid, exe_path.clone());
            raw_procs.push(RawProcEntry {
                pid,
                exe_path,
                cpu_pct,
                gpu_pct: gpu_p,
                ram_mb,
                is_fg,
            });
        }
        let previous_cpu = std::mem::replace(&mut self.prev_proc_cpu_100ns, next_cpu_map);

        struct ProcSample {
            app_key: String,
            name: String,
            exe_name: String,
            exe_path: String,
            category: String,
            cpu_pct: f64,
            gpu_pct: f64,
            ram_mb: f64,
            is_fg: bool,
        }

        let mut agg: HashMap<String, ProcSample> = HashMap::new();
        let mut fg_app_key = String::new();

        for rp in raw_procs {
            let is_own_tree = rp.pid == self_pid || is_descendant_of(rp.pid, self_pid, &parent_map);
            if sample_compute && !is_own_tree {
                let previous_creation = previous_cpu.get(&rp.pid).and_then(|&(_, creation)| creation);
                if let Some(sample) = sys_procs
                    .get(&rp.pid)
                    .and_then(|process| compute_process_sample(process, previous_creation, rp.cpu_pct, pdh))
                {
                    compute_processes.push(sample);
                }
            }
            let is_webview2 = rp.exe_path.to_lowercase().ends_with("\\msedgewebview2.exe")
                || rp.exe_path.eq_ignore_ascii_case("msedgewebview2.exe");

            // Roll WattPulse's own WebView2 children/grandchildren strictly into WattPulse (NEVER Microsoft Edge!),
            // and attribute any other app's WebView2 subprocesses to their true host process when resolvable.
            let (resolved_path, id) = if is_own_tree {
                let id = canonicalize_app_identity("wattpulse", Some("WattPulse"), Some("WattPulse.exe")).unwrap();
                (own_exe.clone(), id)
            } else if is_webview2 {
                let mut host_path = rp.exe_path.clone();
                let mut cur = rp.pid;
                for _ in 0..5 {
                    let Some(&ppid) = parent_map.get(&cur) else { break };
                    if let Some(p_exe) = exe_by_pid.get(&ppid) {
                        let p_low = p_exe.to_lowercase();
                        if !p_low.ends_with("\\msedgewebview2.exe") && p_low != "msedgewebview2.exe" {
                            host_path = p_exe.clone();
                            break;
                        }
                    }
                    cur = ppid;
                }
                let Some(id) = canonicalize_app_identity(&host_path, None, None) else {
                    continue;
                };
                (host_path, id)
            } else {
                let Some(id) = canonicalize_app_identity(&rp.exe_path, None, None) else {
                    continue;
                };
                (rp.exe_path, id)
            };

            if rp.is_fg {
                fg_app_key = id.app_key.clone();
            }

            // Keep known or potentially busy workloads even between activity spikes.
            if !rp.is_fg && rp.cpu_pct < 0.08 && rp.gpu_pct < 0.1 && rp.ram_mb < 85.0
                && !needs_power_protection(&id.app_key, Some(&id.category), unsaved_work_app_keys)
            {
                continue;
            }

            agg.entry(id.app_key.clone())
                .and_modify(|e| {
                    e.cpu_pct += rp.cpu_pct;
                    e.gpu_pct = (e.gpu_pct + rp.gpu_pct).min(100.0);
                    e.ram_mb += rp.ram_mb;
                    if e.category == "system" && id.category != "system" {
                        e.category = id.category.clone();
                    }
                    if rp.is_fg {
                        e.is_fg = true;
                    }
                })
                .or_insert(ProcSample {
                    app_key: id.app_key,
                    name: id.name,
                    exe_name: id.exe_name,
                    exe_path: resolved_path,
                    category: id.category,
                    cpu_pct: rp.cpu_pct,
                    gpu_pct: rp.gpu_pct,
                    ram_mb: rp.ram_mb,
                    is_fg: rp.is_fg,
                });
        }

        let mut samples: Vec<ProcSample> = agg.into_values().collect();
        let mut attr_inputs: Vec<ProcAttributionInput> = samples
            .iter()
            .map(|p| ProcAttributionInput {
                app_key: p.app_key.clone(),
                category: p.category.clone(),
                cpu_pct: p.cpu_pct,
                gpu_pct: p.gpu_pct,
                ram_mb: p.ram_mb,
                is_fg: p.is_fg,
            })
            .collect();

        let attr_ctx = PowerAttributionContext {
            cpu_w,
            gpu_w,
            ram_w,
            ram_total_mb,
            total_cpu_time_pct,
            total_gpu_pct,
            is_fullscreen,
        };

        let attributed = attribute_app_power(&mut attr_inputs, &attr_ctx);

        for (sample, input) in samples.iter_mut().zip(attr_inputs.iter()) {
            sample.cpu_pct = input.cpu_pct;
            sample.gpu_pct = input.gpu_pct;
            if sample.is_fg && sample.app_key == fg_app_key {
                // Runtime behavioral detection for custom-engine / unknown fullscreen 3D games
                let promoted = self.game_behavior.observe_foreground(BehaviorObservation {
                    app_key: &sample.app_key,
                    base_category: &sample.category,
                    is_fullscreen,
                    app_gpu_pct: sample.gpu_pct,
                    total_gpu_pct,
                    gpu_watts: gpu_w,
                    gpu_video_decode_pct: pdh.gpu_video_decode_pct,
                    dt_sec: elapsed_sec,
                });
                if promoted && sample.category == "system" {
                    sample.category = "game".into();
                }
            }
        }

        let mut list: Vec<AppLiveMetric> = Vec::with_capacity(samples.len());
        for (p, watts) in samples.into_iter().zip(attributed.into_iter()) {
            let total_w = watts.total_w;
            let app_cpu_w = watts.cpu_w;
            let app_gpu_w = watts.gpu_w;

            // Extract each executable's PNG icon at most once and hand it off to EnergyStore
            // (which caches it in memory + SQLite), avoiding cloning base64 PNGs every 1.5s tick.
            let icon_b64 = if !p.exe_path.is_empty()
                && (total_w >= 0.4 || p.is_fg)
                && self.extracted_icon_paths.insert(p.exe_path.clone())
            {
                extract_exe_icon_base64(&p.exe_path)
            } else {
                None
            };

            let resolved_category = if p.category == "system"
                && self.game_behavior.is_inferred_game(&p.app_key)
            {
                "game".to_string()
            } else {
                p.category
            };

            list.push(AppLiveMetric {
                app_key: p.app_key,
                name: p.name,
                exe_name: p.exe_name,
                exe_path: p.exe_path,
                watts: round2(total_w),
                cpu_watts: round2(app_cpu_w),
                gpu_watts: round2(app_gpu_w),
                cpu_pct: round1(p.cpu_pct),
                gpu_pct: round1(p.gpu_pct),
                ram_mb: round1(p.ram_mb),
                is_foreground: p.is_fg,
                window_title: if p.is_fg { fg_title.to_string() } else { String::new() },
                category: Some(resolved_category),
                icon_base64: icon_b64,
            });
        }

        list.sort_by(|a, b| b.watts.partial_cmp(&a.watts).unwrap_or(std::cmp::Ordering::Equal));
        let mut position = 0;
        list.retain(|app| {
            position += 1;
            should_retain_app_metric(
                position,
                app.is_foreground,
                &app.app_key,
                app.category.as_deref(),
                unsaved_work_app_keys,
            )
        });
        (list, fg_app_key, parent_map, exe_by_pid, compute_processes, fg_cpu_pct, fg_creation_filetime)
    }
}

fn should_retain_app_metric(
    position: usize,
    is_foreground: bool,
    key: &str,
    category: Option<&str>,
    unsaved_keys: &[String],
) -> bool {
    position <= 40 || is_foreground || needs_power_protection(key, category, unsaved_keys)
}

fn needs_power_protection(key: &str, category: Option<&str>, unsaved_keys: &[String]) -> bool {
    crate::idle_policy::is_workload_candidate(key, category)
        || crate::idle_policy::is_unsaved_work_app_key(key, unsaved_keys)
}

#[test]
fn foreground_game_metric_survives_top_40_retention() {
    assert!(should_retain_app_metric(45, true, "honkai-star-rail", Some("game"), &[]));
    assert!(!should_retain_app_metric(45, false, "honkai-star-rail", Some("game"), &[]));
    assert!(should_retain_app_metric(40, false, "other-app", None, &[]));
}

#[test]
fn custom_unsaved_key_survives_both_windows_app_filters() {
    let configured = vec!["  Tiny-Editor  ".to_string()];
    let (cpu, gpu, ram_mb) = (0.0, 0.0, 30.0);
    let is_below_sampling_threshold = cpu < 0.08 && gpu < 0.1 && ram_mb < 85.0;
    assert!(is_below_sampling_threshold);
    // Collection and top-40 truncation both retain protected keys independently of load.
    assert!(needs_power_protection("tiny-editor", None, &configured));
    assert!(!needs_power_protection("tiny-editor", None, &[]));
    assert!(!needs_power_protection("other-editor", None, &configured));
}

fn read_memory_gb() -> (f64, f64) {
    unsafe {
        let mut ms: MEMORYSTATUSEX = zeroed();
        ms.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut ms).is_ok() {
            let tot = ms.ullTotalPhys as f64 / (1024.0 * 1024.0 * 1024.0);
            let avail = ms.ullAvailPhys as f64 / (1024.0 * 1024.0 * 1024.0);
            return ((tot - avail).max(0.0), tot.max(1.0));
        }
    }
    (4.0, 16.0)
}

pub fn read_idle_sec() -> f64 {
    unsafe {
        let mut lii = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if GetLastInputInfo(&mut lii).as_bool() {
            let now_tick = GetTickCount64() as u32;
            let diff = now_tick.wrapping_sub(lii.dwTime);
            return diff as f64 / 1000.0;
        }
    }
    0.0
}

fn read_foreground_window_info() -> (u32, String, bool, bool) {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return (0, String::new(), false, false);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let mut title_buf = [0u16; 256];
        let len = GetWindowTextW(hwnd, &mut title_buf);
        let title = if len > 0 {
            from_wide_slice(&title_buf[..len as usize])
        } else {
            String::new()
        };

        let mut rect: RECT = zeroed();
        let is_fs = if GetWindowRect(hwnd, &mut rect).is_ok() {
            let sw = GetSystemMetrics(SM_CXSCREEN);
            let sh = GetSystemMetrics(SM_CYSCREEN);
            let rw = rect.right - rect.left;
            let rh = rect.bottom - rect.top;
            // Distinguish true borderless/exclusive fullscreen (exact monitor bounds, left/top >= -2)
            // from normal maximized desktop windows (whose DWM frame overshoots to -8/-9 px).
            let is_maximized_frame = rect.left <= -5 && rect.top <= -5;
            sw > 0 && sh > 0 && !is_maximized_frame && rw >= sw - 4 && rh >= sh - 4
        } else {
            false
        };

        let visible = IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool();
        (pid, title, is_fs, visible)
    }
}

fn ft_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_webview2_children_and_grandchildren_strictly_inside_own_pid_tree() {
        let mut parents = HashMap::new();
        // WattPulse (100) -> WebView2 Manager (200) -> Renderer (300) -> Utility (400)
        parents.insert(200, 100);
        parents.insert(300, 200);
        parents.insert(400, 300);
        // Independent Microsoft Edge browser (500) -> Tab (501)
        parents.insert(501, 500);
        // Cycle guard
        parents.insert(900, 901);
        parents.insert(901, 900);

        assert!(is_descendant_of(200, 100, &parents));
        assert!(is_descendant_of(300, 100, &parents));
        assert!(is_descendant_of(400, 100, &parents));
        assert!(!is_descendant_of(500, 100, &parents));
        assert!(!is_descendant_of(501, 100, &parents));
        assert!(!is_descendant_of(900, 100, &parents));
    }

    #[test]
    fn rejects_software_warp_gpu_luid_and_keeps_real_hardware_gpu() {
        let mut monitored = HashSet::new();
        monitored.insert("luid_0x00000000_0x0000d3c3".to_string()); // RTX 5060
        let mut software = HashSet::new();
        software.insert("luid_0x00000000_0x000105e8".to_string()); // Microsoft Basic Render Driver (WARP)

        let warp_counter = "pid_15452_luid_0x00000000_0x000105e8_phys_0_eng_3_engtype_3d";
        let rtx_counter = "pid_13904_luid_0x00000000_0x0000d3c3_phys_0_eng_0_engtype_3d";
        let igpu_counter = "pid_22222_luid_0x00000000_0x0000aaaa_phys_0_eng_0_engtype_3d";

        assert_eq!(parse_luid_from_gpu_counter(warp_counter), Some("luid_0x00000000_0x000105e8"));
        assert!(!is_monitored_gpu_counter(warp_counter, &monitored, &software));
        assert!(is_monitored_gpu_counter(rtx_counter, &monitored, &software));
        assert!(!is_monitored_gpu_counter(igpu_counter, &monitored, &software));
    }

    #[test]
    fn foreground_wattpulse_does_not_inherit_idle_gpu_or_cpu_baseline_power() {
        // Reproduces live idle desktop: RTX 5060 idling at 14.7W (0% util), CPU RAPL 10W (5% util),
        // WattPulse Dashboard open in foreground (~1% CPU, 0% real GPU after WARP filter).
        let ctx = PowerAttributionContext {
            cpu_w: 10.0,
            gpu_w: 14.7,
            ram_w: 7.0,
            ram_total_mb: 32_768.0,
            total_cpu_time_pct: 5.0,
            total_gpu_pct: 0.5,
            is_fullscreen: false,
        };
        let mut procs = vec![
            ProcAttributionInput {
                app_key: "wattpulse".into(),
                category: "system".into(),
                cpu_pct: 1.0,
                gpu_pct: 0.0,
                ram_mb: 460.0,
                is_fg: true,
            },
            ProcAttributionInput {
                app_key: "antigravity".into(),
                category: "dev".into(),
                cpu_pct: 1.6,
                gpu_pct: 0.2,
                ram_mb: 1500.0,
                is_fg: false,
            },
        ];

        let res = attribute_app_power(&mut procs, &ctx);
        let wp = res[0];
        let ag = res[1];

        // WattPulse has --disable-gpu: zero real GPU watts, and ~1% CPU cannot eat >2W at idle.
        assert_eq!(wp.gpu_w, 0.0, "foreground idle app must not be billed 35% of idle GPU power");
        assert!(wp.total_w < 2.0, "expected WattPulse < 2W at 1% CPU, got {:.2}W", wp.total_w);
        assert!(ag.total_w > wp.total_w, "Antigravity (1.6% CPU + 0.2% GPU) should draw more than WattPulse (1.0% CPU)");
    }

    #[test]
    fn non_game_foreground_window_never_triggers_anticheat_residual_dump() {
        // Reproduces peak 56.4W / live 30.4W spike when WattPulse or ChatGPT is focused while
        // background OS/compiler/DWM activity creates an unattributed CPU/GPU gap.
        let ctx = PowerAttributionContext {
            cpu_w: 38.0,
            gpu_w: 35.0,
            ram_w: 7.0,
            ram_total_mb: 32_768.0,
            total_cpu_time_pct: 32.0,
            total_gpu_pct: 35.0,
            is_fullscreen: false,
        };
        let mut procs = vec![
            ProcAttributionInput {
                app_key: "wattpulse".into(),
                category: "system".into(),
                cpu_pct: 0.9,
                gpu_pct: 0.0,
                ram_mb: 460.0,
                is_fg: true,
            },
            ProcAttributionInput {
                app_key: "antigravity".into(),
                category: "dev".into(),
                cpu_pct: 1.5,
                gpu_pct: 0.3,
                ram_mb: 1500.0,
                is_fg: false,
            },
        ];

        let res = attribute_app_power(&mut procs, &ctx);
        assert_eq!(res[0].gpu_w, 0.0, "WattPulse must not inherit unattributed GPU gap");
        assert!(res[0].total_w < 3.0, "WattPulse must not spike to 30W+ from background gap, got {:.2}W", res[0].total_w);
    }

    #[test]
    fn heavy_game_and_anticheat_fullscreen_game_still_receive_accurate_high_power() {
        // Normal visible heavy game (Black Myth: Wukong)
        let game_ctx = PowerAttributionContext {
            cpu_w: 65.0,
            gpu_w: 155.0,
            ram_w: 8.0,
            ram_total_mb: 32_768.0,
            total_cpu_time_pct: 52.0,
            total_gpu_pct: 98.0,
            is_fullscreen: true,
        };
        let mut game_procs = vec![
            ProcAttributionInput {
                app_key: "black-myth-wukong".into(),
                category: "game".into(),
                cpu_pct: 45.0,
                gpu_pct: 96.0,
                ram_mb: 6000.0,
                is_fg: true,
            },
            ProcAttributionInput {
                app_key: "windows-system".into(),
                category: "system".into(),
                cpu_pct: 2.0,
                gpu_pct: 2.0,
                ram_mb: 300.0,
                is_fg: false,
            },
        ];
        let g_res = attribute_app_power(&mut game_procs, &game_ctx);
        assert!(g_res[0].gpu_w > 120.0 && g_res[0].gpu_w <= 155.0, "expected heavy game GPU 120..155W, got {:.1}W", g_res[0].gpu_w);
        assert!(g_res[0].cpu_w > 40.0 && g_res[0].cpu_w <= 68.0, "expected heavy game CPU 40..68W, got {:.1}W", g_res[0].cpu_w);

        // Kernel anti-cheat fullscreen game hiding its PID CPU/GPU times
        let ac_ctx = PowerAttributionContext {
            cpu_w: 55.0,
            gpu_w: 130.0,
            ram_w: 8.0,
            ram_total_mb: 32_768.0,
            total_cpu_time_pct: 45.0,
            total_gpu_pct: 80.0,
            is_fullscreen: true,
        };
        let mut ac_procs = vec![
            ProcAttributionInput {
                app_key: "valorant".into(),
                category: "game".into(),
                cpu_pct: 0.0,
                gpu_pct: 0.0,
                ram_mb: 3500.0,
                is_fg: true,
            },
            ProcAttributionInput {
                app_key: "windows-system".into(),
                category: "system".into(),
                cpu_pct: 3.0,
                gpu_pct: 2.0,
                ram_mb: 300.0,
                is_fg: false,
            },
        ];
        let ac_res = attribute_app_power(&mut ac_procs, &ac_ctx);
        assert!(ac_res[0].gpu_w > 80.0, "fullscreen anti-cheat game must still recover GPU watts, got {:.1}W", ac_res[0].gpu_w);
        assert!(ac_res[0].cpu_w > 25.0, "fullscreen anti-cheat game must still recover CPU watts, got {:.1}W", ac_res[0].cpu_w);
    }

    #[test]
    fn ram_power_share_does_not_steal_cpu_compile_spikes_for_idle_apps() {
        // Heavy rustc build (80W CPU) while Antigravity is idle at 0% CPU holding 2GB RAM.
        let ctx = PowerAttributionContext {
            cpu_w: 80.0,
            gpu_w: 12.0,
            ram_w: 7.0,
            ram_total_mb: 32_768.0,
            total_cpu_time_pct: 85.0,
            total_gpu_pct: 1.0,
            is_fullscreen: false,
        };
        let mut procs = vec![
            ProcAttributionInput {
                app_key: "rustc".into(),
                category: "dev".into(),
                cpu_pct: 82.0,
                gpu_pct: 0.0,
                ram_mb: 800.0,
                is_fg: false,
            },
            ProcAttributionInput {
                app_key: "antigravity".into(),
                category: "dev".into(),
                cpu_pct: 0.0,
                gpu_pct: 0.0,
                ram_mb: 2048.0,
                is_fg: false,
            },
        ];
        let res = attribute_app_power(&mut procs, &ctx);
        assert!(res[1].total_w < 1.0, "idle app at 0% CPU should not steal CPU spike via RAM share, got {:.2}W", res[1].total_w);
        assert!(res[0].cpu_w > 60.0, "rustc at 82% CPU should receive dominant CPU watts, got {:.2}W", res[0].cpu_w);
    }

    #[test]
    fn attributed_app_watts_strictly_conserve_compute_power_ceiling() {
        let ctx = PowerAttributionContext {
            cpu_w: 65.0,
            gpu_w: 155.0,
            ram_w: 8.0,
            ram_total_mb: 32_768.0,
            total_cpu_time_pct: 60.0,
            total_gpu_pct: 95.0,
            is_fullscreen: true,
        };
        let mut procs = vec![
            ProcAttributionInput {
                app_key: "honkai-star-rail".into(),
                category: "game".into(),
                cpu_pct: 45.0,
                gpu_pct: 90.0,
                ram_mb: 8000.0,
                is_fg: true,
            },
            ProcAttributionInput {
                app_key: "opera".into(),
                category: "browser".into(),
                cpu_pct: 10.0,
                gpu_pct: 4.0,
                ram_mb: 4000.0,
                is_fg: false,
            },
            ProcAttributionInput {
                app_key: "windows-system".into(),
                category: "system".into(),
                cpu_pct: 5.0,
                gpu_pct: 1.0,
                ram_mb: 1000.0,
                is_fg: false,
            },
        ];
        let res = attribute_app_power(&mut procs, &ctx);
        let sum_cpu: f64 = res.iter().map(|r| r.cpu_w).sum();
        let sum_gpu: f64 = res.iter().map(|r| r.gpu_w).sum();
        let sum_total: f64 = res.iter().map(|r| r.total_w).sum();

        assert!(sum_cpu <= ctx.cpu_w + 1e-6, "sum_cpu={sum_cpu} > cpu_w={}", ctx.cpu_w);
        assert!(sum_gpu <= ctx.gpu_w + 1e-6, "sum_gpu={sum_gpu} > gpu_w={}", ctx.gpu_w);
        assert!(sum_total <= ctx.cpu_w + ctx.gpu_w + 1e-6, "sum_total={sum_total} > compute");
        // Under heavy gaming, idle cap (8W CPU + 14W GPU = 22W) preserves >= 85% of compute power
        assert!(sum_total >= (ctx.cpu_w + ctx.gpu_w) - 22.5, "got {sum_total:.1}W");
    }

    #[test]
    fn system_process_information_offsets_and_live_snapshot_read_protected_os_processes() {
        assert_eq!(std::mem::offset_of!(SystemProcessInformation, create_time), 32);
        assert_eq!(std::mem::offset_of!(SystemProcessInformation, user_time), 40);
        assert_eq!(std::mem::offset_of!(SystemProcessInformation, kernel_time), 48);
        assert_eq!(std::mem::offset_of!(SystemProcessInformation, image_name), 56);
        assert_eq!(std::mem::offset_of!(SystemProcessInformation, unique_process_id), 80);
        assert_eq!(std::mem::offset_of!(SystemProcessInformation, inherited_from_unique_process_id), 88);
        assert_eq!(std::mem::offset_of!(SystemProcessInformation, working_set_size), 144);

        let procs = query_system_processes();
        let self_pid = std::process::id();
        let current = procs.get(&self_pid).expect("snapshot must include current test process");
        unsafe {
            let (mut create, mut exit, mut kernel, mut user) = (zeroed(), zeroed(), zeroed(), zeroed());
            GetProcessTimes(GetCurrentProcess(), &mut create, &mut exit, &mut kernel, &mut user).unwrap();
            assert_eq!(current.creation_filetime, Some(ft_to_u64(create)));
        }
        assert!(
            procs.values().any(|p| p.image_name.eq_ignore_ascii_case("dwm.exe") || p.pid == 4),
            "snapshot must capture protected OS processes unelevated"
        );
    }

    #[test]
    fn nvml_sanity_guard_rejects_counter_glitch_spikes() {
        assert!(is_sane_nvml_gpu_watts(12.5, 170.0));
        assert!(is_sane_nvml_gpu_watts(185.0, 170.0));
        assert!(is_sane_nvml_gpu_watts(420.0, 170.0));
        assert!(is_sane_nvml_gpu_watts(600.0, 170.0));
        assert!(!is_sane_nvml_gpu_watts(1_422_000.0, 170.0));
        assert!(!is_sane_nvml_gpu_watts(f64::NAN, 170.0));
        assert!(!is_sane_nvml_gpu_watts(f64::INFINITY, 170.0));
        assert!(!is_sane_nvml_gpu_watts(0.0, 170.0));
        assert!(is_sane_nvml_gpu_watts(950.0, 450.0));
        assert!(!is_sane_nvml_gpu_watts(1250.0, 600.0));
    }

    #[test]
    fn xinput_deadzone_filter_ignores_initial_poll_and_resting_jitter_but_detects_real_input() {
        let base = XInputSnapshot {
            buttons: 0,
            left_trigger: 2,
            right_trigger: 0,
            thumb_lx: 400,
            thumb_ly: -350,
            thumb_rx: 120,
            thumb_ry: -90,
        };
        // First sighting MUST return false so baseline capture never resets idle
        assert!(!is_meaningful_xinput_change(None, &base));

        // Resting analog stick & trigger jitter well below deadzone -> false
        let jitter = XInputSnapshot {
            buttons: 0,
            left_trigger: 10,
            right_trigger: 8,
            thumb_lx: 1900,
            thumb_ly: -2100,
            thumb_rx: -1400,
            thumb_ry: 1200,
        };
        assert!(!is_meaningful_xinput_change(Some(&base), &jitter));

        // Real button press -> true
        let btn = XInputSnapshot {
            buttons: 0x1000, // A button
            ..base
        };
        assert!(is_meaningful_xinput_change(Some(&base), &btn));

        // Real trigger pull (> 12 delta) -> true
        let trig = XInputSnapshot {
            right_trigger: 45,
            ..base
        };
        assert!(is_meaningful_xinput_change(Some(&base), &trig));

        // Real stick deflection (>= 4500 delta from center, or >= 2500 while deflected > 8000) -> true
        let stick = XInputSnapshot {
            thumb_lx: 5200,
            ..base
        };
        assert!(is_meaningful_xinput_change(Some(&base), &stick));

        let held_a = XInputSnapshot {
            thumb_rx: 9500,
            ..base
        };
        let held_b = XInputSnapshot {
            thumb_rx: 12_200,
            ..base
        };
        assert!(is_meaningful_xinput_change(Some(&held_a), &held_b));
    }

    #[test]
    fn nonforced_shutdown_args_never_contain_force_flag_or_delayed_os_timer() {
        assert_eq!(NONFORCED_SHUTDOWN_ARGS, &["/s", "/t", "0"]);
        assert!(!NONFORCED_SHUTDOWN_ARGS.iter().any(|a| a.eq_ignore_ascii_case("/f")));
    }

    #[test]
    fn nvml_pci_info_layout_matches_c_abi() {
        assert_eq!(size_of::<NvmlPciInfo>(), 68);
        assert_eq!(std::mem::offset_of!(NvmlPciInfo, pci_device_id), 28);
        assert_eq!(std::mem::offset_of!(NvmlPciInfo, bus_id), 36);
    }

    #[test]
    fn assemble_nvml_sample_validates_fields_independently() {
        // Power fails (rc != 0), util & temp succeed -> preserves util & temp, watts is None
        let partial = assemble_nvml_sample(
            999,
            0,
            170.0,
            0,
            42,
            0,
            67,
            0,
            2 * 1024 * 1024 * 1024,
            8 * 1024 * 1024 * 1024,
            0,
            2100,
        )
        .expect("valid util & temp must still produce sample");
        assert_eq!(partial.watts, None);
        assert_eq!(partial.util_pct, Some(42.0));
        assert_eq!(partial.temp_c, Some(67.0));
        assert_eq!(partial.vram_used_mb, Some(2048.0));
        assert_eq!(partial.vram_total_mb, Some(8192.0));
        assert_eq!(partial.clock_mhz, Some(2100.0));

        // Power < 50 mW or insane glitch spike -> watts None, temp & util preserved
        let low_mw = assemble_nvml_sample(0, 30, 170.0, 0, 0, 0, 52, 1, 0, 0, 1, 0).unwrap();
        assert_eq!(low_mw.watts, None);
        assert_eq!(low_mw.util_pct, Some(0.0));
        assert_eq!(low_mw.temp_c, Some(52.0));

        let glitch = assemble_nvml_sample(0, 1_500_000_000, 170.0, 0, 88, 0, 74, 1, 0, 0, 1, 0).unwrap();
        assert_eq!(glitch.watts, None);
        assert_eq!(glitch.util_pct, Some(88.0));
        assert_eq!(glitch.temp_c, Some(74.0));

        // Non-zero temp_rc -> temp_c is None (NEVER silent 0.0°C)
        let bad_temp = assemble_nvml_sample(0, 65_000, 170.0, 0, 50, 3, 0, 1, 0, 0, 1, 0).unwrap();
        assert_eq!(bad_temp.watts, Some(65.0));
        assert_eq!(bad_temp.temp_c, None);

        // All core metrics failed -> None
        assert_eq!(assemble_nvml_sample(1, 0, 170.0, 1, 0, 1, 0, 1, 0, 0, 1, 0), None);
    }

    #[test]
    fn selects_best_nvml_device_by_pci_id_then_name_then_vram() {
        let candidates = vec![
            NvmlDeviceCandidate {
                index: 0,
                name: "NVIDIA GeForce GT 1030".into(),
                vram_bytes: 2 * 1024 * 1024 * 1024,
                vendor_id: 0x10DE,
                device_id: 0x1D01,
            },
            NvmlDeviceCandidate {
                index: 1,
                name: "NVIDIA GeForce RTX 5060".into(),
                vram_bytes: 8 * 1024 * 1024 * 1024,
                vendor_id: 0x10DE,
                device_id: 0x2D05,
            },
        ];

        // 1. Exact PCI device_id match wins even if index 0 is another NVIDIA GPU
        assert_eq!(
            select_best_nvml_device_index(&candidates, 0x10DE, 0x2D05, "Different Name"),
            Some(1)
        );
        // 2. Normalized name match when PCI device_id does not match
        assert_eq!(
            select_best_nvml_device_index(&candidates, 0x10DE, 0x9999, "NVIDIA GeForce GT 1030"),
            Some(0)
        );
        // 3. Highest VRAM discrete GPU fallback when neither PCI ID nor name matches
        assert_eq!(
            select_best_nvml_device_index(&candidates, 0x8086, 0x1234, "Intel UHD Graphics"),
            Some(1)
        );
    }

    #[test]
    fn pdh_gpu_aggregation_uses_max_across_engines_and_respects_warmup_and_luid_isolation() {
        let mut monitored = HashSet::new();
        monitored.insert("luid_0x00000000_0x0000aaaa".to_string());
        let mut software = HashSet::new();
        software.insert("luid_0x00000000_0x0000ffff".to_string());

        let items = vec![
            // Same 3D engine across two PIDs -> sums per engine, clamped to 100
            ("pid_100_luid_0x00000000_0x0000aaaa_phys_0_eng_0_engtype_3D".to_string(), 60.0),
            ("pid_200_luid_0x00000000_0x0000aaaa_phys_0_eng_0_engtype_3D".to_string(), 25.0),
            // Distinct Compute engine on same adapter -> takes max(85, 40) = 85, NEVER sums 85 + 40
            ("pid_300_luid_0x00000000_0x0000aaaa_phys_0_eng_1_engtype_Compute".to_string(), 40.0),
            // Software WARP and unmonitored adapter B -> excluded
            ("pid_400_luid_0x00000000_0x0000ffff_phys_0_eng_0_engtype_3D".to_string(), 99.0),
            ("pid_500_luid_0x00000000_0x0000bbbb_phys_0_eng_0_engtype_3D".to_string(), 95.0),
        ];

        // Unwarmed query (< 2 collects) MUST yield None (not Some(0.0))
        let cold = aggregate_pdh_gpu_engines(&items, &monitored, &software, false);
        assert_eq!(cold.gpu_total_pct, None);
        assert!(cold.gpu_3d_by_pid.is_empty());

        // Warmed query aggregates per engine and takes max across distinct engines
        let warm = aggregate_pdh_gpu_engines(&items, &monitored, &software, true);
        assert_eq!(warm.gpu_total_pct, Some(85.0));
        assert!(!warm.gpu_by_pid.contains_key(&400));
        assert!(!warm.gpu_by_pid.contains_key(&500));
        assert_eq!(
            warm.gpu_3d_by_pid,
            HashMap::from([(100, 60.0), (200, 25.0), (500, 95.0)])
        );

        // Real compute-only workload is preserved (not dropped)
        let compute_only = vec![(
            "pid_300_luid_0x00000000_0x0000aaaa_phys_0_eng_1_engtype_Compute".to_string(),
            72.0,
        )];
        let comp = aggregate_pdh_gpu_engines(&compute_only, &monitored, &software, true);
        assert_eq!(comp.gpu_total_pct, Some(72.0));
        assert_eq!(comp.gpu_compute_by_pid, HashMap::from([(300, 72.0)]));
        assert!(comp.gpu_encode_by_pid.is_empty());
        assert_eq!(warm.gpu_compute_by_pid, HashMap::from([(300, 40.0)]));

        // Matched adapter with explicit 0.0% counter -> Some(0.0), whereas no matched counter -> None
        let idle_matched = vec![(
            "pid_100_luid_0x00000000_0x0000aaaa_phys_0_eng_0_engtype_3D".to_string(),
            0.0,
        )];
        let idle = aggregate_pdh_gpu_engines(&idle_matched, &monitored, &software, true);
        assert_eq!(idle.gpu_total_pct, Some(0.0));
        assert_eq!(idle.gpu_3d_by_pid, HashMap::from([(100, 0.0)]));
        let only_other_adapter = vec![(
            "pid_500_luid_0x00000000_0x0000bbbb_phys_0_eng_0_engtype_3D".to_string(),
            85.0,
        )];
        assert_eq!(
            aggregate_pdh_gpu_engines(&only_other_adapter, &monitored, &software, true).gpu_total_pct,
            None
        );
    }

    #[test]
    fn keep_awake_attribution_excludes_decode_processing_and_unmonitored_adapters() {
        let monitored = HashSet::from(["luid_0x00000000_0x0000aaaa".to_string()]);
        let sample = |pid, adapter, engine, kind, pct| {
            (format!("pid_{pid}_luid_0x00000000_{adapter}_phys_0_eng_{engine}_engtype_{kind}"), pct)
        };
        let items = [
            sample(10, "0x0000aaaa", 0, "VideoDecode", 98.0),
            sample(10, "0x0000aaaa", 1, "VideoProcessing", 80.0),
            sample(11, "0x0000aaaa", 2, "VideoEncode", 30.0),
            sample(11, "0x0000aaaa", 3, "VideoEncode", 50.0),
            sample(11, "0x0000aaaa", 4, "Compute", f64::NAN),
            sample(12, "0x0000bbbb", 2, "VideoEncode", 70.0),
        ];
        let result = aggregate_pdh_gpu_engines(&items, &monitored, &HashSet::new(), true);
        assert_eq!(result.gpu_encode_by_pid, HashMap::from([(11, 50.0)]));
        assert!(result.gpu_compute_by_pid.is_empty());
        assert!(result.gpu_by_pid[&10] > 0.0);
    }

    #[test]
    fn cuda_is_attributed_only_as_per_process_compute() {
        let monitored = HashSet::from([
            "luid_0x00000000_0x0000aaaa".to_string(),
            "luid_0x00000000_0x0000ffff".to_string(),
        ]);
        let software = HashSet::from(["luid_0x00000000_0x0000ffff".to_string()]);
        let items = [
            ("pid_10_luid_0x00000000_0x0000aaaa_phys_0_eng_0_engtype_CuDa".into(), 80.0),
            ("pid_11_luid_0x00000000_0x0000aaaa_phys_0_eng_1_engtype_3D".into(), 40.0),
            ("pid_12_luid_0x00000000_0x0000bbbb_phys_0_eng_0_engtype_Cuda".into(), 90.0),
            ("pid_13_luid_0x00000000_0x0000ffff_phys_0_eng_0_engtype_Cuda".into(), 90.0),
        ];
        let result = aggregate_pdh_gpu_engines(&items, &monitored, &software, true);
        assert_eq!(result.gpu_compute_by_pid, HashMap::from([(10, 80.0)]));
        assert_eq!(result.gpu_total_pct, Some(40.0));
    }

    #[test]
    fn recycled_pid_and_partial_pdh_window_cannot_inherit_compute_or_encode() {
        let prior_creation = 0x01dc_7c30_4d7c_c001;
        let window_start = prior_creation + PDH_COMPUTE_CLOCK_TOLERANCE_100NS + 2;
        let mut process = SysProcEntry {
            pid: 77,
            ppid: 10,
            image_name: "BLENDER.EXE".into(),
            creation_filetime: Some(prior_creation),
            total_cpu_100ns: 0,
            ram_mb: 0.0,
        };
        let mut pdh = PdhSample {
            gpu_compute_by_pid: HashMap::from([(77, 90.0)]),
            gpu_encode_by_pid: HashMap::from([(77, 95.0)]),
            compute_window_start: Some(window_start),
            ..Default::default()
        };
        let eligible = compute_process_sample(&process, Some(prior_creation), 0.0, &pdh).unwrap();
        assert_eq!(eligible.creation_filetime.as_deref(), Some("01dc7c304d7cc001"));
        assert_eq!(eligible.gpu_compute_pct, 90.0);
        assert_eq!(eligible.gpu_encode_pct, 95.0);

        process.creation_filetime = Some(prior_creation + 1);
        assert!(compute_process_sample(&process, Some(prior_creation), 0.0, &pdh).is_none());
        let within_clock_margin = window_start - PDH_COMPUTE_CLOCK_TOLERANCE_100NS;
        process.creation_filetime = Some(within_clock_margin);
        assert!(compute_process_sample(&process, Some(within_clock_margin), 0.0, &pdh).is_none());
        process.creation_filetime = Some(window_start);
        for exe in ["blender.exe", "ffmpeg.exe"] {
            process.image_name = exe.into();
            assert!(compute_process_sample(&process, Some(window_start), 0.0, &pdh).is_none());
            process.creation_filetime = Some(window_start + 1);
            assert!(compute_process_sample(&process, Some(window_start + 1), 0.0, &pdh).is_none());
            process.creation_filetime = Some(window_start);
        }
        pdh.compute_window_start = None;
        assert!(compute_process_sample(&process, Some(window_start), 0.0, &pdh).is_none());
        process.image_name = "ollama.exe".into();
        let cpu_only = compute_process_sample(&process, Some(window_start), 12.0, &pdh).unwrap();
        assert_eq!((cpu_only.gpu_compute_pct, cpu_only.gpu_encode_pct), (0.0, 0.0));
        assert!(compute_process_sample(&process, Some(prior_creation), 90.0, &pdh).is_none());
        process.creation_filetime = None;
        assert!(compute_process_sample(&process, None, 90.0, &pdh).is_none());
    }

    #[test]
    fn compute_pdh_window_rejects_wake_and_wall_clock_discontinuities() {
        let before = PdhComputeBoundary {
            utc_filetime: 0x01dc_7c30_4d7c_c001,
            monotonic: Instant::now(),
            wake_epoch: 3,
        };
        let after = PdhComputeBoundary {
            utc_filetime: before.utc_filetime + 15_000_000,
            monotonic: before.monotonic + std::time::Duration::from_millis(1500),
            ..before
        };
        assert_eq!(after.window_start(before), Some(before.utc_filetime));
        for discontinuous in [
            PdhComputeBoundary { wake_epoch: 4, ..after },
            PdhComputeBoundary { utc_filetime: before.utc_filetime - 1, ..after },
            PdhComputeBoundary { utc_filetime: after.utc_filetime + 2_500_001, ..after },
            PdhComputeBoundary {
                utc_filetime: before.utc_filetime + 50_010_000,
                monotonic: before.monotonic + std::time::Duration::from_millis(5001),
                ..before
            },
        ] {
            assert_eq!(discontinuous.window_start(before), None);
        }
    }

    #[test]
    fn synthetic_fallback_sequence_preserves_provenance_and_invalidates_on_reset() {
        let luid_a1 = "luid_0x00000000_0x0000a001".to_string();
        let luid_a2 = "luid_0x00000000_0x0000a002".to_string();
        let luid_b = "luid_0x00000000_0x0000b001".to_string();

        let make_dxgi = |primary_luid: &str| DxgiGpuInfo {
            name: "NVIDIA GeForce RTX 5060".into(),
            vram_gb: 8.0,
            estimated_tdp_w: 150.0,
            primary_vendor_id: 0x10DE,
            primary_device_id: 0x2D05,
            primary_nvidia_luid: Some(primary_luid.to_string()),
            hardware_luids: HashSet::from([primary_luid.to_string(), luid_b.clone()]),
            nvidia_luids: HashSet::from([primary_luid.to_string()]),
            software_luids: HashSet::new(),
        };

        let mut binding = GpuAdapterBinding::new(make_dxgi(&luid_a1), true, 2);
        assert_eq!(binding.monitored_luids, HashSet::from([luid_a1.clone()]));

        // Step 1: Adapter A has valid NVML util = 0% and temp = 67°C, NVML power fails (None),
        // while PDH reports adapter B busy (85%).
        let pdh_step1_items = vec![
            (format!("pid_99_luid_0x00000000_0x0000b001_phys_0_eng_0_engtype_3D"), 85.0),
        ];
        let pdh_step1 = aggregate_pdh_gpu_engines(
            &pdh_step1_items,
            &binding.monitored_luids,
            &binding.dxgi.software_luids,
            binding.pdh_valid_collects >= 2,
        );
        assert_eq!(pdh_step1.gpu_total_pct, None); // Never borrows adapter B

        let nvml_step1 = assemble_nvml_sample(999, 0, 150.0, 0, 0, 0, 67, 1, 0, 0, 1, 0);
        let res1 = resolve_gpu_metrics(
            nvml_step1,
            pdh_step1.gpu_total_pct,
            0.0,
            "NVIDIA GeForce RTX 5060",
            150.0,
            &binding.dxgi,
        );
        assert_eq!(res1.util_pct, Some(0.0));
        assert_eq!(res1.util_source, GpuUtilSource::Nvml);
        assert_eq!(res1.temp_c, 67.0);
        assert_eq!(res1.temp_source, GpuTempSource::Nvml);
        assert!(!res1.sensor_real);
        assert!(res1.details.contains("ước tính công suất"));

        // Step 2: Remove A's NVML util (None) and recreate/reset PDH query (cold warm-up < 2 samples).
        // GPU utilization MUST be unavailable (None / Unavailable), NOT 0%.
        binding.reset_pdh_warmup();
        let warmed_first = binding.record_pdh_collect(true);
        assert!(!warmed_first);
        let pdh_step2_items = vec![
            (format!("pid_10_luid_0x00000000_0x0000a001_phys_0_eng_0_engtype_3D"), 44.0),
            (format!("pid_99_luid_0x00000000_0x0000b001_phys_0_eng_0_engtype_3D"), 85.0),
        ];
        let pdh_step2 = aggregate_pdh_gpu_engines(
            &pdh_step2_items,
            &binding.monitored_luids,
            &binding.dxgi.software_luids,
            warmed_first,
        );
        assert_eq!(pdh_step2.gpu_total_pct, None);
        let nvml_no_util = assemble_nvml_sample(999, 0, 150.0, 1, 0, 0, 67, 1, 0, 0, 1, 0);
        let res2 = resolve_gpu_metrics(
            nvml_no_util,
            pdh_step2.gpu_total_pct,
            0.0,
            "NVIDIA GeForce RTX 5060",
            150.0,
            &binding.dxgi,
        );
        assert_eq!(res2.util_pct, None);
        assert_eq!(res2.util_source, GpuUtilSource::Unavailable);
        assert_eq!(res2.temp_c, 67.0);
        assert_eq!(res2.temp_source, GpuTempSource::Nvml);

        // Step 3: Second valid PDH sample matches adapter A's current LUID -> PdhMatched fallback
        let warmed_second = binding.record_pdh_collect(true);
        assert!(warmed_second);
        let pdh_step3 = aggregate_pdh_gpu_engines(
            &pdh_step2_items,
            &binding.monitored_luids,
            &binding.dxgi.software_luids,
            warmed_second,
        );
        assert_eq!(pdh_step3.gpu_total_pct, Some(44.0));
        let res3 = resolve_gpu_metrics(
            nvml_no_util,
            pdh_step3.gpu_total_pct,
            0.0,
            "NVIDIA GeForce RTX 5060",
            150.0,
            &binding.dxgi,
        );
        assert_eq!(res3.util_pct, Some(44.0));
        assert_eq!(res3.util_source, GpuUtilSource::PdhMatched);

        // Step 4: Adapter reset changes A's LUID (a001 -> a002) and thermal service restarts.
        // Stale LUID identity & PDH warm-up MUST be invalidated; old a001 counters ignored;
        // new a002 requires fresh 2-sample warm-up.
        assert!(binding.refresh_dxgi(make_dxgi(&luid_a2), true));
        assert_eq!(binding.monitored_luids, HashSet::from([luid_a2.clone()]));
        assert_eq!(binding.pdh_valid_collects, 0);

        let warmed_after_reset_1 = binding.record_pdh_collect(true);
        assert!(!warmed_after_reset_1);
        let stale_and_new_items = vec![
            (format!("pid_10_luid_0x00000000_0x0000a001_phys_0_eng_0_engtype_3D"), 99.0),
            (format!("pid_10_luid_0x00000000_0x0000a002_phys_0_eng_0_engtype_3D"), 31.0),
        ];
        assert_eq!(
            aggregate_pdh_gpu_engines(
                &stale_and_new_items,
                &binding.monitored_luids,
                &binding.dxgi.software_luids,
                warmed_after_reset_1
            )
            .gpu_total_pct,
            None
        );

        let warmed_after_reset_2 = binding.record_pdh_collect(true);
        assert!(warmed_after_reset_2);
        let pdh_after_reset = aggregate_pdh_gpu_engines(
            &stale_and_new_items,
            &binding.monitored_luids,
            &binding.dxgi.software_luids,
            warmed_after_reset_2,
        );
        assert_eq!(pdh_after_reset.gpu_total_pct, Some(31.0));

        // Thermal service restart invalidation: stale SHM handle drops and reopens cleanly
        let mut direct: Option<u32> = None;
        let mut shm_handle: Option<u32> = Some(1);
        let recovered = crate::thermal::read_cpu_temp_with_reopen(
            &mut direct,
            &mut shm_handle,
            || true,
            45.0,
            || None,
            |_| None,
            || Some(2),
            |h| {
                if *h == 2 {
                    Some((
                        crate::thermal::CpuTempSample {
                            temp_c: 64.0,
                            tj_max_c: 100.0,
                            source: crate::thermal::SOURCE_INTEL_MSR,
                        },
                        150,
                    ))
                } else {
                    None
                }
            },
        );
        assert_eq!(shm_handle, Some(2));
        assert_eq!(recovered.source, CpuTempSource::ShmIntelMsr);
        assert_eq!(recovered.temp_c, 64.0);
        assert_eq!(recovered.age_ms, Some(150));
    }

    #[test]
    fn pipeline_refresh_runs_before_pdh_sample_and_distinguishes_zero_from_unavailable() {
        let luid_a1 = "luid_0x00000000_0x0000a001".to_string();
        let luid_a2 = "luid_0x00000000_0x0000a002".to_string();
        let luid_b = "luid_0x00000000_0x0000b001".to_string();

        let make_dxgi = |primary_luid: &str| DxgiGpuInfo {
            name: "NVIDIA GeForce RTX 5060".into(),
            vram_gb: 8.0,
            estimated_tdp_w: 150.0,
            primary_vendor_id: 0x10DE,
            primary_device_id: 0x2D05,
            primary_nvidia_luid: Some(primary_luid.to_string()),
            hardware_luids: HashSet::from([primary_luid.to_string(), luid_b.clone()]),
            nvidia_luids: HashSet::from([primary_luid.to_string()]),
            software_luids: HashSet::new(),
        };

        struct MockPipelineState {
            pdh_valid_collects: u64,
            events: Vec<&'static str>,
            sampled_luids: Option<HashSet<String>>,
        }

        let mut binding = GpuAdapterBinding::new(make_dxgi(&luid_a1), true, 2);
        let mut nvml_available = true;
        let mut state = MockPipelineState {
            pdh_valid_collects: 2,
            events: Vec::new(),
            sampled_luids: None,
        };

        // Tick 1: 12s refresh detects LUID change a001 -> a002.
        // Pipeline MUST refresh & reset PDH warm-up BEFORE sampling PDH on the same tick.
        let tick1_items = vec![
            (format!("pid_10_{}_phys_0_eng_0_engtype_3D", luid_a1), 99.0),
            (format!("pid_20_{}_phys_0_eng_0_engtype_3D", luid_b), 85.0),
            (format!("pid_30_{}_phys_0_eng_0_engtype_3D", luid_a2), 42.0),
        ];
        let (refreshed, agg1) = refresh_gpu_binding_and_sample_pdh(
            true,
            &mut binding,
            &mut nvml_available,
            &mut state,
            |st| {
                st.events.push("detect_dxgi");
                make_dxgi(&luid_a2)
            },
            |st, _| {
                st.events.push("reinit_nvml");
                true
            },
            |st| {
                st.events.push("reset_warmup");
                st.pdh_valid_collects = 0;
            },
            |st, monitored, software| {
                st.events.push("sample_pdh");
                st.sampled_luids = Some(monitored.clone());
                st.pdh_valid_collects += 1;
                aggregate_pdh_gpu_engines(&tick1_items, monitored, software, st.pdh_valid_collects >= 2)
            },
        );
        assert!(refreshed);
        assert_eq!(state.events, vec!["detect_dxgi", "reinit_nvml", "reset_warmup", "sample_pdh"]);
        assert_eq!(state.sampled_luids, Some(HashSet::from([luid_a2.clone()])));
        assert_eq!(state.pdh_valid_collects, 1);
        assert_eq!(agg1.gpu_total_pct, None); // Cold 1st sample after reset -> Unavailable, never stale a001/B

        let res1 = resolve_gpu_metrics(None, agg1.gpu_total_pct, 0.0, "", 0.0, &binding.dxgi);
        assert_eq!(res1.util_pct, None);
        assert_eq!(res1.util_source, GpuUtilSource::Unavailable);

        // Tick 2: Warmed up (2nd collect). Adapter A (a002) genuinely idle 0.0%, adapter B busy 85%.
        let tick2_idle_items = vec![
            (format!("pid_20_{}_phys_0_eng_0_engtype_3D", luid_b), 85.0),
            (format!("pid_30_{}_phys_0_eng_0_engtype_3D", luid_a2), 0.0),
        ];
        let (_, agg2) = refresh_gpu_binding_and_sample_pdh(
            false,
            &mut binding,
            &mut nvml_available,
            &mut state,
            |_| unreachable!("no refresh on tick 2"),
            |_, _| unreachable!("no nvml reinit on tick 2"),
            |_| unreachable!("no reset on tick 2"),
            |st, monitored, software| {
                st.pdh_valid_collects += 1;
                aggregate_pdh_gpu_engines(&tick2_idle_items, monitored, software, st.pdh_valid_collects >= 2)
            },
        );
        assert_eq!(agg2.gpu_total_pct, Some(0.0));
        let res2 = resolve_gpu_metrics(None, agg2.gpu_total_pct, 0.0, "", 0.0, &binding.dxgi);
        assert_eq!(res2.util_pct, Some(0.0));
        assert_eq!(res2.util_source, GpuUtilSource::PdhMatched);

        // Tick 3: Warmed up, but only adapter B has counters -> Unavailable (never false 0% or B's 85%)
        let tick3_only_b = vec![(format!("pid_20_{}_phys_0_eng_0_engtype_3D", luid_b), 85.0)];
        let (_, agg3) = refresh_gpu_binding_and_sample_pdh(
            false,
            &mut binding,
            &mut nvml_available,
            &mut state,
            |_| unreachable!(),
            |_, _| unreachable!(),
            |_| unreachable!(),
            |st, monitored, software| {
                st.pdh_valid_collects += 1;
                aggregate_pdh_gpu_engines(&tick3_only_b, monitored, software, st.pdh_valid_collects >= 2)
            },
        );
        assert_eq!(agg3.gpu_total_pct, None);
        let res3 = resolve_gpu_metrics(None, agg3.gpu_total_pct, 0.0, "", 0.0, &binding.dxgi);
        assert_eq!(res3.util_pct, None);
        assert_eq!(res3.util_source, GpuUtilSource::Unavailable);

        // Raw NVML step drops (81 -> 67°C, 76 -> 64°C) pass through without smoothing or clamping
        for (raw_c, expected_c) in [(81u32, 81.0), (67, 67.0), (76, 76.0), (64, 64.0)] {
            let sample = assemble_nvml_sample(0, 110_000, 150.0, 0, 50, 0, raw_c, 1, 0, 0, 1, 0);
            let resolved = resolve_gpu_metrics(sample, None, 0.0, "RTX 5060", 150.0, &binding.dxgi);
            assert_eq!(resolved.temp_c, expected_c);
            assert_eq!(resolved.temp_source, GpuTempSource::Nvml);
        }
    }
}

fn is_sane_nvml_gpu_watts(watts: f64, power_limit_w: f64) -> bool {
    let max_sane_w = (power_limit_w.max(100.0) * 2.5).clamp(600.0, 1200.0);
    watts.is_finite() && watts >= 0.05 && watts <= max_sane_w
}
