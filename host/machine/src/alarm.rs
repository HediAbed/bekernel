#[derive(Debug, Default)]
pub struct Alarm {
    armed: Option<u64>,
}

impl Alarm {
    pub fn request(&mut self, wanted: Option<u64>) -> Option<u64> {
        let wanted = wanted?;
        if self.armed.is_some_and(|armed| armed <= wanted) {
            return None;
        }
        self.armed = Some(wanted);
        Some(wanted)
    }

    pub fn fired(&mut self) {
        self.armed = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_nearer_deadline_than_the_armed_one_starts_another_wait() {
        let mut alarm = Alarm::default();
        assert_eq!(alarm.request(None), None);
        assert_eq!(alarm.request(Some(100)), Some(100));
        assert_eq!(alarm.request(Some(100)), None);
        assert_eq!(alarm.request(Some(200)), None);
        assert_eq!(alarm.request(Some(50)), Some(50));
    }

    #[test]
    fn after_the_wait_fired_the_next_request_starts_again() {
        let mut alarm = Alarm::default();
        alarm.request(Some(100));
        alarm.fired();
        assert_eq!(alarm.request(Some(300)), Some(300));
    }
}
