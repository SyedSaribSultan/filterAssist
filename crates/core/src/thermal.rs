//! What the machine tells us about heat and power, without needing administrator rights.
//!
//! - macOS: the system's own thermal pressure level and low-power mode (public NSProcessInfo readings).
//! - Linux: temperatures from /sys/class/thermal.
//! - Windows: no dependable heat reading without admin rights or vendor drivers; only power state.
//!   On every platform the pacer also watches the model's own speed, which drops when a machine throttles.

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Heat { Normal = 0, Warm = 1, Hot = 2, Critical = 3 }

impl Heat {
    pub fn label(self) -> &'static str {
        match self { Heat::Normal => "normal", Heat::Warm => "warm", Heat::Hot => "hot", Heat::Critical => "critical" }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Reading {
    /// None when this system offers no heat reading.
    pub heat: Option<Heat>,
    /// Where the heat reading came from, for diagnostics.
    pub source: &'static str,
    pub on_battery: bool,
    pub low_power: bool,
}

pub fn read() -> Reading { imp::read() }

#[cfg(target_os = "macos")]
mod imp {
    use super::{Heat, Reading};
    use std::ffi::{c_char, c_void};

    #[link(name = "Foundation", kind = "framework")]
    extern "C" {}
    #[link(name = "objc")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
    }

    /// [NSProcessInfo processInfo], then thermalState (0 nominal .. 3 critical) and isLowPowerModeEnabled.
    fn process_info() -> Option<(i64, bool)> {
        unsafe {
            let class = objc_getClass(c"NSProcessInfo".as_ptr());
            if class.is_null() { return None; }
            let send_obj: extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void = std::mem::transmute(objc_msgSend as *const c_void);
            let send_int: extern "C" fn(*mut c_void, *mut c_void) -> i64 = std::mem::transmute(objc_msgSend as *const c_void);
            let send_bool: extern "C" fn(*mut c_void, *mut c_void) -> u8 = std::mem::transmute(objc_msgSend as *const c_void);
            let info = send_obj(class, sel_registerName(c"processInfo".as_ptr()));
            if info.is_null() { return None; }
            let state = send_int(info, sel_registerName(c"thermalState".as_ptr()));
            let low = send_bool(info, sel_registerName(c"isLowPowerModeEnabled".as_ptr())) != 0;
            Some((state, low))
        }
    }

    pub fn read() -> Reading {
        let info = process_info();
        let heat = info.map(|(s, _)| match s { 0 => Heat::Normal, 1 => Heat::Warm, 2 => Heat::Hot, _ => Heat::Critical });
        let batt = crate::util::run("pmset", &["-g", "batt"], std::time::Duration::from_secs(5));
        Reading { heat, source: "macOS thermal state", on_battery: String::from_utf8_lossy(&batt.stdout).contains("Battery Power"), low_power: info.map(|(_, l)| l).unwrap_or(false) }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::{Heat, Reading};
    use std::fs;

    pub fn read() -> Reading {
        let mut hottest: Option<f64> = None;
        if let Ok(zones) = fs::read_dir("/sys/class/thermal") {
            for z in zones.flatten() {
                if !z.file_name().to_string_lossy().starts_with("thermal_zone") { continue; }
                if let Some(t) = fs::read_to_string(z.path().join("temp")).ok().and_then(|s| s.trim().parse::<f64>().ok()) {
                    let c = t / 1000.0;
                    if (1.0..150.0).contains(&c) { hottest = Some(hottest.map_or(c, |h: f64| h.max(c))); }
                }
            }
        }
        let heat = hottest.map(|c| if c >= 95.0 { Heat::Critical } else if c >= 87.0 { Heat::Hot } else if c >= 78.0 { Heat::Warm } else { Heat::Normal });
        let mut on_battery = false;
        if let Ok(supplies) = fs::read_dir("/sys/class/power_supply") {
            for s in supplies.flatten() {
                let read = |f: &str| fs::read_to_string(s.path().join(f)).unwrap_or_default().trim().to_string();
                if read("type") == "Battery" && read("status") == "Discharging" { on_battery = true; }
            }
        }
        Reading { heat, source: "Linux thermal zones", on_battery, low_power: false }
    }
}

#[cfg(windows)]
mod imp {
    use super::Reading;

    #[repr(C)]
    #[derive(Default)]
    struct SystemPowerStatus { ac_line_status: u8, battery_flag: u8, battery_life_percent: u8, system_status_flag: u8, battery_life_time: u32, battery_full_life_time: u32 }
    #[link(name = "kernel32")]
    extern "system" { fn GetSystemPowerStatus(status: *mut SystemPowerStatus) -> i32; }

    pub fn read() -> Reading {
        let mut s = SystemPowerStatus::default();
        let ok = unsafe { GetSystemPowerStatus(&mut s) } != 0;
        Reading { heat: None, source: "none (Windows gives no heat reading without admin rights)", on_battery: ok && s.ac_line_status == 0, low_power: ok && s.system_status_flag == 1 }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
mod imp {
    pub fn read() -> super::Reading { super::Reading { heat: None, source: "none", on_battery: false, low_power: false } }
}
