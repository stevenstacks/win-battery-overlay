//! Bluetooth devices from the Windows device tree. No radio traffic.

use crate::model::{Device, Kind, Link};
use std::collections::HashMap;
use windows::{
    core::{w, GUID, PCWSTR},
    Win32::{
        Devices::DeviceAndDriverInstallation::*, Devices::Properties::DEVPROPTYPE,
        Foundation::DEVPROPKEY,
    },
};

const ENUMERATORS: [PCWSTR; 2] = [w!("BTHENUM"), w!("BTHLE")];

const BATTERY: DEVPROPKEY =
    DEVPROPKEY { fmtid: GUID::from_u128(0x104EA319_6EE2_4701_BD47_8DDBF425BBE5), pid: 2 };
const CONNECTED: DEVPROPKEY =
    DEVPROPKEY { fmtid: GUID::from_u128(0x83DA6326_97A6_4088_9453_A1923F573B29), pid: 15 };
const FRIENDLY_NAME: DEVPROPKEY =
    DEVPROPKEY { fmtid: GUID::from_u128(0xA45C254E_DF1C_4EFD_8020_67D146A850E0), pid: 14 };
const CLASS_OF_DEVICE: DEVPROPKEY =
    DEVPROPKEY { fmtid: GUID::from_u128(0x2BD67D8B_8BEB_48D5_87E0_6CDA3428040A), pid: 10 };

/// Bluetooth address in lower case hex, taken from an instance id.
/// The address is the last 12 digit hex token, after any service GUID.
pub fn address_of(instance_id: &str) -> Option<String> {
    instance_id
        .split(|c: char| !c.is_ascii_alphanumeric())
        .rfind(|t| t.len() == 12 && t.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase)
}

/// Kind from the 24 bit Bluetooth class of device.
pub fn kind_from_class(class: u32) -> Option<Kind> {
    let minor = (class >> 2) & 0x3F;
    match (class >> 8) & 0x1F {
        0x04 => Some(Kind::Headphones),
        0x05 => match (minor >> 4, minor & 0x0F) {
            (_, 1) | (_, 2) => Some(Kind::Controller),
            (1, _) => Some(Kind::Keyboard),
            (2, _) => Some(Kind::Mouse),
            _ => Some(Kind::Other),
        },
        _ => None,
    }
}

/// Kind from the service GUID in a child node id.
pub fn kind_from_service(instance_id: &str) -> Option<Kind> {
    let id = instance_id.to_ascii_uppercase();
    // Headset, hands free, A2DP sink and audio sink profiles.
    ["{0000111E-", "{0000111F-", "{0000110B-", "{00001108-", "{0000110A-"]
        .iter()
        .any(|guid| id.contains(guid))
        .then_some(Kind::Headphones)
}

fn id_list(enumerator: PCWSTR) -> Vec<String> {
    let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    let mut len = 0u32;
    // SAFETY: plain calls with valid pointers and a buffer of the asked size.
    unsafe {
        if CM_Get_Device_ID_List_SizeW(&mut len, enumerator, flags) != CR_SUCCESS || len == 0 {
            return Vec::new();
        }
        let mut buf = vec![0u16; len as usize];
        if CM_Get_Device_ID_ListW(enumerator, &mut buf, flags) != CR_SUCCESS {
            return Vec::new();
        }
        buf.split(|&c| c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
    }
}

fn property(node: u32, key: &DEVPROPKEY) -> Option<Vec<u8>> {
    let mut kind = DEVPROPTYPE(0);
    let mut size = 0u32;
    // SAFETY: the first call only asks for the size.
    unsafe {
        CM_Get_DevNode_PropertyW(node, key, &mut kind, None, &mut size, 0);
        if size == 0 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        let ok =
            CM_Get_DevNode_PropertyW(node, key, &mut kind, Some(buf.as_mut_ptr()), &mut size, 0);
        (ok == CR_SUCCESS).then_some(buf)
    }
}

fn locate(instance_id: &str) -> Option<u32> {
    let wide: Vec<u16> = instance_id.encode_utf16().chain([0]).collect();
    let mut node = 0u32;
    // SAFETY: `wide` ends with a null.
    let ok =
        unsafe { CM_Locate_DevNodeW(&mut node, PCWSTR(wide.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) };
    (ok == CR_SUCCESS).then_some(node)
}

fn utf16(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|&c| u16::from_le_bytes(c)).collect();
    String::from_utf16_lossy(&units).trim_end_matches('\0').to_string()
}

#[derive(Default)]
struct Entry {
    name: Option<String>,
    connected: bool,
    level: Option<u8>,
    kind: Option<Kind>,
    class_kind: Option<Kind>,
}

fn entries() -> HashMap<String, Entry> {
    let mut map: HashMap<String, Entry> = HashMap::new();
    for enumerator in ENUMERATORS {
        for id in id_list(enumerator) {
            let Some(address) = address_of(&id) else { continue };
            let Some(node) = locate(&id) else { continue };
            let entry = map.entry(address).or_default();
            if id.to_ascii_uppercase().contains("\\DEV_") {
                // A dual-mode device has a DEV_ node in both trees.
                entry.name =
                    entry.name.take().or_else(|| property(node, &FRIENDLY_NAME).map(|b| utf16(&b)));
                entry.connected |= property(node, &CONNECTED)
                    .is_some_and(|b| b.first() == Some(&0xFF) || b.first() == Some(&1));
                let class_kind = property(node, &CLASS_OF_DEVICE)
                    .filter(|b| b.len() >= 4)
                    .and_then(|b| kind_from_class(u32::from_le_bytes([b[0], b[1], b[2], b[3]])));
                entry.class_kind = entry.class_kind.or(class_kind);
            } else if entry.kind.is_none() {
                entry.kind = kind_from_service(&id);
            }
            if let Some(b) = property(node, &BATTERY) {
                if let Some(&p) = b.first().filter(|&&p| p <= 100) {
                    entry.level = Some(p);
                }
            }
        }
    }
    map
}

/// Connected Bluetooth devices. A device with no percent has `level` `None`.
pub fn read() -> Vec<Device> {
    let mut out: Vec<Device> = entries()
        .into_iter()
        .filter(|(_, e)| e.connected)
        .map(|(address, e)| Device {
            id: format!("bt:{address}"),
            name: e.name.filter(|n| !n.is_empty()).unwrap_or_else(|| "Bluetooth device".into()),
            kind: e.class_kind.or(e.kind).unwrap_or(Kind::Other),
            link: Link::Bluetooth,
            level: e.level,
            charging: None,
            stale: false,
        })
        .collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// Connected devices as `address=percent`. Cheap check for the light poll.
pub fn connected_ids() -> Vec<String> {
    let mut ids: Vec<String> = entries()
        .into_iter()
        .filter(|(_, e)| e.connected)
        .map(|(a, e)| format!("{a}={}", e.level.map_or(-1, i32::from)))
        .collect();
    ids.sort();
    ids
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_after_guid() {
        let id = "BTHENUM\\{0000111E-0000-1000-8000-00805F9B34FB}_VID&0001005D_PID&0001\\7&1A2B3C&0&AABBCCDDEEFF_C00000000";
        assert_eq!(address_of(id).as_deref(), Some("aabbccddeeff"));
    }

    #[test]
    fn address_of_dev_nodes() {
        assert_eq!(
            address_of("BTHENUM\\DEV_AABBCCDDEEFF\\7&1A2B3C&0&BLUETOOTHDEVICE_AABBCCDDEEFF")
                .as_deref(),
            Some("aabbccddeeff")
        );
        assert_eq!(
            address_of("BTHLE\\DEV_112233445566\\8&1&0&112233445566").as_deref(),
            Some("112233445566")
        );
        assert_eq!(address_of("USB\\VID_046D&PID_C548\\5&1"), None);
    }

    #[test]
    fn class_of_device() {
        assert_eq!(kind_from_class(0x240404), Some(Kind::Headphones));
        assert_eq!(kind_from_class(0x002508), Some(Kind::Controller));
        assert_eq!(kind_from_class(0x002580), Some(Kind::Mouse));
        assert_eq!(kind_from_class(0x002540), Some(Kind::Keyboard));
        assert_eq!(kind_from_class(0x00010C), None);
    }

    #[test]
    fn service_guid() {
        let id =
            "BTHENUM\\{0000110B-0000-1000-8000-00805f9b34fb}_VID&1\\7&1&0&AABBCCDDEEFF_C00000000";
        assert_eq!(kind_from_service(id), Some(Kind::Headphones));
        assert_eq!(kind_from_service("BTHENUM\\{00001124-0000-1000-8000-00805f9b34fb}\\1"), None);
    }
}
