use std::path::PathBuf;

use thiserror::Error;

use crate::wisp::limits::Limits;
use egress_policy::Policy;

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub site_dir: PathBuf,
    pub layers_dir: PathBuf,
    pub policy: Policy,
    pub limits: Limits,
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("the directory of the web page is missing or cannot be read: {}", .0.display())]
    SiteDirectory(PathBuf),
    #[error("the directory of the desktop image is missing or cannot be read: {}", .0.display())]
    LayersDirectory(PathBuf),
}
