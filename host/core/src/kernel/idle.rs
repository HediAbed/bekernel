const SHORT_WAIT_FROM_MS: f64 = 1.0;
const SHORT_WAIT_BELOW_MS: f64 = 4.0;
pub const IDLE_WATCH_LIMIT_MS: f64 = 60_000.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IdlePlan {
    pub timer_ms: Option<f64>,
    pub short_wait_ms: Option<f64>,
    pub watch_irq: bool,
}

#[must_use]
pub fn plan(wait_ms: f64, secondaries: bool) -> IdlePlan {
    let bounded = wait_ms.is_finite();
    let delay = wait_ms.max(0.0);
    IdlePlan {
        timer_ms: bounded.then_some(delay),
        short_wait_ms: (SHORT_WAIT_FROM_MS..SHORT_WAIT_BELOW_MS).contains(&wait_ms).then_some(wait_ms),
        watch_irq: secondaries,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unbounded_wait_has_no_timer_and_watches_the_irq_word() {
        let planned = plan(f64::INFINITY, true);
        assert_eq!(planned.timer_ms, None);
        assert_eq!(planned.short_wait_ms, None);
        assert!(planned.watch_irq);
    }

    #[test]
    fn a_wait_under_the_timer_resolution_gets_a_second_precise_wait() {
        assert_eq!(
            plan(2.5, false),
            IdlePlan { timer_ms: Some(2.5), short_wait_ms: Some(2.5), watch_irq: false }
        );
        assert_eq!(plan(0.5, false).short_wait_ms, None);
        assert_eq!(plan(4.0, false).short_wait_ms, None);
    }

    #[test]
    fn a_deadline_that_has_passed_waits_no_time_at_all() {
        let planned = plan(-3.0, true);
        assert_eq!(planned.timer_ms, Some(0.0));
        assert!(planned.watch_irq);
    }
}
