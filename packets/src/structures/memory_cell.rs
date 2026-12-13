use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub enum MemoryCell<S> {
    Boolean(bool),
    Integer(i64),
    Float(f64),
    String(S),
}

impl<S: PartialEq> Eq for MemoryCell<S> {}

impl<S: std::fmt::Display> std::fmt::Debug for MemoryCell<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Boolean(v) => write!(f, "{v}"),
            Self::Integer(v) => write!(f, "{v}"),
            Self::Float(v) => write!(f, "{v}"),
            Self::String(v) => write!(f, "{v}"),
        }
    }
}

impl<S> From<bool> for MemoryCell<S> {
    fn from(value: bool) -> Self {
        Self::Boolean(value)
    }
}

impl<S> From<i64> for MemoryCell<S> {
    fn from(value: i64) -> Self {
        Self::Integer(value)
    }
}

impl<S> From<f64> for MemoryCell<S> {
    fn from(value: f64) -> Self {
        Self::Float(value)
    }
}

impl<S: From<String>> From<String> for MemoryCell<S> {
    fn from(value: String) -> Self {
        Self::String(value.into())
    }
}

impl<'a, S: From<&'a str>> From<&'a str> for MemoryCell<S> {
    fn from(value: &'a str) -> Self {
        Self::String(value.into())
    }
}
