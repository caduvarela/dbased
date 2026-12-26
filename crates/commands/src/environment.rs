//! What kind of server a connection reaches (docs/PROJECT.md 16.1).

/// The longest name of a custom environment, in characters.
pub const ENVIRONMENT_NAME_LIMIT: usize = 24;

/// A fixed list, so every color keeps its contrast in both themes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvironmentColor {
    Red,
    Orange,
    Yellow,
    Green,
    Teal,
    Blue,
    Purple,
    Gray,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Environment {
    Development,
    Staging,
    Production,
    Custom {
        name: String,
        color: EnvironmentColor,
    },
}

impl Environment {
    pub fn color(&self) -> EnvironmentColor {
        match self {
            Self::Development => EnvironmentColor::Green,
            Self::Staging => EnvironmentColor::Yellow,
            Self::Production => EnvironmentColor::Red,
            Self::Custom { color, .. } => *color,
        }
    }

    /// Whether choosing this environment turns the write confirmation on.
    pub fn confirms_writes_by_default(&self) -> bool {
        matches!(self, Self::Production)
    }

    /// The same environment with a custom name trimmed, or why the name cannot be saved.
    pub fn checked(self) -> Result<Self, &'static str> {
        let Self::Custom { name, color } = self else {
            return Ok(self);
        };
        let name = name.trim();
        if name.is_empty() {
            return Err("the environment needs a name");
        }
        if name.chars().count() > ENVIRONMENT_NAME_LIMIT {
            return Err("the environment name is longer than 24 characters");
        }
        Ok(Self::Custom {
            name: name.to_owned(),
            color,
        })
    }
}
