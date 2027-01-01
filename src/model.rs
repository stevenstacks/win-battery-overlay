//! Types shared by the device readers, the worker and the UI.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Controller,
    Headphones,
    Mouse,
    Keyboard,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    Bluetooth,
    Dongle,
    Wired,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    /// Stable between polls. Alerts use it as a key.
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub link: Link,
    /// Percent, 0 to 100. `None` when the device does not tell.
    pub level: Option<u8>,
    pub charging: Option<bool>,
    /// True when the device sleeps and `level` is the last known value.
    pub stale: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Low,
    Critical,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    pub device: Device,
    pub severity: Severity,
}

/// Messages from the worker thread to the UI thread.
#[derive(Debug, Clone)]
pub enum ToUi {
    Devices(Vec<Device>),
    Alert(Alert),
}

/// Messages from the UI thread to the worker thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToWorker {
    Refresh,
    Quit,
}
