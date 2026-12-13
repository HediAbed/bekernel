use axum::{Router, middleware, routing::get};

use crate::{config::ConfigError, config::ServerConfig, files, headers, state::AppState, wisp};

pub fn router(config: ServerConfig) -> Result<Router, ConfigError> {
    let state = AppState::new(config)?;
    Ok(Router::new()
        .route(wisp::PATH, get(wisp::upgrade))
        .fallback(files::serve)
        .layer(middleware::from_fn(headers::guard))
        .with_state(state))
}
