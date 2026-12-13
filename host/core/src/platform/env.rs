use std::rc::Rc;

use super::{Files, Guest, Runtime, Transport};
use crate::task::Executor;

#[derive(Clone)]
pub struct Env {
    pub files: Rc<dyn Files>,
    pub transport: Rc<dyn Transport>,
    pub runtime: Rc<dyn Runtime>,
    pub guest: Rc<dyn Guest>,
    pub executor: Executor,
}

impl std::fmt::Debug for Env {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Env").finish_non_exhaustive()
    }
}

impl Env {
    #[must_use]
    pub fn new<P>(platform: &Rc<P>, executor: Executor) -> Self
    where
        P: Files + Transport + Runtime + Guest + 'static,
    {
        Self {
            files: Rc::clone(platform) as Rc<dyn Files>,
            transport: Rc::clone(platform) as Rc<dyn Transport>,
            runtime: Rc::clone(platform) as Rc<dyn Runtime>,
            guest: Rc::clone(platform) as Rc<dyn Guest>,
            executor,
        }
    }
}
