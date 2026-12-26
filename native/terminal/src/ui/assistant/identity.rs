//! The assistant that answers on a computer.
use togle_session::assistant::{DEFAULT_NAME, Identity};

/// Its saved name. A computer without an AI account has none.
#[derive(Default)]
pub struct Named(Option<Identity>);

impl Named {
    pub fn name(&self) -> &str {
        self.0.as_ref().map_or(DEFAULT_NAME, |saved| &saved.name)
    }

    pub fn available(&self) -> bool {
        self.0.is_some()
    }

    pub fn refresh(&mut self, saved: Option<Identity>) {
        self.0 = saved;
    }
}
