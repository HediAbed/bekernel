use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Targets {
    pub browser: PathBuf,
    pub server: PathBuf,
    pub layers: PathBuf,
    pub site: PathBuf,
}
