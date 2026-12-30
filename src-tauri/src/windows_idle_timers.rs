use crate::types::{WindowsIdleTimeouts, WindowsIdleTimers};
use windows::core::{w, GUID};
use windows::Win32::Foundation::{LocalFree, ERROR_SUCCESS, HLOCAL};
use windows::Win32::System::Power::{
    GetSystemPowerStatus, PowerGetActiveScheme, PowerReadACValueIndex, PowerReadDCValueIndex,
    PowerReadFriendlyName, SYSTEM_POWER_STATUS,
};
use windows::Win32::System::SystemServices::{
    GUID_ALLOW_SYSTEM_REQUIRED, GUID_SLEEP_SUBGROUP, GUID_STANDBY_TIMEOUT,
    GUID_UNATTEND_SLEEP_TIMEOUT, GUID_VIDEO_POWERDOWN_TIMEOUT, GUID_VIDEO_SUBGROUP,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

pub fn read() -> Option<WindowsIdleTimers> {
    let mut scheme = std::ptr::null_mut();
    let scheme = unsafe {
        if PowerGetActiveScheme(None, &mut scheme) != ERROR_SUCCESS || scheme.is_null() {
            return None;
        }
        let value = *scheme;
        let _ = LocalFree(HLOCAL(scheme.cast()));
        value
    };
    let mut power = SYSTEM_POWER_STATUS::default();
    let plugged_in = if unsafe { GetSystemPowerStatus(&mut power).is_ok() } {
        match power.ACLineStatus {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    } else {
        None
    };
    let settings = |ac| WindowsIdleTimeouts {
        display_sec: index(
            ac,
            &scheme,
            &GUID_VIDEO_SUBGROUP,
            &GUID_VIDEO_POWERDOWN_TIMEOUT,
        ),
        normal_sleep_sec: index(ac, &scheme, &GUID_SLEEP_SUBGROUP, &GUID_STANDBY_TIMEOUT),
        unattended_sleep_sec: index(
            ac,
            &scheme,
            &GUID_SLEEP_SUBGROUP,
            &GUID_UNATTEND_SLEEP_TIMEOUT,
        ),
    };
    Some(WindowsIdleTimers {
        scheme: friendly_name(&scheme),
        plugged_in,
        ac: settings(true),
        dc: settings(false),
        ac_system_required: index(
            true,
            &scheme,
            &GUID_SLEEP_SUBGROUP,
            &GUID_ALLOW_SYSTEM_REQUIRED,
        )
        .map(|value| value != 0),
    })
}

fn index(ac: bool, scheme: &GUID, subgroup: &GUID, setting: &GUID) -> Option<u32> {
    let mut value = 0;
    let ok = unsafe {
        if ac {
            PowerReadACValueIndex(
                None,
                Some(scheme),
                Some(subgroup),
                Some(setting),
                &mut value,
            ) == ERROR_SUCCESS
        } else {
            PowerReadDCValueIndex(
                None,
                Some(scheme),
                Some(subgroup),
                Some(setting),
                &mut value,
            ) == 0
        }
    };
    ok.then_some(value)
}

fn friendly_name(scheme: &GUID) -> Option<String> {
    let mut bytes = 0;
    unsafe {
        let _ = PowerReadFriendlyName(None, Some(scheme), None, None, None, &mut bytes);
    }
    if bytes == 0 || bytes > 4096 || bytes % 2 != 0 {
        return None;
    }
    let mut name = vec![0u16; (bytes / 2) as usize];
    let result = unsafe {
        PowerReadFriendlyName(
            None,
            Some(scheme),
            None,
            None,
            Some(name.as_mut_ptr().cast()),
            &mut bytes,
        )
    };
    (result == ERROR_SUCCESS).then(|| {
        String::from_utf16_lossy(&name)
            .trim_end_matches('\0')
            .to_owned()
    })
}

pub fn open_settings() -> bool {
    // Invoke a fixed system URI. User input and power-plan values never reach the shell.
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            w!("ms-settings:powersleep"),
            None,
            None,
            SW_SHOWNORMAL,
        )
        .0 as isize
            > 32
    }
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "reads the active Windows power plan without modifying it"]
    fn active_power_plan_exposes_separate_timers() {
        let timers = super::read().expect("active scheme");
        assert!(timers.ac.display_sec.is_some());
        assert!(timers.ac.normal_sleep_sec.is_some());
        assert!(timers.ac.unattended_sleep_sec.is_some());
        println!("{}", serde_json::to_string(&timers).unwrap());
    }
}
