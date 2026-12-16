//! The writes (ADR 0007): `tasks add`, `edit`, `done`, `reopen`, `rm` and `mv`, and
//! `tasks lists add|rename|rm`, with the app's Occurrence-scope rules (CONTEXT.md → Occurrence).
//!
//! A change to an open recurring Task, or to a Subtask of one, needs `--this` or `--future` where
//! the app would ask; `applyTo` is always sent, so the server's default never decides. Completing,
//! reopening and moving never ask.
//!
//! `--json` prints the server's answer as it is: a `TaskChanges`, or for `done`, `reopen` and `rm`
//! an array with one entry per Task, in the order given. The readable output prints every Task the
//! answer changed, with the cascades labelled.

use std::collections::{HashMap, HashSet};

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::api::Method;
use crate::app::App;
use crate::dates::Viewer;
use crate::error::{Error, ScopeAction};
use crate::reads::{self, DIM, OneTask, Reader, Style, Task, encode, is_not_found};

/// Which Occurrences of a recurring Task a change reaches: `--this` or `--future`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyTo {
    Occurrence,
    Future,
}

impl ApplyTo {
    fn as_str(self) -> &'static str {
        match self {
            ApplyTo::Occurrence => "occurrence",
            ApplyTo::Future => "future",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Priority {
    High,
    Medium,
    Low,
    None,
}

impl Priority {
    fn to_json(self) -> Value {
        match self {
            Priority::High => json!("high"),
            Priority::Medium => json!("medium"),
            Priority::Low => json!("low"),
            Priority::None => Value::Null,
        }
    }
}

/// `--description`: the text, or `-` for stdin.
fn description(app: &mut App, value: String) -> Result<String, Error> {
    if value == "-" {
        app.read_input()
    } else {
        Ok(value)
    }
}

/// What `tasks add` adds.
pub struct NewTask {
    pub title: String,
    pub list: Option<String>,
    pub parent: Option<String>,
    pub description: Option<String>,
    pub scope: Option<ApplyTo>,
}

/// What `tasks edit` changes.
pub struct TaskEdit {
    pub title: Option<String>,
    pub description: Option<String>,
    pub priority: Option<Priority>,
    pub scope: Option<ApplyTo>,
}

/// Where `tasks mv` moves a Task.
pub enum Destination {
    List(String),
    Parent(String),
    Top,
}

/// The command a change answer came from, for labelling its cascades.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Add,
    Edit,
    Done,
    Reopen,
    Rm,
    Mv,
}

/// `TaskChanges`: what a write changed. `undo` and other fields are ignored.
#[derive(Debug, Default, Deserialize)]
pub struct Changes {
    #[serde(default)]
    pub upserted: Vec<Task>,
    #[serde(default)]
    pub deleted: Vec<String>,
}

/// The Task a write is about, read before it: with its Subtasks, and its parent with the parent's
/// Subtasks. It gives the change output the short ids and Titles the answer lacks.
pub struct Family {
    pub target: Task,
    pub parent: Option<Task>,
}

impl Family {
    /// Every Task read, by id, without their nested Subtasks.
    fn known(&self) -> HashMap<String, Task> {
        let mut known = HashMap::new();
        add_known(&mut known, &self.target);
        if let Some(parent) = &self.parent {
            add_known(&mut known, parent);
        }
        known
    }

    /// The recurring Task a change to the target concerns, as the app decides (`seriesTarget`):
    /// the target while it is an open Occurrence, or its parent while that is one. Its Title,
    /// and the target's if it is the parent's Subtask.
    fn series(&self) -> Option<(String, Option<String>)> {
        series(&self.target, self.parent.as_ref())
    }
}

fn series(task: &Task, parent: Option<&Task>) -> Option<(String, Option<String>)> {
    if task.completed_at.is_some() {
        return None;
    }
    if task.recurrence.is_some() {
        return Some((task.title.clone(), None));
    }
    parent
        .filter(|parent| parent.recurrence.is_some() && parent.completed_at.is_none())
        .map(|parent| (parent.title.clone(), Some(task.title.clone())))
}

/// A 404 as `missing`: the reference the CLI sent names nothing.
fn or_missing(missing: impl FnOnce() -> Error) -> impl FnOnce(Error) -> Error {
    |error| {
        if is_not_found(&error) {
            missing()
        } else {
            error
        }
    }
}

fn add_known(known: &mut HashMap<String, Task>, task: &Task) {
    for subtask in &task.subtasks {
        add_known(known, subtask);
    }
    known.insert(
        task.id.clone(),
        Task {
            subtasks: Vec::new(),
            ..task.clone()
        },
    );
}

/// The `applyTo` to send: the choice for a change the app would ask about, which then is required;
/// otherwise "future", which is what the app sends (nothing to choose, so the server's default).
fn apply_to(
    series: Option<(String, Option<String>)>,
    scope: Option<ApplyTo>,
    action: ScopeAction,
) -> Result<ApplyTo, Error> {
    match (series, scope) {
        (None, _) => Ok(ApplyTo::Future),
        (Some(_), Some(scope)) => Ok(scope),
        (Some((series, subtask)), None) => Err(Error::ScopeRequired {
            action,
            series,
            subtask,
        }),
    }
}

/// The writes' requests, on top of the reads'.
trait Writes {
    fn send(
        &self,
        app: &mut App,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, Error>;
    fn task(&self, app: &mut App, reference: &str) -> Result<Task, Error>;
    fn family(&self, app: &mut App, reference: &str) -> Result<Family, Error>;
    fn list_id(&self, app: &mut App, reference: &str) -> Result<String, Error>;
}

/// The start of `GET /api/lists/[ref]/tasks`, which resolves a List reference.
#[derive(Deserialize)]
struct ResolvedList {
    list: ListId,
}

#[derive(Deserialize)]
struct ListId {
    id: String,
}

impl Writes for Reader {
    /// A write: the answer's JSON (`null` for none).
    fn send(
        &self,
        app: &mut App,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, Error> {
        Ok(app
            .call(&self.client, method, path, body)?
            .unwrap_or(Value::Null))
    }

    /// One Task with its Subtasks; an unknown reference is [`Error::NoSuchTask`].
    fn task(&self, app: &mut App, reference: &str) -> Result<Task, Error> {
        self.get::<OneTask>(app, &format!("/api/tasks/{}", encode(reference)))
            .map(|(_, one)| one.task)
            .map_err(or_missing(|| Error::NoSuchTask(reference.to_owned())))
    }

    fn family(&self, app: &mut App, reference: &str) -> Result<Family, Error> {
        let target = self.task(app, reference)?;
        let parent = match &target.parent_id {
            Some(id) => Some(self.task(app, id)?),
            None => None,
        };
        Ok(Family { target, parent })
    }

    /// The full id of a List: its name, short id or id.
    fn list_id(&self, app: &mut App, reference: &str) -> Result<String, Error> {
        self.get::<ResolvedList>(app, &format!("/api/lists/{}/tasks", encode(reference)))
            .map(|(_, resolved)| resolved.list.id)
            .map_err(or_missing(|| Error::NoSuchList(reference.to_owned())))
    }
}

/// A write's answer and what the change output needs to label it.
struct Written {
    answer: Value,
    action: Action,
    /// The Task the command named; for `add`, the new one.
    target: Option<String>,
    target_parent: Option<String>,
    /// The Tasks read before the write, by id.
    known: HashMap<String, Task>,
}

impl Written {
    fn new(answer: Value, action: Action, family: &Family) -> Self {
        Written {
            answer,
            action,
            target: Some(family.target.id.clone()),
            target_parent: family.target.parent_id.clone(),
            known: family.known(),
        }
    }
}

#[derive(Deserialize)]
struct FirstLists {
    lists: Vec<ListId>,
}

/// `tasks add <title>`: to `-l`, to the first List, or as a Subtask of `--parent`.
pub fn add(app: &mut App, new: NewTask) -> Result<(), Error> {
    let reader = Reader::new(app)?;
    let description = new.description.map(|d| description(app, d)).transpose()?;
    let mut known = HashMap::new();
    let (list_id, parent_id, applies) = match &new.parent {
        Some(parent) => {
            let parent = reader.task(app, parent)?;
            let applies = apply_to(series(&parent, None), new.scope, ScopeAction::AddSubtask)?;
            add_known(&mut known, &parent);
            (parent.list_id, Some(parent.id), applies)
        }
        None => {
            let list_id = match &new.list {
                Some(list) => reader.list_id(app, list)?,
                None => {
                    let (_, lists): (_, FirstLists) = reader.get(app, "/api/lists")?;
                    lists.lists.into_iter().next().ok_or(Error::NoLists)?.id
                }
            };
            (list_id, None, ApplyTo::Future)
        }
    };

    let mut body = json!({
        "listId": list_id,
        "title": new.title,
        "applyTo": applies.as_str(),
    });
    if let Some(parent_id) = &parent_id {
        body["parentId"] = json!(parent_id);
    }
    if let Some(description) = description {
        body["description"] = json!(description);
    }
    let answer = reader.send(app, Method::Post, "/api/tasks", Some(&body))?;
    let target = answer
        .pointer("/upserted/0/id")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let written = Written {
        answer,
        action: Action::Add,
        target,
        target_parent: parent_id,
        known,
    };
    print_written(app, &reader, written)
}

/// `tasks edit <task>`: Title, description and Priority.
pub fn edit(app: &mut App, reference: &str, edit: TaskEdit) -> Result<(), Error> {
    let reader = Reader::new(app)?;
    let description = edit.description.map(|d| description(app, d)).transpose()?;
    let family = reader.family(app, reference)?;
    let applies = apply_to(family.series(), edit.scope, ScopeAction::Edit)?;

    let mut body = Map::new();
    if let Some(title) = edit.title {
        body.insert("title".into(), json!(title));
    }
    if let Some(description) = description {
        body.insert("description".into(), json!(description));
    }
    if let Some(priority) = edit.priority {
        body.insert("priority".into(), priority.to_json());
    }
    body.insert("applyTo".into(), json!(applies.as_str()));
    let path = format!("/api/tasks/{}", encode(&family.target.id));
    let answer = reader.send(app, Method::Patch, &path, Some(&Value::Object(body)))?;
    print_written(app, &reader, Written::new(answer, Action::Edit, &family))
}

/// `tasks mv <task>`: to the top of another List, under a parent (as its last Subtask), or out of
/// its parent to right after it, as the app's outdent does (`stepMove`).
pub fn mv(app: &mut App, reference: &str, destination: Destination) -> Result<(), Error> {
    let reader = Reader::new(app)?;
    let family = reader.family(app, reference)?;
    let body = match destination {
        Destination::List(list) => {
            json!({ "listId": reader.list_id(app, &list)?, "parentId": null })
        }
        Destination::Parent(parent) => {
            let parent = reader.task(app, &parent)?;
            json!({ "listId": parent.list_id, "parentId": parent.id })
        }
        Destination::Top => {
            let target = &family.target;
            let parent = target
                .parent_id
                .as_ref()
                .ok_or_else(|| Error::NotASubtask(target.title.clone()))?;
            json!({ "listId": target.list_id, "parentId": null, "after": parent })
        }
    };
    let path = format!("/api/tasks/{}/move", encode(&family.target.id));
    let answer = reader.send(app, Method::Post, &path, Some(&body))?;
    print_written(app, &reader, Written::new(answer, Action::Mv, &family))
}

/// `tasks done <task>…`.
pub fn done(app: &mut App, references: &[String]) -> Result<(), Error> {
    each(app, references, |app, reader, reference| {
        let family = reader.family(app, reference)?;
        let body = json!({ "timeZone": reader.zone });
        let path = format!("/api/tasks/{}/complete", encode(&family.target.id));
        let answer = reader.send(app, Method::Post, &path, Some(&body))?;
        Ok(Written::new(answer, Action::Done, &family))
    })
}

#[derive(Deserialize)]
struct ListTasks {
    tasks: Vec<Task>,
}

/// `tasks reopen <task>…`.
pub fn reopen(app: &mut App, references: &[String]) -> Result<(), Error> {
    each(app, references, |app, reader, reference| {
        let family = reader.family(app, reference)?;
        let mut known = family.known();
        // Reopening an Occurrence may delete the current one it created: read it first, to say
        // which it was.
        let recurs = family.target.recurrence.is_some()
            || family
                .parent
                .as_ref()
                .is_some_and(|p| p.recurrence.is_some());
        if recurs && !app.json {
            let path = format!("/api/lists/{}/tasks", encode(&family.target.list_id));
            let (_, list): (_, ListTasks) = reader.get(app, &path)?;
            for task in &list.tasks {
                add_known(&mut known, task);
            }
        }
        let path = format!("/api/tasks/{}/reopen", encode(&family.target.id));
        let answer = reader.send(app, Method::Post, &path, Some(&json!({})))?;
        Ok(Written {
            known,
            ..Written::new(answer, Action::Reopen, &family)
        })
    })
}

/// `tasks rm <task>…`.
pub fn rm(app: &mut App, references: &[String], scope: Option<ApplyTo>) -> Result<(), Error> {
    each(app, references, |app, reader, reference| {
        let family = reader.family(app, reference)?;
        let applies = apply_to(family.series(), scope, ScopeAction::Delete)?;
        let path = format!(
            "/api/tasks/{}?applyTo={}&timeZone={}",
            encode(&family.target.id),
            applies.as_str(),
            encode(&reader.zone)
        );
        let answer = reader.send(app, Method::Delete, &path, None)?;
        Ok(Written::new(answer, Action::Rm, &family))
    })
}

/// Runs `write` for each Task on its own and fails if any failed. Readable output prints each
/// one's changes and reports each failure on stderr; a single Task's failure reads like any
/// command's. `--json` prints an array instead, one entry per Task: its answer, or its
/// `{ "error" }` with the `ref`; stderr then only says that some failed.
fn each(
    app: &mut App,
    references: &[String],
    mut write: impl FnMut(&mut App, &Reader, &str) -> Result<Written, Error>,
) -> Result<(), Error> {
    let reader = Reader::new(app)?;
    let mut answers = Vec::new();
    let mut failed = 0;
    for reference in references {
        match write(app, &reader, reference) {
            Err(error) if references.len() == 1 && !app.json => return Err(error),
            Ok(written) if app.json => answers.push(written.answer),
            Ok(written) => print_written(app, &reader, written)?,
            Err(error) => {
                failed += 1;
                if app.json {
                    let mut json = error.to_json();
                    json["error"]["ref"] = json!(reference);
                    answers.push(json);
                } else {
                    let message = error.message(app.language);
                    writeln!(app.err, "{reference}: {message}")?;
                }
            }
        }
    }
    if app.json {
        app.print_json(&Value::Array(answers))?;
    }
    if failed > 0 {
        return Err(Error::SomeFailed {
            failed,
            total: references.len(),
        });
    }
    Ok(())
}

/// Prints a write's answer: as it is with `--json`, otherwise every Task it changed.
fn print_written(app: &mut App, reader: &Reader, written: Written) -> Result<(), Error> {
    if app.json {
        return app.print_json(&written.answer).map_err(Error::from);
    }
    let unexpected = || Error::UnexpectedAnswer {
        url: reader.client.url.clone(),
    };
    let mut changes: Changes =
        serde_json::from_value(written.answer.clone()).map_err(|_| unexpected())?;
    let mut known = written.known;
    let context = Context {
        action: written.action,
        target: written.target,
        target_parent: written.target_parent,
        before: known.keys().cloned().collect(),
    };
    fill_short_ids(app, reader, &mut changes, &mut known);
    let text = render_changes(&changes, &context, &known, &app.viewer(), app.color);
    write!(app.out, "{text}").map_err(Error::from)
}

/// Gives each changed Task its short id, which `TaskChanges` lacks: from the Tasks read before
/// the write, or by reading a new one (a new Task, a next Occurrence) with its Subtasks. If that
/// read fails, the change still happened: the id's first 8 characters stand in.
fn fill_short_ids(
    app: &mut App,
    reader: &Reader,
    changes: &mut Changes,
    known: &mut HashMap<String, Task>,
) {
    for task in &mut changes.upserted {
        if !known.contains_key(&task.id)
            && let Ok(read) = reader.task(app, &task.id)
        {
            add_known(known, &read);
        }
        task.short_id = match known.get(&task.id) {
            Some(read) => read.short_id.clone(),
            None => task.id.chars().take(8).collect(),
        };
    }
}

/// What labels a change answer's cascades.
pub struct Context {
    pub action: Action,
    pub target: Option<String>,
    pub target_parent: Option<String>,
    /// The ids of the Tasks that existed before the write, as far as the CLI read them.
    pub before: HashSet<String>,
}

impl Context {
    /// The label of a changed Task other than the target, if it was a cascade.
    fn label(&self, task: &Task) -> Option<&'static str> {
        let target = self.target.as_deref()?;
        if task.id == target {
            return None;
        }
        let of_target = task.parent_id.as_deref() == Some(target);
        let is_parent = self.target_parent.as_deref() == Some(task.id.as_str());
        match self.action {
            Action::Done if of_target && task.completed_at.is_some() => {
                Some("change.completed_with_parent")
            }
            Action::Reopen if of_target && task.completed_at.is_none() => {
                Some("change.reopened_with_parent")
            }
            Action::Reopen if is_parent && task.completed_at.is_none() => {
                Some("change.reopened_with_subtask")
            }
            // A new Task next to the one completed or skipped.
            Action::Done | Action::Rm
                if !self.before.contains(&task.id) && task.parent_id == self.target_parent =>
            {
                Some("change.next_occurrence")
            }
            _ => None,
        }
    }
}

/// One line of the change output.
struct Entry {
    task: Task,
    label: Option<&'static str>,
}

/// The readable change output: every changed Task, then every deleted one, Subtasks indented
/// under their parent when it is listed too, and cascades labelled.
pub fn render_changes(
    changes: &Changes,
    context: &Context,
    known: &HashMap<String, Task>,
    viewer: &Viewer,
    color: bool,
) -> String {
    let changed = changes.upserted.iter().map(|task| Entry {
        label: context.label(task),
        task: task.clone(),
    });
    let deleted = changes.deleted.iter().map(|id| Entry {
        task: known.get(id).cloned().unwrap_or_else(|| Task {
            id: id.clone(),
            short_id: id.chars().take(8).collect(),
            ..placeholder()
        }),
        label: Some("change.deleted"),
    });
    let mut entries: Vec<Entry> = changed.chain(deleted).collect();
    let titles: HashMap<String, String> = known
        .values()
        .chain(entries.iter().map(|entry| &entry.task))
        .map(|task| (task.id.clone(), task.title.clone()))
        .collect();
    let listed: HashSet<String> = entries.iter().map(|entry| entry.task.id.clone()).collect();
    for entry in &mut entries {
        entry.task.parent_title = entry
            .task
            .parent_id
            .as_ref()
            .and_then(|parent| titles.get(parent).cloned());
    }

    let style = Style::for_tasks(entries.iter().map(|entry| &entry.task), color);
    let line = |entry: &Entry, depth: usize| {
        let mut line = reads::task_line(&entry.task, depth, depth == 0, viewer, &style);
        if let Some(label) = entry.label {
            line.pop();
            let label = format!("({})", viewer.language.t(label, &[]));
            line.push_str(&format!("  {}\n", style.paint(DIM, &label)));
        }
        line
    };
    let is_root = |entry: &Entry| {
        entry
            .task
            .parent_id
            .as_ref()
            .is_none_or(|parent| !listed.contains(parent))
    };
    let mut text = String::new();
    for root in entries.iter().filter(|entry| is_root(entry)) {
        text.push_str(&line(root, 0));
        for child in entries
            .iter()
            .filter(|entry| entry.task.parent_id.as_deref() == Some(root.task.id.as_str()))
        {
            text.push_str(&line(child, 1));
        }
    }
    text
}

/// A Task the CLI knows nothing about but its id.
fn placeholder() -> Task {
    serde_json::from_value(json!({ "title": "" })).expect("a Task needs only a Title")
}

/// A List as `GET /api/lists` answers it, with what `lists rm` needs to know.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListCount {
    id: String,
    name: String,
    short_id: String,
    total_count: u64,
}

#[derive(Debug, Deserialize)]
struct ListCounts {
    lists: Vec<Value>,
}

/// `GET /api/lists`: each List as it came, and parsed.
fn list_counts(app: &mut App, reader: &Reader) -> Result<Vec<(Value, ListCount)>, Error> {
    let unexpected = || Error::UnexpectedAnswer {
        url: reader.client.url.clone(),
    };
    let (_, answer): (_, ListCounts) = reader.get(app, "/api/lists")?;
    answer
        .lists
        .into_iter()
        .map(|json| {
            let parsed = serde_json::from_value(json.clone()).map_err(|_| unexpected())?;
            Ok((json, parsed))
        })
        .collect()
}

#[derive(Deserialize)]
struct ListAnswer {
    list: NamedList,
}

#[derive(Deserialize)]
struct NamedList {
    id: String,
    name: String,
}

fn list_answer(reader: &Reader, answer: &Value) -> Result<NamedList, Error> {
    serde_json::from_value::<ListAnswer>(answer.clone())
        .map(|answer| answer.list)
        .map_err(|_| Error::UnexpectedAnswer {
            url: reader.client.url.clone(),
        })
}

/// `tasks lists add <name>`: a new List at the end.
pub fn lists_add(app: &mut App, name: &str) -> Result<(), Error> {
    let reader = Reader::new(app)?;
    let body = json!({ "name": name });
    let answer = reader.send(app, Method::Post, "/api/lists", Some(&body))?;
    if app.json {
        return app.print_json(&answer).map_err(Error::from);
    }
    let list = list_answer(&reader, &answer)?;
    let short_id = list_counts(app, &reader)?
        .into_iter()
        .find(|(_, count)| count.id == list.id)
        .map_or(list.id, |(_, count)| count.short_id);
    let text = app.t("lists.added", &[("name", &list.name), ("id", &short_id)]);
    writeln!(app.out, "{text}").map_err(Error::from)
}

/// `tasks lists rename <list> <name>`.
pub fn lists_rename(app: &mut App, reference: &str, name: &str) -> Result<(), Error> {
    let reader = Reader::new(app)?;
    let body = json!({ "name": name });
    let path = format!("/api/lists/{}", encode(reference));
    let answer = reader
        .send(app, Method::Patch, &path, Some(&body))
        .map_err(or_missing(|| Error::NoSuchList(reference.to_owned())))?;
    if app.json {
        return app.print_json(&answer).map_err(Error::from);
    }
    let list = list_answer(&reader, &answer)?;
    let text = app.t("lists.renamed", &[("name", &list.name)]);
    writeln!(app.out, "{text}").map_err(Error::from)
}

/// `tasks lists rm <list>`: refuses a List that has Tasks, Completed ones and Subtasks included,
/// unless `force`. `--json` prints the List as `GET /api/lists` described it.
pub fn lists_rm(app: &mut App, reference: &str, force: bool) -> Result<(), Error> {
    let reader = Reader::new(app)?;
    let id = reader.list_id(app, reference)?;
    let (json, list) = list_counts(app, &reader)?
        .into_iter()
        .find(|(_, count)| count.id == id)
        .ok_or_else(|| Error::NoSuchList(reference.to_owned()))?;
    if list.total_count > 0 && !force {
        return Err(Error::ListNotEmpty {
            name: list.name,
            count: list.total_count,
        });
    }
    reader.send(
        app,
        Method::Delete,
        &format!("/api/lists/{}", encode(&id)),
        None,
    )?;
    if app.json {
        return app
            .print_json(&json!({ "list": json, "deleted": true }))
            .map_err(Error::from);
    }
    let text = app.t(
        "lists.deleted",
        &[
            ("name", &list.name),
            ("count", &list.total_count.to_string()),
        ],
    );
    writeln!(app.out, "{text}").map_err(Error::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dates::tests::viewer;
    use crate::i18n::Language;

    fn task(id: &str, title: &str, extra: Value) -> Task {
        let mut json = json!({
            "id": format!("{id}-0000"), "title": title, "description": "", "listId": "l",
            "parentId": null, "planned": null, "due": null, "priority": null,
            "completedAt": null, "recurrence": null, "position": "a0"
        });
        json.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        serde_json::from_value(json).unwrap()
    }

    fn read(task: Task) -> Task {
        let short_id = task.id.split('-').next().unwrap().to_owned();
        Task { short_id, ..task }
    }

    fn done() -> Value {
        json!({ "completedAt": "2026-12-09T09:00:00Z" })
    }

    fn day(date: &str) -> Value {
        json!({ "kind": "date", "date": date })
    }

    fn weekly() -> Value {
        json!({ "recurrence": { "frequency": "weekly", "interval": 1, "weekdays": [3],
                "end": { "kind": "never" }, "anchor": "schedule" } })
    }

    fn with(mut base: Value, extra: Value) -> Value {
        base.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        base
    }

    fn known(tasks: &[Task]) -> HashMap<String, Task> {
        tasks
            .iter()
            .map(|task| (task.id.clone(), read(task.clone())))
            .collect()
    }

    fn context(action: Action, target: &str, known: &HashMap<String, Task>) -> Context {
        Context {
            action,
            target: Some(format!("{target}-0000")),
            target_parent: None,
            before: known.keys().cloned().collect(),
        }
    }

    fn filled(mut changes: Changes, known: &HashMap<String, Task>) -> Changes {
        for task in &mut changes.upserted {
            task.short_id = known.get(&task.id).map_or_else(
                || task.id.split('-').next().unwrap().to_owned(),
                |read| read.short_id.clone(),
            );
        }
        changes
    }

    /// Completing a recurring Task with a Subtask: the Subtask is completed with it, and the next
    /// Occurrence appears with its own Subtask.
    fn completed_series() -> (Changes, HashMap<String, Task>) {
        let parent = |extra| task("3f9a", "Water plants", with(weekly(), extra));
        let before = [
            parent(json!({ "due": day("2026-12-09") })),
            task("b21c", "Fetch can", json!({ "parentId": "3f9a-0000" })),
        ];
        let known = known(&before);
        let changes = Changes {
            upserted: vec![
                parent(with(done(), json!({ "due": day("2026-12-09") }))),
                task(
                    "b21c",
                    "Fetch can",
                    with(done(), json!({ "parentId": "3f9a-0000" })),
                ),
                parent(json!({ "due": day("2026-12-16") })).clone_with_id("77ab-0000"),
                task("c0de", "Fetch can", json!({ "parentId": "77ab-0000" })),
            ],
            deleted: vec![],
        };
        (filled(changes, &known), known)
    }

    trait WithId {
        fn clone_with_id(self, id: &str) -> Task;
    }

    impl WithId for Task {
        fn clone_with_id(self, id: &str) -> Task {
            Task {
                id: id.into(),
                ..self
            }
        }
    }

    #[test]
    fn done_labels_the_cascade_and_the_next_occurrence() {
        let (changes, known) = completed_series();
        let context = context(Action::Done, "3f9a", &known);
        assert_eq!(
            render_changes(&changes, &context, &known, &viewer(Language::En), false),
            "3f9a  [x] Water plants  due Today  ↻\n\
             b21c    [x] Fetch can  (completed with its parent)\n\
             77ab  [ ] Water plants  due Wed 16 Dec  ↻  (next Occurrence)\n\
             c0de    [ ] Fetch can\n"
        );
        assert_eq!(
            render_changes(&changes, &context, &known, &viewer(Language::De), false),
            "3f9a  [x] Water plants  fällig Heute  ↻\n\
             b21c    [x] Fetch can  (mit der übergeordneten Aufgabe erledigt)\n\
             77ab  [ ] Water plants  fällig Mi. 16. Dez.  ↻  (nächster Termin)\n\
             c0de    [ ] Fetch can\n"
        );
    }

    #[test]
    fn rm_lists_the_deleted_subtasks() {
        let before = [
            task("3f9a", "Party", json!({})),
            task("b21c", "Cake", json!({ "parentId": "3f9a-0000" })),
        ];
        let known = known(&before);
        let changes = Changes {
            upserted: vec![],
            deleted: vec!["3f9a-0000".into(), "b21c-0000".into(), "e9e9e9e9-1".into()],
        };
        let context = context(Action::Rm, "3f9a", &known);
        assert_eq!(
            render_changes(&changes, &context, &known, &viewer(Language::En), false),
            "3f9a      [ ] Party  (deleted)\n\
             b21c        [ ] Cake  (deleted)\n\
             e9e9e9e9  [ ]   (deleted)\n"
        );
        assert_eq!(
            render_changes(&changes, &context, &known, &viewer(Language::De), false)
                .lines()
                .nth(1),
            Some("b21c        [ ] Cake  (gelöscht)")
        );
    }

    #[test]
    fn rm_this_occurrence_shows_the_next_one() {
        let series = task(
            "3f9a",
            "Standup",
            with(weekly(), json!({ "due": day("2026-12-09") })),
        );
        let known = known(std::slice::from_ref(&series));
        let next = Task {
            due: serde_json::from_value(day("2026-12-16")).unwrap(),
            ..series.clone_with_id("77ab-0000")
        };
        let changes = filled(
            Changes {
                upserted: vec![next],
                deleted: vec!["3f9a-0000".into()],
            },
            &known,
        );
        let context = context(Action::Rm, "3f9a", &known);
        assert_eq!(
            render_changes(&changes, &context, &known, &viewer(Language::En), false),
            "77ab  [ ] Standup  due Wed 16 Dec  ↻  (next Occurrence)\n\
             3f9a  [ ] Standup  due Today  ↻  (deleted)\n"
        );
    }

    #[test]
    fn reopening_a_subtask_reopens_its_parent() {
        let before = [
            task("3f9a", "Party", done()),
            task(
                "b21c",
                "Cake",
                with(done(), json!({ "parentId": "3f9a-0000" })),
            ),
        ];
        let known = known(&before);
        let changes = filled(
            Changes {
                upserted: vec![
                    task("b21c", "Cake", json!({ "parentId": "3f9a-0000" })),
                    task("3f9a", "Party", json!({})),
                ],
                deleted: vec![],
            },
            &known,
        );
        let context = Context {
            target_parent: Some("3f9a-0000".into()),
            ..context(Action::Reopen, "b21c", &known)
        };
        assert_eq!(
            render_changes(&changes, &context, &known, &viewer(Language::En), false),
            "3f9a  [ ] Party  (reopened with its Subtask)\n\
             b21c    [ ] Cake\n"
        );
    }

    #[test]
    fn a_subtask_alone_names_its_parent() {
        let before = [task("3f9a", "Party", json!({}))];
        let known = known(&before);
        let changes = Changes {
            upserted: vec![read(task(
                "b21c",
                "Cake",
                json!({ "parentId": "3f9a-0000", "priority": "high" }),
            ))],
            deleted: vec![],
        };
        let context = Context {
            target_parent: Some("3f9a-0000".into()),
            ..context(Action::Add, "b21c", &known)
        };
        assert_eq!(
            render_changes(&changes, &context, &known, &viewer(Language::En), false),
            "b21c  [ ] Party › Cake  !high\n"
        );
    }

    #[test]
    fn the_occurrence_scope_is_asked_where_the_app_asks() {
        let series_task = task(
            "3f9a",
            "Standup",
            with(weekly(), json!({ "due": day("2026-12-09") })),
        );
        let plain = task("b21c", "Cake", json!({}));
        let subtask = task("c0de", "Notes", json!({ "parentId": "3f9a-0000" }));
        let completed = Task {
            completed_at: Some("2026-12-09T09:00:00Z".into()),
            ..series_task.clone()
        };

        // An open recurring Task, or a Subtask of one, needs a choice.
        assert_eq!(series(&series_task, None), Some(("Standup".into(), None)));
        assert_eq!(
            series(&subtask, Some(&series_task)),
            Some(("Standup".into(), Some("Notes".into())))
        );
        // A one-off Task, a Completed Occurrence, or a Subtask of one doesn't.
        assert_eq!(series(&plain, None), None);
        assert_eq!(series(&completed, None), None);
        assert_eq!(series(&subtask, Some(&completed)), None);

        let required = apply_to(series(&series_task, None), None, ScopeAction::Edit);
        assert!(matches!(required, Err(Error::ScopeRequired { .. })));
        assert_eq!(
            apply_to(
                series(&series_task, None),
                Some(ApplyTo::Occurrence),
                ScopeAction::Edit
            )
            .unwrap(),
            ApplyTo::Occurrence
        );
        // Nothing to ask: what the app sends.
        assert_eq!(
            apply_to(
                series(&plain, None),
                Some(ApplyTo::Occurrence),
                ScopeAction::Edit
            )
            .unwrap(),
            ApplyTo::Future
        );
    }

    #[test]
    fn the_scope_error_names_both_flags() {
        let error = |action, subtask: Option<&str>| Error::ScopeRequired {
            action,
            series: "Standup".into(),
            subtask: subtask.map(str::to_owned),
        };
        assert_eq!(
            error(ScopeAction::Delete, None).message(Language::En),
            "“Standup” repeats. Say which Occurrences to delete:\n  \
             --this    this Occurrence only; the next one takes its place\n  \
             --future  this and all future Occurrences"
        );
        assert_eq!(
            error(ScopeAction::Edit, Some("Notes")).message(Language::En),
            "“Notes” is a Subtask of “Standup”, which repeats. Say which Occurrences to change:\n  \
             --this    this Occurrence only\n  \
             --future  this and all future Occurrences"
        );
        assert_eq!(
            error(ScopeAction::Delete, None).message(Language::De),
            "„Standup“ wiederholt sich. Gib an, welche Termine gelöscht werden:\n  \
             --this    nur dieser Termin; der nächste tritt an seine Stelle\n  \
             --future  dieser und alle folgenden Termine"
        );
        assert_eq!(
            error(ScopeAction::AddSubtask, None).code(),
            "scope_required"
        );
    }
}
