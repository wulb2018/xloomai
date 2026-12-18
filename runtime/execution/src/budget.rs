use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverBudget {
    Tokens,
    Time,
}

/// 单次 pay 的预算。用单调时间计量，允许只限制其中一种资源。
pub struct Budget {
    start: Instant,
    timeout: Option<Duration>,
    tokens: Option<AtomicU64>,
}

impl Budget {
    pub fn new(tokens: Option<u64>, timeout: Option<Duration>) -> Self {
        Self {
            start: Instant::now(),
            timeout,
            tokens: tokens.map(AtomicU64::new),
        }
    }

    pub fn remaining_time(&self) -> Result<Option<Duration>, OverBudget> {
        match self.timeout {
            None => Ok(None),
            Some(limit) => {
                let left = limit.saturating_sub(self.start.elapsed());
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
            tokens
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |left| {
                    left.checked_sub(count)
                })
                .map_err(|_| OverBudget::Tokens)?;
        }
        Ok(())
    }
}
