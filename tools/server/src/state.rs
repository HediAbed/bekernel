use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::{
    config::{ConfigError, ServerConfig},
    site_path,
    wisp::Wisp,
};

#[derive(Debug)]
pub struct LayersDirectory {
    path: PathBuf,
}

impl LayersDirectory {
    fn new(path: PathBuf) -> Result<Self, ConfigError> {
        if !fs::metadata(&path).is_ok_and(|metadata| metadata.is_dir()) {
            return Err(ConfigError::LayersDirectory(path));
        }
        Ok(Self { path })
    }

    #[must_use]
    pub fn resolve(&self, requested: &str) -> Option<PathBuf> {
        let file = site_path::resolve(&self.path, requested)?;
        (file.parent() == Some(self.path.as_path())).then_some(file)
    }
}

#[derive(Debug, Clone)]
pub struct AppState {
    pub site_dir: Arc<Path>,
    pub layers: Arc<LayersDirectory>,
    pub wisp: Arc<Wisp>,
}

impl AppState {
    pub fn new(config: ServerConfig) -> Result<Self, ConfigError> {
        if !fs::metadata(&config.site_dir).is_ok_and(|metadata| metadata.is_dir()) {
            return Err(ConfigError::SiteDirectory(config.site_dir));
        }
        Ok(Self {
            site_dir: Arc::from(config.site_dir),
            layers: Arc::new(LayersDirectory::new(config.layers_dir)?),
            wisp: Arc::new(Wisp::new(config.policy, config.limits)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wisp::limits::Limits;
    use egress_policy::Policy;

    fn layers_in(directory: &Path) -> LayersDirectory {
        LayersDirectory { path: directory.to_path_buf() }
    }

    #[test]
    fn a_layer_is_served_only_as_one_file_name_directly_below_the_directory() {
        let layers = layers_in(Path::new("/layers"));
        assert_eq!(layers.resolve("disk.erofs"), Some(PathBuf::from("/layers/disk.erofs")));
        assert_eq!(layers.resolve("layers.json"), Some(PathBuf::from("/layers/layers.json")));
        for refused in ["", "/", "sub/disk.erofs", ".secret", "..%2f..%2fetc", "a%2fb", "%2e%2e"] {
            assert_eq!(layers.resolve(refused), None, "{refused}");
        }
    }

    #[test]
    fn the_file_name_is_compared_after_one_percent_decoding_only() {
        let layers = layers_in(Path::new("/layers"));
        assert_eq!(layers.resolve("my%20layer.erofs"), Some(PathBuf::from("/layers/my layer.erofs")));
        assert_eq!(layers.resolve("my%2520layer.erofs"), Some(PathBuf::from("/layers/my%20layer.erofs")));
    }

    fn config_in(directory: &Path) -> ServerConfig {
        ServerConfig {
            site_dir: directory.to_path_buf(),
            layers_dir: directory.join("layers"),
            policy: Policy::strict(),
            limits: Limits::DEFAULT,
        }
    }

    #[test]
    fn existing_site_and_layers_directory_build_a_state() {
        let directory = tempfile::tempdir().unwrap();
        fs::create_dir(directory.path().join("layers")).unwrap();
        let state = AppState::new(config_in(directory.path())).unwrap();
        assert_eq!(state.layers.resolve("layers.json"), Some(directory.path().join("layers/layers.json")));
    }

    #[test]
    fn layers_that_are_a_file_are_a_config_error() {
        let directory = tempfile::tempdir().unwrap();
        fs::write(directory.path().join("layers"), b"bytes").unwrap();
        assert!(matches!(AppState::new(config_in(directory.path())), Err(ConfigError::LayersDirectory(_))));
    }

    #[test]
    fn missing_layers_directory_is_a_config_error() {
        let directory = tempfile::tempdir().unwrap();
        assert!(matches!(AppState::new(config_in(directory.path())), Err(ConfigError::LayersDirectory(_))));
    }

    #[test]
    fn site_that_is_a_file_is_a_config_error() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("site");
        fs::write(&file, b"bytes").unwrap();
        let config = ServerConfig {
            site_dir: file.clone(),
            layers_dir: file,
            policy: Policy::strict(),
            limits: Limits::DEFAULT,
        };
        assert!(matches!(AppState::new(config), Err(ConfigError::SiteDirectory(_))));
    }

    #[test]
    fn missing_site_directory_is_a_config_error() {
        let config = ServerConfig {
            site_dir: PathBuf::from("/nonexistent/site"),
            layers_dir: PathBuf::from("/nonexistent/layers"),
            policy: Policy::strict(),
            limits: Limits::DEFAULT,
        };
        assert!(matches!(AppState::new(config), Err(ConfigError::SiteDirectory(_))));
    }
}
