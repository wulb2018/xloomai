use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverBudget {
    Tokens,
    Time,
}

/// 单次 pay 的预算。用单调时间计量，允许只限制其中一种资源。
pub struct Budget {
    clock: crate::scheduler::Clock,
    start: Instant,
    timeout: Option<Duration>,
    tokens: Option<AtomicU64>,
}

impl Budget {
    pub fn new(tokens: Option<u64>, timeout: Option<Duration>) -> Self {
        Self::with_clock(Default::default(), tokens, timeout)
    }

    pub fn with_clock(
        clock: crate::scheduler::Clock,
        tokens: Option<u64>,
        timeout: Option<Duration>,
    ) -> Self {
        Self {
            start: clock.instant(),
            clock,
            timeout,
            tokens: tokens.map(AtomicU64::new),
        }
    }

    pub fn remaining_time(&self) -> Result<Option<Duration>, OverBudget> {
        match self.timeout {
            None => Ok(None),
            Some(limit) => {
                let left = limit
                    .saturating_sub(self.clock.instant().saturating_duration_since(self.start));
                if left.is_zero() {
                    Err(OverBudget::Time)
                } else {
                    Ok(Some(left))
                }
            }
        }
    }

    pub fn remaining_tokens(&self) -> Option<u64> {
        self.tokens.as_ref().map(|t| t.load(Ordering::Relaxed))
    }

    /// 在发送请求或接收下一批 token 前扣减。余额不足时保留原余额。
    pub fn charge(&self, count: u64) -> Result<(), OverBudget> {
        self.remaining_time()?;
        if let Some(tokens) = &self.tokens {
            let mut left = tokens.load(Ordering::Relaxed);
            loop {
                let next = left.checked_sub(count).ok_or(OverBudget::Tokens)?;
                match tokens.compare_exchange_weak(left, next, Ordering::Relaxed, Ordering::Relaxed)
                {
                    Ok(_) => break,
                    Err(current) => left = current,
                }
            }
        }
        Ok(())
    }
}
