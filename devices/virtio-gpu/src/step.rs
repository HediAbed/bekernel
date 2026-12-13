use crate::effect::Effect;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    Size { edid: bool },
    BackendResource { id: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Disposition {
    Respond(Vec<u8>),
    Backend,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    pub effects: Vec<Effect>,
    pub disposition: Disposition,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    Need(Need),
    Done(Completion),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub fenced: bool,
    pub progress: Progress,
}
