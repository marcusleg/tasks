//! What the CLI reads from its surroundings: environment variables, the platform, the clock and
//! the time zone. Passed in rather than read globally, so tests can describe any machine.

use std::collections::HashMap;

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;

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
    /// When the command runs: "today" and overdue depend on it.
    pub now: Timestamp,
    /// The machine's zone, unless `TZ` names another.
    system_zone: TimeZone,
    /// `--tz`, which wins over `TZ` and the machine's zone.
    flag_zone: Option<TimeZone>,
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
            now: Timestamp::now(),
            system_zone: TimeZone::system(),
            flag_zone: None,
        }
    }

    /// A machine at Wednesday 9 December 2026, 09:00 UTC, in UTC unless `TZ` says otherwise.
    #[cfg(test)]
    pub fn fake(os: Os, vars: &[(&str, &str)]) -> Self {
        Env {
            vars: vars
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            os,
            now: "2026-12-09T09:00:00Z".parse().unwrap(),
            system_zone: TimeZone::UTC,
            flag_zone: None,
        }
    }

    /// The zone dates are read in: `--tz`, else `TZ` when it names an IANA zone
    /// (`Europe/Berlin`, `:UTC`), otherwise the machine's.
    pub fn time_zone(&self) -> TimeZone {
        if let Some(zone) = &self.flag_zone {
            return zone.clone();
        }
        self.var("TZ")
            .and_then(|name| TimeZone::get(name.trim_start_matches(':')).ok())
            .unwrap_or_else(|| self.system_zone.clone())
    }

    /// Reads dates in `zone` (`--tz`) from now on.
    pub fn set_time_zone(&mut self, zone: TimeZone) {
        self.flag_zone = Some(zone);
    }

    /// Today's date in [`Env::time_zone`].
    pub fn today(&self) -> Date {
        self.now.to_zoned_datetime(self.time_zone()).date()
    }

    /// A variable's value, treating an empty one as unset.
    pub fn var(&self, name: &str) -> Option<&str> {
        self.vars
            .get(name)
            .map(String::as_str)
            .filter(|value| !value.is_empty())
    }
}
