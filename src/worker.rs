//! Background thread: polls devices and sends results to the UI.

use crate::{
    alerts::{Alerts, Verdict},
    config::Config,
    devices::{Recheck, Scanner},
    model::{Alert, Device, ToUi, ToWorker},
};
use std::{
    sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender},
    time::{Duration, Instant},
};

const LIGHT_CHECK: Duration = Duration::from_secs(30);
const REFRESH_GAP: Duration = Duration::from_secs(2);
const CONFIRM_DELAY: Duration = Duration::from_secs(10);

pub fn spawn(config: &Config, notify: Box<dyn Fn(ToUi) + Send>) -> Sender<ToWorker> {
    let (tx, rx) = channel();
    let poll_every = Duration::from_secs(u64::from(config.poll_secs.max(10)));
    let alerts = Alerts::new(config.low_percent, config.critical_percent);
    std::thread::spawn(move || run(&rx, &*notify, poll_every, alerts));
    tx
}

struct Worker<'a> {
    scanner: Scanner,
    alerts: Alerts,
    notify: &'a dyn Fn(ToUi),
    cached: Vec<Device>,
    last_poll: Instant,
    recheck: Recheck,
}

fn run(rx: &Receiver<ToWorker>, notify: &dyn Fn(ToUi), poll_every: Duration, alerts: Alerts) {
    let mut worker = Worker {
        scanner: Scanner::default(),
        alerts,
        notify,
        cached: Vec::new(),
        last_poll: Instant::now(),
        recheck: Recheck::default(),
    };
    let mut last_light = Instant::now();
    if !worker.full_poll(rx) {
        return;
    }
    loop {
        let due = (worker.last_poll + poll_every).min(last_light + LIGHT_CHECK);
        match rx.recv_timeout(due.saturating_duration_since(Instant::now())) {
            Ok(ToWorker::Quit) | Err(RecvTimeoutError::Disconnected) => return,
            Ok(ToWorker::Refresh) => {
                if worker.last_poll.elapsed() < REFRESH_GAP {
                    notify(ToUi::Devices(worker.cached.clone()));
                } else if !worker.full_poll(rx) {
                    return;
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                let now = Instant::now();
                let poll_due = now >= worker.last_poll + poll_every;
                let changed = !poll_due
                    && now >= last_light + LIGHT_CHECK
                    && worker.recheck.poll_now(worker.scanner.changed());
                if now >= last_light + LIGHT_CHECK {
                    last_light = now;
                }
                if poll_due || changed {
                    if !worker.full_poll(rx) {
                        return;
                    }
                    last_light = Instant::now();
                }
            }
        }
    }
}

impl Worker<'_> {
    /// Returns false when the thread must end.
    fn full_poll(&mut self, rx: &Receiver<ToWorker>) -> bool {
        let devices = self.scanner.poll();
        self.publish(devices);
        let pending: Vec<String> = self
            .cached
            .clone()
            .iter()
            .filter(|d| self.alerts.check(d, false) == Verdict::Confirm)
            .map(|d| d.id.clone())
            .collect();
        self.last_poll = Instant::now();
        if pending.is_empty() {
            return true;
        }
        let cached = self.cached.clone();
        if !wait(rx, CONFIRM_DELAY, &|| (self.notify)(ToUi::Devices(cached.clone()))) {
            return false;
        }
        // Read again, then let the second read decide.
        let devices = self.scanner.poll();
        self.publish(devices);
        for device in self.cached.clone().iter().filter(|d| pending.contains(&d.id)) {
            if let Verdict::Fire(severity) = self.alerts.check(device, true) {
                (self.notify)(ToUi::Alert(Alert { device: device.clone(), severity }));
            }
        }
        self.last_poll = Instant::now();
        true
    }

    fn publish(&mut self, devices: Vec<Device>) {
        self.cached = devices;
        (self.notify)(ToUi::Devices(self.cached.clone()));
    }
}

/// Sleeps on the channel. False means quit or a closed channel.
fn wait(rx: &Receiver<ToWorker>, total: Duration, on_refresh: &dyn Fn()) -> bool {
    let end = Instant::now() + total;
    loop {
        match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok(ToWorker::Quit) | Err(RecvTimeoutError::Disconnected) => return false,
            Ok(ToWorker::Refresh) => on_refresh(),
            Err(RecvTimeoutError::Timeout) => return true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wait_ends_on_quit() {
        let (tx, rx) = channel();
        tx.send(ToWorker::Refresh).unwrap();
        tx.send(ToWorker::Quit).unwrap();
        assert!(!wait(&rx, Duration::from_secs(5), &|| {}));
    }

    #[test]
    fn wait_ends_on_closed_channel() {
        let (tx, rx) = channel::<ToWorker>();
        drop(tx);
        assert!(!wait(&rx, Duration::from_secs(5), &|| {}));
    }

    #[test]
    fn wait_times_out() {
        let (_tx, rx) = channel::<ToWorker>();
        assert!(wait(&rx, Duration::from_millis(20), &|| {}));
    }

    /// Touches real devices, so run it by hand with `--ignored`.
    #[test]
    #[ignore]
    fn thread_polls_refreshes_and_quits() {
        let (out, seen) = channel();
        let out = std::sync::Mutex::new(out);
        let tx = spawn(&Config::default(), Box::new(move |m| out.lock().unwrap().send(m).unwrap()));
        assert!(matches!(seen.recv_timeout(Duration::from_secs(30)), Ok(ToUi::Devices(_))));
        tx.send(ToWorker::Refresh).unwrap();
        assert!(matches!(seen.recv_timeout(Duration::from_secs(5)), Ok(ToUi::Devices(_))));
        tx.send(ToWorker::Quit).unwrap();
        // The thread ends, so the sender inside the callback drops.
        while seen.recv_timeout(Duration::from_secs(5)).is_ok() {}
        assert!(matches!(seen.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected)));
    }
}
