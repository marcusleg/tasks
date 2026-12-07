//! What the CLI reads from its surroundings: environment variables and the platform. Passed in
//! rather than read globally, so tests can describe any machine.

use std::collections::HashMap;

/// The platforms whose config directory differs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    MacOs,
    /// Linux and every other Unix: XDG directories.
    Other,
}

#[derive(Clone, Debug)]
pub struct Env {
    vars: HashMap<String, String>,
    pub os: Os,
}

impl Env {
    /// This process's environment on this platform.
    pub fn from_process() -> Self {
        let os = if cfg!(target_os = "macos") {
            Os::MacOs
        } else {
            Os::Other
        };
        Env {
            vars: std::env::vars().collect(),
            os,
        }
    }

    #[cfg(test)]
    pub fn fake(os: Os, vars: &[(&str, &str)]) -> Self {
        Env {
            vars: vars
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            os,
        }
    }

    /// A variable's value, treating an empty one as unset.
    pub fn var(&self, name: &str) -> Option<&str> {
        self.vars
            .get(name)
            .map(String::as_str)
            .filter(|value| !value.is_empty())
    }
}
