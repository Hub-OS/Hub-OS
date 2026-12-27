use std::collections::HashSet;
use std::sync::Arc;

#[derive(Default)]
pub struct StringInterner {
    strings: HashSet<Arc<str>>,
}

impl StringInterner {
    pub fn intern(&mut self, string: &str) -> Arc<str> {
        if let Some(string) = self.strings.get(string) {
            string.clone()
        } else {
            let string: Arc<str> = string.into();
            self.strings.insert(string.clone());
            string
        }
    }

    pub fn sweep(&mut self) {
        self.strings.retain(|value| Arc::strong_count(&value) > 1);
    }
}
