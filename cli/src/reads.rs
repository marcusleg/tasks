//! The reads (ADR 0007): `tasks lists`, `show`, `priority` and `agenda`. `--json` prints the
//! server's answers; the readable output writes one line per Task: short id, checkbox, Title,
//! then Priority, Planned Date, Due Date and ↻ for a Recurrence, when set.

use jiff::civil::Date;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::api::{self, Client, Method};
use crate::app::App;
use crate::dates::{Recurrence, TaskDate, Viewer};
use crate::error::Error;
use crate::i18n::Language;

/// A Task's Priority.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Priority {
    High,
    Medium,
    Low,
}

impl Priority {
    fn name(self) -> &'static str {
        match self {
            Priority::High => "high",
            Priority::Medium => "medium",
            Priority::Low => "low",
        }
    }
}

/// A Task as the server answers it (`SerializedTask`, plus `shortId` from the reads); other
/// fields are ignored.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    /// Missing from write answers (`TaskChanges`); the CLI fills it in before printing them.
    #[serde(default)]
    pub short_id: String,
    pub list_id: String,
    pub parent_id: Option<String>,
    pub title: String,
    pub description: String,
    pub planned: Option<TaskDate>,
    pub due: Option<TaskDate>,
    pub priority: Option<Priority>,
    pub completed_at: Option<String>,
    pub recurrence: Option<Recurrence>,
    /// In the Priority View and the Agenda, and for one Task: a Subtask's parent.
    #[serde(default)]
    pub parent_title: Option<String>,
    /// A top-level Task's Subtasks, where the answer nests them.
    #[serde(default)]
    pub subtasks: Vec<Task>,
}

/// A List as one List's answers carry it: `{ list }` and the start of `GET /api/lists/[ref]/tasks`.
#[derive(Debug, Deserialize)]
pub struct ListRef {
    pub id: String,
    pub name: String,
}

/// `POST /api/lists` and `PATCH /api/lists/[ref]`.
#[derive(Debug, Deserialize)]
pub struct ListAnswer {
    pub list: ListRef,
}

/// `GET /api/lists`: the User's Lists in List order.
#[derive(Debug, Deserialize)]
pub struct Lists {
    pub lists: Vec<ListSummary>,
}

/// A List of `GET /api/lists`, with its counts (Subtasks included in both).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListSummary {
    pub id: String,
    pub name: String,
    pub short_id: String,
    pub open_count: u64,
    pub total_count: u64,
}

/// `GET /api/lists/[ref]/tasks`.
#[derive(Debug, Deserialize)]
pub struct ListTasks {
    pub list: ListRef,
    pub tasks: Vec<Task>,
    #[serde(default)]
    pub completed: Option<Vec<Task>>,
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
    pub priority: Priority,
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

/// The signed-in User's side of the API: the client and the machine's zone. The reads are here,
/// the writes in `writes`.
pub struct Session {
    pub client: Client,
    pub zone: String,
}

impl Session {
    pub fn new(app: &App) -> Result<Self, Error> {
        let config = app.signed_in()?;
        Ok(Session {
            client: app.client(&config.url, Some(&config.token)),
            zone: app.viewer().zone_name().to_owned(),
        })
    }

    /// `body` as `T`, or [`Error::UnexpectedAnswer`].
    pub fn parse<T: DeserializeOwned>(&self, body: &Value) -> Result<T, Error> {
        api::parse(&self.client.url, Some(body))
    }

    /// GETs `path` (with `?timeZone=` added): the JSON as it came, and as `T`.
    pub fn get<T: DeserializeOwned>(&self, app: &mut App, path: &str) -> Result<(Value, T), Error> {
        let separator = if path.contains('?') { '&' } else { '?' };
        let path = format!("{path}{separator}timeZone={}", encode(&self.zone));
        let body = app
            .call(&self.client, Method::Get, &path, None)?
            .unwrap_or(Value::Null);
        let parsed = self.parse(&body)?;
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

/// A 404 as `missing`: the reference the CLI sent names nothing.
pub fn or_missing(missing: impl FnOnce() -> Error) -> impl FnOnce(Error) -> Error {
    |error| {
        if is_not_found(&error) {
            missing()
        } else {
            error
        }
    }
}

/// `tasks lists`: each List's short id, name and open Tasks, in List order.
pub fn lists(app: &mut App) -> Result<(), Error> {
    let session = Session::new(app)?;
    let (json, lists): (_, Lists) = session.get(app, "/api/lists")?;
    app.print(&json, |app| {
        render_lists(&lists.lists, app.language, app.color)
    })
}

/// `tasks show [<list>…] [--completed]`, or `tasks show <task>`: one argument that names no List
/// is looked up as a Task.
pub fn show(app: &mut App, refs: &[String], completed: bool) -> Result<(), Error> {
    let session = Session::new(app)?;
    let refs = if refs.is_empty() {
        let (_, lists): (_, Lists) = session.get(app, "/api/lists")?;
        lists.lists.into_iter().map(|list| list.id).collect()
    } else {
        refs.to_vec()
    };

    let mut answers = Vec::new();
    for reference in &refs {
        match session.list(app, reference, completed) {
            Ok(answer) => answers.push(answer),
            Err(error) if is_not_found(&error) && refs.len() == 1 => {
                return show_task(app, &session, reference);
            }
            Err(error) => return Err(error),
        }
    }

    let (json, lists): (Vec<Value>, Vec<ListTasks>) = answers.into_iter().unzip();
    app.print(&json!({ "lists": json }), |app| {
        render_show(&lists, &app.viewer(), app.color)
    })
}

fn show_task(app: &mut App, session: &Session, reference: &str) -> Result<(), Error> {
    let (json, answer): (_, OneTask) = session
        .get(app, &format!("/api/tasks/{}", encode(reference)))
        .map_err(or_missing(|| Error::NoSuchListOrTask(reference.to_owned())))?;
    app.print(&json, |app| {
        render_task(&answer.task, &app.viewer(), app.color)
    })
}

/// `tasks priority`.
pub fn priority(app: &mut App) -> Result<(), Error> {
    let session = Session::new(app)?;
    let (json, view): (_, PriorityView) = session.get(app, "/api/priority")?;
    app.print(&json, |app| {
        render_priority(&view, &app.viewer(), app.color)
    })
}

/// `tasks agenda`: Overdue (when the range starts today or earlier), then each day from `from`
/// (today) to `to` (7 days after `from`), both included.
pub fn agenda(app: &mut App, from: Option<Date>, to: Option<Date>) -> Result<(), Error> {
    let session = Session::new(app)?;
    let range: Vec<String> = [("from", from), ("to", to)]
        .into_iter()
        .filter_map(|(name, day)| Some(format!("{name}={}", day?)))
        .collect();
    let path = if range.is_empty() {
        "/api/agenda".to_owned()
    } else {
        format!("/api/agenda?{}", range.join("&"))
    };
    let (json, agenda): (_, Agenda) = session.get(app, &path)?;
    app.print(&json, |app| {
        render_agenda(&agenda, &app.viewer(), app.color)
    })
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

    /// A short id, padded and dimmed.
    fn id(&self, short_id: &str) -> String {
        self.paint(DIM, &format!("{short_id:<width$}", width = self.id_width))
    }

    fn header(&self, text: &str) -> String {
        format!("{}\n", self.paint(BOLD, text))
    }

    /// Text that starts in the column of a top-level Task's checkbox.
    fn indent(&self) -> String {
        " ".repeat(self.id_width + 2)
    }
}

/// The readable `tasks lists`: one line per List, columns aligned.
pub fn render_lists(lists: &[ListSummary], language: Language, color: bool) -> String {
    if lists.is_empty() {
        return format!("{}\n", language.t("lists.none", &[]));
    }
    let width = |text: &str| text.chars().count();
    let style = Style {
        color,
        id_width: lists.iter().map(|l| width(&l.short_id)).max().unwrap_or(0),
    };
    let name_width = lists.iter().map(|l| width(&l.name)).max().unwrap_or(0);
    lists
        .iter()
        .map(|list| {
            let open = language.t("lists.open", &[("count", &list.open_count.to_string())]);
            let id = style.id(&list.short_id);
            format!("{id}  {:<name_width$}  {open}\n", list.name)
        })
        .collect()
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
    let id = style.id(&task.short_id);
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
    if let Some(priority) = task.priority {
        extra(
            viewer
                .language
                .t(&format!("priority.mark_{}", priority.name()), &[]),
        );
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
                .t(&format!("priority.{}", group.priority.name()), &[]);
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
                list: ListRef {
                    id: "l1".into(),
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
                list: ListRef {
                    id: "l2".into(),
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
             3f9a   [ ] Plan party  !hoch  Fr. 11. Dez. 18:00 (2 Std.)  ↻\n\
             b21c     [ ] Invite people  überfällig Gestern\n\
             c0de1    [x] Book room\n\
             77ab   [ ] Milk  !mittel  fällig Morgen\n\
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
        let group = |priority, tasks| PriorityGroup { priority, tasks };
        PriorityView {
            groups: vec![
                group(
                    Priority::High,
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
                group(Priority::Medium, vec![]),
                group(
                    Priority::Low,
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
             3f9a    [ ] Taxes  !hoch  fällig Heute\n\
             b21c12  [ ] Party › Cake  !hoch\n\
             \n\
             Niedrig\n\
             c0de    [ ] Plants  !niedrig\n"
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

    fn sample_lists_summary() -> Vec<ListSummary> {
        let list = |id: &str, name: &str, open| ListSummary {
            id: format!("{id}-full"),
            name: name.into(),
            short_id: id.into(),
            open_count: open,
            total_count: open,
        };
        vec![
            list("3f9a", "Groceries", 4),
            list("b21c12", "Work", 12),
            list("0c4e", "Einkäufe", 0),
        ]
    }

    #[test]
    fn lists_in_english() {
        assert_eq!(
            render_lists(&sample_lists_summary(), Language::En, false),
            "3f9a    Groceries  4 open\n\
             b21c12  Work       12 open\n\
             0c4e    Einkäufe   0 open\n"
        );
        assert_eq!(render_lists(&[], Language::En, false), "No Lists.\n");
    }

    #[test]
    fn lists_in_german() {
        assert_eq!(
            render_lists(&sample_lists_summary(), Language::De, false),
            "3f9a    Groceries  4 offen\n\
             b21c12  Work       12 offen\n\
             0c4e    Einkäufe   0 offen\n"
        );
        assert_eq!(render_lists(&[], Language::De, false), "Keine Listen.\n");
    }

    #[test]
    fn colour_dims_the_short_ids() {
        let text = render_lists(&sample_lists_summary()[..1], Language::En, true);
        assert_eq!(text, "\x1b[2m3f9a\x1b[0m  Groceries  4 open\n");
    }

    #[test]
    fn encodes_references_and_zones() {
        assert_eq!(encode("Einkäufe & mehr"), "Eink%C3%A4ufe%20%26%20mehr");
        assert_eq!(encode("Etc/GMT+1"), "Etc%2FGMT%2B1");
        assert_eq!(encode("3f9a-b_c.d~"), "3f9a-b_c.d~");
    }
}
