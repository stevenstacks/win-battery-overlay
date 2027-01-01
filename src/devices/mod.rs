//! Finds devices and reads their battery.

mod eightbitdo;
mod logitech;
mod windows_bt;
mod wired;

use crate::model::Device;
use hidapi::HidApi;
use windows::{
    core::{GUID, PCWSTR},
    Win32::Devices::DeviceAndDriverInstallation::*,
};

const HID_CLASS: GUID = GUID::from_u128(0x4D1E55B2_F16F_11CF_88CB_001111000030);

/// Keeps the last known values between polls.
#[derive(Default)]
pub struct Scanner {
    logitech: logitech::Reader,
    signature: Vec<String>,
}

/// Order for the overlay: by kind, then by name.
pub fn sort(devices: &mut [Device]) {
    devices.sort_by(|a, b| (a.kind as u8, &a.name, &a.id).cmp(&(b.kind as u8, &b.name, &b.id)));
}

impl Scanner {
    /// Full poll. This sends read queries to HID devices.
    pub fn poll(&mut self) -> Vec<Device> {
        // Before the reads, so a device that joins during them counts as a change.
        self.signature = signature();
        let mut devices = windows_bt::read();
        if let Ok(api) = HidApi::new() {
            devices.extend(self.logitech.read(&api));
            devices.extend(eightbitdo::read(&api));
            devices.extend(wired::read(&api));
        }
        sort(&mut devices);
        devices
    }

    /// Light check without HID writes. True when the device set changed.
    pub fn changed(&self) -> bool {
        signature() != self.signature
    }
}

/// Present HID interface paths. Opens nothing.
fn hid_paths() -> Vec<String> {
    let flags = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
    let mut len = 0u32;
    // SAFETY: valid pointers, and a buffer of the size that Windows asked for.
    unsafe {
        let ok = CM_Get_Device_Interface_List_SizeW(&mut len, &HID_CLASS, PCWSTR::null(), flags);
        if ok != CR_SUCCESS || len == 0 {
            return Vec::new();
        }
        let mut buf = vec![0u16; len as usize];
        if CM_Get_Device_Interface_ListW(&HID_CLASS, PCWSTR::null(), &mut buf, flags) != CR_SUCCESS
        {
            return Vec::new();
        }
        buf.split(|&c| c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
    }
}

/// Connected Bluetooth devices with percent, and present HID paths.
/// A new percent counts as a change.
fn signature() -> Vec<String> {
    let mut sig = windows_bt::connected_ids();
    sig.extend(hid_paths());
    sig.sort();
    sig
}

/// Decides when the light check starts a full poll.
/// A new device is often not ready at once, so one extra poll follows a change.
#[derive(Default)]
pub struct Recheck {
    pending: bool,
}

impl Recheck {
    pub fn poll_now(&mut self, changed: bool) -> bool {
        let poll = changed || self.pending;
        self.pending = changed;
        poll
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Kind, Link};

    fn device(name: &str, kind: Kind) -> Device {
        Device {
            id: name.into(),
            name: name.into(),
            kind,
            link: Link::Wired,
            level: None,
            charging: None,
            stale: false,
        }
    }

    #[test]
    fn sorts_by_kind_then_name() {
        let mut list = vec![
            device("b", Kind::Keyboard),
            device("z", Kind::Controller),
            device("a", Kind::Other),
            device("m", Kind::Headphones),
            device("a", Kind::Controller),
            device("k", Kind::Mouse),
        ];
        sort(&mut list);
        let names: Vec<_> = list.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["a", "z", "m", "k", "b", "a"]);
        assert_eq!(list[5].kind, Kind::Other);
    }

    #[test]
    fn one_extra_poll_after_a_change() {
        let mut r = Recheck::default();
        assert!(!r.poll_now(false));
        assert!(r.poll_now(true));
        assert!(r.poll_now(false));
        assert!(!r.poll_now(false));
        assert!(!r.poll_now(false));
    }

    #[test]
    fn a_new_change_starts_a_new_round() {
        let mut r = Recheck::default();
        assert!(r.poll_now(true));
        assert!(r.poll_now(true));
        assert!(r.poll_now(false));
        assert!(!r.poll_now(false));
    }

    /// Prints the time of one light check. The first call is slower.
    #[test]
    #[ignore]
    fn time_light_check() {
        let scanner = Scanner::default();
        for _ in 0..2 {
            let start = std::time::Instant::now();
            scanner.changed();
            println!("light check {:?}", start.elapsed());
        }
    }
}
