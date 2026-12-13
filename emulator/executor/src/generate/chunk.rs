use crate::encode::branch::{branch, branch_condition, compare_branch, test_branch};
use crate::encode::integer::pc_relative;

const WORD_BYTES: i64 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Label {
    pub chunk: usize,
    pub word: usize,
}

impl Label {
    #[must_use]
    pub const fn start(chunk: usize) -> Self {
        Self { chunk, word: 0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relocation {
    Branch { link: bool },
    Condition(u32),
    CompareBranch { width64: bool, nonzero: bool, rt: u32 },
    TestBranch { nonzero: bool, bit: u32, rt: u32 },
    Address { rd: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece {
    Word(u32),
    Link(Relocation, Label),
}

#[derive(Clone, Debug, Default)]
pub struct Chunk {
    pub pieces: Vec<Piece>,
}

impl Chunk {
    pub fn words(&mut self, words: impl IntoIterator<Item = u32>) {
        self.pieces.extend(words.into_iter().map(Piece::Word));
    }

    pub fn link(&mut self, relocation: Relocation, label: Label) {
        self.pieces.push(Piece::Link(relocation, label));
    }
}

fn starts(chunks: &[Chunk]) -> Vec<usize> {
    let mut at = 0;
    chunks
        .iter()
        .map(|chunk| {
            let start = at;
            at += chunk.pieces.len();
            start
        })
        .collect()
}

fn offset_words(from: usize, to: usize) -> i64 {
    i64::try_from(to).unwrap_or_default() - i64::try_from(from).unwrap_or_default()
}

fn link_word(relocation: Relocation, here: usize, target: usize) -> u32 {
    let words = offset_words(here, target);
    match relocation {
        Relocation::Branch { link } => branch(link, words),
        Relocation::Condition(condition) => branch_condition(condition, words),
        Relocation::CompareBranch { width64, nonzero, rt } => compare_branch(width64, nonzero, words, rt),
        Relocation::TestBranch { nonzero, bit, rt } => test_branch(nonzero, bit, words, rt),
        Relocation::Address { rd } => pc_relative(false, words * WORD_BYTES, rd),
    }
}

#[must_use]
pub fn resolve(chunks: &[Chunk]) -> Vec<u32> {
    let starts = starts(chunks);
    let mut code = Vec::new();
    for chunk in chunks {
        for piece in &chunk.pieces {
            let here = code.len();
            code.push(match *piece {
                Piece::Word(word) => word,
                Piece::Link(relocation, label) => {
                    link_word(relocation, here, starts[label.chunk] + label.word)
                }
            });
        }
    }
    code
}
