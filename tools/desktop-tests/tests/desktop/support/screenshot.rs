use std::fs;

use vm_host::{Guest, distinct_colors, encode_png};

use super::environment::Environment;
use super::failure::{Outcome, fail};

#[derive(Debug, Clone, Copy)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub distinct_colors: usize,
}

pub fn capture_if_shown(guest: &Guest, name: &str) -> Outcome<Option<Picture>> {
    let Some(frame) = guest.read_frame()? else { return Ok(None) };
    let environment = Environment::read()?;
    fs::create_dir_all(&environment.screenshots)?;
    fs::write(environment.screenshots.join(format!("{name}.png")), encode_png(&frame)?)?;
    Ok(Some(Picture { width: frame.width, height: frame.height, distinct_colors: distinct_colors(&frame) }))
}

pub fn capture(guest: &Guest, name: &str) -> Outcome<Picture> {
    match capture_if_shown(guest, name)? {
        Some(picture) => Ok(picture),
        None => fail("the display has no picture"),
    }
}
