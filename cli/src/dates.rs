//! Planned Dates, Due Dates and Recurrence as the server sends them (`#lib/domain/dates` and
//! `#lib/domain/recurrence`), and how the readable output writes them: in the app's words
//! (`Today`, `Tue 9 Dec`, `10:00 (1h)`; `Heute`, `Di. 9. Dez.`), relative to a [`Viewer`].
//!
//! The words follow the app's, which the browser writes with `formatTaskDate` in
//! `src/lib/domain/date-display.ts` and `describeRecurrence` in `src/lib/domain/recurring-tasks.ts`:
//! a change there belongs here too.

use jiff::Timestamp;
use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

use crate::i18n::Language;

/// A set Planned Date or Due Date (`null` on the wire when unset).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(
    tag = "kind",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum TaskDate {
    /// All day: `YYYY-MM-DD`, the same day in every zone.
    Date { date: String },
    /// A wall-clock `YYYY-MM-DDTHH:mm` in an IANA zone; a Planned Date also lasts a Duration.
    Timed {
        date_time: String,
        time_zone: String,
        #[serde(default)]
        duration_minutes: Option<u32>,
    },
}

/// A Recurrence (`SerializedRecurrence`), as the server sends and takes it; fields the CLI
/// doesn't know are ignored.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Recurrence {
    pub frequency: Frequency,
    pub interval: u32,
    /// ISO weekdays (1 = Monday) of a weekly rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weekdays: Option<Vec<u8>>,
    pub end: RecurrenceEnd,
    pub anchor: Anchor,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Frequency {
    Daily,
    Weekly,
    Monthly,
    Yearly,
    /// One of a newer server: written as a plain "Repeats".
    #[serde(other)]
    Other,
}

/// What the next Occurrence is counted from.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Anchor {
    Schedule,
    Completion,
    #[serde(other)]
    Other,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum RecurrenceEnd {
    Never,
    Until { date: String },
    Count { count: u32 },
}

/// Who looks at the dates, and when: "today" and overdue depend on it.
#[derive(Clone, Debug)]
pub struct Viewer {
    pub now: Timestamp,
    pub zone: TimeZone,
    pub language: Language,
}

impl Viewer {
    fn today(&self) -> Date {
        self.now.to_zoned_datetime(self.zone.clone()).date()
    }

    /// The IANA name of the viewer's zone, as the server takes it in `timeZone`.
    pub fn zone_name(&self) -> &str {
        self.zone.iana_name().unwrap_or("UTC")
    }
}

/// A timed date resolved against its zone.
struct Timed {
    wall: DateTime,
    zone: TimeZone,
    zone_name: String,
    instant: Timestamp,
}

fn timed(date_time: &str, time_zone: &str) -> Option<Timed> {
    let wall: DateTime = date_time.parse().ok()?;
    let zone = TimeZone::get(time_zone).ok()?;
    let instant = wall.to_zoned_datetime(zone.clone()).ok()?.timestamp();
    Some(Timed {
        wall,
        zone,
        zone_name: time_zone.to_owned(),
        instant,
    })
}

impl TaskDate {
    /// Whether this Due Date has passed: an all-day one once its day is over for the viewer, a
    /// timed one once its instant is in the past.
    pub fn is_overdue(&self, viewer: &Viewer) -> bool {
        match self {
            TaskDate::Date { date } => date.parse::<Date>().is_ok_and(|date| date < viewer.today()),
            TaskDate::Timed {
                date_time,
                time_zone,
                ..
            } => timed(date_time, time_zone).is_some_and(|t| t.instant < viewer.now),
        }
    }

    /// The readable date: `Today`, `Tue 9 Dec`, `Fri 9 Jan 2027 10:00 (1h)`. A timed date is
    /// written in the viewer's zone, or, set in another one, at its own time with that zone's name.
    /// A value the CLI can't read is written as it came.
    pub fn format(&self, viewer: &Viewer) -> String {
        match self {
            TaskDate::Date { date } => date
                .parse::<Date>()
                .map_or_else(|_| date.clone(), |date| format_day(date, viewer)),
            TaskDate::Timed {
                date_time,
                time_zone,
                duration_minutes,
            } => {
                let Some(t) = timed(date_time, time_zone) else {
                    return format!("{date_time} {time_zone}");
                };
                let elsewhere = t.zone_name != viewer.zone_name();
                let wall = if elsewhere {
                    t.wall
                } else {
                    t.instant.to_zoned_datetime(t.zone.clone()).datetime()
                };
                let mut text = format!(
                    "{} {:02}:{:02}",
                    format_day(wall.date(), viewer),
                    wall.hour(),
                    wall.minute()
                );
                if elsewhere {
                    text.push(' ');
                    text.push_str(&t.zone_name);
                }
                if let Some(minutes) = duration_minutes {
                    text.push_str(&format!(
                        " ({})",
                        format_duration(*minutes, viewer.language)
                    ));
                }
                text
            }
        }
    }
}

/// `Yesterday`, `Today`, `Tomorrow`, otherwise the day as [`format_date`] writes it.
pub fn format_day(date: Date, viewer: &Viewer) -> String {
    let key = match viewer.today().until(date).map(|span| span.get_days()) {
        Ok(-1) => "date.yesterday",
        Ok(0) => "date.today",
        Ok(1) => "date.tomorrow",
        _ => return format_date(date, viewer),
    };
    viewer.language.t(key, &[])
}

/// A day with its weekday: `Tue 9 Dec`, with the year only when it isn't this year
/// (`Sat 9 Jan 2027`); in German `Di. 9. Dez.`.
pub fn format_date(date: Date, viewer: &Viewer) -> String {
    let language = viewer.language;
    let pick = |key: &str, index: usize| {
        language
            .t(key, &[])
            .split(' ')
            .nth(index)
            .unwrap_or_default()
            .to_owned()
    };
    let weekday = pick(
        "date.weekdays",
        date.weekday().to_monday_zero_offset() as usize,
    );
    let month = pick("date.months", date.month() as usize - 1);
    let args = [
        ("weekday", weekday.as_str()),
        ("day", &date.day().to_string()),
        ("month", month.as_str()),
        ("year", &date.year().to_string()),
    ];
    let key = if date.year() == viewer.today().year() {
        "date.day"
    } else {
        "date.day_year"
    };
    language.t(key, &args)
}

/// A Duration: `1h`, `30m`, `1h 30m`; in German `1 Std. 30 Min.`.
pub fn format_duration(minutes: u32, language: Language) -> String {
    let (hours, rest) = (minutes / 60, minutes % 60);
    let mut parts = Vec::new();
    if hours > 0 {
        parts.push(language.t("duration.hours", &[("hours", &hours.to_string())]));
    }
    if rest > 0 || hours == 0 {
        parts.push(language.t("duration.minutes", &[("minutes", &rest.to_string())]));
    }
    parts.join(" ")
}

impl Recurrence {
    /// The Recurrence in words, as the app writes it, plus its weekdays and end:
    /// `Repeats every 2 weeks on Mon, Thu, until Sat 9 Jan 2027`.
    pub fn describe(&self, viewer: &Viewer) -> String {
        let language = viewer.language;
        let t = |key: &str, args: &[(&str, &str)]| language.t(key, args);
        let count = self.interval.to_string();
        let names = match self.frequency {
            Frequency::Daily => Some(("daily", "days")),
            Frequency::Weekly => Some(("weekly", "weeks")),
            Frequency::Monthly => Some(("monthly", "months")),
            Frequency::Yearly => Some(("yearly", "years")),
            Frequency::Other => None,
        };
        // An interval of 1 has its own words ("Repeats weekly"), so "every {count}" is never 1.
        let mut text = match (names, self.interval) {
            (None, _) => t("recurrence.repeats", &[]),
            (Some((once, _)), 1) => t(&format!("recurrence.{once}"), &[]),
            (Some((_, unit)), _) => t(&format!("recurrence.every_{unit}"), &[("count", &count)]),
        };
        if let Some(weekdays) = self.weekdays.as_ref().filter(|days| !days.is_empty()) {
            let names = language.t("date.weekdays", &[]);
            let names: Vec<&str> = names.split(' ').collect();
            let days = weekdays
                .iter()
                .filter_map(|day| names.get(usize::from(*day).checked_sub(1)?).copied())
                .collect::<Vec<_>>()
                .join(", ");
            text = t("recurrence.on", &[("summary", &text), ("days", &days)]);
        }
        if self.anchor == Anchor::Completion {
            text = t("recurrence.after_completion", &[("summary", &text)]);
        }
        match &self.end {
            RecurrenceEnd::Never => text,
            RecurrenceEnd::Until { date } => {
                let date = date
                    .parse::<Date>()
                    .map_or_else(|_| date.clone(), |date| format_date(date, viewer));
                t("recurrence.until", &[("summary", &text), ("date", &date)])
            }
            RecurrenceEnd::Count { count } => {
                language.plural("recurrence.count", u64::from(*count), &[("summary", &text)])
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Wednesday 9 December 2026, 10:00 in Berlin.
    pub fn viewer(language: Language) -> Viewer {
        Viewer {
            now: "2026-12-09T09:00:00Z".parse().unwrap(),
            zone: TimeZone::get("Europe/Berlin").unwrap(),
            language,
        }
    }

    fn day(date: &str) -> TaskDate {
        TaskDate::Date { date: date.into() }
    }

    fn at(date_time: &str, zone: &str, duration: Option<u32>) -> TaskDate {
        TaskDate::Timed {
            date_time: date_time.into(),
            time_zone: zone.into(),
            duration_minutes: duration,
        }
    }

    #[test]
    fn days_in_english() {
        let en = viewer(Language::En);
        let cases = [
            ("2026-12-08", "Yesterday"),
            ("2026-12-09", "Today"),
            ("2026-12-10", "Tomorrow"),
            ("2026-12-11", "Fri 11 Dec"),
            ("2026-11-30", "Mon 30 Nov"),
            ("2027-01-09", "Sat 9 Jan 2027"),
            ("not a date", "not a date"),
        ];
        for (date, expected) in cases {
            assert_eq!(day(date).format(&en), expected, "{date}");
        }
    }

    #[test]
    fn days_in_german() {
        let de = viewer(Language::De);
        let cases = [
            ("2026-12-08", "Gestern"),
            ("2026-12-09", "Heute"),
            ("2026-12-10", "Morgen"),
            ("2026-12-15", "Di. 15. Dez."),
            ("2026-03-05", "Do. 5. März"),
            ("2027-09-09", "Do. 9. Sept. 2027"),
        ];
        for (date, expected) in cases {
            assert_eq!(day(date).format(&de), expected, "{date}");
        }
    }

    #[test]
    fn times_with_their_duration_and_a_foreign_zone() {
        let en = viewer(Language::En);
        assert_eq!(
            at("2026-12-09T10:00", "Europe/Berlin", Some(60)).format(&en),
            "Today 10:00 (1h)"
        );
        assert_eq!(
            at("2026-12-15T08:05", "Europe/Berlin", Some(90)).format(&en),
            "Tue 15 Dec 08:05 (1h 30m)"
        );
        assert_eq!(
            at("2026-12-10T23:30", "Europe/Berlin", None).format(&en),
            "Tomorrow 23:30"
        );
        // Set in New York: its own time, with the zone.
        assert_eq!(
            at("2026-12-09T20:00", "America/New_York", Some(30)).format(&en),
            "Today 20:00 America/New_York (30m)"
        );
        assert_eq!(
            at("2026-12-09T10:00", "Europe/Berlin", Some(150)).format(&viewer(Language::De)),
            "Heute 10:00 (2 Std. 30 Min.)"
        );
    }

    #[test]
    fn overdue_is_a_past_day_or_instant() {
        let en = viewer(Language::En);
        assert!(day("2026-12-08").is_overdue(&en));
        assert!(!day("2026-12-09").is_overdue(&en));
        assert!(at("2026-12-09T09:59", "Europe/Berlin", None).is_overdue(&en));
        assert!(!at("2026-12-09T10:01", "Europe/Berlin", None).is_overdue(&en));
    }

    fn rule(frequency: Frequency, interval: u32, end: RecurrenceEnd) -> Recurrence {
        Recurrence {
            frequency,
            interval,
            end,
            anchor: Anchor::Schedule,
            weekdays: None,
        }
    }

    #[test]
    fn recurrence_in_words() {
        let (en, de) = (viewer(Language::En), viewer(Language::De));
        let weekly = Recurrence {
            weekdays: Some(vec![1, 4]),
            ..rule(Frequency::Weekly, 2, RecurrenceEnd::Never)
        };
        assert_eq!(weekly.describe(&en), "Repeats every 2 weeks on Mon, Thu");
        assert_eq!(
            weekly.describe(&de),
            "Wiederholt sich alle 2 Wochen am Mo., Do."
        );

        let daily = Recurrence {
            anchor: Anchor::Completion,
            ..rule(Frequency::Daily, 1, RecurrenceEnd::Count { count: 5 })
        };
        assert_eq!(
            daily.describe(&en),
            "Repeats daily after completion, 5 times in all"
        );
        assert_eq!(
            daily.describe(&de),
            "Wiederholt sich täglich, gezählt ab Erledigung, insgesamt 5-mal"
        );

        let until = RecurrenceEnd::Until {
            date: "2027-01-09".into(),
        };
        assert_eq!(
            rule(Frequency::Monthly, 1, until.clone()).describe(&en),
            "Repeats monthly, until Sat 9 Jan 2027"
        );
        assert_eq!(
            rule(Frequency::Yearly, 3, until).describe(&de),
            "Wiederholt sich alle 3 Jahre, bis Sa. 9. Jan. 2027"
        );
    }

    #[test]
    fn reads_the_server_s_shapes() {
        let planned: TaskDate = serde_json::from_str(
            r#"{"kind":"timed","dateTime":"2026-12-09T10:00","timeZone":"Europe/Berlin","durationMinutes":60}"#,
        )
        .unwrap();
        assert_eq!(planned, at("2026-12-09T10:00", "Europe/Berlin", Some(60)));
        let rule: Recurrence = serde_json::from_str(
            r#"{"frequency":"weekly","interval":1,"weekdays":[1],"end":{"kind":"count","count":3},"anchor":"schedule","later":true}"#,
        )
        .unwrap();
        assert_eq!(rule.end, RecurrenceEnd::Count { count: 3 });
        let newer: Recurrence = serde_json::from_str(
            r#"{"frequency":"hourly","interval":2,"end":{"kind":"never"},"anchor":"schedule"}"#,
        )
        .unwrap();
        assert_eq!(newer.describe(&viewer(Language::En)), "Repeats");
    }

    #[test]
    fn a_single_occurrence_count_is_singular() {
        let once = rule(Frequency::Daily, 1, RecurrenceEnd::Count { count: 1 });
        assert_eq!(
            once.describe(&viewer(Language::En)),
            "Repeats daily, 1 time in all"
        );
        assert_eq!(
            once.describe(&viewer(Language::De)),
            "Wiederholt sich täglich, insgesamt 1-mal"
        );
    }
}
