const PERMISSION_GRANTED: u32 = 0;
const PERMISSION_DENIED: u32 = 1;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ReadAccess {
    #[default]
    Unavailable,
    Undecided,
    Granted,
    Refused,
}

impl ReadAccess {
    #[must_use]
    pub const fn from_permission(state: u32) -> Self {
        match state {
            PERMISSION_GRANTED => Self::Granted,
            PERMISSION_DENIED => Self::Refused,
            _ => Self::Undecided,
        }
    }
}

#[derive(Debug, Default)]
pub struct ReadGate {
    access: ReadAccess,
    asked: bool,
}

impl ReadGate {
    pub fn learned(&mut self, access: ReadAccess) {
        self.access = access;
    }

    #[must_use]
    pub const fn may_read(&self) -> bool {
        matches!(self.access, ReadAccess::Granted)
    }

    pub fn start_asking(&mut self) -> bool {
        let ask = self.access == ReadAccess::Undecided && !self.asked;
        self.asked |= ask;
        ask
    }

    pub fn answered(&mut self, got_text: bool) {
        if self.access == ReadAccess::Undecided {
            self.access = if got_text { ReadAccess::Granted } else { ReadAccess::Refused };
        }
    }
}

#[derive(Debug, Default)]
pub struct Shared {
    known: String,
    unwritten: Option<String>,
}

impl Shared {
    pub fn offered(&mut self, text: &str) -> bool {
        if text.is_empty() || text == self.known {
            return false;
        }
        text.clone_into(&mut self.known);
        true
    }

    pub fn pasted(&mut self, text: &str) {
        if !text.is_empty() {
            text.clone_into(&mut self.known);
        }
    }

    pub fn arrived(&mut self, text: &str) {
        text.clone_into(&mut self.known);
        self.unwritten = None;
    }

    pub fn write_failed(&mut self, text: String) {
        self.unwritten = Some(text);
    }

    #[must_use]
    pub fn unwritten(&self) -> Option<String> {
        self.unwritten.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_permission_states_map_to_the_access_the_page_acts_on() {
        assert_eq!(ReadAccess::from_permission(0), ReadAccess::Granted);
        assert_eq!(ReadAccess::from_permission(1), ReadAccess::Refused);
        assert_eq!(ReadAccess::from_permission(2), ReadAccess::Undecided);
    }

    #[test]
    fn the_page_asks_for_the_clipboard_once_and_only_while_the_browser_has_not_decided() {
        let mut gate = ReadGate::default();
        assert!(!gate.start_asking());
        gate.learned(ReadAccess::Undecided);
        assert!(gate.start_asking());
        assert!(!gate.start_asking());
    }

    #[test]
    fn an_answer_with_text_grants_and_one_without_refuses_while_undecided() {
        let mut granted = ReadGate::default();
        granted.learned(ReadAccess::Undecided);
        granted.answered(true);
        assert!(granted.may_read());
        let mut refused = ReadGate::default();
        refused.learned(ReadAccess::Undecided);
        refused.answered(false);
        assert!(!refused.may_read());
    }

    #[test]
    fn an_answer_does_not_overrule_what_the_browser_already_decided() {
        let mut gate = ReadGate::default();
        gate.learned(ReadAccess::Refused);
        gate.answered(true);
        assert!(!gate.may_read());
    }

    #[test]
    fn only_text_that_is_new_and_not_empty_is_offered_to_the_desktop() {
        let mut shared = Shared::default();
        assert!(!shared.offered(""));
        assert!(shared.offered("a"));
        assert!(!shared.offered("a"));
        assert!(shared.offered("b"));
    }

    #[test]
    fn pasted_text_is_remembered_unless_it_is_empty() {
        let mut shared = Shared::default();
        shared.pasted("x");
        shared.pasted("");
        assert!(!shared.offered("x"));
    }

    #[test]
    fn text_from_the_desktop_is_known_and_clears_what_could_not_be_written() {
        let mut shared = Shared::default();
        shared.write_failed("old".to_owned());
        assert_eq!(shared.unwritten().as_deref(), Some("old"));
        shared.arrived("new");
        assert_eq!(shared.unwritten(), None);
        assert!(!shared.offered("new"));
    }
}
