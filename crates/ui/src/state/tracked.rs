use std::ops::{Deref, DerefMut};

/// A value that counts how many times it was borrowed to be changed, so a view built from it
/// knows when to build again.
#[derive(Debug, Default)]
pub struct Tracked<T> {
    value: T,
    revision: u64,
}

impl<T> Tracked<T> {
    /// Grows with every mutable borrow: equal revisions mean an unchanged value.
    pub fn revision(&self) -> u64 {
        self.revision
    }
}

impl<T> Deref for Tracked<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.value
    }
}

// @NOTE: counting here rather than in each method means no change can forget to.
impl<T> DerefMut for Tracked<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.revision += 1;
        &mut self.value
    }
}
