//! The keys of the comments that were sent. A browser sends a request again by itself when its
//! connection ends before the answer, and the second one has the same key.

use std::{collections::VecDeque, sync::Mutex};

/// A repeated request comes within moments, so only the newest are kept.
const KEPT: usize = 1000;

#[derive(Default)]
pub struct Keys(Mutex<VecDeque<(u64, String)>>);

impl Keys {
    /// Whether the user's key wasn't there yet. It is from now on.
    pub fn take(&self, user: u64, key: &str) -> bool {
        let mut taken = self.0.lock().unwrap_or_else(|broken| broken.into_inner());
        if taken.iter().any(|(by, it)| *by == user && it == key) {
            return false;
        }
        if taken.len() == KEPT {
            taken.pop_front();
        }
        taken.push_back((user, key.into()));
        true
    }

    /// Takes the key back, once it's sure that nothing was written with it.
    pub fn free(&self, user: u64, key: &str) {
        let mut taken = self.0.lock().unwrap_or_else(|broken| broken.into_inner());
        taken.retain(|(by, it)| *by != user || it != key);
    }
}
