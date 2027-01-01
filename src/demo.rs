//! Fake devices, so the UI can run without hardware.

use crate::model::{Alert, Device, Kind, Link, Severity, ToUi, ToWorker};
use std::{
    sync::mpsc::{channel, Sender},
    time::Duration,
};

pub fn devices() -> Vec<Device> {
    let device = |name: &str, kind, link, level, charging, stale| Device {
        id: name.into(),
        name: name.into(),
        kind,
        link,
        level,
        charging,
        stale,
    };
    vec![
        device("Controller", Kind::Controller, Link::Dongle, Some(18), None, false),
        device("Headphones", Kind::Headphones, Link::Bluetooth, Some(100), None, false),
        device("Mouse", Kind::Mouse, Link::Dongle, Some(4), Some(false), true),
        device("Second controller", Kind::Controller, Link::Dongle, Some(64), Some(true), false),
        device("Keyboard", Kind::Keyboard, Link::Wired, None, None, false),
        device("USB headset", Kind::Headphones, Link::Dongle, None, None, false),
    ]
}

pub fn spawn(notify: Box<dyn Fn(ToUi) + Send>) -> Sender<ToWorker> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        notify(ToUi::Devices(devices()));
        for (index, severity) in [(0, Severity::Low), (2, Severity::Critical)] {
            std::thread::sleep(Duration::from_secs(3));
            notify(ToUi::Alert(Alert { device: devices()[index].clone(), severity }));
        }
        while let Ok(ToWorker::Refresh) = rx.recv() {
            notify(ToUi::Devices(devices()));
        }
    });
    tx
}
