#[derive(Debug, Clone, Default)]
pub struct Flow {
    stalled: bool,
    fence_tail: Option<u32>,
    last_token: u32,
    pending: u32,
    epoch: u32,
}

impl Flow {
    #[must_use]
    pub fn is_stalled(&self) -> bool {
        self.stalled
    }

    #[must_use]
    pub fn has_fence_tail(&self) -> bool {
        self.fence_tail.is_some()
    }

    #[must_use]
    pub fn pending(&self) -> u32 {
        self.pending
    }

    pub fn defer(&mut self) -> u32 {
        self.pending += 1;
        self.epoch
    }

    pub fn open_fence_tail(&mut self) -> u32 {
        self.last_token = self.last_token.wrapping_add(1);
        self.fence_tail = Some(self.last_token);
        self.last_token
    }

    pub fn close_fence_tail(&mut self, token: u32) {
        if self.fence_tail == Some(token) {
            self.fence_tail = None;
        }
    }

    pub fn stall(&mut self) {
        self.stalled = true;
    }

    pub fn release(&mut self) {
        self.stalled = false;
    }

    #[must_use]
    pub fn is_current(&self, epoch: u32) -> bool {
        epoch == self.epoch
    }

    pub fn complete(&mut self, epoch: u32) -> bool {
        let current = self.is_current(epoch);
        if current {
            self.pending = self.pending.saturating_sub(1);
        }
        current
    }

    pub fn reset(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.stalled = false;
        self.fence_tail = None;
        self.pending = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_deferred_commands_until_they_complete() {
        let mut flow = Flow::default();
        let epoch = flow.defer();
        flow.defer();
        assert_eq!(flow.pending(), 2);
        assert!(flow.complete(epoch));
        assert_eq!(flow.pending(), 1);
    }

    #[test]
    fn drops_what_completes_after_a_reset() {
        let mut flow = Flow::default();
        let epoch = flow.defer();
        flow.stall();
        let token = flow.open_fence_tail();
        flow.reset();
        assert!(!flow.is_stalled());
        assert!(!flow.has_fence_tail());
        assert_eq!(flow.pending(), 0);
        assert!(!flow.is_current(epoch));
        assert!(!flow.complete(epoch));
        assert_eq!(flow.pending(), 0);
        flow.close_fence_tail(token);
        assert!(!flow.has_fence_tail());
    }

    #[test]
    fn keeps_a_newer_fence_tail_when_an_older_one_settles() {
        let mut flow = Flow::default();
        let older = flow.open_fence_tail();
        let newer = flow.open_fence_tail();
        flow.close_fence_tail(older);
        assert!(flow.has_fence_tail());
        flow.close_fence_tail(newer);
        assert!(!flow.has_fence_tail());
    }

    #[test]
    fn stalls_until_released() {
        let mut flow = Flow::default();
        flow.stall();
        assert!(flow.is_stalled());
        flow.release();
        assert!(!flow.is_stalled());
    }
}
