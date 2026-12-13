use std::collections::HashMap;

use super::frame::{ClipboardError, Frame, FrameDecoder, ProtocolError, encode_text_frame};

pub const MAX_CONNECTIONS: usize = 4;

pub type SessionId = u64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    Write { session: SessionId, bytes: Vec<u8> },
    Close { session: SessionId },
    Text(String),
    Log(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sending {
    Held,
    Written { session: SessionId, upto: u64, frame: Vec<u8> },
}

#[derive(Debug, Default)]
struct Session {
    decoder: FrameDecoder,
    greeted: bool,
    sent: u64,
    applied: u64,
}

#[derive(Debug, Default)]
pub struct ClipboardLink {
    sessions: HashMap<SessionId, Session>,
    owner: Option<SessionId>,
    unsent: Option<String>,
    next_session: SessionId,
}

impl ClipboardLink {
    #[must_use]
    pub fn connected(&self) -> bool {
        self.owner.is_some()
    }

    #[must_use]
    pub fn is_greeted(&self, session: SessionId) -> bool {
        self.sessions.get(&session).is_some_and(|entry| entry.greeted)
    }

    pub fn admit(&mut self) -> Option<SessionId> {
        if self.sessions.len() >= MAX_CONNECTIONS {
            return None;
        }
        let session = self.next_session;
        self.next_session += 1;
        self.sessions.insert(session, Session::default());
        Some(session)
    }

    pub fn send(&mut self, text: &str) -> Result<Sending, ClipboardError> {
        if text.is_empty() {
            return Ok(Sending::Held);
        }
        let frame = encode_text_frame(text)?;
        let Some(owner) = self.owner else {
            self.unsent = Some(text.to_owned());
            return Ok(Sending::Held);
        };
        let upto = self.count_sent(owner);
        Ok(Sending::Written { session: owner, upto, frame })
    }

    fn count_sent(&mut self, session: SessionId) -> u64 {
        self.sessions.get_mut(&session).map_or(0, |entry| {
            entry.sent += 1;
            entry.sent
        })
    }

    #[must_use]
    pub fn is_applied(&self, session: SessionId, upto: u64) -> bool {
        self.sessions.get(&session).is_none_or(|entry| entry.applied >= upto)
    }

    pub fn receive(&mut self, session: SessionId, bytes: &[u8], effects: &mut Vec<Effect>) -> bool {
        match self.consume(session, bytes, effects) {
            Ok(()) => true,
            Err(error) => {
                effects.push(Effect::Log(format!("[clipboard] {error}")));
                effects.push(Effect::Close { session });
                self.end(session);
                false
            }
        }
    }

    fn consume(
        &mut self,
        session: SessionId,
        bytes: &[u8],
        effects: &mut Vec<Effect>,
    ) -> Result<(), ProtocolError> {
        let Some(entry) = self.sessions.get_mut(&session) else { return Ok(()) };
        let greeted = entry.greeted;
        let frames = entry.decoder.push(bytes, greeted)?;
        for frame in frames {
            if self.sessions.get(&session).is_some_and(|entry| entry.greeted) {
                self.deliver(session, frame, effects);
            } else if frame == Frame::Applied {
                self.own(session, effects);
                if let Some(entry) = self.sessions.get_mut(&session) {
                    entry.greeted = true;
                }
            } else {
                return Err(ProtocolError::NotGreeted);
            }
        }
        Ok(())
    }

    fn own(&mut self, session: SessionId, effects: &mut Vec<Effect>) {
        if let Some(previous) = self.owner.replace(session) {
            effects.push(Effect::Close { session: previous });
            self.sessions.remove(&previous);
        }
        if let Some(text) = self.unsent.take()
            && let Ok(frame) = encode_text_frame(&text)
        {
            self.count_sent(session);
            effects.push(Effect::Write { session, bytes: frame });
        }
    }

    fn deliver(&mut self, session: SessionId, frame: Frame, effects: &mut Vec<Effect>) {
        match frame {
            Frame::Applied => {
                if let Some(entry) = self.sessions.get_mut(&session) {
                    entry.applied += 1;
                }
            }
            Frame::Text(text) => effects.push(Effect::Text(text)),
        }
    }

    pub fn end(&mut self, session: SessionId) {
        if self.owner == Some(session) {
            self.owner = None;
        }
        self.sessions.remove(&session);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clipboard::frame::MAX_CLIPBOARD_TEXT_BYTES;

    const GREETING: [u8; 4] = [0, 0, 0, 0];

    fn greeted(link: &mut ClipboardLink) -> SessionId {
        let session = link.admit().unwrap();
        assert!(link.receive(session, &GREETING, &mut Vec::new()));
        session
    }

    fn text_frame(text: &str) -> Vec<u8> {
        encode_text_frame(text).unwrap()
    }

    #[test]
    fn a_text_goes_to_the_owner_and_is_applied_when_the_helper_confirms_it() {
        let mut link = ClipboardLink::default();
        let helper = greeted(&mut link);
        let Sending::Written { session, upto, frame } = link.send("hi").unwrap() else { panic!("held") };
        assert_eq!((session, upto, frame), (helper, 1, text_frame("hi")));
        assert!(!link.is_applied(helper, upto));
        assert!(link.receive(helper, &GREETING, &mut Vec::new()));
        assert!(link.is_applied(helper, upto));
    }

    #[test]
    fn a_confirmation_releases_only_the_send_it_belongs_to() {
        let mut link = ClipboardLink::default();
        let helper = greeted(&mut link);
        let _ = link.send("one").unwrap();
        let Sending::Written { upto: second, .. } = link.send("two").unwrap() else { panic!("held") };
        link.receive(helper, &GREETING, &mut Vec::new());
        assert!(!link.is_applied(helper, second));
        link.receive(helper, &GREETING, &mut Vec::new());
        assert!(link.is_applied(helper, second));
    }

    #[test]
    fn a_text_above_the_limit_is_refused_and_nothing_is_written() {
        let mut link = ClipboardLink::default();
        let _helper = greeted(&mut link);
        let refused = link.send(&"a".repeat(MAX_CLIPBOARD_TEXT_BYTES + 1));
        assert_eq!(refused, Err(ClipboardError::TooLarge { bytes: MAX_CLIPBOARD_TEXT_BYTES + 1 }));
        let accepted = link.send(&"a".repeat(MAX_CLIPBOARD_TEXT_BYTES));
        assert!(matches!(accepted, Ok(Sending::Written { .. })));
    }

    #[test]
    fn an_empty_text_is_not_sent() {
        let mut link = ClipboardLink::default();
        let _helper = greeted(&mut link);
        assert_eq!(link.send(""), Ok(Sending::Held));
    }

    #[test]
    fn text_sent_before_any_helper_connected_goes_to_the_first_helper_and_only_the_latest() {
        let mut link = ClipboardLink::default();
        assert_eq!(link.send("early"), Ok(Sending::Held));
        assert_eq!(link.send("late"), Ok(Sending::Held));
        let first = link.admit().unwrap();
        let mut effects = Vec::new();
        link.receive(first, &GREETING, &mut effects);
        assert_eq!(effects, [Effect::Write { session: first, bytes: text_frame("late") }]);
        let second = link.admit().unwrap();
        let mut replaced = Vec::new();
        assert!(link.receive(second, &GREETING, &mut replaced));
        assert_eq!(replaced, [Effect::Close { session: first }]);
    }

    #[test]
    fn a_helper_that_greets_replaces_the_owner_and_the_old_connection_is_closed() {
        let mut link = ClipboardLink::default();
        let owner = greeted(&mut link);
        let Sending::Written { upto, .. } = link.send("waiting").unwrap() else { panic!("held") };
        let newcomer = link.admit().unwrap();
        let mut effects = Vec::new();
        assert!(link.receive(newcomer, &GREETING, &mut effects));
        assert_eq!(effects, [Effect::Close { session: owner }]);
        assert!(link.is_applied(owner, upto));
        let Sending::Written { session, .. } = link.send("for the new one").unwrap() else { panic!("held") };
        assert_eq!(session, newcomer);
        link.end(owner);
        assert!(link.connected());
    }

    #[test]
    fn an_owner_that_died_without_closing_is_replaced_and_text_flows_to_the_new_helper() {
        let mut link = ClipboardLink::default();
        let dead = greeted(&mut link);
        let alive = link.admit().unwrap();
        let mut effects = Vec::new();
        assert!(link.receive(alive, &GREETING, &mut effects));
        assert_eq!(effects, [Effect::Close { session: dead }]);
        let Sending::Written { session, upto, frame } = link.send("after the crash").unwrap() else {
            panic!("held")
        };
        assert_eq!((session, frame), (alive, text_frame("after the crash")));
        assert!(!link.is_applied(alive, upto));
        link.receive(alive, &GREETING, &mut Vec::new());
        assert!(link.is_applied(alive, upto));
        let mut heard = Vec::new();
        link.receive(alive, &text_frame("from the new helper"), &mut heard);
        assert_eq!(heard, [Effect::Text("from the new helper".to_owned())]);
    }

    #[test]
    fn a_connection_that_starts_with_text_instead_of_the_greeting_is_closed_and_never_owns() {
        let mut link = ClipboardLink::default();
        let session = link.admit().unwrap();
        let mut effects = Vec::new();
        assert!(!link.receive(session, &text_frame("hello"), &mut effects));
        assert!(effects.contains(&Effect::Close { session }));
        assert!(!link.connected());
    }

    #[test]
    fn a_new_helper_is_taken_once_the_owner_has_gone() {
        let mut link = ClipboardLink::default();
        let owner = greeted(&mut link);
        link.end(owner);
        assert!(!link.connected());
        let next = greeted(&mut link);
        assert!(link.connected());
        assert_ne!(owner, next);
    }

    #[test]
    fn a_send_that_waited_on_a_session_counts_as_applied_when_the_session_ends() {
        let mut link = ClipboardLink::default();
        let helper = greeted(&mut link);
        let Sending::Written { upto, .. } = link.send("hi").unwrap() else { panic!("held") };
        link.end(helper);
        assert!(link.is_applied(helper, upto));
    }

    #[test]
    fn text_from_the_helper_comes_out_as_an_effect() {
        let mut link = ClipboardLink::default();
        let helper = greeted(&mut link);
        let mut effects = Vec::new();
        assert!(link.receive(helper, &text_frame("from the guest"), &mut effects));
        assert_eq!(effects, [Effect::Text("from the guest".to_owned())]);
    }

    #[test]
    fn a_frame_that_is_not_valid_closes_the_connection_and_is_logged() {
        let mut link = ClipboardLink::default();
        let helper = greeted(&mut link);
        let mut effects = Vec::new();
        let oversized = u32::try_from(MAX_CLIPBOARD_TEXT_BYTES + 1).unwrap().to_le_bytes();
        assert!(!link.receive(helper, &oversized, &mut effects));
        assert!(matches!(&effects[0], Effect::Log(text) if text.starts_with("[clipboard] ")));
        assert_eq!(effects[1], Effect::Close { session: helper });
        assert!(!link.connected());
    }

    #[test]
    fn no_more_than_the_connection_limit_is_admitted_at_once() {
        let mut link = ClipboardLink::default();
        let admitted: Vec<_> = (0..MAX_CONNECTIONS).map(|_| link.admit().unwrap()).collect();
        assert_eq!(link.admit(), None);
        link.end(admitted[0]);
        assert!(link.admit().is_some());
    }

    #[test]
    fn a_text_arriving_in_pieces_is_delivered_once_whole() {
        let mut link = ClipboardLink::default();
        let helper = greeted(&mut link);
        let frame = text_frame("split");
        let mut effects = Vec::new();
        for byte in &frame {
            assert!(link.receive(helper, std::slice::from_ref(byte), &mut effects));
        }
        assert_eq!(effects, [Effect::Text("split".to_owned())]);
    }
}
