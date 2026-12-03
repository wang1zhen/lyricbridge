//! A small in-memory store of song details seen in search, album and playlist results.
//!
//! Some services have no public "song details by id" endpoint (Kuwo) or only an unreliable one, but their
//! search and list endpoints carry everything a [`Song`] needs. Providers remember those details here so a
//! song picked from a result can be fetched without a lookup.

use std::collections::HashMap;
use std::sync::Mutex;

use lyricbridge_core::model::Song;

const CAPACITY: usize = 4096;

pub struct Memo<T = Song> {
    map: Mutex<HashMap<String, T>>,
}

impl<T: Clone> Default for Memo<T> {
    fn default() -> Self {
        Self {
            map: Mutex::new(HashMap::new()),
        }
    }
}

impl<T: Clone> Memo<T> {
    pub fn get(&self, id: &str) -> Option<T> {
        self.map
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned()
    }

    pub fn put(&self, id: impl Into<String>, value: T) {
        let mut m = self.map.lock().unwrap_or_else(|e| e.into_inner());
        if m.len() >= CAPACITY {
            m.clear();
        }
        m.insert(id.into(), value);
    }
}
