use std::collections::HashMap;

/// How many different strings a cache keeps. Animated values such as `scale(1.0372)`
/// rarely repeat, so a full cache is emptied instead of growing for the whole video.
pub(crate) const CAPACITY: usize = 1024;

/// Remembers what strings stand for. A copy of a `V` must be cheap.
pub(crate) struct StringCache<V>(HashMap<String, V>);

impl<V> Default for StringCache<V> {
    fn default() -> Self {
        StringCache(HashMap::new())
    }
}

impl<V: Clone> StringCache<V> {
    pub(crate) fn get(&mut self, text: &str, read: impl FnOnce(&str) -> V) -> V {
        if let Some(known) = self.0.get(text) {
            return known.clone();
        }
        let value = read(text);
        if self.0.len() >= CAPACITY {
            self.0.clear();
        }
        self.0.insert(text.to_string(), value.clone());
        value
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }
}
