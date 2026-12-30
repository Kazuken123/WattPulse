//! Hardware CPU package temperature telemetry via PawnIO signed kernel modules
//! (`IntelMSR.bin` + `AMDFamily17.bin`), read-only shared memory (`Global\WattPulseCpuTempV1`),
//! and ACPI/PDH fallback.
//!
//! Security model:
//! - `\Device\PawnIO` keeps its official strict SDDL (`D:P(A;;GA;;;SY)(A;;GA;;;BA)`).
//! - The dedicated LocalSystem service `wattpulse-thermal.exe` opens PawnIO read-only,
//!   polls CPU package temperature every 1.5s, and writes a 64-byte seqlock record to
//!   `Global\WattPulseCpuTempV1` with DACL `SYSTEM/Admins: Full, AuthenticatedUsers: Read-Only`.
//! - Standard (non-admin) `WattPulse.exe` reads that 64-byte read-only mapping with zero UAC.

#![allow(dead_code)]
#![cfg(target_os = "windows")]

use std::ffi::{c_void, OsString};
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::ptr::copy_nonoverlapping;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::types::CpuTempSource;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, LocalFree, GENERIC_READ, GENERIC_WRITE, HANDLE, HLOCAL, INVALID_HANDLE_VALUE,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Memory::{
    CreateFileMappingW, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, FILE_MAP_ALL_ACCESS,
    FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READWRITE,
};

const PAWNIO_DEVICE_TYPE: u32 = 41394; // 0xA1B2 (from namazso/PawnIO pawnio_um.h)
const IOCTL_PIO_LOAD_BINARY: u32 = (PAWNIO_DEVICE_TYPE << 16) | (0x821 << 2);
const IOCTL_PIO_EXECUTE_FN: u32 = (PAWNIO_DEVICE_TYPE << 16) | (0x841 << 2);
const FN_NAME_LENGTH: usize = 32;

const MSR_IA32_THERM_STATUS: u64 = 0x0000_019C;
const MSR_IA32_TEMPERATURE_TARGET: u64 = 0x0000_01A2;
const MSR_IA32_PACKAGE_THERM_STATUS: u64 = 0x0000_01B1;
const AMD_F17_THM_TCON_CUR_TMP: u64 = 0x0005_9800;

const INTEL_MSR_MODULE: &[u8] = include_bytes!("../assets/pawnio/IntelMSR.bin");
const AMD_F17_MODULE: &[u8] = include_bytes!("../assets/pawnio/AMDFamily17.bin");

pub const THERMAL_SHM_NAME: &str = r"Global\WattPulseCpuTempV1";
pub const THERMAL_SHM_SIZE: usize = 64;
const SHM_MAGIC: [u8; 8] = *b"WPCT0001";
pub const SHM_STALE_MS: i64 = 12_000;
pub const SHM_WARN_AGE_MS: i64 = 4_000;

pub const SOURCE_NONE: u32 = 0;
pub const SOURCE_INTEL_MSR: u32 = 1;
pub const SOURCE_AMD_F17_SMN: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CpuTempSample {
    pub temp_c: f64,
    pub tj_max_c: f64,
    pub source: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CpuTempReading {
    pub temp_c: f64,
    pub source: CpuTempSource,
    pub age_ms: Option<i64>,
}

impl CpuTempReading {
    pub fn is_package(&self) -> bool {
        self.source.is_package()
    }

    pub fn is_aging(&self) -> bool {
        self.age_ms.map(|age| age >= SHM_WARN_AGE_MS).unwrap_or(false)
    }
}

fn map_direct_source(source: u32) -> CpuTempSource {
    match source {
        SOURCE_INTEL_MSR => CpuTempSource::IntelMsr,
        SOURCE_AMD_F17_SMN => CpuTempSource::AmdSmn,
        _ => CpuTempSource::None,
    }
}

fn map_shm_source(source: u32) -> CpuTempSource {
    match source {
        SOURCE_INTEL_MSR => CpuTempSource::ShmIntelMsr,
        SOURCE_AMD_F17_SMN => CpuTempSource::ShmAmdSmn,
        _ => CpuTempSource::None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpuVendor {
    Intel,
    Amd,
    Other,
}

fn to_wide(s: &str) -> Vec<u16> {
    OsString::from(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

pub fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn detect_cpu_vendor() -> CpuVendor {
    #[cfg(target_arch = "x86_64")]
    {
        let r = std::arch::x86_64::__cpuid(0);
        let mut vendor = [0u8; 12];
        vendor[0..4].copy_from_slice(&r.ebx.to_le_bytes());
        vendor[4..8].copy_from_slice(&r.edx.to_le_bytes());
        vendor[8..12].copy_from_slice(&r.ecx.to_le_bytes());
        match &vendor {
            b"GenuineIntel" => CpuVendor::Intel,
            b"AuthenticAMD" => CpuVendor::Amd,
            _ => CpuVendor::Other,
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        CpuVendor::Other
    }
}

/// Decodes Intel `MSR_IA32_TEMPERATURE_TARGET` (`0x1A2`) bits `[23:16]` -> TjMax in °C.
pub fn decode_intel_tj_max(msr_1a2: u64) -> Option<f64> {
    let tj = ((msr_1a2 >> 16) & 0xFF) as f64;
    if (50.0..=130.0).contains(&tj) {
        Some(tj)
    } else {
        None
    }
}

/// Decodes Intel `MSR_IA32_PACKAGE_THERM_STATUS` (`0x1B1`) or `MSR_IA32_THERM_STATUS` (`0x19C`).
/// Bit 31 is reading-valid; bits `[22:16]` hold digital readout distance below TjMax.
pub fn decode_intel_therm_status(msr_val: u64, tj_max: f64, require_valid_bit: bool) -> Option<f64> {
    if require_valid_bit && (msr_val & 0x8000_0000) == 0 {
        return None;
    }
    let delta = ((msr_val >> 16) & 0x7F) as f64;
    let temp = tj_max - delta;
    if (1.0..=130.0).contains(&temp) {
        Some((temp * 10.0).round() / 10.0)
    } else {
        None
    }
}

/// Decodes AMD Family 17h–1Ah `F17H_M01H_THM_TCON_CUR_TMP` (`SMN 0x00059800`) -> Tctl in °C.
pub fn decode_amd_f17_cur_tmp(smn_val: u32) -> Option<f64> {
    let mut temp = (((smn_val >> 21) & 0x7FF) as f64) * 0.125;
    if (smn_val & 0x0008_0000) != 0 {
        temp -= 49.0;
    }
    if (1.0..=130.0).contains(&temp) {
        Some((temp * 10.0).round() / 10.0)
    } else {
        None
    }
}

/// Decodes a 64-byte shared memory snapshot written by `ThermalShmWriter`, returning
/// both the decoded sample and its non-negative sample age in milliseconds.
pub fn decode_thermal_shm_bytes_with_age(
    buf: &[u8; THERMAL_SHM_SIZE],
    now_ms: i64,
) -> Option<(CpuTempSample, i64)> {
    if buf[0..8] != SHM_MAGIC {
        return None;
    }
    let seq = u64::from_le_bytes(buf[8..16].try_into().ok()?);
    if seq == 0 || (seq & 1) != 0 {
        return None;
    }
    let temp_c = f64::from_le_bytes(buf[16..24].try_into().ok()?);
    let updated_ms = i64::from_le_bytes(buf[24..32].try_into().ok()?);
    let tj_max_c = f64::from_le_bytes(buf[32..40].try_into().ok()?);
    let source = u32::from_le_bytes(buf[40..44].try_into().ok()?);

    if !temp_c.is_finite() || !(1.0..=130.0).contains(&temp_c) {
        return None;
    }
    let raw_age_ms = now_ms.saturating_sub(updated_ms);
    if raw_age_ms > SHM_STALE_MS || raw_age_ms < -60_000 {
        return None;
    }
    let age_ms = raw_age_ms.max(0);
    Some((
        CpuTempSample {
            temp_c: (temp_c * 10.0).round() / 10.0,
            tj_max_c: if tj_max_c.is_finite() && tj_max_c > 0.0 {
                tj_max_c
            } else {
                100.0
            },
            source,
        },
        age_ms,
    ))
}

/// Decodes a 64-byte shared memory snapshot written by `ThermalShmWriter`.
pub fn decode_thermal_shm_bytes(buf: &[u8; THERMAL_SHM_SIZE], now_ms: i64) -> Option<CpuTempSample> {
    decode_thermal_shm_bytes_with_age(buf, now_ms).map(|(sample, _)| sample)
}

pub fn encode_thermal_shm_bytes(
    seq: u64,
    sample: CpuTempSample,
    updated_ms: i64,
) -> [u8; THERMAL_SHM_SIZE] {
    let mut buf = [0u8; THERMAL_SHM_SIZE];
    buf[0..8].copy_from_slice(&SHM_MAGIC);
    buf[8..16].copy_from_slice(&seq.to_le_bytes());
    buf[16..24].copy_from_slice(&sample.temp_c.to_le_bytes());
    buf[24..32].copy_from_slice(&updated_ms.to_le_bytes());
    buf[32..40].copy_from_slice(&sample.tj_max_c.to_le_bytes());
    buf[40..44].copy_from_slice(&sample.source.to_le_bytes());
    buf
}

// ============================================================================
// Direct PawnIO Driver Client (requires SYSTEM / Administrators)
// ============================================================================

pub struct PawnIoCpuTempReader {
    handle: HANDLE,
    vendor: CpuVendor,
    tj_max_c: f64,
}

unsafe impl Send for PawnIoCpuTempReader {}

impl PawnIoCpuTempReader {
    pub fn open() -> Result<Self, String> {
        let vendor = detect_cpu_vendor();
        let module_bytes = match vendor {
            CpuVendor::Intel => INTEL_MSR_MODULE,
            CpuVendor::Amd => AMD_F17_MODULE,
            CpuVendor::Other => return Err("Unsupported CPU vendor for PawnIO MSR/SMN".into()),
        };

        let handle = open_pawnio_device()?;
        if let Err(e) = pawnio_load(handle, module_bytes) {
            unsafe {
                let _ = CloseHandle(handle);
            }
            return Err(format!("Failed to load PawnIO module: {e}"));
        }

        let tj_max_c = if vendor == CpuVendor::Intel {
            pawnio_execute_1(handle, "ioctl_read_msr", MSR_IA32_TEMPERATURE_TARGET)
                .ok()
                .and_then(decode_intel_tj_max)
                .unwrap_or(100.0)
        } else {
            95.0
        };

        Ok(Self {
            handle,
            vendor,
            tj_max_c,
        })
    }

    pub fn read_temp(&self) -> Result<CpuTempSample, String> {
        match self.vendor {
            CpuVendor::Intel => {
                // 1. Prefer Package Thermal Status (MSR 0x1B1) with valid bit checked
                let pkg_msr = pawnio_execute_1(self.handle, "ioctl_read_msr", MSR_IA32_PACKAGE_THERM_STATUS);
                if let Ok(v) = pkg_msr {
                    if let Some(t) = decode_intel_therm_status(v, self.tj_max_c, true) {
                        return Ok(CpuTempSample {
                            temp_c: t,
                            tj_max_c: self.tj_max_c,
                            source: SOURCE_INTEL_MSR,
                        });
                    }
                }
                // 2. Fallback to Core Thermal Status (MSR 0x19C)
                if let Ok(v) = pawnio_execute_1(self.handle, "ioctl_read_msr", MSR_IA32_THERM_STATUS) {
                    if let Some(t) = decode_intel_therm_status(v, self.tj_max_c, true) {
                        return Ok(CpuTempSample {
                            temp_c: t,
                            tj_max_c: self.tj_max_c,
                            source: SOURCE_INTEL_MSR,
                        });
                    }
                }
                // 3. Relaxed 0x1B1 check (some Intel chips leave bit 31 clear on package MSR)
                if let Ok(v) = pkg_msr {
                    if let Some(t) = decode_intel_therm_status(v, self.tj_max_c, false) {
                        return Ok(CpuTempSample {
                            temp_c: t,
                            tj_max_c: self.tj_max_c,
                            source: SOURCE_INTEL_MSR,
                        });
                    }
                }
                Err("Intel thermal MSRs returned no valid reading".into())
            }
            CpuVendor::Amd => {
                let raw = pawnio_execute_1(self.handle, "ioctl_read_smn", AMD_F17_THM_TCON_CUR_TMP)?;
                let t = decode_amd_f17_cur_tmp(raw as u32)
                    .ok_or_else(|| format!("AMD SMN thermal reading out of range: 0x{raw:08x}"))?;
                Ok(CpuTempSample {
                    temp_c: t,
                    tj_max_c: self.tj_max_c,
                    source: SOURCE_AMD_F17_SMN,
                })
            }
            CpuVendor::Other => Err("Unsupported CPU vendor".into()),
        }
    }

    pub fn debug_raw_intel(&self) -> Option<(u64, u64, u64)> {
        if self.vendor != CpuVendor::Intel {
            return None;
        }
        let target = pawnio_execute_1(self.handle, "ioctl_read_msr", MSR_IA32_TEMPERATURE_TARGET).unwrap_or(0);
        let pkg = pawnio_execute_1(self.handle, "ioctl_read_msr", MSR_IA32_PACKAGE_THERM_STATUS).unwrap_or(0);
        let core = pawnio_execute_1(self.handle, "ioctl_read_msr", MSR_IA32_THERM_STATUS).unwrap_or(0);
        Some((target, pkg, core))
    }
}

impl Drop for PawnIoCpuTempReader {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

fn open_pawnio_device() -> Result<HANDLE, String> {
    let paths = [r"\\?\GLOBALROOT\Device\PawnIO", r"\\.\PawnIO"];
    let mut last_err = String::new();
    for path in paths {
        let wide = to_wide(path);
        let res = unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                HANDLE::default(),
            )
        };
        match res {
            Ok(h) if !h.is_invalid() => return Ok(h),
            Ok(_) => last_err = format!("{path}: invalid handle"),
            Err(e) => last_err = format!("{path}: {e}"),
        }
    }
    Err(format!("Unable to open PawnIO device ({last_err})"))
}

fn pawnio_load(handle: HANDLE, blob: &[u8]) -> Result<(), String> {
    let mut returned = 0u32;
    let res = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_PIO_LOAD_BINARY,
            Some(blob.as_ptr() as *const c_void),
            blob.len() as u32,
            None,
            0,
            Some(&mut returned),
            None,
        )
    };
    res.map_err(|e| format!("IOCTL_PIO_LOAD_BINARY failed: {e}"))
}

fn pawnio_execute_1(handle: HANDLE, fn_name: &str, arg0: u64) -> Result<u64, String> {
    let name_bytes = fn_name.as_bytes();
    if name_bytes.len() >= FN_NAME_LENGTH {
        return Err("PawnIO function name too long".into());
    }
    let mut in_buf = [0u8; FN_NAME_LENGTH + 8];
    in_buf[..name_bytes.len()].copy_from_slice(name_bytes);
    in_buf[FN_NAME_LENGTH..FN_NAME_LENGTH + 8].copy_from_slice(&arg0.to_le_bytes());

    let mut out_val = 0u64;
    let mut returned = 0u32;
    let res = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_PIO_EXECUTE_FN,
            Some(in_buf.as_ptr() as *const c_void),
            in_buf.len() as u32,
            Some(&mut out_val as *mut u64 as *mut c_void),
            size_of::<u64>() as u32,
            Some(&mut returned),
            None,
        )
    };
    res.map_err(|e| format!("IOCTL_PIO_EXECUTE_FN({fn_name}) failed: {e}"))?;
    if (returned as usize) < size_of::<u64>() {
        return Err(format!("IOCTL_PIO_EXECUTE_FN({fn_name}) returned {returned} bytes"));
    }
    Ok(out_val)
}

// ============================================================================
// Shared Memory Writer (used ONLY by LocalSystem service wattpulse-thermal.exe)
// ============================================================================

pub struct ThermalShmWriter {
    map_handle: HANDLE,
    view_ptr: *mut u8,
    seq: u64,
}

unsafe impl Send for ThermalShmWriter {}

impl ThermalShmWriter {
    /// Creates `Global\WattPulseCpuTempV1` writable only by SYSTEM/Admins, read-only for Authenticated Users.
    pub fn create() -> Result<Self, String> {
        // SDDL: SYSTEM = Generic All, Built-in Admins = Generic All, Authenticated Users = Generic Read
        let sddl_w = to_wide("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GR;;;AU)");
        let mut sd = PSECURITY_DESCRIPTOR::default();
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(sddl_w.as_ptr()),
                SDDL_REVISION_1,
                &mut sd,
                None,
            )
            .map_err(|e| format!("ConvertStringSecurityDescriptor failed: {e}"))?;
        }

        let sa = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: false.into(),
        };

        let name_w = to_wide(THERMAL_SHM_NAME);
        let map_res = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                Some(&sa),
                PAGE_READWRITE,
                0,
                THERMAL_SHM_SIZE as u32,
                PCWSTR(name_w.as_ptr()),
            )
        };
        unsafe {
            let _ = LocalFree(HLOCAL(sd.0));
        }

        let map_handle = map_res.map_err(|e| format!("CreateFileMappingW failed: {e}"))?;
        let view = unsafe { MapViewOfFile(map_handle, FILE_MAP_ALL_ACCESS, 0, 0, THERMAL_SHM_SIZE) };
        if view.Value.is_null() {
            unsafe {
                let _ = CloseHandle(map_handle);
            }
            return Err("MapViewOfFile failed".into());
        }

        unsafe {
            std::ptr::write_bytes(view.Value as *mut u8, 0, THERMAL_SHM_SIZE);
            copy_nonoverlapping(SHM_MAGIC.as_ptr(), view.Value as *mut u8, 8);
        }

        Ok(Self {
            map_handle,
            view_ptr: view.Value as *mut u8,
            seq: 0,
        })
    }

    pub fn publish(&mut self, sample: CpuTempSample) {
        let now_ms = now_unix_ms();
        unsafe {
            let seq_ptr = self.view_ptr.add(8) as *const AtomicU64;
            // Odd seq = write in progress
            self.seq = self.seq.wrapping_add(1) | 1;
            (*seq_ptr).store(self.seq, Ordering::Release);

            let bytes = encode_thermal_shm_bytes(self.seq.wrapping_add(1), sample, now_ms);
            copy_nonoverlapping(bytes.as_ptr().add(16), self.view_ptr.add(16), THERMAL_SHM_SIZE - 16);

            // Even seq = consistent snapshot committed
            self.seq = self.seq.wrapping_add(1);
            (*seq_ptr).store(self.seq, Ordering::Release);
        }
    }
}

impl Drop for ThermalShmWriter {
    fn drop(&mut self) {
        unsafe {
            if !self.view_ptr.is_null() {
                let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                    Value: self.view_ptr as *mut c_void,
                });
            }
            if !self.map_handle.is_invalid() {
                let _ = CloseHandle(self.map_handle);
            }
        }
    }
}

// ============================================================================
// Read-Only Shared Memory Reader + Unified User-Mode CpuTempReader
// ============================================================================

struct ThermalShmReader {
    map_handle: HANDLE,
    view_ptr: *const u8,
}

unsafe impl Send for ThermalShmReader {}

impl ThermalShmReader {
    fn open() -> Option<Self> {
        let name_w = to_wide(THERMAL_SHM_NAME);
        let map_handle = unsafe {
            OpenFileMappingW(FILE_MAP_READ.0, false, PCWSTR(name_w.as_ptr())).ok()?
        };
        let view = unsafe { MapViewOfFile(map_handle, FILE_MAP_READ, 0, 0, THERMAL_SHM_SIZE) };
        if view.Value.is_null() {
            unsafe {
                let _ = CloseHandle(map_handle);
            }
            return None;
        }
        Some(Self {
            map_handle,
            view_ptr: view.Value as *const u8,
        })
    }

    fn read_with_age(&self) -> Option<(CpuTempSample, i64)> {
        let now_ms = now_unix_ms();
        for _ in 0..4 {
            let mut buf = [0u8; THERMAL_SHM_SIZE];
            unsafe {
                let seq_ptr = self.view_ptr.add(8) as *const AtomicU64;
                let s1 = (*seq_ptr).load(Ordering::Acquire);
                if s1 == 0 || (s1 & 1) != 0 {
                    std::hint::spin_loop();
                    continue;
                }
                copy_nonoverlapping(self.view_ptr, buf.as_mut_ptr(), THERMAL_SHM_SIZE);
                let s2 = (*seq_ptr).load(Ordering::Acquire);
                if s1 != s2 {
                    continue;
                }
                buf[8..16].copy_from_slice(&s1.to_le_bytes());
            }
            return decode_thermal_shm_bytes_with_age(&buf, now_ms);
        }
        None
    }

    fn read(&self) -> Option<CpuTempSample> {
        self.read_with_age().map(|(sample, _)| sample)
    }
}

impl Drop for ThermalShmReader {
    fn drop(&mut self) {
        unsafe {
            if !self.view_ptr.is_null() {
                let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                    Value: self.view_ptr as *mut c_void,
                });
            }
            if !self.map_handle.is_invalid() {
                let _ = CloseHandle(self.map_handle);
            }
        }
    }
}

pub fn read_cpu_temp_with_reopen<D, S, FShouldReconnect, FOpenDirect, FReadDirect, FOpenShm, FReadShm>(
    direct: &mut Option<D>,
    shm: &mut Option<S>,
    should_reconnect: FShouldReconnect,
    pdh_acpi_temp_c: f64,
    mut open_direct: FOpenDirect,
    mut read_direct: FReadDirect,
    mut open_shm: FOpenShm,
    mut read_shm: FReadShm,
) -> CpuTempReading
where
    FShouldReconnect: FnOnce() -> bool,
    FOpenDirect: FnMut() -> Option<D>,
    FReadDirect: FnMut(&D) -> Option<CpuTempSample>,
    FOpenShm: FnMut() -> Option<S>,
    FReadShm: FnMut(&S) -> Option<(CpuTempSample, i64)>,
{
    if let Some(ref p) = direct {
        if let Some(sample) = read_direct(p) {
            let source = map_direct_source(sample.source);
            if source.is_package() {
                return CpuTempReading {
                    temp_c: sample.temp_c,
                    source,
                    age_ms: Some(0),
                };
            }
        }
    }

    if let Some(ref s) = shm {
        if let Some((sample, age_ms)) = read_shm(s) {
            let source = map_shm_source(sample.source);
            if source.is_package() {
                return CpuTempReading {
                    temp_c: sample.temp_c,
                    source,
                    age_ms: Some(age_ms),
                };
            }
        }
    }

    // Periodically retry opening direct PawnIO or reopen SHM (dropping any stale mapping
    // even when `shm.is_some()`, e.g. after `WattPulseThermal` service restart).
    if should_reconnect() {
        if direct.is_none() {
            *direct = open_direct();
        }
        if direct.is_none() {
            *shm = None;
            *shm = open_shm();
        }
        if let Some(ref p) = direct {
            if let Some(sample) = read_direct(p) {
                let source = map_direct_source(sample.source);
                if source.is_package() {
                    return CpuTempReading {
                        temp_c: sample.temp_c,
                        source,
                        age_ms: Some(0),
                    };
                }
            }
        }
        if let Some(ref s) = shm {
            if let Some((sample, age_ms)) = read_shm(s) {
                let source = map_shm_source(sample.source);
                if source.is_package() {
                    return CpuTempReading {
                        temp_c: sample.temp_c,
                        source,
                        age_ms: Some(age_ms),
                    };
                }
            }
        }
    }

    if pdh_acpi_temp_c.is_finite() && (15.0..=125.0).contains(&pdh_acpi_temp_c) {
        return CpuTempReading {
            temp_c: (pdh_acpi_temp_c * 10.0).round() / 10.0,
            source: CpuTempSource::AcpiZone,
            age_ms: None,
        };
    }

    CpuTempReading {
        temp_c: 0.0,
        source: CpuTempSource::None,
        age_ms: None,
    }
}

pub struct CpuTempReader {
    direct_pawnio: Option<PawnIoCpuTempReader>,
    shm: Option<ThermalShmReader>,
    last_reconnect: Instant,
}

impl CpuTempReader {
    pub fn new() -> Self {
        let direct_pawnio = PawnIoCpuTempReader::open().ok();
        let shm = if direct_pawnio.is_none() {
            ThermalShmReader::open()
        } else {
            None
        };
        Self {
            direct_pawnio,
            shm,
            last_reconnect: Instant::now(),
        }
    }

    /// Reads CPU temperature with explicit provenance and sample age.
    /// Priority: (1) direct PawnIO if elevated, (2) `WattPulseThermal` read-only SHM,
    /// (3) PDH ACPI Thermal Zone fallback (explicitly tagged `AcpiZone`, never package).
    pub fn read_detailed(&mut self, pdh_acpi_temp_c: f64) -> CpuTempReading {
        let last_reconnect = &mut self.last_reconnect;
        read_cpu_temp_with_reopen(
            &mut self.direct_pawnio,
            &mut self.shm,
            || {
                if last_reconnect.elapsed().as_secs() >= 10 {
                    *last_reconnect = Instant::now();
                    true
                } else {
                    false
                }
            },
            pdh_acpi_temp_c,
            || PawnIoCpuTempReader::open().ok(),
            |p| p.read_temp().ok(),
            ThermalShmReader::open,
            |s| s.read_with_age(),
        )
    }

    /// Reads CPU temperature in °C and returns whether it is a verified CPU package sensor.
    /// ACPI fallback returns `(temp_c, false)`.
    pub fn read(&mut self, pdh_acpi_temp_c: f64) -> (f64, bool) {
        let reading = self.read_detailed(pdh_acpi_temp_c);
        (reading.temp_c, reading.is_package())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_intel_tj_max_and_package_temperature() {
        // TjMax = 100°C -> bits [23:16] = 0x64
        let msr_1a2 = 0x0064_0000_u64;
        assert_eq!(decode_intel_tj_max(msr_1a2), Some(100.0));
        assert_eq!(decode_intel_tj_max(0), None);

        // Reading Valid (bit 31 = 1), delta = 54°C (0x36 << 16) -> 100 - 54 = 46°C
        let msr_1b1 = 0x8000_0000_u64 | (54_u64 << 16);
        assert_eq!(decode_intel_therm_status(msr_1b1, 100.0, true), Some(46.0));

        // Invalid bit 31 rejected when strict, accepted when relaxed
        let msr_unmarked = 54_u64 << 16;
        assert_eq!(decode_intel_therm_status(msr_unmarked, 100.0, true), None);
        assert_eq!(decode_intel_therm_status(msr_unmarked, 100.0, false), Some(46.0));
    }

    #[test]
    fn decodes_amd_ryzen_smn_temperature_with_and_without_range_offset() {
        // 52.5°C = 420 * 0.125 -> bits [31:21] = 420
        let raw_normal = 420_u32 << 21;
        assert_eq!(decode_amd_f17_cur_tmp(raw_normal), Some(52.5));

        // With range_sel bit 19 set (-49°C offset): raw 812 * 0.125 = 101.5 - 49.0 = 52.5°C
        let raw_offset = (812_u32 << 21) | 0x0008_0000;
        assert_eq!(decode_amd_f17_cur_tmp(raw_offset), Some(52.5));
    }

    #[test]
    fn encodes_and_decodes_shared_memory_and_rejects_stale_or_torn_records() {
        let sample = CpuTempSample {
            temp_c: 47.0,
            tj_max_c: 100.0,
            source: SOURCE_INTEL_MSR,
        };
        let buf = encode_thermal_shm_bytes(4, sample, 1_000_000);
        assert_eq!(decode_thermal_shm_bytes(&buf, 1_001_500), Some(sample));

        // Stale (> 12s old) rejected
        assert_eq!(decode_thermal_shm_bytes(&buf, 1_020_000), None);

        // Odd seq (write in progress) rejected
        let torn = encode_thermal_shm_bytes(5, sample, 1_000_000);
        assert_eq!(decode_thermal_shm_bytes(&torn, 1_000_500), None);
    }

    #[test]
    fn decodes_shm_with_exact_age_and_12s_cutoff_boundary() {
        let sample = CpuTempSample {
            temp_c: 64.2,
            tj_max_c: 100.0,
            source: SOURCE_INTEL_MSR,
        };
        let buf = encode_thermal_shm_bytes(8, sample, 1_000_000);

        // Exact age preserved
        assert_eq!(
            decode_thermal_shm_bytes_with_age(&buf, 1_003_360),
            Some((sample, 3_360))
        );
        // Exact 12_000ms boundary accepted
        assert_eq!(
            decode_thermal_shm_bytes_with_age(&buf, 1_012_000),
            Some((sample, 12_000))
        );
        // 12_001ms rejected as stale
        assert_eq!(decode_thermal_shm_bytes_with_age(&buf, 1_012_001), None);
        // Slight backward clock skew clamped to 0ms within -60s tolerance
        assert_eq!(
            decode_thermal_shm_bytes_with_age(&buf, 999_500),
            Some((sample, 0))
        );
    }

    #[test]
    fn cpu_temp_provenance_tags_and_acpi_fallback_never_claim_package() {
        // Direct Intel MSR
        let mut direct = Some(1u32);
        let mut shm: Option<u32> = None;
        let r_intel = read_cpu_temp_with_reopen(
            &mut direct,
            &mut shm,
            || false,
            45.0,
            || None,
            |_| Some(CpuTempSample { temp_c: 71.0, tj_max_c: 100.0, source: SOURCE_INTEL_MSR }),
            || None,
            |_| None,
        );
        assert_eq!(r_intel.source, CpuTempSource::IntelMsr);
        assert_eq!(r_intel.age_ms, Some(0));
        assert!(r_intel.is_package());
        assert!(!r_intel.is_aging());

        // Direct AMD SMN
        let r_amd = read_cpu_temp_with_reopen(
            &mut direct,
            &mut shm,
            || false,
            45.0,
            || None,
            |_| Some(CpuTempSample { temp_c: 68.5, tj_max_c: 95.0, source: SOURCE_AMD_F17_SMN }),
            || None,
            |_| None,
        );
        assert_eq!(r_amd.source, CpuTempSource::AmdSmn);
        assert_eq!(r_amd.age_ms, Some(0));
        assert!(r_amd.is_package());

        // SHM Intel MSR aging (>= 4s)
        let mut no_direct: Option<u32> = None;
        let mut live_shm = Some(1u32);
        let r_shm_intel = read_cpu_temp_with_reopen(
            &mut no_direct,
            &mut live_shm,
            || false,
            45.0,
            || None,
            |_| None,
            || None,
            |_| Some((CpuTempSample { temp_c: 63.0, tj_max_c: 100.0, source: SOURCE_INTEL_MSR }, 4_500)),
        );
        assert_eq!(r_shm_intel.source, CpuTempSource::ShmIntelMsr);
        assert_eq!(r_shm_intel.age_ms, Some(4_500));
        assert!(r_shm_intel.is_package());
        assert!(r_shm_intel.is_aging());

        // SHM AMD SMN fresh
        let r_shm_amd = read_cpu_temp_with_reopen(
            &mut no_direct,
            &mut live_shm,
            || false,
            45.0,
            || None,
            |_| None,
            || None,
            |_| Some((CpuTempSample { temp_c: 59.0, tj_max_c: 95.0, source: SOURCE_AMD_F17_SMN }, 1_200)),
        );
        assert_eq!(r_shm_amd.source, CpuTempSource::ShmAmdSmn);
        assert_eq!(r_shm_amd.age_ms, Some(1_200));
        assert!(r_shm_amd.is_package());
        assert!(!r_shm_amd.is_aging());

        // ACPI fallback -> AcpiZone, is_package() == false
        let mut empty_shm: Option<u32> = None;
        let r_acpi = read_cpu_temp_with_reopen(
            &mut no_direct,
            &mut empty_shm,
            || false,
            48.24,
            || None,
            |_| None,
            || None,
            |_| None,
        );
        assert_eq!(r_acpi.temp_c, 48.2);
        assert_eq!(r_acpi.source, CpuTempSource::AcpiZone);
        assert_eq!(r_acpi.age_ms, None);
        assert!(!r_acpi.is_package());

        // Invalid ACPI -> None
        let r_none = read_cpu_temp_with_reopen(
            &mut no_direct,
            &mut empty_shm,
            || false,
            0.0,
            || None,
            |_| None,
            || None,
            |_| None,
        );
        assert_eq!(r_none.temp_c, 0.0);
        assert_eq!(r_none.source, CpuTempSource::None);
        assert!(!r_none.is_package());
    }

    #[test]
    fn stale_existing_shm_handle_is_dropped_and_reopened_on_reconnect_interval() {
        let mut direct: Option<u32> = None;
        let mut shm: Option<u32> = Some(1); // stale handle from before service restart
        let mut reopen_count = 0usize;

        // Before reconnect interval: stale handle returns None -> falls back to ACPI without reopening
        let before = read_cpu_temp_with_reopen(
            &mut direct,
            &mut shm,
            || false,
            46.0,
            || None,
            |_| None,
            || {
                reopen_count += 1;
                Some(2)
            },
            |handle| {
                if *handle == 2 {
                    Some((CpuTempSample { temp_c: 69.0, tj_max_c: 100.0, source: SOURCE_INTEL_MSR }, 250))
                } else {
                    None
                }
            },
        );
        assert_eq!(reopen_count, 0);
        assert_eq!(shm, Some(1));
        assert_eq!(before.source, CpuTempSource::AcpiZone);

        // On reconnect interval: even though shm is Some(1), it MUST drop and reopen to handle 2
        let after = read_cpu_temp_with_reopen(
            &mut direct,
            &mut shm,
            || true,
            46.0,
            || None,
            |_| None,
            || {
                reopen_count += 1;
                Some(2)
            },
            |handle| {
                if *handle == 2 {
                    Some((CpuTempSample { temp_c: 69.0, tj_max_c: 100.0, source: SOURCE_INTEL_MSR }, 250))
                } else {
                    None
                }
            },
        );
        assert_eq!(reopen_count, 1);
        assert_eq!(shm, Some(2));
        assert_eq!(after.temp_c, 69.0);
        assert_eq!(after.source, CpuTempSource::ShmIntelMsr);
        assert_eq!(after.age_ms, Some(250));
        assert!(after.is_package());
    }
}
