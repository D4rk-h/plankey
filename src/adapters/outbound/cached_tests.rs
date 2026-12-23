use std::sync::atomic::{AtomicU64, Ordering};

use super::*;

/// Counts how often it is really asked; fails the first `failures` times.
#[derive(Default)]
struct SlowMeter {
    asked: AtomicU64,
    failures: u64,
}

#[async_trait]
impl PlanMeter for SlowMeter {
    async fn read(&self) -> Result<PlanUsage, ToolError> {
        tokio::time::sleep(Duration::from_secs(3)).await;
        if self.asked.fetch_add(1, Ordering::SeqCst) < self.failures {
            return Err(ToolError::Failed("offline".into()));
        }
        Ok(PlanUsage::NotReported)
    }
}

const MINUTE: Duration = Duration::from_secs(60);

fn asked(meter: &Cached<SlowMeter, PlanUsage>) -> u64 {
    meter.source.asked.load(Ordering::SeqCst)
}

#[tokio::test(start_paused = true)]
async fn an_answer_is_reused_for_a_while_and_then_refreshed() {
    let meter = Cached::new(SlowMeter::default(), MINUTE);
    meter.read().await.unwrap();
    tokio::time::sleep(Duration::from_secs(59)).await;
    meter.read().await.unwrap();
    assert_eq!(asked(&meter), 1);
    tokio::time::sleep(Duration::from_secs(1)).await;
    meter.read().await.unwrap();
    assert_eq!(asked(&meter), 2);
}

#[tokio::test(start_paused = true)]
async fn requests_at_the_same_time_share_one_answer() {
    let meter = Cached::new(SlowMeter::default(), MINUTE);
    let (one, two, three) = tokio::join!(meter.read(), meter.read(), meter.read());
    assert!(one.is_ok() && two.is_ok() && three.is_ok());
    assert_eq!(asked(&meter), 1);
}

#[tokio::test(start_paused = true)]
async fn a_failure_is_not_remembered() {
    let meter = Cached::new(SlowMeter { failures: 1, ..SlowMeter::default() }, MINUTE);
    assert!(meter.read().await.is_err());
    assert!(meter.read().await.is_ok());
}
