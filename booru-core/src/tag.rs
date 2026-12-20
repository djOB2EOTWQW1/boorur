use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Tag(String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum TagError {
    #[error("empty tag")]
    Empty,
    #[error("whitespace inside tag")]
    InternalWhitespace,
}

impl Tag {
    pub fn new(name: &str) -> Result<Self, TagError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(TagError::Empty);
        }
        if name.contains(char::is_whitespace) {
            return Err(TagError::InternalWhitespace);
        }
        Ok(Self(name.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// None at the call site means the category was not supplied.
/// Other preserves a site-specific value, including codes such as "0".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TagCategory {
    Artist,
    Character,
    Copyright,
    General,
    Meta,
    Other(String),
}

/// Categories belong to individual occurrences, never to search keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostTag {
    pub name: Tag,
    pub category: Option<TagCategory>,
}

impl PostTag {
    pub fn as_str(&self) -> &str {
        self.name.as_str()
    }
}
