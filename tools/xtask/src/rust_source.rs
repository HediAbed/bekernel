use ra_ap_rustc_lexer::{Base, FrontmatterAllowed, LiteralKind, TokenKind, tokenize};

const DIGIT_SEPARATOR: char = '_';
const RADIX_PREFIX_LENGTH: usize = 2;
const SELF_EVIDENT_FLOATS: [f64; 2] = [0.0, 1.0];
const LARGEST_SELF_EVIDENT_INTEGER: u128 = 1;
const UNSAFE_KEYWORD: &str = "unsafe";

#[derive(Debug, Clone, Copy)]
pub struct Number<'a> {
    digits: &'a str,
    radix: u32,
    float: bool,
}

impl Number<'_> {
    pub fn is_self_evident(&self) -> bool {
        let plain: String = self.digits.chars().filter(|character| *character != DIGIT_SEPARATOR).collect();
        if self.float {
            return plain.parse::<f64>().is_ok_and(|value| {
                SELF_EVIDENT_FLOATS.iter().any(|evident| evident.to_bits() == value.to_bits())
            });
        }
        let digits = if self.radix == Base::Decimal as u32 {
            Some(plain.as_str())
        } else {
            plain.get(RADIX_PREFIX_LENGTH..)
        };
        digits
            .and_then(|digits| u128::from_str_radix(digits, self.radix).ok())
            .is_some_and(|value| value <= LARGEST_SELF_EVIDENT_INTEGER)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RustToken<'a> {
    pub text: &'a str,
    pub offset: usize,
    pub number: Option<Number<'a>>,
    pub comment: bool,
}

fn number_of(kind: TokenKind, text: &str) -> Option<Number<'_>> {
    let TokenKind::Literal { kind: literal, suffix_start } = kind else {
        return None;
    };
    let (base, float) = match literal {
        LiteralKind::Int { base, .. } => (base, false),
        LiteralKind::Float { base, .. } => (base, true),
        _ => return None,
    };
    text.get(..suffix_start as usize).map(|digits| Number { digits, radix: base as u32, float })
}

fn rust_tokens(content: &str) -> Vec<RustToken<'_>> {
    let mut offset = 0;
    let mut tokens = Vec::new();
    for token in tokenize(content, FrontmatterAllowed::No) {
        let text = &content[offset..offset + token.len as usize];
        let comment = matches!(token.kind, TokenKind::LineComment { .. } | TokenKind::BlockComment { .. });
        if comment || !matches!(token.kind, TokenKind::Whitespace) {
            tokens.push(RustToken { text, offset, number: number_of(token.kind, text), comment });
        }
        offset += token.len as usize;
    }
    tokens
}

pub fn code_tokens(content: &str) -> Vec<RustToken<'_>> {
    rust_tokens(content).into_iter().filter(|token| !token.comment).collect()
}

pub fn comment_offsets(content: &str) -> Vec<usize> {
    rust_tokens(content).into_iter().filter(|token| token.comment).map(|token| token.offset).collect()
}

pub fn unsafe_offsets(content: &str) -> Vec<usize> {
    code_tokens(content)
        .into_iter()
        .filter(|token| token.text == UNSAFE_KEYWORD)
        .map(|token| token.offset)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn self_evident(source: &str) -> Vec<bool> {
        code_tokens(source)
            .iter()
            .filter_map(|token| token.number.as_ref().map(Number::is_self_evident))
            .collect()
    }

    #[test]
    fn knows_zero_and_one_however_they_are_spelled() {
        let spellings = "0 1 0x0 0x1 0b1 0o1 0_1 1_u8 0usize 0.0 1.0 1. 1e0 0_f64 1.0_f32";
        assert_eq!(self_evident(spellings), vec![true; spellings.split(' ').count()]);
    }

    #[test]
    fn knows_every_other_number() {
        assert_eq!(
            self_evident("2 0x2 0b10 0xff 1.5 0.01 1e3 340282366920938463463374607431768211456"),
            vec![false; 8]
        );
    }

    #[test]
    fn finds_comments_and_unsafe_outside_text() {
        let source = "fn a() {} // note\nconst T: &str = \"// no\"; unsafe { run() }\n";
        assert_eq!(comment_offsets(source), vec![10]);
        assert_eq!(unsafe_offsets(source), vec![source.find("unsafe {").unwrap()]);
    }
}
