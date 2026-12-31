//! Uploads and offline downloads in progress, for `Transfers` and `TransferProgress` on D-Bus
//! (and the activity screen of M6). Reads of open files are not listed: they are many and
//! short.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
}

impl Direction {
    pub fn as_str(self) -> &'static str {
        match self {
            Direction::Up => "up",
            Direction::Down => "down",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transfer {
    /// Path from the account root.
    pub path: String,
    pub direction: Direction,
    pub done: u64,
    pub total: u64,
    pub elapsed: Duration,
}

impl Transfer {
    /// Average bytes per second since it started.
    pub fn speed(&self) -> u64 {
        let secs = self.elapsed.as_secs_f64();
        if secs < 0.5 {
            return 0;
        }
        (self.done as f64 / secs) as u64
    }
}

struct Entry {
    path: String,
    direction: Direction,
    done: Arc<AtomicU64>,
    total: u64,
    started: Instant,
}

#[derive(Default)]
pub struct Transfers {
    entries: Mutex<HashMap<u64, Entry>>,
    next: AtomicU64,
}

impl Transfers {
    fn lock(&self) -> MutexGuard<'_, HashMap<u64, Entry>> {
        self.entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Lists a transfer until the returned guard is dropped.
    pub fn start(&self, path: String, direction: Direction, total: u64) -> TransferGuard<'_> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let done = Arc::new(AtomicU64::new(0));
        self.lock().insert(
            id,
            Entry {
                path,
                direction,
                done: Arc::clone(&done),
                total,
                started: Instant::now(),
            },
        );
        TransferGuard {
            transfers: self,
            id,
            done,
        }
    }

    pub fn snapshot(&self) -> Vec<Transfer> {
        let mut transfers: Vec<Transfer> = self
            .lock()
            .values()
            .map(|entry| Transfer {
                path: entry.path.clone(),
                direction: entry.direction,
                done: entry.done.load(Ordering::Relaxed).min(entry.total),
                total: entry.total,
                elapsed: entry.started.elapsed(),
            })
            .collect();
        transfers.sort_by(|a, b| a.path.cmp(&b.path));
        transfers
    }

    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }
}

pub struct TransferGuard<'a> {
    transfers: &'a Transfers,
    id: u64,
    done: Arc<AtomicU64>,
}

impl TransferGuard<'_> {
    pub fn set_done(&self, bytes: u64) {
        self.done.store(bytes, Ordering::Relaxed);
    }
}

impl Drop for TransferGuard<'_> {
    fn drop(&mut self) {
        self.transfers.lock().remove(&self.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transfers_are_listed_while_their_guard_lives() {
        let transfers = Transfers::default();
        {
            let guard = transfers.start("My Drive/a.bin".into(), Direction::Up, 100);
            guard.set_done(250);
            let listed = transfers.snapshot();
            assert_eq!(listed.len(), 1);
            assert_eq!((listed[0].done, listed[0].total), (100, 100));
            assert_eq!(listed[0].direction.as_str(), "up");
        }
        assert!(transfers.is_empty());
    }
}
