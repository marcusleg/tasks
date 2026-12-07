//! The CLI's one file, `config.toml`: the instance it is signed in to and its Access Token
//! (CONTEXT.md → Access Token). Readable only by the User, since the token acts as them.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::env::{Env, Os};

pub const FILE_NAME: &str = "config.toml";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    /// The instance's base URL, without a trailing slash.
    pub url: String,
    /// The Access Token, `tasks_…`.
    pub token: String,
}

/// The directory `config.toml` lives in: `TASKS_CONFIG_DIR` if set; otherwise
/// `~/Library/Application Support/tasks` on macOS, and `$XDG_CONFIG_HOME/tasks` (falling back to
/// `~/.config/tasks`) everywhere else. `None` when there's no home directory to go by.
pub fn config_dir(env: &Env) -> Option<PathBuf> {
    if let Some(dir) = env.var("TASKS_CONFIG_DIR") {
        return Some(PathBuf::from(dir));
    }
    let home = env.var("HOME").map(PathBuf::from);
    match env.os {
        Os::MacOs => Some(home?.join("Library/Application Support/tasks")),
        Os::Other => {
            // The XDG spec ignores a relative XDG_CONFIG_HOME.
            let xdg = env
                .var("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .filter(|dir| dir.is_absolute());
            Some(xdg.or_else(|| Some(home?.join(".config")))?.join("tasks"))
        }
    }
}

/// Why the config file couldn't be read or written.
#[derive(Debug)]
pub struct ConfigError {
    pub path: PathBuf,
    pub detail: String,
}

fn config_error(path: &Path, detail: impl ToString) -> ConfigError {
    ConfigError {
        path: path.to_path_buf(),
        detail: detail.to_string(),
    }
}

/// The saved config in `dir`, or `None` when the CLI isn't signed in.
pub fn load(dir: &Path) -> Result<Option<Config>, ConfigError> {
    let path = dir.join(FILE_NAME);
    match fs::read_to_string(&path) {
        Ok(text) => toml::from_str(&text)
            .map(Some)
            .map_err(|e| config_error(&path, e.message())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(config_error(&path, e)),
    }
}

/// Saves `config` in `dir`, creating the directory. The file is replaced whole and is `0600`
/// from the start, so the token is never readable by others, not even for a moment.
pub fn save(dir: &Path, config: &Config) -> Result<(), ConfigError> {
    let path = dir.join(FILE_NAME);
    create_private_dir(dir).map_err(|e| config_error(dir, e))?;
    let text = toml::to_string(config).map_err(|e| config_error(&path, e))?;

    let temporary = dir.join(format!(".{FILE_NAME}.{}", std::process::id()));
    let written = open_private(&temporary)
        .and_then(|mut file| {
            file.write_all(text.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&temporary, &path));
    if let Err(e) = written {
        let _ = fs::remove_file(&temporary);
        return Err(config_error(&path, e));
    }
    Ok(())
}

/// Forgets the saved config. Nothing to forget is fine.
pub fn remove(dir: &Path) -> Result<(), ConfigError> {
    let path = dir.join(FILE_NAME);
    match fs::remove_file(&path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(config_error(&path, e)),
        _ => Ok(()),
    }
}

#[cfg(unix)]
fn create_private_dir(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

#[cfg(not(unix))]
fn create_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)
}

#[cfg(unix)]
fn open_private(path: &Path) -> io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
fn open_private(path: &Path) -> io::Result<fs::File> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(os: Os, vars: &[(&str, &str)]) -> Option<PathBuf> {
        config_dir(&Env::fake(os, vars))
    }

    #[test]
    fn linux_uses_xdg_config_home() {
        assert_eq!(
            dir(
                Os::Other,
                &[("HOME", "/home/alice"), ("XDG_CONFIG_HOME", "/xdg")]
            ),
            Some(PathBuf::from("/xdg/tasks"))
        );
    }

    #[test]
    fn linux_falls_back_to_dot_config() {
        let expected = Some(PathBuf::from("/home/alice/.config/tasks"));
        assert_eq!(dir(Os::Other, &[("HOME", "/home/alice")]), expected);
        // Empty and relative XDG_CONFIG_HOME are ignored, as the XDG spec says.
        assert_eq!(
            dir(
                Os::Other,
                &[("HOME", "/home/alice"), ("XDG_CONFIG_HOME", "")]
            ),
            expected
        );
        assert_eq!(
            dir(
                Os::Other,
                &[("HOME", "/home/alice"), ("XDG_CONFIG_HOME", "relative")]
            ),
            expected
        );
    }

    #[test]
    fn macos_uses_application_support() {
        assert_eq!(
            dir(
                Os::MacOs,
                &[("HOME", "/Users/alice"), ("XDG_CONFIG_HOME", "/xdg")]
            ),
            Some(PathBuf::from(
                "/Users/alice/Library/Application Support/tasks"
            ))
        );
    }

    #[test]
    fn tasks_config_dir_overrides_everything() {
        for os in [Os::Other, Os::MacOs] {
            assert_eq!(
                dir(
                    os,
                    &[
                        ("HOME", "/home/alice"),
                        ("XDG_CONFIG_HOME", "/xdg"),
                        ("TASKS_CONFIG_DIR", "/elsewhere")
                    ]
                ),
                Some(PathBuf::from("/elsewhere"))
            );
        }
    }

    #[test]
    fn no_home_no_directory() {
        assert_eq!(dir(Os::Other, &[]), None);
        assert_eq!(dir(Os::MacOs, &[("XDG_CONFIG_HOME", "/xdg")]), None);
    }

    fn sample() -> Config {
        Config {
            url: "https://tasks.example.com".into(),
            token: "tasks_secret".into(),
        }
    }

    #[test]
    fn saves_loads_and_removes() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("nested/tasks");

        assert_eq!(load(&dir).unwrap(), None);
        save(&dir, &sample()).unwrap();
        assert_eq!(load(&dir).unwrap(), Some(sample()));

        remove(&dir).unwrap();
        assert_eq!(load(&dir).unwrap(), None);
        remove(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_file_is_created_0600() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;

        save(tmp.path(), &sample()).unwrap();
        assert_eq!(mode(&tmp.path().join(FILE_NAME)), 0o600);

        // Also when it replaces a file that others could read.
        let path = tmp.path().join(FILE_NAME);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        save(tmp.path(), &sample()).unwrap();
        assert_eq!(mode(&path), 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn a_new_directory_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("tasks");

        save(&dir, &sample()).unwrap();

        assert_eq!(
            fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }

    #[test]
    fn a_broken_file_is_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join(FILE_NAME), "url = ").unwrap();

        let error = load(tmp.path()).unwrap_err();
        assert_eq!(error.path, tmp.path().join(FILE_NAME));
    }
}
