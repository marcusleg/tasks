//! `tasks show`, `tasks priority` and `tasks agenda`: the reads (ADR 0007). `--json` prints the
//! server's answers; the readable output writes one line per Task: short id, checkbox, Title,
//! then Priority, Planned Date, Due Date and ↻ for a Recurrence, when set.

use jiff::civil::Date;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::api::{Client, Method};
use crate::app::App;
use crate::dates::{Recurrence, TaskDate, Viewer};
use crate::error::Error;

/// A Task as the read endpoints answer it (`SerializedTask` plus `shortId`); other fields are
/// ignored.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    #[serde(default)]
    pub id: String,
    /// Missing from write answers (`TaskChanges`); the CLI fills it in before printing them.
    #[serde(default)]
    pub short_id: String,
    #[serde(default)]
    pub list_id: String,
    #[serde(default)]
    pub parent_id: Option<String>,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub planned: Option<TaskDate>,
    pub due: Option<TaskDate>,
    pub priority: Option<String>,
    pub completed_at: Option<String>,
    pub recurrence: Option<Recurrence>,
    /// In the Priority View and the Agenda, and for one Task: a Subtask's parent.
    #[serde(default)]
    pub parent_title: Option<String>,
    /// A top-level Task's Subtasks, where the answer nests them.
    #[serde(default)]
    pub subtasks: Vec<Task>,
}

/// `GET /api/lists/[ref]/tasks`.
#[derive(Debug, Deserialize)]
pub struct ListTasks {
    pub list: ListHeading,
    pub tasks: Vec<Task>,
    #[serde(default)]
    pub completed: Option<Vec<Task>>,
}

#[derive(Debug, Deserialize)]
pub struct ListHeading {
    pub name: String,
}

/// `GET /api/tasks/[ref]`.
#[derive(Debug, Deserialize)]
pub struct OneTask {
    pub task: Task,
}

/// `GET /api/priority`.
#[derive(Debug, Deserialize)]
pub struct PriorityView {
    pub groups: Vec<PriorityGroup>,
}

#[derive(Debug, Deserialize)]
pub struct PriorityGroup {
    pub priority: String,
    pub tasks: Vec<Task>,
}

/// `GET /api/agenda`.
#[derive(Debug, Deserialize)]
pub struct Agenda {
    pub overdue: Vec<Task>,
    pub days: Vec<AgendaDay>,
}

#[derive(Debug, Deserialize)]
pub struct AgendaDay {
    pub date: String,
    pub tasks: Vec<Task>,
}

#[derive(Debug, Deserialize)]
struct ListIds {
    lists: Vec<ListId>,
}

#[derive(Debug, Deserialize)]
struct ListId {
    id: String,
}

/// Percent-encodes a path segment or query value: everything but `A-Z a-z 0-9 - . _ ~`.
pub fn encode(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// What the commands share: the signed-in client and the machine's zone.
pub struct Reader {
    pub client: Client,
    pub zone: String,
}

impl Reader {
    pub fn new(app: &App) -> Result<Self, Error> {
        let config = app.signed_in()?;
        Ok(Reader {
            client: app.client(&config.url, Some(&config.token)),
            zone: app.viewer().zone_name().to_owned(),
        })
    }

    /// GETs `path` (with `?timeZone=` added): the JSON as it came, and as `T`.
    pub fn get<T: DeserializeOwned>(&self, app: &mut App, path: &str) -> Result<(Value, T), Error> {
        let separator = if path.contains('?') { '&' } else { '?' };
        let path = format!("{path}{separator}timeZone={}", encode(&self.zone));
        let unexpected = || Error::UnexpectedAnswer {
            url: self.client.url.clone(),
        };
        let body = app
            .call(&self.client, Method::Get, &path, None)?
            .ok_or_else(unexpected)?;
        let parsed = serde_json::from_value(body.clone()).map_err(|_| unexpected())?;
        Ok((body, parsed))
    }

    fn list(
        &self,
        app: &mut App,
        list: &str,
        completed: bool,
    ) -> Result<(Value, ListTasks), Error> {
        let query = if completed { "?completed=true" } else { "" };
        self.get(app, &format!("/api/lists/{}/tasks{query}", encode(list)))
    }
}

pub fn is_not_found(error: &Error) -> bool {
    matches!(error, Error::Api { status: 404, .. })
}

/// `tasks show [<list>…] [--completed]`, or `tasks show <task>`: one argument that names no List
/// is looked up as a Task.
pub fn show(app: &mut App, refs: &[String], completed: bool) -> Result<(), Error> {
    let reader = Reader::new(app)?;
    let refs = if refs.is_empty() {
        let (_, lists): (_, ListIds) = reader.get(app, "/api/lists")?;
        lists.lists.into_iter().map(|list| list.id).collect()
    } else {
        refs.to_vec()
    };

    let mut answers = Vec::new();
    for reference in &refs {
        match reader.list(app, reference, completed) {
            Ok(answer) => answers.push(answer),
            Err(error) if is_not_found(&error) && refs.len() == 1 => {
                return show_task(app, &reader, reference);
            }
            Err(error) => return Err(error),
        }
    }

    if app.json {
        let lists: Vec<&Value> = answers.iter().map(|(json, _)| json).collect();
        app.print_json(&json!({ "lists": lists }))
    } else {
        let lists: Vec<ListTasks> = answers.into_iter().map(|(_, list)| list).collect();
        let text = render_show(&lists, &app.viewer(), app.color);
        write!(app.out, "{text}")
    }
    .map_err(Error::from)
}

fn show_task(app: &mut App, reader: &Reader, reference: &str) -> Result<(), Error> {
    let (json, answer): (_, OneTask) = reader
        .get(app, &format!("/api/tasks/{}", encode(reference)))
        .map_err(|error| {
            if is_not_found(&error) {
                Error::NoSuchListOrTask(reference.to_owned())
            } else {
                error
            }
        })?;
    if app.json {
        app.print_json(&json)
    } else {
        let text = render_task(&answer.task, &app.viewer(), app.color);
        write!(app.out, "{text}")
    }
    .map_err(Error::from)
}

/// `tasks priority`.
pub fn priority(app: &mut App) -> Result<(), Error> {
    let reader = Reader::new(app)?;
    let (json, view): (_, PriorityView) = reader.get(app, "/api/priority")?;
    if app.json {
        app.print_json(&json)
    } else {
        let text = render_priority(&view, &app.viewer(), app.color);
        write!(app.out, "{text}")
    }
    .map_err(Error::from)
}

/// `tasks agenda`: Overdue (when the range starts today or earlier), then each day from `from`
/// (today) to `to` (7 days after `from`), both included.
pub fn agenda(app: &mut App, from: Option<Date>, to: Option<Date>) -> Result<(), Error> {
    let reader = Reader::new(app)?;
    let range: Vec<String> = [("from", from), ("to", to)]
        .into_iter()
        .filter_map(|(name, day)| Some(format!("{name}={}", day?)))
        .collect();
    let path = if range.is_empty() {
        "/api/agenda".to_owned()
    } else {
        format!("/api/agenda?{}", range.join("&"))
    };
    let (json, agenda): (_, Agenda) = reader.get(app, &path)?;
    if app.json {
        app.print_json(&json)
    } else {
        let text = render_agenda(&agenda, &app.viewer(), app.color);
        write!(app.out, "{text}")
    }
    .map_err(Error::from)
}

const BOLD: &str = "\x1b[1m";
pub const DIM: &str = "\x1b[2m";
const RED: &str = "\x1b[31m";
const RESET: &str = "\x1b[0m";

/// How lines are written: colour only on a terminal, short ids padded to one width.
pub struct Style {
    color: bool,
    id_width: usize,
}

impl Style {
    pub fn for_tasks<'a>(tasks: impl IntoIterator<Item = &'a Task>, color: bool) -> Style {
        fn widest(tasks: &[Task]) -> usize {
            tasks
                .iter()
                .map(|task| task.short_id.chars().count().max(widest(&task.subtasks)))
                .max()
                .unwrap_or(0)
        }
        let id_width = tasks
            .into_iter()
            .map(|task| task.short_id.chars().count().max(widest(&task.subtasks)))
            .max()
            .unwrap_or(0);
        Style { color, id_width }
    }

    pub fn paint(&self, code: &str, text: &str) -> String {
        if self.color {
            format!("{code}{text}{RESET}")
        } else {
            text.to_owned()
        }
    }

    fn header(&self, text: &str) -> String {
        format!("{}\n", self.paint(BOLD, text))
    }

    /// Text that starts in the column of a top-level Task's checkbox.
    fn indent(&self) -> String {
        " ".repeat(self.id_width + 2)
    }
}

/// One Task's line: `3f9a  [ ] Title  !high  Today 10:00 (1h)  due Fri 11 Dec  ↻`. A Subtask
/// (`depth` 1) is indented; `with_parent` writes a Subtask's Title after its parent's.
pub fn task_line(
    task: &Task,
    depth: usize,
    with_parent: bool,
    viewer: &Viewer,
    style: &Style,
) -> String {
    let id = style.paint(
        DIM,
        &format!("{:<width$}", task.short_id, width = style.id_width),
    );
    let checkbox = if task.completed_at.is_some() {
        "[x]"
    } else {
        "[ ]"
    };
    let title = match (&task.parent_title, with_parent) {
        (Some(parent), true) => format!("{parent} › {}", task.title),
        _ => task.title.clone(),
    };
    let mut line = format!("{id}  {}{checkbox} {title}", "  ".repeat(depth));

    let mut extra = |text: String| {
        line.push_str("  ");
        line.push_str(&text);
    };
    if let Some(priority) = &task.priority {
        let short = match priority.as_str() {
            "medium" => "med",
            other => other,
        };
        extra(format!("!{short}"));
    }
    if let Some(planned) = &task.planned {
        extra(planned.format(viewer));
    }
    if let Some(due) = &task.due {
        let date = due.format(viewer);
        if task.completed_at.is_none() && due.is_overdue(viewer) {
            extra(style.paint(RED, &viewer.language.t("date.overdue", &[("date", &date)])));
        } else {
            extra(viewer.language.t("date.due", &[("date", &date)]));
        }
    }
    if task.recurrence.is_some() {
        extra("↻".to_owned());
    }
    line.push('\n');
    line
}

/// Tasks with their Subtasks indented under them.
fn nested_lines(tasks: &[Task], viewer: &Viewer, style: &Style) -> String {
    tasks
        .iter()
        .flat_map(|task| {
            std::iter::once(task_line(task, 0, false, viewer, style)).chain(
                task.subtasks
                    .iter()
                    .map(|subtask| task_line(subtask, 1, false, viewer, style)),
            )
        })
        .collect()
}

/// Groups under headers, separated by blank lines.
fn sections(sections: Vec<String>) -> String {
    sections.join("\n")
}

/// The readable `tasks show`: each List under its name, with a Completed section when asked.
pub fn render_show(lists: &[ListTasks], viewer: &Viewer, color: bool) -> String {
    let all = lists
        .iter()
        .flat_map(|list| list.tasks.iter().chain(list.completed.iter().flatten()));
    let style = Style::for_tasks(all, color);
    let t = |key: &str| viewer.language.t(key, &[]);
    sections(
        lists
            .iter()
            .map(|list| {
                let mut text = style.header(&list.list.name);
                if list.tasks.is_empty() {
                    text.push_str(&format!("{}{}\n", style.indent(), t("show.no_tasks")));
                }
                text.push_str(&nested_lines(&list.tasks, viewer, &style));
                if let Some(completed) = list.completed.as_ref().filter(|c| !c.is_empty()) {
                    text.push_str(&format!("{}{}\n", style.indent(), t("show.completed")));
                    text.push_str(&nested_lines(completed, viewer, &style));
                }
                text
            })
            .collect(),
    )
}

/// The readable `tasks show <task>`: its line, then its description, Recurrence in words, and
/// Subtasks.
pub fn render_task(task: &Task, viewer: &Viewer, color: bool) -> String {
    let style = Style::for_tasks([task], color);
    let indent = style.indent();
    let mut text = task_line(task, 0, true, viewer, &style);
    for line in task.description.lines() {
        if line.trim().is_empty() {
            text.push('\n');
        } else {
            text.push_str(&format!("{indent}{line}\n"));
        }
    }
    if let Some(recurrence) = &task.recurrence {
        text.push_str(&format!("{indent}↻ {}\n", recurrence.describe(viewer)));
    }
    for subtask in &task.subtasks {
        text.push_str(&task_line(subtask, 1, false, viewer, &style));
    }
    text
}

/// The readable `tasks priority`: High, Medium and Low, the empty ones left out.
pub fn render_priority(view: &PriorityView, viewer: &Viewer, color: bool) -> String {
    let style = Style::for_tasks(view.groups.iter().flat_map(|g| &g.tasks), color);
    let groups: Vec<String> = view
        .groups
        .iter()
        .filter(|group| !group.tasks.is_empty())
        .map(|group| {
            let name = viewer
                .language
                .t(&format!("priority.{}", group.priority), &[]);
            let lines: String = group
                .tasks
                .iter()
                .map(|task| task_line(task, 0, true, viewer, &style))
                .collect();
            format!("{}{lines}", style.header(&name))
        })
        .collect();
    if groups.is_empty() {
        return format!("{}\n", viewer.language.t("priority.none", &[]));
    }
    sections(groups)
}

/// The readable `tasks agenda`: Overdue first, then each day that has Tasks.
pub fn render_agenda(agenda: &Agenda, viewer: &Viewer, color: bool) -> String {
    let all = agenda
        .overdue
        .iter()
        .chain(agenda.days.iter().flat_map(|day| &day.tasks));
    let style = Style::for_tasks(all, color);
    let lines = |tasks: &[Task]| -> String {
        tasks
            .iter()
            .map(|task| task_line(task, 0, true, viewer, &style))
            .collect()
    };
    let mut groups = Vec::new();
    if !agenda.overdue.is_empty() {
        let header = viewer.language.t("agenda.overdue", &[]);
        let header = style.paint(RED, &style.paint(BOLD, &header));
        groups.push(format!("{header}\n{}", lines(&agenda.overdue)));
    }
    for day in &agenda.days {
        let name = TaskDate::Date {
            date: day.date.clone(),
        }
        .format(viewer);
        groups.push(format!("{}{}", style.header(&name), lines(&day.tasks)));
    }
    if groups.is_empty() {
        return format!("{}\n", viewer.language.t("agenda.none", &[]));
    }
    sections(groups)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dates::tests::viewer;
    use crate::i18n::Language;

    fn task(id: &str, title: &str, extra: Value) -> Task {
        let mut json = json!({
            "id": format!("{id}-full"), "shortId": id, "title": title, "description": "",
            "planned": null, "due": null, "priority": null, "completedAt": null,
            "recurrence": null, "listId": "l", "position": "a0", "later": "ignored"
        });
        json.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        serde_json::from_value(json).unwrap()
    }

    fn day(date: &str) -> Value {
        json!({ "kind": "date", "date": date })
    }

    fn weekly() -> Value {
        json!({ "frequency": "weekly", "interval": 1, "weekdays": [1, 4],
                "end": { "kind": "never" }, "anchor": "schedule" })
    }

    fn sample_lists() -> Vec<ListTasks> {
        let party = Task {
            subtasks: vec![
                task("b21c", "Invite people", json!({ "due": day("2026-12-08") })),
                task(
                    "c0de1",
                    "Book room",
                    json!({ "completedAt": "2026-12-01T10:00:00Z" }),
                ),
            ],
            ..task(
                "3f9a",
                "Plan party",
                json!({ "priority": "high", "recurrence": weekly(), "planned": {
                    "kind": "timed", "dateTime": "2026-12-11T18:00", "timeZone": "Europe/Berlin",
                    "durationMinutes": 120 } }),
            )
        };
        vec![
            ListTasks {
                list: ListHeading {
                    name: "Chores".into(),
                },
                tasks: vec![
                    party,
                    task(
                        "77ab",
                        "Milk",
                        json!({ "priority": "medium", "due": day("2026-12-10") }),
                    ),
                ],
                completed: Some(vec![task(
                    "9e0f",
                    "Taxes",
                    json!({ "completedAt": "2026-12-02T10:00:00Z", "due": day("2026-12-01") }),
                )]),
            },
            ListTasks {
                list: ListHeading {
                    name: "Hidden".into(),
                },
                tasks: vec![],
                completed: Some(vec![]),
            },
        ]
    }

    #[test]
    fn show_in_english() {
        assert_eq!(
            render_show(&sample_lists(), &viewer(Language::En), false),
            "Chores\n\
             3f9a   [ ] Plan party  !high  Fri 11 Dec 18:00 (2h)  ↻\n\
             b21c     [ ] Invite people  overdue Yesterday\n\
             c0de1    [x] Book room\n\
             77ab   [ ] Milk  !med  due Tomorrow\n\
             \x20      Completed\n\
             9e0f   [x] Taxes  due Tue 1 Dec\n\
             \n\
             Hidden\n\
             \x20      No open Tasks.\n"
        );
    }

    #[test]
    fn show_in_german() {
        assert_eq!(
            render_show(&sample_lists(), &viewer(Language::De), false),
            "Chores\n\
             3f9a   [ ] Plan party  !high  Fr. 11. Dez. 18:00 (2 Std.)  ↻\n\
             b21c     [ ] Invite people  überfällig Gestern\n\
             c0de1    [x] Book room\n\
             77ab   [ ] Milk  !med  fällig Morgen\n\
             \x20      Erledigt\n\
             9e0f   [x] Taxes  fällig Di. 1. Dez.\n\
             \n\
             Hidden\n\
             \x20      Keine offenen Aufgaben.\n"
        );
    }

    #[test]
    fn colour_marks_ids_headers_and_overdue() {
        let lists = sample_lists();
        let text = render_show(&lists[..1], &viewer(Language::En), true);
        assert!(text.starts_with("\x1b[1mChores\x1b[0m\n\x1b[2m3f9a \x1b[0m  [ ] Plan party"));
        assert!(text.contains("\x1b[31moverdue Yesterday\x1b[0m"));
        // A Completed Task is never overdue.
        assert!(text.contains("[x] Taxes  due Tue 1 Dec\n"));
    }

    #[test]
    fn one_task_in_full() {
        let party = Task {
            description: "Bring cake.\n\nAnd candles.".into(),
            ..sample_lists().remove(0).tasks.remove(0)
        };
        assert_eq!(
            render_task(&party, &viewer(Language::En), false),
            "3f9a   [ ] Plan party  !high  Fri 11 Dec 18:00 (2h)  ↻\n\
             \x20      Bring cake.\n\
             \n\
             \x20      And candles.\n\
             \x20      ↻ Repeats weekly on Mon, Thu\n\
             b21c     [ ] Invite people  overdue Yesterday\n\
             c0de1    [x] Book room\n"
        );
        assert_eq!(
            render_task(&party, &viewer(Language::De), false)
                .lines()
                .nth(4),
            Some("       ↻ Wiederholt sich wöchentlich am Mo., Do.")
        );
        let subtask = task(
            "b21c",
            "Invite people",
            json!({ "parentTitle": "Plan party" }),
        );
        assert_eq!(
            render_task(&subtask, &viewer(Language::En), false),
            "b21c  [ ] Plan party › Invite people\n"
        );
    }

    fn sample_priority() -> PriorityView {
        let group = |priority: &str, tasks| PriorityGroup {
            priority: priority.into(),
            tasks,
        };
        PriorityView {
            groups: vec![
                group(
                    "high",
                    vec![
                        task(
                            "3f9a",
                            "Taxes",
                            json!({ "priority": "high", "due": day("2026-12-09") }),
                        ),
                        task(
                            "b21c12",
                            "Cake",
                            json!({ "priority": "high", "parentTitle": "Party" }),
                        ),
                    ],
                ),
                group("medium", vec![]),
                group(
                    "low",
                    vec![task("c0de", "Plants", json!({ "priority": "low" }))],
                ),
            ],
        }
    }

    #[test]
    fn priority_in_english_and_german() {
        assert_eq!(
            render_priority(&sample_priority(), &viewer(Language::En), false),
            "High\n\
             3f9a    [ ] Taxes  !high  due Today\n\
             b21c12  [ ] Party › Cake  !high\n\
             \n\
             Low\n\
             c0de    [ ] Plants  !low\n"
        );
        assert_eq!(
            render_priority(&sample_priority(), &viewer(Language::De), false),
            "Hoch\n\
             3f9a    [ ] Taxes  !high  fällig Heute\n\
             b21c12  [ ] Party › Cake  !high\n\
             \n\
             Niedrig\n\
             c0de    [ ] Plants  !low\n"
        );
        let empty = PriorityView { groups: vec![] };
        assert_eq!(
            render_priority(&empty, &viewer(Language::De), false),
            "Keine offenen Aufgaben mit Priorität.\n"
        );
    }

    fn sample_agenda() -> Agenda {
        let at = |date_time: &str| {
            json!({ "kind": "timed", "dateTime": date_time, "timeZone": "Europe/Berlin",
                    "durationMinutes": 60 })
        };
        Agenda {
            overdue: vec![task("3f9a", "Rent", json!({ "due": day("2026-12-01") }))],
            days: vec![
                AgendaDay {
                    date: "2026-12-09".into(),
                    tasks: vec![task(
                        "b21c",
                        "Standup",
                        json!({ "planned": at("2026-12-09T10:00"), "recurrence": weekly() }),
                    )],
                },
                AgendaDay {
                    date: "2026-12-14".into(),
                    tasks: vec![task(
                        "c0de",
                        "Invite people",
                        json!({ "parentTitle": "Party", "due": day("2026-12-14") }),
                    )],
                },
            ],
        }
    }

    #[test]
    fn agenda_in_english() {
        assert_eq!(
            render_agenda(&sample_agenda(), &viewer(Language::En), false),
            "Overdue\n\
             3f9a  [ ] Rent  overdue Tue 1 Dec\n\
             \n\
             Today\n\
             b21c  [ ] Standup  Today 10:00 (1h)  ↻\n\
             \n\
             Mon 14 Dec\n\
             c0de  [ ] Party › Invite people  due Mon 14 Dec\n"
        );
        let empty = Agenda {
            overdue: vec![],
            days: vec![],
        };
        assert_eq!(
            render_agenda(&empty, &viewer(Language::En), false),
            "Nothing planned or due.\n"
        );
    }

    #[test]
    fn agenda_in_german() {
        assert_eq!(
            render_agenda(&sample_agenda(), &viewer(Language::De), false),
            "Überfällig\n\
             3f9a  [ ] Rent  überfällig Di. 1. Dez.\n\
             \n\
             Heute\n\
             b21c  [ ] Standup  Heute 10:00 (1 Std.)  ↻\n\
             \n\
             Mo. 14. Dez.\n\
             c0de  [ ] Party › Invite people  fällig Mo. 14. Dez.\n"
        );
    }

    #[test]
    fn encodes_references_and_zones() {
        assert_eq!(encode("Einkäufe & mehr"), "Eink%C3%A4ufe%20%26%20mehr");
        assert_eq!(encode("Etc/GMT+1"), "Etc%2FGMT%2B1");
        assert_eq!(encode("3f9a-b_c.d~"), "3f9a-b_c.d~");
    }
}
