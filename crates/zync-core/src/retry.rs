//! Exponential backoff with jitter, shared by the token endpoint and the Drive API.

use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Total attempts, the first one included.
    pub max_attempts: u32,
    /// Delay before the first retry; doubles on each retry.
    pub base_delay: Duration,
    /// Ceiling for one delay. Also the wait for daily-limit errors.
    pub max_delay: Duration,
}

impl Default for RetryPolicy {
    /// 6 attempts, 0.5 s doubling up to 32 s (`docs/07-drive-api.md`).
    fn default() -> Self {
        Self {
            max_attempts: 6,
            base_delay: Duration::from_millis(500),
            max_delay: Duration::from_secs(32),
        }
    }
}

impl RetryPolicy {
    /// Delay before retry number `retry` (1 = after the first failure), with "equal jitter":
    /// half of the exponential step is fixed and the other half is random.
    pub fn delay(&self, retry: u32) -> Duration {
        self.delay_with(retry, fastrand::f64())
    }

    /// Same as [`RetryPolicy::delay`] with the random factor (`0.0..=1.0`) given.
    pub fn delay_with(&self, retry: u32, random: f64) -> Duration {
        let step = self.step(retry);
        let half = step / 2;
        half + half.mul_f64(random.clamp(0.0, 1.0))
    }

    /// Smallest delay [`RetryPolicy::delay`] can return for `retry`.
    pub fn min_delay(&self, retry: u32) -> Duration {
        self.step(retry) / 2
    }

    fn step(&self, retry: u32) -> Duration {
        let exponent = retry.saturating_sub(1).min(16);
        self.base_delay
            .saturating_mul(1 << exponent)
            .min(self.max_delay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grows_and_caps() {
        let policy = RetryPolicy::default();
        assert_eq!(policy.delay_with(1, 1.0), Duration::from_millis(500));
        assert_eq!(policy.delay_with(1, 0.0), Duration::from_millis(250));
        assert_eq!(policy.delay_with(2, 1.0), Duration::from_secs(1));
        assert_eq!(policy.delay_with(5, 1.0), Duration::from_secs(8));
        assert_eq!(policy.delay_with(7, 1.0), Duration::from_secs(32));
        assert_eq!(policy.delay_with(40, 1.0), Duration::from_secs(32));
        assert_eq!(policy.min_delay(3), Duration::from_secs(1));
    }

    #[test]
    fn jitter_stays_in_range() {
        let policy = RetryPolicy::default();
        for _ in 0..1000 {
            let delay = policy.delay(3);
            assert!(delay >= Duration::from_secs(1) && delay <= Duration::from_secs(2));
        }
    }
}
