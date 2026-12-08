use std::{
    collections::BTreeMap,
    sync::Mutex,
    time::{Duration, Instant},
};

struct Window {
    started: Instant,
    count: u32,
}

pub struct RateLimit {
    entries: Mutex<BTreeMap<String, Window>>,
    maximum: u32,
    capacity: usize,
}

impl RateLimit {
    pub fn new(maximum: u32, capacity: usize) -> Self {
        Self {
            entries: Mutex::new(BTreeMap::new()),
            maximum,
            capacity,
        }
    }
    pub fn allow(&self, key: &str) -> bool {
        self.allow_at(key, Instant::now())
    }
    fn allow_at(&self, key: &str, now: Instant) -> bool {
        let Ok(mut entries) = self.entries.lock() else {
            return false;
        };
        if !entries.contains_key(key) && entries.len() >= self.capacity {
            entries
                .retain(|_, window| now.duration_since(window.started) < Duration::from_secs(60));
            if entries.len() >= self.capacity {
                return false;
            }
        }
        let window = entries.entry(key.to_owned()).or_insert(Window {
            started: now,
            count: 0,
        });
        if now.duration_since(window.started) >= Duration::from_secs(60) {
            *window = Window {
                started: now,
                count: 0,
            };
        }
        if window.count >= self.maximum {
            return false;
        }
        window.count += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn limits_each_identity_without_growing_memory_without_bound() {
        let limits = RateLimit::new(2, 2);
        let now = Instant::now();
        assert!(limits.allow_at("one", now));
        assert!(limits.allow_at("one", now));
        assert!(!limits.allow_at("one", now));
        assert!(limits.allow_at("two", now));
        assert!(!limits.allow_at("three", now));
        assert!(limits.allow_at("three", now + Duration::from_secs(61)));
        assert!(limits.allow("four"));
    }
}
