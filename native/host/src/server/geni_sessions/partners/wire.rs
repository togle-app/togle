//! A line between two hosts of one test. The test carries every request and
//! every answer over it, so it can lose one, repeat one or cut the line.
use super::far::{Computer, Heard, Line};
use std::sync::{Arc, Mutex};
use togle_session::collab::Far;

/// The place where the answer to one request arrives.
#[derive(Clone, Default)]
pub struct Read(Arc<Mutex<Option<Heard>>>);

impl Read {
    pub fn answer(&self) -> Option<Heard> {
        self.0.lock().unwrap().take()
    }

    pub fn give(&self, heard: Heard) {
        *self.0.lock().unwrap() = Some(heard);
    }
}

/// A request on its way: the computer that it goes to, its words as they
/// travel, and where the answer goes.
pub struct Asked {
    pub to: String,
    pub words: String,
    pub read: Read,
}

#[derive(Clone, Default)]
pub struct Wire {
    /// The id and the name of each computer at the other end.
    pub others: Vec<(String, String)>,
    /// When they joined.
    pub joined: u64,
    pub asked: Arc<Mutex<Vec<Asked>>>,
}

impl Wire {
    pub fn computers(&self) -> Vec<Computer> {
        let others = self.others.iter();
        others
            .map(|(id, name)| Computer {
                id: id.clone(),
                name: name.clone(),
                joined: self.joined,
                line: Line::Made(self.clone()),
            })
            .collect()
    }

    pub fn ask(&self, to: &str, ask: Far) -> Read {
        let read = Read::default();
        self.asked.lock().unwrap().push(Asked {
            to: to.to_owned(),
            words: serde_json::to_string(&ask).unwrap(),
            read: read.clone(),
        });
        read
    }
}
