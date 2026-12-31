//! Concurrency and rate limits: 8 downloads, 2 uploads, ~10 metadata requests per second.

use std::time::Duration;

use tokio::sync::{Mutex, Semaphore, SemaphorePermit};
use tokio::time::Instant;

pub const DOWNLOAD_SLOTS: usize = 8;
pub const UPLOAD_SLOTS: usize = 2;
/// Metadata requests per second (and burst size).
pub const METADATA_RATE: f64 = 10.0;

/// Token bucket: `burst` requests at once, refilled at `rate` per second.
#[derive(Debug)]
pub struct TokenBucket {
    rate: f64,
    burst: f64,
    state: Mutex<BucketState>,
}

#[derive(Debug)]
struct BucketState {
    tokens: f64,
    last: Instant,
}

impl TokenBucket {
    pub fn new(rate: f64, burst: f64) -> Self {
        let rate = rate.max(0.001);
        let burst = burst.max(1.0);
        Self {
            rate,
            burst,
            state: Mutex::new(BucketState {
                tokens: burst,
                last: Instant::now(),
            }),
        }
    }

    /// Waits for a token. Waiters are served in arrival order (fair mutex).
    pub async fn acquire(&self) {
        let mut state = self.state.lock().await;
        loop {
            let now = Instant::now();
            let refill = now.duration_since(state.last).as_secs_f64() * self.rate;
            state.tokens = (state.tokens + refill).min(self.burst);
            state.last = now;
            if state.tokens >= 1.0 {
                state.tokens -= 1.0;
                return;
            }
            let wait = (1.0 - state.tokens) / self.rate;
            tokio::time::sleep(Duration::from_secs_f64(wait)).await;
        }
    }
}

#[derive(Debug)]
pub struct Limiter {
    metadata: TokenBucket,
    downloads: Semaphore,
    uploads: Semaphore,
}

impl Default for Limiter {
    fn default() -> Self {
        Self::new(METADATA_RATE)
    }
}

impl Limiter {
    pub fn new(metadata_rate: f64) -> Self {
        Self {
            metadata: TokenBucket::new(metadata_rate, metadata_rate),
            downloads: Semaphore::new(DOWNLOAD_SLOTS),
            uploads: Semaphore::new(UPLOAD_SLOTS),
        }
    }

    pub async fn metadata(&self) {
        self.metadata.acquire().await;
    }

    pub async fn download(&self) -> SemaphorePermit<'_> {
        // The semaphore is never closed.
        self.downloads
            .acquire()
            .await
            .expect("download semaphore is never closed")
    }

    pub async fn upload(&self) -> SemaphorePermit<'_> {
        self.uploads
            .acquire()
            .await
            .expect("upload semaphore is never closed")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn bucket_allows_a_burst_then_paces() {
        let bucket = TokenBucket::new(10.0, 10.0);
        let start = Instant::now();
        for _ in 0..10 {
            bucket.acquire().await;
        }
        assert_eq!(start.elapsed(), Duration::ZERO);
        bucket.acquire().await;
        let elapsed = start.elapsed();
        assert!(elapsed >= Duration::from_millis(99) && elapsed <= Duration::from_millis(110));
        for _ in 0..10 {
            bucket.acquire().await;
        }
        assert!(start.elapsed() >= Duration::from_millis(1090));
    }

    #[tokio::test]
    async fn slots() {
        let limiter = Limiter::default();
        let uploads = [limiter.upload().await, limiter.upload().await];
        assert_eq!(limiter.uploads.available_permits(), 0);
        drop(uploads);
        assert_eq!(limiter.uploads.available_permits(), UPLOAD_SLOTS);
        let _download = limiter.download().await;
        assert_eq!(limiter.downloads.available_permits(), DOWNLOAD_SLOTS - 1);
    }
}
