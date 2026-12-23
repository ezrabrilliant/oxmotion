use std::collections::HashMap;

/// How many different strings a cache keeps. Animated values such as `scale(1.0372)`
/// rarely repeat, so a full cache is emptied instead of growing for the whole video.
pub(crate) const CAPACITY: usize = 1024;

/// How many bytes all these strings may have. An animated path is a long string that is new for
/// each frame, and its outline takes several times as much memory. Every thread has a cache.
const MAX_BYTES: usize = 1 << 20;

/// Remembers what strings stand for. A copy of a `V` must be cheap.
pub(crate) struct StringCache<V> {
    values: HashMap<String, V>,
    /// The length of all strings.
    bytes: usize,
}

impl<V> Default for StringCache<V> {
    fn default() -> Self {
        StringCache {
            values: HashMap::new(),
            bytes: 0,
        }
    }
}

impl<V: Clone> StringCache<V> {
    pub(crate) fn get(&mut self, text: &str, read: impl FnOnce(&str) -> V) -> V {
        if let Some(known) = self.find(text) {
            return known;
        }
        let value = read(text);
        self.insert(text, value.clone());
        value
    }

    pub(crate) fn find(&self, text: &str) -> Option<V> {
        self.values.get(text).cloned()
    }

    pub(crate) fn insert(&mut self, text: &str, value: V) {
        if self.values.len() >= CAPACITY || self.bytes + text.len() > MAX_BYTES {
            self.values.clear();
            self.bytes = 0;
        }
        if self.values.insert(text.to_string(), value).is_none() {
            self.bytes += text.len();
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.values.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_emptied_when_it_is_full() {
        let mut cache = StringCache::default();
        for number in 0..CAPACITY {
            cache.insert(&number.to_string(), number);
        }
        assert_eq!((cache.len(), cache.find("7")), (CAPACITY, Some(7)));
        cache.insert("new", 0);
        assert_eq!((cache.len(), cache.find("7")), (1, None));
    }

    #[test]
    fn long_strings_fill_it_sooner() {
        let mut cache = StringCache::default();
        let text = |letter: &str, length: usize| letter.repeat(length);
        for (letter, count) in [("a", 1), ("b", 2), ("c", 1)] {
            cache.insert(&text(letter, MAX_BYTES / 2), ());
            assert_eq!(cache.len(), count, "{letter}");
        }
        // One string always has room, so that a drawing that never changes is read once.
        let long = text("d", 2 * MAX_BYTES);
        cache.insert(&long, ());
        assert_eq!((cache.len(), cache.find(&long)), (1, Some(())));
    }
}
