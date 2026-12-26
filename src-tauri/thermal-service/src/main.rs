//! Minimal LocalSystem Windows Service (`WattPulseThermal`) that reads CPU package temperature
//! via the signed PawnIO kernel driver and publishes ONLY a 64-byte read-only shared memory struct
//! (`Global\WattPulseCpuTempV1`) so non-admin `WattPulse.exe` displays real CPU °C with zero UAC.
//!
//! Supports `--once` for elevated one-shot CLI diagnostics.

#[cfg(not(target_os = "windows"))]
fn main() {
    eprintln!("wattpulse-thermal is a Windows-only thermal service.");
}

#[cfg(target_os = "windows")]
#[path = "../../src/thermal.rs"]
mod thermal;

#[cfg(target_os = "windows")]
mod win_service {
use std::ffi::{c_void, OsString};
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use windows::core::PWSTR;
use windows::Win32::Foundation::NO_ERROR;
use windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use windows::Win32::System::Services::{
    RegisterServiceCtrlHandlerExW, SetServiceStatus, StartServiceCtrlDispatcherW,
    SERVICE_ACCEPT_SHUTDOWN, SERVICE_ACCEPT_STOP, SERVICE_CONTROL_INTERROGATE,
    SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP, SERVICE_RUNNING, SERVICE_START_PENDING,
    SERVICE_STATUS, SERVICE_STATUS_HANDLE, SERVICE_STOPPED, SERVICE_STOP_PENDING,
    SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, ProcessPowerThrottling, SetPriorityClass, SetProcessInformation,
    BELOW_NORMAL_PRIORITY_CLASS, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
};

use crate::thermal::{PawnIoCpuTempReader, ThermalShmWriter, SOURCE_AMD_F17_SMN, SOURCE_INTEL_MSR};

const SERVICE_NAME: &str = "WattPulseThermal";

static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);
static STATUS_HANDLE_RAW: AtomicUsize = AtomicUsize::new(0);

fn to_wide(s: &str) -> Vec<u16> {
    OsString::from(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn apply_low_footprint() {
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
        let _ = K32EmptyWorkingSet(cur);
    }
}

fn report_service_status(state: u32, exit_code: u32, wait_hint: u32) {
    let raw = STATUS_HANDLE_RAW.load(Ordering::SeqCst);
    if raw == 0 {
        return;
    }
    let controls = if state == SERVICE_RUNNING.0 {
        SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN
    } else {
        0
    };
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: windows::Win32::System::Services::SERVICE_STATUS_CURRENT_STATE(state),
        dwControlsAccepted: controls,
        dwWin32ExitCode: exit_code,
        dwServiceSpecificExitCode: 0,
        dwCheckPoint: 0,
        dwWaitHint: wait_hint,
    };
    unsafe {
        let _ = SetServiceStatus(SERVICE_STATUS_HANDLE(raw as *mut c_void), &status);
    }
}

unsafe extern "system" fn service_ctrl_handler(
    control: u32,
    _event_type: u32,
    _event_data: *mut c_void,
    _context: *mut c_void,
) -> u32 {
    match control {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            STOP_REQUESTED.store(true, Ordering::SeqCst);
            report_service_status(SERVICE_STOP_PENDING.0, 0, 3000);
            NO_ERROR.0
        }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR.0,
        _ => NO_ERROR.0,
    }
}

unsafe extern "system" fn service_main(_argc: u32, _argv: *mut PWSTR) {
    let mut name_w = to_wide(SERVICE_NAME);
    let Ok(handle) = RegisterServiceCtrlHandlerExW(
        windows::core::PCWSTR(name_w.as_mut_ptr()),
        Some(service_ctrl_handler),
        None,
    ) else {
        return;
    };
    STATUS_HANDLE_RAW.store(handle.0 as usize, Ordering::SeqCst);
    report_service_status(SERVICE_START_PENDING.0, 0, 3000);

    apply_low_footprint();
    report_service_status(SERVICE_RUNNING.0, 0, 0);

    run_polling_loop();

    report_service_status(SERVICE_STOPPED.0, 0, 0);
}

fn run_polling_loop() {
    let mut shm = ThermalShmWriter::create().ok();
    let mut reader = PawnIoCpuTempReader::open().ok();
    let mut last_trim = Instant::now();

    while !STOP_REQUESTED.load(Ordering::Relaxed) {
        if shm.is_none() {
            shm = ThermalShmWriter::create().ok();
        }
        if reader.is_none() {
            reader = PawnIoCpuTempReader::open().ok();
        }

        if let (Some(ref mut writer), Some(ref pawn)) = (shm.as_mut(), reader.as_ref()) {
            match pawn.read_temp() {
                Ok(sample) => writer.publish(sample),
                Err(_) => {
                    // Re-open PawnIO on transient driver restart
                    reader = None;
                }
            }
        }

        if last_trim.elapsed().as_secs() >= 120 {
            unsafe {
                let _ = K32EmptyWorkingSet(GetCurrentProcess());
            }
            last_trim = Instant::now();
        }

        // Sleep 1500ms in 150ms slices for instant stop responsiveness
        for _ in 0..10 {
            if STOP_REQUESTED.load(Ordering::Relaxed) {
                break;
            }
            thread::sleep(Duration::from_millis(150));
        }
    }
}

fn run_once() -> i32 {
    match PawnIoCpuTempReader::open() {
        Ok(reader) => {
            if let Some((t, pkg, core)) = reader.debug_raw_intel() {
                println!(
                    "raw_intel target=0x{t:016x} pkg_therm=0x{pkg:016x} core_therm=0x{core:016x}"
                );
            }
            match reader.read_temp() {
                Ok(s) => {
                    let src = match s.source {
                        SOURCE_INTEL_MSR => "IntelMSR",
                        SOURCE_AMD_F17_SMN => "AMDFamily17",
                        _ => "Unknown",
                    };
                    println!("cpu_temp_c={:.1} tj_max_c={:.0} source={}", s.temp_c, s.tj_max_c, src);
                    0
                }
                Err(e) => {
                    eprintln!("READ_ERROR: {e}");
                    2
                }
            }
        }
        Err(e) => {
            eprintln!("OPEN_ERROR: {e}");
            1
        }
    }
}

pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--once") {
        std::process::exit(run_once());
    }
    if args.iter().any(|a| a == "--console") {
        apply_low_footprint();
        run_polling_loop();
        return;
    }

    let mut name_w = to_wide(SERVICE_NAME);
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: PWSTR(name_w.as_mut_ptr()),
            lpServiceProc: Some(service_main),
        },
        unsafe { zeroed() },
    ];
    let _ = unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) };
}
}

#[cfg(target_os = "windows")]
fn main() {
    win_service::run();
}
