//! Logitech devices behind a Unifying or Bolt style receiver, HID++ 2.0.
//! Only read queries are sent: root feature lookup, battery, name, type.

use crate::model::{Device, Kind, Link};
use hidapi::{HidApi, HidDevice};
use std::time::{Duration, Instant};

const VENDOR: u16 = 0x046D;
const PRODUCT: u16 = 0xC548;
const USAGE_PAGE: u16 = 0xFF00;
/// Not a common default, so Options+ replies do not match.
const SOFTWARE_ID: u8 = 0x6;
const SLOTS: std::ops::RangeInclusive<u8> = 1..=6;
const FORGET_AFTER: Duration = Duration::from_secs(30 * 60);
/// A sleeping mouse needs time to wake and answer the first query.
const WAKE_WAIT: Duration = Duration::from_millis(1500);
const REPLY_WAIT: Duration = Duration::from_millis(500);

const FEATURE_BATTERY_UNIFIED: u16 = 0x1004;
const FEATURE_BATTERY_LEGACY: u16 = 0x1000;
const FEATURE_NAME: u16 = 0x0005;

#[derive(Debug, PartialEq, Eq)]
pub enum Reply<'a> {
    Data(&'a [u8]),
    Error(u8),
}

/// Request packet. Short reports are 7 bytes, id 0x10.
pub fn request(slot: u8, index: u8, function: u8, params: [u8; 3]) -> [u8; 7] {
    let [a, b, c] = params;
    [0x10, slot, index, (function << 4) | SOFTWARE_ID, a, b, c]
}

/// Accepts a reply only when slot, feature index, function and software id match.
pub fn parse_reply(packet: &[u8], slot: u8, index: u8, function: u8) -> Option<Reply<'_>> {
    if packet.len() < 7 || !matches!(packet[0], 0x10 | 0x11) || packet[1] != slot {
        return None;
    }
    let tag = (function << 4) | SOFTWARE_ID;
    match packet[2] {
        // HID++ 1.0 and 2.0 error reports.
        0x8F | 0xFF if packet[3] == index && packet[4] == tag => Some(Reply::Error(packet[5])),
        i if i == index && packet[3] == tag => Some(Reply::Data(&packet[4..])),
        _ => None,
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct Battery {
    pub level: Option<u8>,
    pub charging: bool,
}

/// Unified battery status, feature 0x1004, function 1.
pub fn parse_unified(data: &[u8]) -> Option<Battery> {
    let (&percent, &flags, &status) = (data.first()?, data.get(1)?, data.get(2)?);
    if percent > 100 || status > 4 {
        return None;
    }
    // Percent 0 with a good or full flag means the device does not report it.
    let unknown = percent == 0 && flags & 0b1100 != 0;
    Some(Battery { level: (!unknown).then_some(percent), charging: matches!(status, 1..=3) })
}

/// Legacy battery status, feature 0x1000, function 0.
pub fn parse_legacy(data: &[u8]) -> Option<Battery> {
    let (&percent, &status) = (data.first()?, data.get(2)?);
    if percent > 100 || status > 6 {
        return None;
    }
    Some(Battery { level: Some(percent), charging: matches!(status, 1..=4) })
}

pub fn kind_from_type(code: u8) -> Kind {
    match code {
        0 | 2 => Kind::Keyboard,
        3..=5 => Kind::Mouse,
        8 => Kind::Headphones,
        11 | 12 => Kind::Controller,
        _ => Kind::Other,
    }
}

enum Answer {
    Data(Vec<u8>),
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Unified(u8),
    Legacy(u8),
}

struct Slot {
    source: Source,
    name: String,
    kind: Kind,
    last: Battery,
    last_seen: Instant,
    stale: bool,
}

/// Keeps feature indexes and last values between polls.
#[derive(Default)]
pub struct Reader {
    slots: [Option<Slot>; 6],
}

struct Channel {
    short: HidDevice,
    long: Option<HidDevice>,
}

impl Channel {
    /// Drops old replies, so a late answer is never taken for a new one.
    fn drain(&self) {
        let mut buf = [0u8; 32];
        for dev in [Some(&self.short), self.long.as_ref()].into_iter().flatten() {
            while dev.read_timeout(&mut buf, 0).is_ok_and(|n| n > 0) {}
        }
    }

    /// Waits for the reply to one query. Other traffic is ignored.
    fn ask(&self, slot: u8, index: u8, function: u8, params: [u8; 3], wait: Duration) -> Answer {
        self.drain();
        if self.short.write(&request(slot, index, function, params)).is_err() {
            return Answer::Failed;
        }
        let end = Instant::now() + wait;
        let mut buf = [0u8; 32];
        while Instant::now() < end {
            for dev in [Some(&self.short), self.long.as_ref()].into_iter().flatten() {
                let n = dev.read_timeout(&mut buf, 10).unwrap_or(0);
                match parse_reply(&buf[..n], slot, index, function) {
                    Some(Reply::Data(d)) => return Answer::Data(d.to_vec()),
                    Some(Reply::Error(_)) => return Answer::Failed,
                    None => {}
                }
            }
        }
        Answer::Failed
    }

    fn data(&self, slot: u8, index: u8, function: u8, params: [u8; 3]) -> Option<Vec<u8>> {
        match self.ask(slot, index, function, params, REPLY_WAIT) {
            Answer::Data(d) => Some(d),
            Answer::Failed => None,
        }
    }

    /// `Ok(None)` means the device does not have the feature.
    /// `Err` means no answer. The fallback must not run then, because a
    /// late answer would look like the answer to the next lookup.
    fn feature_index(&self, slot: u8, feature: u16, wait: Duration) -> Result<Option<u8>, ()> {
        let [hi, lo] = feature.to_be_bytes();
        match self.ask(slot, 0, 0, [hi, lo, 0], wait) {
            Answer::Data(d) => Ok(d.first().copied().filter(|&i| i != 0)),
            Answer::Failed => Err(()),
        }
    }

    fn name_and_kind(&self, slot: u8) -> Option<(String, Kind)> {
        let index = self.feature_index(slot, FEATURE_NAME, REPLY_WAIT).ok()??;
        let length = *self.data(slot, index, 0, [0; 3])?.first()? as usize;
        let mut name = Vec::new();
        while name.len() < length.min(60) {
            let chunk = self.data(slot, index, 1, [name.len() as u8, 0, 0])?;
            let take = (length - name.len()).min(chunk.len());
            if take == 0 {
                break;
            }
            name.extend_from_slice(&chunk[..take]);
        }
        let kind = self.data(slot, index, 2, [0; 3])?.first().copied().map(kind_from_type)?;
        Some((String::from_utf8_lossy(&name).trim_end_matches('\0').to_string(), kind))
    }

    fn battery(&self, slot: u8, source: Source) -> Option<Battery> {
        let (index, function) = match source {
            Source::Unified(i) => (i, 1),
            Source::Legacy(i) => (i, 0),
        };
        let Answer::Data(data) = self.ask(slot, index, function, [0; 3], WAKE_WAIT) else {
            return None;
        };
        match source {
            Source::Unified(_) => parse_unified(&data),
            Source::Legacy(_) => parse_legacy(&data),
        }
    }

    fn find_source(&self, slot: u8) -> Option<Source> {
        match self.feature_index(slot, FEATURE_BATTERY_UNIFIED, WAKE_WAIT).ok()? {
            Some(i) => Some(Source::Unified(i)),
            None => self
                .feature_index(slot, FEATURE_BATTERY_LEGACY, REPLY_WAIT)
                .ok()?
                .map(Source::Legacy),
        }
    }
}

fn open(api: &HidApi) -> Option<Channel> {
    let mut short = None;
    let mut long = None;
    for info in api.device_list().filter(|i| {
        i.vendor_id() == VENDOR && i.product_id() == PRODUCT && i.usage_page() == USAGE_PAGE
    }) {
        match info.usage() {
            1 if short.is_none() => short = info.open_device(api).ok(),
            2 if long.is_none() => long = info.open_device(api).ok(),
            _ => {}
        }
    }
    Some(Channel { short: short?, long })
}

impl Reader {
    pub fn read(&mut self, api: &HidApi) -> Vec<Device> {
        let now = Instant::now();
        if let Some(channel) = open(api) {
            for slot in SLOTS {
                self.update(&channel, slot, now);
            }
        } else {
            // No receiver, so its devices are gone too.
            self.slots = Default::default();
        }
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| Some((i as u8 + 1, s.as_ref()?)))
            .map(|(slot, s)| Device {
                id: format!("logi:{slot}"),
                name: s.name.clone(),
                kind: s.kind,
                link: Link::Dongle,
                level: s.last.level,
                charging: Some(s.last.charging),
                stale: s.stale,
            })
            .collect()
    }

    fn update(&mut self, channel: &Channel, slot: u8, now: Instant) {
        let cell = &mut self.slots[slot as usize - 1];
        if cell.as_ref().is_some_and(|s| now.duration_since(s.last_seen) > FORGET_AFTER) {
            *cell = None;
        }
        let source = match cell.as_ref() {
            Some(s) => Some(s.source),
            None => channel.find_source(slot),
        };
        let battery = source.and_then(|src| channel.battery(slot, src).map(|b| (src, b)));
        match (battery, cell.as_mut()) {
            (Some((_, b)), Some(s)) => {
                s.last = b;
                s.last_seen = now;
                s.stale = false;
            }
            (Some((source, last)), None) => {
                let (name, kind) = channel
                    .name_and_kind(slot)
                    .unwrap_or_else(|| ("Logitech device".into(), Kind::Other));
                *cell = Some(Slot { source, name, kind, last, last_seen: now, stale: false });
            }
            (None, Some(s)) => s.stale = true,
            (None, None) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(slot: u8, index: u8, function: u8, data: &[u8]) -> Vec<u8> {
        let mut p = vec![0x11, slot, index, (function << 4) | SOFTWARE_ID];
        p.extend_from_slice(data);
        p.resize(20, 0);
        p
    }

    #[test]
    fn builds_root_query() {
        assert_eq!(request(2, 0, 0, [0x10, 0x04, 0]), [0x10, 2, 0, SOFTWARE_ID, 0x10, 0x04, 0]);
        assert_eq!(request(3, 9, 1, [0; 3]), [0x10, 3, 9, 0x10 | SOFTWARE_ID, 0, 0, 0]);
    }

    #[test]
    fn matches_own_reply() {
        let p = packet(2, 7, 1, &[55, 4, 0]);
        assert_eq!(parse_reply(&p, 2, 7, 1), Some(Reply::Data(&p[4..])));
    }

    #[test]
    fn ignores_other_traffic() {
        let p = packet(2, 7, 1, &[55, 4, 0]);
        assert_eq!(parse_reply(&p, 3, 7, 1), None);
        assert_eq!(parse_reply(&p, 2, 8, 1), None);
        assert_eq!(parse_reply(&p, 2, 7, 0), None);
        let mut other_sw = p.clone();
        other_sw[3] = 0x10 | 0x1;
        assert_eq!(parse_reply(&other_sw, 2, 7, 1), None);
        assert_eq!(parse_reply(&[0x02, 2, 7, 0x10 | SOFTWARE_ID, 0, 0, 0], 2, 7, 1), None);
        assert_eq!(parse_reply(&[0x10, 2], 2, 7, 1), None);
    }

    #[test]
    fn empty_slot_is_an_error() {
        let p = [0x10, 2, 0x8F, 0x00, SOFTWARE_ID, 0x09, 0x00];
        assert_eq!(parse_reply(&p, 2, 0, 0), Some(Reply::Error(9)));
        let v2 = [0x11, 2, 0xFF, 7, 0x10 | SOFTWARE_ID, 0x05, 0];
        assert_eq!(parse_reply(&v2, 2, 7, 1), Some(Reply::Error(5)));
        assert_eq!(parse_reply(&p, 2, 0, 1), None);
    }

    #[test]
    fn unified_battery() {
        assert_eq!(parse_unified(&[55, 4, 0]), Some(Battery { level: Some(55), charging: false }));
        assert_eq!(parse_unified(&[80, 4, 1]), Some(Battery { level: Some(80), charging: true }));
        assert_eq!(parse_unified(&[100, 8, 3]), Some(Battery { level: Some(100), charging: true }));
        assert_eq!(parse_unified(&[0, 4, 0]), Some(Battery { level: None, charging: false }));
        assert_eq!(parse_unified(&[0, 1, 0]), Some(Battery { level: Some(0), charging: false }));
        assert_eq!(parse_unified(&[101, 4, 0]), None);
        assert_eq!(parse_unified(&[50, 4, 9]), None);
        assert_eq!(parse_unified(&[50]), None);
    }

    #[test]
    fn legacy_battery() {
        assert_eq!(parse_legacy(&[70, 60, 0]), Some(Battery { level: Some(70), charging: false }));
        assert_eq!(parse_legacy(&[70, 60, 1]), Some(Battery { level: Some(70), charging: true }));
        assert_eq!(parse_legacy(&[170, 60, 0]), None);
        assert_eq!(parse_legacy(&[]), None);
    }

    #[test]
    fn device_types() {
        assert_eq!(kind_from_type(3), Kind::Mouse);
        assert_eq!(kind_from_type(0), Kind::Keyboard);
        assert_eq!(kind_from_type(8), Kind::Headphones);
        assert_eq!(kind_from_type(12), Kind::Controller);
        assert_eq!(kind_from_type(7), Kind::Other);
    }
}
