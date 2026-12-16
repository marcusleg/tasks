//! What the date, Duration and Recurrence flags say: `--planned`, `--due`, `--duration`,
//! `--every` with `--on`, `--from-completion`, `--until` and `--times`, and the days of
//! `agenda --from/--to`. Read against "today" in the CLI's zone, and written in the server's
//! serialized shapes (`#lib/domain/dates`, `#lib/domain/recurrence`).
//!
//! A value the CLI can't read is a usage error (exit 2) that lists the accepted forms. The domain's
//! rules (a recurring Task needs a date; a Task and its Subtasks can't both recur) are the
//! server's to enforce. Keywords are English only, in any case: `today`, `Fri`, `NONE`.

use jiff::Span;
use jiff::civil::{Date, DateTime, Time, Weekday};
use serde_json::{Map, Value, json};

use crate::dates::{Anchor, Frequency, Recurrence, RecurrenceEnd};
use crate::usage::Problem;

/// The Duration of a Planned Date when it isn't given: the server's default for a new Task.
pub const DEFAULT_DURATION_MINUTES: u32 = 30;

/// A date as given: a day (all day), or a wall-clock time in the CLI's zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    Day(Date),
    At(DateTime),
}

impl When {
    /// As the server takes a Due Date: `{ kind: "date", date }` or `{ kind: "timed", dateTime,
    /// timeZone }`. A Planned Date adds its `durationMinutes` to the timed one.
    fn to_json(self, zone: &str) -> Value {
        match self {
            When::Day(date) => json!({ "kind": "date", "date": date.to_string() }),
            When::At(at) => json!({
                "kind": "timed",
                "dateTime": format!("{}T{:02}:{:02}", at.date(), at.hour(), at.minute()),
                "timeZone": zone,
            }),
        }
    }
}

/// A whole number written in ASCII digits only: no sign, no spaces.
fn number<T: std::str::FromStr>(text: &str) -> Option<T> {
    let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    digits.then(|| text.parse().ok()).flatten()
}

/// `text` split before its last character, which may be any `char`: `("12", 'd')` from `12d`.
fn split_last(text: &str) -> Option<(&str, char)> {
    let last = text.chars().next_back()?;
    Some((&text[..text.len() - last.len_utf8()], last))
}

/// `YYYY-MM-DD` exactly: jiff alone would also take other ISO 8601 spellings.
fn iso_day(text: &str) -> Option<Date> {
    let bytes = text.as_bytes();
    let shaped = bytes.len() == 10
        && bytes.iter().enumerate().all(|(i, byte)| match i {
            4 | 7 => *byte == b'-',
            _ => byte.is_ascii_digit(),
        });
    shaped.then(|| text.parse().ok()).flatten()
}

/// A weekday word: `mon`…`sun`.
fn weekday(word: &str) -> Option<Weekday> {
    const NAMES: [(&str, Weekday); 7] = [
        ("mon", Weekday::Monday),
        ("tue", Weekday::Tuesday),
        ("wed", Weekday::Wednesday),
        ("thu", Weekday::Thursday),
        ("fri", Weekday::Friday),
        ("sat", Weekday::Saturday),
        ("sun", Weekday::Sunday),
    ];
    NAMES
        .iter()
        .find(|(name, _)| word == *name)
        .map(|(_, day)| *day)
}

/// `+Nd` or `+Nw`: N days or weeks from today.
fn offset(word: &str, today: Date) -> Option<Date> {
    let (count, unit) = split_last(word.strip_prefix('+')?)?;
    let count: i64 = number(count)?;
    let span: Span = match unit {
        'd' => Span::new().try_days(count).ok()?,
        'w' => Span::new().try_weeks(count).ok()?,
        _ => return None,
    };
    today.checked_add(span).ok()
}

/// A day: `YYYY-MM-DD`, `today`, `tomorrow`, a weekday (the next one after today), `+Nd`, `+Nw`.
fn day(word: &str, today: Date) -> Option<Date> {
    match word {
        "today" => Some(today),
        "tomorrow" => today.tomorrow().ok(),
        _ => iso_day(word)
            .or_else(|| weekday(word).and_then(|day| today.nth_weekday(1, day).ok()))
            .or_else(|| offset(word, today)),
    }
}

/// A 24-hour time: `H:mm` or `HH:mm`.
fn time(text: &str) -> Option<Time> {
    let (hour, minute) = text.split_once(':')?;
    if !(1..=2).contains(&hour.len()) || minute.len() != 2 {
        return None;
    }
    Time::new(number(hour)?, number(minute)?, 0, 0).ok()
}

/// A date flag's value, read against `today`; `None` when it isn't one of the date forms.
pub fn parse_when(text: &str, today: Date) -> Option<When> {
    let text = text.trim().to_ascii_lowercase();
    // `YYYY-MM-DDTHH:mm`: the `T` directly between the day and the time. Text shaped like it
    // that isn't (`2027-01-31T`, a day or time that doesn't exist) is no other form either.
    if let Some((date, rest)) = text.split_at_checked(10)
        && let Some(at) = rest.strip_prefix('t')
    {
        return Some(When::At(iso_day(date)?.to_datetime(time(at)?)));
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    match words[..] {
        [word] => day(word, today).map(When::Day),
        [word, at] => Some(When::At(day(word, today)?.to_datetime(time(at)?))),
        _ => None,
    }
}

/// A day flag's value (`--until`, `agenda --from/--to`): a date form without a time.
pub fn parse_day(text: &str, today: Date) -> Option<Date> {
    match parse_when(text, today)? {
        When::Day(date) => Some(date),
        When::At(_) => None,
    }
}

/// `--duration`: `90m`, `1h30m`, `2h`; a positive number of minutes.
pub fn parse_duration(text: &str) -> Option<u32> {
    let text = text.trim().to_ascii_lowercase();
    let (hours, rest) = match text.split_once('h') {
        Some((hours, rest)) => (Some(hours), rest),
        None => (None, text.as_str()),
    };
    let minutes = match rest {
        "" => None,
        rest => Some(rest.strip_suffix('m')?),
    };
    if hours.is_none() && minutes.is_none() {
        return None;
    }
    let hours: u32 = hours.map_or(Some(0), number)?;
    let minutes: u32 = minutes.map_or(Some(0), number)?;
    let total = hours.checked_mul(60)?.checked_add(minutes)?;
    (total > 0).then_some(total)
}

/// `--every`: a frequency and its interval.
fn parse_every(text: &str) -> Option<(Frequency, u32)> {
    let text = text.trim().to_ascii_lowercase();
    // A word means once per unit: `week`.
    let word = match text.as_str() {
        "day" => Some(Frequency::Daily),
        "week" => Some(Frequency::Weekly),
        "month" => Some(Frequency::Monthly),
        "year" => Some(Frequency::Yearly),
        _ => None,
    };
    if let Some(frequency) = word {
        return Some((frequency, 1));
    }
    // Otherwise a count and a unit's letter: `2w`.
    let (count, unit) = split_last(&text)?;
    let frequency = match unit {
        'd' => Frequency::Daily,
        'w' => Frequency::Weekly,
        'm' => Frequency::Monthly,
        'y' => Frequency::Yearly,
        _ => return None,
    };
    let interval = number::<u32>(count).filter(|n| *n > 0)?;
    Some((frequency, interval))
}

/// `--on`: ISO weekdays (1 = Monday), sorted and without repeats.
fn parse_weekdays(text: &str) -> Option<Vec<u8>> {
    let mut days = text
        .split(',')
        .map(|word| weekday(&word.trim().to_ascii_lowercase()).map(|d| d.to_monday_one_offset()))
        .collect::<Option<Vec<i8>>>()?;
    days.sort_unstable();
    days.dedup();
    Some(days.into_iter().map(|day| day as u8).collect())
}

/// The flags a Task's dates and Recurrence come from, as given: `add` and `edit` take them.
/// Their help is in the messages (`help.arg.*`).
#[derive(Clone, Debug, Default, clap::Args)]
#[group(skip)]
pub struct DateFlags {
    #[arg(long, value_name = "DATE")]
    pub planned: Option<String>,
    #[arg(long, value_name = "DURATION", requires = "planned")]
    pub duration: Option<String>,
    #[arg(long, value_name = "DATE")]
    pub due: Option<String>,
    #[arg(long, value_name = "EVERY")]
    pub every: Option<String>,
    #[arg(long, value_name = "DAYS", requires = "every")]
    pub on: Option<String>,
    #[arg(long, requires = "every")]
    pub from_completion: bool,
    #[arg(
        long,
        value_name = "DATE",
        requires = "every",
        conflicts_with = "times"
    )]
    pub until: Option<String>,
    #[arg(long, value_name = "N", requires = "every")]
    pub times: Option<String>,
}

/// A Planned Date to set: all day, or timed with the Duration given (if any).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Planned {
    Day(Date),
    At { at: DateTime, minutes: Option<u32> },
}

/// What the flags change: each field `None` when not given, `Some(None)` to clear it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DateChanges {
    pub planned: Option<Option<Planned>>,
    pub due: Option<Option<When>>,
    /// `Some(None)` stops repeating.
    pub recurrence: Option<Option<Recurrence>>,
}

/// `none`, or a date form.
fn clearable(flag: &str, value: &str, today: Date) -> Result<Option<When>, Problem> {
    if value.trim().eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    parse_when(value, today)
        .map(Some)
        .ok_or_else(|| Problem::invalid("usage.invalid_date", flag, value))
}

impl DateFlags {
    /// Reads the flags against `today`.
    pub fn read(self, today: Date) -> Result<DateChanges, Problem> {
        let recurrence = self.recurrence(today)?;
        let due = self
            .due
            .map(|due| clearable("--due", &due, today))
            .transpose()?;
        let minutes = self
            .duration
            .map(|text| {
                parse_duration(&text)
                    .ok_or_else(|| Problem::invalid("usage.invalid_duration", "--duration", &text))
            })
            .transpose()?;
        let planned = self
            .planned
            .map(|planned| clearable("--planned", &planned, today))
            .transpose()?;
        let planned = match (planned, minutes) {
            (Some(Some(When::At(at))), minutes) => Some(Some(Planned::At { at, minutes })),
            (_, Some(_)) => return Err(Problem::new("usage.duration_needs_time", &[])),
            (Some(Some(When::Day(day))), None) => Some(Some(Planned::Day(day))),
            (Some(None), None) => Some(None),
            (None, None) => None,
        };
        Ok(DateChanges {
            planned,
            due,
            recurrence,
        })
    }

    fn recurrence(&self, today: Date) -> Result<Option<Option<Recurrence>>, Problem> {
        let Some(every) = &self.every else {
            return Ok(None);
        };
        if every.trim().eq_ignore_ascii_case("none") {
            let rule_flags = self.on.is_some()
                || self.from_completion
                || self.until.is_some()
                || self.times.is_some();
            if rule_flags {
                return Err(Problem::new("usage.every_none_alone", &[]));
            }
            return Ok(Some(None));
        }
        let (frequency, interval) = parse_every(every)
            .ok_or_else(|| Problem::invalid("usage.invalid_every", "--every", every))?;
        let end = match (&self.until, &self.times) {
            (Some(until), _) => {
                let date = parse_day(until, today)
                    .ok_or_else(|| Problem::invalid("usage.invalid_day", "--until", until))?;
                RecurrenceEnd::Until {
                    date: date.to_string(),
                }
            }
            (None, Some(times)) => {
                let count = number::<u32>(times.trim())
                    .filter(|count| *count > 0)
                    .ok_or_else(|| Problem::invalid("usage.invalid_times", "--times", times))?;
                RecurrenceEnd::Count { count }
            }
            (None, None) => RecurrenceEnd::Never,
        };
        let weekdays = match &self.on {
            Some(_) if frequency != Frequency::Weekly => {
                return Err(Problem::new("usage.on_needs_weekly", &[]));
            }
            Some(on) => Some(
                parse_weekdays(on)
                    .ok_or_else(|| Problem::invalid("usage.invalid_on", "--on", on))?,
            ),
            None => None,
        };
        let anchor = if self.from_completion {
            Anchor::Completion
        } else {
            Anchor::Schedule
        };
        Ok(Some(Some(Recurrence {
            frequency,
            interval,
            weekdays,
            end,
            anchor,
        })))
    }
}

impl DateChanges {
    /// Whether a date changes: a field change, which on a recurring Task needs a scope.
    pub fn changes_dates(&self) -> bool {
        self.planned.is_some() || self.due.is_some()
    }

    /// Adds the given fields to a POST or PATCH body. A timed Planned Date without `--duration`
    /// keeps `current_minutes` (the Task's Duration), or gets the default.
    pub fn write(&self, body: &mut Map<String, Value>, zone: &str, current_minutes: Option<u32>) {
        if let Some(planned) = self.planned {
            let value = match planned {
                None => Value::Null,
                Some(Planned::Day(day)) => When::Day(day).to_json(zone),
                Some(Planned::At { at, minutes }) => {
                    let mut value = When::At(at).to_json(zone);
                    let minutes = minutes
                        .or(current_minutes)
                        .unwrap_or(DEFAULT_DURATION_MINUTES);
                    value["durationMinutes"] = json!(minutes);
                    value
                }
            };
            body.insert("planned".into(), value);
        }
        if let Some(due) = self.due {
            let value = due.map_or(Value::Null, |due| due.to_json(zone));
            body.insert("due".into(), value);
        }
        if let Some(recurrence) = &self.recurrence {
            body.insert("recurrence".into(), json!(recurrence));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    /// Wednesday 9 December 2026.
    const TODAY: Date = date(2026, 12, 9);

    fn at(y: i16, m: i8, d: i8, hour: i8, minute: i8) -> When {
        When::At(date(y, m, d).at(hour, minute, 0, 0))
    }

    #[test]
    fn every_accepted_date_form() {
        let day = |y, m, d| When::Day(date(y, m, d));
        let cases = [
            ("2027-01-31", day(2027, 1, 31)),
            ("2027-01-31T08:05", at(2027, 1, 31, 8, 5)),
            ("2027-01-31 18:30", at(2027, 1, 31, 18, 30)),
            ("today", day(2026, 12, 9)),
            ("Today", day(2026, 12, 9)),
            ("tomorrow", day(2026, 12, 10)),
            ("thu", day(2026, 12, 10)),
            ("fri", day(2026, 12, 11)),
            ("sun", day(2026, 12, 13)),
            ("mon", day(2026, 12, 14)),
            ("tue", day(2026, 12, 15)),
            ("Fri", day(2026, 12, 11)),
            ("+0d", day(2026, 12, 9)),
            ("+3d", day(2026, 12, 12)),
            ("+30d", day(2027, 1, 8)),
            ("+2w", day(2026, 12, 23)),
            ("today 23:59", at(2026, 12, 9, 23, 59)),
            ("tomorrow 10:00", at(2026, 12, 10, 10, 0)),
            ("fri 9:30", at(2026, 12, 11, 9, 30)),
            ("+1w 0:00", at(2026, 12, 16, 0, 0)),
            ("  tomorrow   7:15 ", at(2026, 12, 10, 7, 15)),
        ];
        for (text, expected) in cases {
            assert_eq!(parse_when(text, TODAY), Some(expected), "{text}");
        }
    }

    #[test]
    fn a_weekday_on_that_weekday_means_next_week() {
        assert_eq!(
            parse_when("wed", TODAY),
            Some(When::Day(date(2026, 12, 16)))
        );
        assert_eq!(parse_when("wed 8:00", TODAY), Some(at(2026, 12, 16, 8, 0)));
    }

    #[test]
    fn rejected_date_forms() {
        for text in [
            "",
            "none",
            "yesterday",
            "next week",
            "morgen",
            "2027-1-31",
            "2027-02-30",
            "20270131",
            "31.01.2027",
            "2027-01-31T8",
            "2027-01-31T08:05:00",
            "2027-01-31 24:00",
            "2027-01-31 9:5",
            "tomorrow 10",
            "tomorrow 10:00 pm",
            "today T10:00",
            "fri9:30",
            "+d",
            "+3",
            "+3m",
            "-3d",
            "+99999999999w",
            "2027-01-31T",
            "2027-01-31T 10:00",
            "2027-01-31t",
            "+3é",
            "+é",
            "é",
            "fré 9:30",
            // Only the short weekdays (PRD #133).
            "friday",
            "wednesday 8:00",
        ] {
            assert_eq!(parse_when(text, TODAY), None, "{text}");
        }
    }

    #[test]
    fn days_take_no_time() {
        assert_eq!(parse_day("+1w", TODAY), Some(date(2026, 12, 16)));
        assert_eq!(parse_day("2027-01-31", TODAY), Some(date(2027, 1, 31)));
        assert_eq!(parse_day("tomorrow 10:00", TODAY), None);
        assert_eq!(parse_day("2027-01-31T10:00", TODAY), None);
    }

    #[test]
    fn durations() {
        for (text, minutes) in [
            ("90m", 90),
            ("1h", 60),
            ("1h30m", 90),
            ("2H5M", 125),
            ("0h15m", 15),
        ] {
            assert_eq!(parse_duration(text), Some(minutes), "{text}");
        }
        for text in [
            "", "0m", "0h", "h", "m", "1h30", "30", "1.5h", "1h 30m", "-5m", "1m1h",
        ] {
            assert_eq!(parse_duration(text), None, "{text}");
        }
    }

    fn flags() -> DateFlags {
        DateFlags::default()
    }

    fn rule(flags: DateFlags) -> Result<Option<Value>, Problem> {
        flags
            .read(TODAY)
            .map(|changes| changes.recurrence.map(|rule| json!(rule)))
    }

    fn every(text: &str) -> DateFlags {
        DateFlags {
            every: Some(text.into()),
            ..flags()
        }
    }

    #[test]
    fn recurrence_flags_to_the_serialized_rule() {
        let simple = |frequency: &str, interval: u32| {
            Some(json!({ "frequency": frequency, "interval": interval,
                         "end": { "kind": "never" }, "anchor": "schedule" }))
        };
        for (text, frequency, interval) in [
            ("day", "daily", 1),
            ("week", "weekly", 1),
            ("Month", "monthly", 1),
            ("year", "yearly", 1),
            ("3d", "daily", 3),
            ("2w", "weekly", 2),
            ("6m", "monthly", 6),
            ("10y", "yearly", 10),
        ] {
            assert_eq!(rule(every(text)), Ok(simple(frequency, interval)), "{text}");
        }
        assert_eq!(rule(every("none")), Ok(Some(Value::Null)));
        assert_eq!(rule(flags()), Ok(None));

        let weekly = DateFlags {
            on: Some("thu, mon,thu".into()),
            from_completion: true,
            until: Some("+4w".into()),
            ..every("2w")
        };
        assert_eq!(
            rule(weekly),
            Ok(Some(json!({
                "frequency": "weekly", "interval": 2, "weekdays": [1, 4],
                "end": { "kind": "until", "date": "2027-01-06" }, "anchor": "completion"
            })))
        );
        let counted = DateFlags {
            times: Some("5".into()),
            ..every("month")
        };
        assert_eq!(
            rule(counted).unwrap().unwrap()["end"],
            json!({ "kind": "count", "count": 5 })
        );
    }

    #[test]
    fn invalid_recurrence_flags() {
        for text in [
            "",
            "d",
            "0d",
            "2x",
            "weekly",
            "daily",
            "fortnight",
            "-1w",
            "2 w",
            "2é",
            "é",
            "+2w",
        ] {
            assert_eq!(
                rule(every(text)),
                Err(Problem::invalid("usage.invalid_every", "--every", text)),
                "{text}"
            );
        }
        for times in ["0", "-1", "two", "1.5", ""] {
            let counted = DateFlags {
                times: Some(times.into()),
                ..every("week")
            };
            assert_eq!(
                rule(counted),
                Err(Problem::invalid("usage.invalid_times", "--times", times)),
                "{times}"
            );
        }
        let on_monthly = DateFlags {
            on: Some("mon".into()),
            ..every("month")
        };
        assert_eq!(
            rule(on_monthly),
            Err(Problem::new("usage.on_needs_weekly", &[]))
        );
        let bad_days = DateFlags {
            on: Some("mon,funday".into()),
            ..every("week")
        };
        assert!(rule(bad_days).is_err());
        let until_with_time = DateFlags {
            until: Some("fri 10:00".into()),
            ..every("day")
        };
        assert!(rule(until_with_time).is_err());
        let none_with_rule = DateFlags {
            times: Some("3".into()),
            ..every("none")
        };
        assert!(rule(none_with_rule).is_err());
    }

    #[test]
    fn planned_dates_with_their_duration() {
        let read = |planned: Option<&str>, duration: Option<&str>| {
            DateFlags {
                planned: planned.map(Into::into),
                duration: duration.map(Into::into),
                ..flags()
            }
            .read(TODAY)
            .map(|changes| changes.planned)
        };
        assert_eq!(
            read(Some("tomorrow 10:00"), Some("1h")),
            Ok(Some(Some(Planned::At {
                at: date(2026, 12, 10).at(10, 0, 0, 0),
                minutes: Some(60)
            })))
        );
        assert_eq!(
            read(Some("fri"), None),
            Ok(Some(Some(Planned::Day(date(2026, 12, 11)))))
        );
        assert_eq!(read(Some("none"), None), Ok(Some(None)));
        assert!(read(Some("fri"), Some("1h")).is_err());
        assert!(read(Some("none"), Some("1h")).is_err());
        assert!(read(None, Some("1h")).is_err());
        assert!(read(Some("fri 10:00"), Some("90")).is_err());
        assert!(read(Some("someday"), None).is_err());
    }

    #[test]
    fn writes_the_server_s_shapes() {
        let changes = DateChanges {
            planned: Some(Some(Planned::At {
                at: date(2026, 12, 10).at(10, 0, 0, 0),
                minutes: None,
            })),
            due: Some(Some(When::Day(date(2026, 12, 11)))),
            recurrence: None,
        };
        let mut body = Map::new();
        changes.write(&mut body, "Europe/Berlin", Some(45));
        assert_eq!(
            Value::Object(body),
            json!({
                "planned": { "kind": "timed", "dateTime": "2026-12-10T10:00",
                             "timeZone": "Europe/Berlin", "durationMinutes": 45 },
                "due": { "kind": "date", "date": "2026-12-11" }
            })
        );

        let mut body = Map::new();
        let cleared = DateChanges {
            planned: changes.planned,
            due: Some(None),
            recurrence: Some(None),
        };
        cleared.write(&mut body, "UTC", None);
        assert_eq!(body["planned"]["durationMinutes"], 30);
        assert_eq!(body["due"], Value::Null);
        assert_eq!(body["recurrence"], Value::Null);
    }
}
