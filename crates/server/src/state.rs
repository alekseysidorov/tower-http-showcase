use std::{sync::Arc, time::Duration};

#[derive(Debug)]
pub struct AppState {
    worker_id: String,
    worker_delay: Duration,
}

pub type SharedAppState = Arc<AppState>;

impl AppState {
    pub fn new(worker_id: impl Into<String>, worker_delay: Duration) -> Self {
        Self {
            worker_id: worker_id.into(),
            worker_delay,
        }
    }

    pub fn worker_id(&self) -> &str {
        &self.worker_id
    }

    pub fn worker_delay(&self) -> Duration {
        self.worker_delay
    }
}
