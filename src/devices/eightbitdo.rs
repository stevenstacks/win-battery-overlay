//! 8BitDo Ultimate 2 behind its 2.4G dongle.
//! Only one fixed read query is sent. Never add other commands.

use crate::model::{Device, Kind, Link};
use hidapi::{HidApi, HidDevice};
use std::time::{Duration, Instant};

const VENDOR: u16 = 0x2DC8;
const PRODUCT: u16 = 0x310B;
const USAGE_PAGE: u16 = 0xFF7A;
const REPLY_HEAD: [u8; 6] = [0x02, 0x04, 0x04, 0x00, 0x21, 0x01];
const READS: usize = 3;

fn query() -> [u8; 64] {
    let mut out = [0u8; 64];
    out[..7].copy_from_slice(&[0x81, 0x04, 0x21, 0x01, 0x00, 0x00, 0x06]);
    out
}

/// Percent from a reply, or `None` for other packets and bad values.
pub fn parse_percent(packet: &[u8]) -> Option<u8> {
    if packet.len() < 19 || packet[..6] != REPLY_HEAD {
        return None;
    }
    Some(packet[18]).filter(|&p| p <= 100)
}

/// Median of the values. The pad is noisy by up to 4 points.
pub fn median(values: &[u8]) -> Option<u8> {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    sorted.get(sorted.len() / 2).copied()
}

fn read_once(dev: &HidDevice) -> Option<u8> {
    dev.write(&query()).ok()?;
    let end = Instant::now() + Duration::from_millis(500);
    let mut buf = [0u8; 64];
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        let n = dev.read_timeout(&mut buf, left.as_millis().max(1) as i32).ok()?;
        if n == 0 {
            return None;
        }
        if let Some(p) = parse_percent(&buf[..n]) {
            return Some(p);
        }
    }
    None
}

/// `None` means the pad is off or on the cable.
pub fn read(api: &HidApi) -> Option<Device> {
    let info = api.device_list().find(|i| {
        i.vendor_id() == VENDOR && i.product_id() == PRODUCT && i.usage_page() == USAGE_PAGE
    })?;
    let dev = info.open_device(api).ok()?;
    let values: Vec<u8> = (0..READS).filter_map(|_| read_once(&dev)).collect();
    let level = median(&values)?;
    Some(Device {
        id: format!("dongle:{VENDOR:04x}:{PRODUCT:04x}"),
        name: "8BitDo Ultimate 2".into(),
        kind: Kind::Controller,
        link: Link::Dongle,
        level: Some(level),
        charging: None,
        stale: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn real_reply() -> Vec<u8> {
        let mut p = vec![
            0x02, 0x04, 0x04, 0x00, 0x21, 0x01, 0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x27, 0x66,
            0x00, 0x00, 0x00, 0x01,
        ];
        p.resize(64, 0);
        p
    }

    #[test]
    fn parses_real_reply() {
        assert_eq!(parse_percent(&real_reply()), Some(39));
    }

    #[test]
    fn rejects_values_over_100() {
        let mut p = real_reply();
        p[18] = 101;
        assert_eq!(parse_percent(&p), None);
    }

    #[test]
    fn rejects_unrelated_packets() {
        assert_eq!(parse_percent(&[0x10, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00]), None);
        let mut p = real_reply();
        p[4] = 0x22;
        assert_eq!(parse_percent(&p), None);
        assert_eq!(parse_percent(&[0x02, 0x04, 0x04, 0x00, 0x21, 0x01]), None);
        assert_eq!(parse_percent(&[]), None);
    }

    #[test]
    fn query_bytes() {
        let q = query();
        assert_eq!(q.len(), 64);
        assert_eq!(&q[..8], &[0x81, 0x04, 0x21, 0x01, 0x00, 0x00, 0x06, 0x00]);
        assert!(q[7..].iter().all(|&b| b == 0));
    }

    #[test]
    fn median_of_noisy_reads() {
        assert_eq!(median(&[39, 43, 37]), Some(39));
        assert_eq!(median(&[40]), Some(40));
        assert_eq!(median(&[40, 42]), Some(42));
        assert_eq!(median(&[]), None);
    }
}
