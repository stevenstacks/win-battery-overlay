//! Wired keyboards. They have no battery data, so `level` is `None`.

use crate::model::{Device, Kind, Link};
use hidapi::{BusType, DeviceInfo, HidApi};
use std::collections::HashSet;

/// Apple's vendor id is shared, so the product string decides.
fn is_wired_keyboard(vendor: u16, product: Option<&str>, bus: BusType) -> bool {
    vendor == 0x05AC
        && matches!(bus, BusType::Usb)
        && product.is_some_and(|p| p.contains("Keychron"))
}

fn device_of(info: &DeviceInfo) -> Device {
    let name = info.product_string().unwrap_or("Keychron").to_string();
    Device {
        id: format!("wired:{:04x}:{:04x}", info.vendor_id(), info.product_id()),
        name,
        kind: Kind::Keyboard,
        link: Link::Wired,
        level: None,
        charging: None,
        stale: false,
    }
}

/// One entry per physical device, not one per HID collection.
pub fn read(api: &HidApi) -> Vec<Device> {
    let mut seen = HashSet::new();
    api.device_list()
        .filter(|i| is_wired_keyboard(i.vendor_id(), i.product_string(), i.bus_type()))
        .map(device_of)
        .filter(|d| seen.insert(d.id.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_keychron_on_usb() {
        assert!(is_wired_keyboard(0x05AC, Some("Keychron Keyboard"), BusType::Usb));
    }

    #[test]
    fn ignores_other_apple_and_bluetooth() {
        assert!(!is_wired_keyboard(0x05AC, Some("Apple Keyboard"), BusType::Usb));
        assert!(!is_wired_keyboard(0x05AC, None, BusType::Usb));
        assert!(!is_wired_keyboard(0x05AC, Some("Keychron Keyboard"), BusType::Bluetooth));
        assert!(!is_wired_keyboard(0x046D, Some("Keychron Keyboard"), BusType::Usb));
    }
}
