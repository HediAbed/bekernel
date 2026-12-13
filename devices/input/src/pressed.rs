#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pressed {
    codes: Vec<u32>,
}

impl Pressed {
    pub fn from_codes(codes: &[u32]) -> Self {
        let mut pressed = Self::default();
        for code in codes {
            pressed.insert(*code);
        }
        pressed
    }

    pub fn insert(&mut self, code: u32) -> bool {
        let is_new = !self.codes.contains(&code);
        if is_new {
            self.codes.push(code);
        }
        is_new
    }

    pub fn remove(&mut self, code: u32) -> bool {
        let position = self.codes.iter().position(|pressed| *pressed == code);
        position.map(|position| self.codes.remove(position)).is_some()
    }

    pub fn codes(&self) -> &[u32] {
        &self.codes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY_A: u32 = 30;
    const KEY_B: u32 = 48;

    #[test]
    fn keeps_codes_in_the_order_they_were_pressed() {
        let mut pressed = Pressed::default();
        assert!(pressed.insert(KEY_B));
        assert!(pressed.insert(KEY_A));
        assert!(!pressed.insert(KEY_B));
        assert_eq!(pressed.codes(), [KEY_B, KEY_A]);
    }

    #[test]
    fn removes_only_what_is_pressed() {
        let mut pressed = Pressed::from_codes(&[KEY_A, KEY_B, KEY_A]);
        assert_eq!(pressed.codes(), [KEY_A, KEY_B]);
        assert!(pressed.remove(KEY_A));
        assert!(!pressed.remove(KEY_A));
        assert_eq!(pressed.codes(), [KEY_B]);
    }
}
