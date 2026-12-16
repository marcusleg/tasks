//! The CLI as a whole against a fake server: arguments in, exit code and output out.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::thread;

use serde_json::{Value, json};

use crate::config::{self, Config};
use crate::env::{Env, Os};

/// A request the fake server received.
#[derive(Debug)]
struct Received {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Option<Value>,
}

impl Received {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// A canned answer: status, extra headers, body.
type Canned = (u16, Vec<(&'static str, &'static str)>, String);

/// Serves `answers` in order, one per connection, on a random port. Returns the base URL and the
/// requests it got.
fn fake_server(answers: Vec<Canned>) -> (String, mpsc::Receiver<Received>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        for (status, headers, body) in answers {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let mut parts = line.split_whitespace();
            let (method, path) = (
                parts.next().unwrap().to_owned(),
                parts.next().unwrap().to_owned(),
            );
            let mut received = Vec::new();
            loop {
                let mut header = String::new();
                reader.read_line(&mut header).unwrap();
                let header = header.trim_end();
                if header.is_empty() {
                    break;
                }
                let (name, value) = header.split_once(':').unwrap();
                received.push((name.trim().to_owned(), value.trim().to_owned()));
            }
            let length: usize = received
                .iter()
                .find(|(n, _)| n.eq_ignore_ascii_case("content-length"))
                .map_or(0, |(_, v)| v.parse().unwrap());
            let mut sent = Vec::new();
            reader.take(length as u64).read_to_end(&mut sent).unwrap();

            let mut answer = format!(
                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n",
                body.len()
            );
            for (name, value) in headers {
                answer.push_str(&format!("{name}: {value}\r\n"));
            }
            answer.push_str("\r\n");
            answer.push_str(&body);
            // Recorded before answering: once the CLI has its answer, a test may read the requests.
            // A test that doesn't read them has dropped the receiver already.
            let _ = sender.send(Received {
                method,
                path,
                headers: received,
                body: serde_json::from_slice(&sent).ok(),
            });
            stream.write_all(answer.as_bytes()).unwrap();
        }
    });
    (url, receiver)
}

struct Outcome {
    code: u8,
    out: String,
    err: String,
}

fn tasks(env: Env, args: &[&str]) -> Outcome {
    tasks_with_input(env, args, "")
}

fn tasks_with_input(env: Env, args: &[&str], input: &str) -> Outcome {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = crate::run(
        std::iter::once("tasks").chain(args.iter().copied()),
        env,
        &mut input.as_bytes(),
        &mut out,
        &mut err,
        false,
    );
    Outcome {
        code,
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap(),
    }
}

/// A machine with the given locale, signed in to `url` (when given) in a fresh config directory.
fn machine(lang: &str, url: Option<&str>) -> (tempfile::TempDir, Env) {
    let dir = tempfile::tempdir().unwrap();
    if let Some(url) = url {
        let config = Config {
            url: url.into(),
            token: "tasks_token".into(),
        };
        config::save(dir.path(), &config).unwrap();
    }
    let env = Env::fake(
        Os::Other,
        &[
            ("TASKS_CONFIG_DIR", dir.path().to_str().unwrap()),
            ("LANG", lang),
        ],
    );
    (dir, env)
}

fn lists_body() -> String {
    json!({ "lists": [
        { "id": "3f9a0000-1111", "name": "Einkäufe", "shortId": "3f9a", "openCount": 2,
          "totalCount": 5, "position": "a0", "sortMode": "custom", "visible": true },
        { "id": "b21c0000-2222", "name": "Arbeit", "shortId": "b21c", "openCount": 0,
          "totalCount": 0, "position": "a1", "sortMode": "custom", "visible": false }
    ]})
    .to_string()
}

const CURRENT: (&str, &str) = ("tasks-version", env!("CARGO_PKG_VERSION"));

#[test]
fn lists_speaks_the_language_the_server_answers_in() {
    let (url, requests) = fake_server(vec![(
        200,
        vec![CURRENT, ("content-language", "de")],
        lists_body(),
    )]);
    // The locale asks for English, but the User chose German.
    let (_dir, env) = machine("en_US.UTF-8", Some(&url));

    let result = tasks(env, &["lists"]);

    assert_eq!(result.code, 0, "{}", result.err);
    assert_eq!(
        result.out,
        "3f9a  Einkäufe  2 offen\nb21c  Arbeit    0 offen\n"
    );
    assert_eq!(result.err, "");
    let request = requests.recv().unwrap();
    assert_eq!(
        (request.method.as_str(), request.path.as_str()),
        ("GET", "/api/lists?timeZone=UTC")
    );
    assert_eq!(request.header("authorization"), Some("Bearer tasks_token"));
    assert_eq!(request.header("accept-language"), Some("en-US"));
}

#[test]
fn lists_in_english() {
    let (url, _) = fake_server(vec![(
        200,
        vec![CURRENT, ("content-language", "en")],
        lists_body(),
    )]);
    let (_dir, env) = machine("de_DE.UTF-8", Some(&url));

    let result = tasks(env, &["lists"]);

    assert_eq!(
        result.out,
        "3f9a  Einkäufe  2 open\nb21c  Arbeit    0 open\n"
    );
}

#[test]
fn lists_json_is_the_server_s_answer() {
    let (url, _) = fake_server(vec![(
        200,
        vec![CURRENT, ("content-language", "de")],
        lists_body(),
    )]);
    let (_dir, env) = machine("de_DE.UTF-8", Some(&url));

    let result = tasks(env, &["lists", "--json"]);

    assert_eq!(result.code, 0);
    let printed: Value = serde_json::from_str(&result.out).unwrap();
    assert_eq!(
        printed,
        serde_json::from_str::<Value>(&lists_body()).unwrap()
    );
}

#[test]
fn warns_about_version_skew_and_still_runs() {
    let (url, _) = fake_server(vec![(
        200,
        vec![("tasks-version", "99.1.0"), ("content-language", "en")],
        lists_body(),
    )]);
    let (_dir, env) = machine("en_US.UTF-8", Some(&url));

    let result = tasks(env, &["lists"]);

    assert_eq!(result.code, 0);
    assert!(result.out.contains("Einkäufe"));
    assert_eq!(
        result.err,
        format!(
            "warning: this tasks CLI is {}, but {url} runs Tasks 99.1.0. Update the older one.\n",
            env!("CARGO_PKG_VERSION")
        )
    );
}

#[test]
fn a_patch_release_apart_is_no_skew() {
    let (major, minor) = {
        let mut parts = env!("CARGO_PKG_VERSION").split('.');
        (parts.next().unwrap(), parts.next().unwrap())
    };
    let server: &'static str = format!("{major}.{minor}.999").leak();
    let (url, _) = fake_server(vec![(200, vec![("tasks-version", server)], lists_body())]);
    let (_dir, env) = machine("en_US.UTF-8", Some(&url));

    let result = tasks(env, &["lists"]);

    assert_eq!((result.code, result.err.as_str()), (0, ""));
}

#[test]
fn not_signed_in_fails_in_the_locale_s_language() {
    let (_dir, env) = machine("de_DE.UTF-8", None);

    let result = tasks(env, &["lists"]);

    assert_eq!(result.code, 1);
    assert_eq!(result.out, "");
    assert_eq!(
        result.err,
        "Nicht angemeldet. Anmelden mit: tasks login <url>\n"
    );
}

#[test]
fn not_signed_in_with_json_is_english_json() {
    let (_dir, env) = machine("de_DE.UTF-8", None);

    let result = tasks(env, &["lists", "--json"]);

    assert_eq!(result.code, 1);
    let error: Value = serde_json::from_str(&result.err).unwrap();
    assert_eq!(error["error"]["code"], "not_signed_in");
    assert_eq!(
        error["error"]["message"],
        "Not signed in. Sign in with: tasks login <url>"
    );
}

#[test]
fn a_refused_token_means_not_signed_in() {
    let (url, _) = fake_server(vec![(
        401,
        vec![CURRENT, ("content-language", "en")],
        json!({ "message": "Not signed in" }).to_string(),
    )]);
    let (_dir, env) = machine("en_US.UTF-8", Some(&url));

    let result = tasks(env, &["lists"]);

    assert_eq!(result.code, 1);
    assert_eq!(
        result.err,
        "Not signed in. Sign in with: tasks login <url>\n"
    );
}

#[test]
fn logout_revokes_the_token_and_forgets_it() {
    let (url, requests) = fake_server(vec![(204, vec![CURRENT], String::new())]);
    let (dir, env) = machine("en_US.UTF-8", Some(&url));

    let result = tasks(env.clone(), &["logout"]);

    assert_eq!(result.code, 0, "{}", result.err);
    assert_eq!(result.out, format!("Signed out of {url}.\n"));
    let request = requests.recv().unwrap();
    assert_eq!(
        (request.method.as_str(), request.path.as_str()),
        ("DELETE", "/api/cli/token")
    );
    assert_eq!(request.header("authorization"), Some("Bearer tasks_token"));
    assert_eq!(config::load(dir.path()).unwrap(), None);

    let again = tasks(env, &["logout", "--json"]);
    assert_eq!(again.code, 0);
    assert_eq!(
        serde_json::from_str::<Value>(&again.out).unwrap(),
        json!({ "signedOut": false })
    );
}

#[test]
fn logout_keeps_the_token_when_the_server_can_t_be_asked() {
    let (url, _) = fake_server(vec![(
        500,
        vec![CURRENT],
        json!({ "message": "Internal Error" }).to_string(),
    )]);
    let (dir, env) = machine("en_US.UTF-8", Some(&url));

    let result = tasks(env, &["logout"]);

    assert_eq!(result.code, 1);
    assert_eq!(result.err, "Internal Error\n");
    assert!(config::load(dir.path()).unwrap().is_some());
}

#[test]
fn usage_errors_exit_2_and_help_exits_0() {
    let (_dir, env) = machine("en_US.UTF-8", None);

    let unknown = tasks(env.clone(), &["frobnicate"]);
    assert_eq!(unknown.code, 2);
    assert!(unknown.err.contains("frobnicate"));

    let missing = tasks(env.clone(), &["login"]);
    assert_eq!(missing.code, 2);

    let help = tasks(env, &["--help"]);
    assert_eq!(help.code, 0);
    assert!(help.out.contains("login"));
    assert!(help.out.lines().count() < 30, "short help:\n{}", help.out);
}

#[test]
fn help_follows_the_locale() {
    let (_dir, env) = machine("de_DE.UTF-8", None);

    let help = tasks(env.clone(), &["--help"]);
    assert_eq!(help.code, 0);
    assert!(
        help.out.starts_with(
            "Deine Listen und Aufgaben auf der Kommandozeile.\n\nAufruf: tasks [OPTIONS] <COMMAND>\n"
        ),
        "{}",
        help.out
    );
    assert!(help.out.contains("\nBefehle:\n"), "{}", help.out);
    assert!(
        help.out.contains("  -h, --help       Hilfe ausgeben\n"),
        "{}",
        help.out
    );

    let reopen = tasks(env.clone(), &["reopen", "--help"]);
    assert!(
        reopen.out.contains("Wieder öffnen hat eigene Regeln"),
        "{}",
        reopen.out
    );
    let add = tasks(env, &["add", "--help"]);
    assert!(
        add.out.contains("\nArgumente:\n  <TITLE>  Der Titel"),
        "{}",
        add.out
    );
    assert!(add.out.contains("\nDaten: YYYY-MM-DD"), "{}", add.out);
}

#[test]
fn usage_errors_follow_the_locale() {
    let (_dir, env) = machine("de_DE.UTF-8", None);

    let unknown = tasks(env.clone(), &["add", "Milch", "--lst", "Einkäufe"]);
    assert_eq!(unknown.code, 2);
    assert_eq!(
        unknown.err,
        "Fehler: unerwartetes Argument „--lst“\n\
         \n  Tipp: ein ähnliches Argument gibt es: „--list“\n\
         \nAufruf: tasks add --list <LIST> <TITLE>\n\
         \nMehr dazu mit „--help“.\n"
    );

    let date = tasks(env, &["add", "Milch", "--due", "irgendwann"]);
    assert_eq!(date.code, 2);
    assert!(
        date.err.starts_with(
            "Fehler: ungültiger Wert „irgendwann“ für „--due“: erlaubt sind YYYY-MM-DD"
        ),
        "{}",
        date.err
    );
    assert!(
        date.err
            .contains("\n\nAufruf: tasks add [OPTIONS] <TITLE>\n"),
        "{}",
        date.err
    );
}

#[test]
fn usage_errors_with_json_are_json() {
    let (_dir, env) = machine("de_DE.UTF-8", None);
    for (args, message) in [
        (
            vec!["frobnicate", "--json"],
            "unrecognized subcommand 'frobnicate'",
        ),
        (
            vec!["--json", "add", "x", "--planned", "fri", "--duration", "1h"],
            "--duration needs a --planned date with a time",
        ),
    ] {
        let result = tasks(env.clone(), &args);
        assert_eq!(result.code, 2, "{args:?}");
        assert_eq!(result.out, "", "{args:?}");
        let error: Value = serde_json::from_str(&result.err).unwrap();
        assert_eq!(
            error,
            json!({ "error": { "code": "usage", "message": message, "status": null } }),
            "{args:?}"
        );
    }
    // After `--`, `--json` is a Title.
    let title = tasks(env, &["add", "--due", "irgendwann", "--", "--json"]);
    assert!(title.err.starts_with("Fehler: "), "{}", title.err);
}

#[test]
fn login_refuses_a_url_that_isn_t_one() {
    let (_dir, env) = machine("en_US.UTF-8", None);

    let result = tasks(env, &["login", "tasks.example.com", "--no-browser"]);

    assert_eq!(result.code, 1);
    assert_eq!(
        result.err,
        "Not an http or https URL of Tasks: tasks.example.com\n"
    );
}

#[test]
fn login_refuses_a_name_the_server_wouldn_t_take_before_waiting() {
    let (_dir, env) = machine("en_US.UTF-8", None);

    let result = tasks(
        env,
        &[
            "login",
            "https://tasks.example.com",
            "--name",
            "  ",
            "--no-browser",
        ],
    );

    assert_eq!(result.code, 1);
    assert_eq!(
        result.err,
        "The name of an Access Token must be 1 to 100 characters long.\n"
    );
}

/// A signed-in machine in Berlin.
fn machine_in_berlin(lang: &str, url: &str) -> (tempfile::TempDir, Env) {
    let (dir, _) = machine(lang, Some(url));
    let env = Env::fake(
        Os::Other,
        &[
            ("TASKS_CONFIG_DIR", dir.path().to_str().unwrap()),
            ("LANG", lang),
            ("TZ", "Europe/Berlin"),
        ],
    );
    (dir, env)
}

fn list_tasks_body(name: &str, tasks: Value) -> String {
    json!({
        "list": { "id": format!("{name}-id"), "name": name, "shortId": "3f9a", "visible": false },
        "tasks": tasks
    })
    .to_string()
}

fn read_task(short_id: &str, title: &str) -> Value {
    json!({
        "id": format!("{short_id}-0000"), "shortId": short_id, "title": title, "description": "",
        "listId": "3f9a0000-1111", "parentId": null, "planned": null, "due": { "kind": "date", "date": "2026-12-10" }, "priority": "low",
        "completedAt": null, "recurrence": null, "subtasks": []
    })
}

#[test]
fn show_reads_every_list_in_the_viewer_s_zone() {
    let en = vec![CURRENT, ("content-language", "en")];
    let (url, requests) = fake_server(vec![
        (200, en.clone(), lists_body()),
        (
            200,
            en.clone(),
            list_tasks_body("Einkäufe", json!([read_task("c0de", "Milk")])),
        ),
        (200, en, list_tasks_body("Arbeit", json!([]))),
    ]);
    let (_dir, env) = machine_in_berlin("en_US.UTF-8", &url);

    let result = tasks(env, &["show"]);

    assert_eq!(result.code, 0, "{}", result.err);
    assert_eq!(
        result.out,
        "Einkäufe\n\
         c0de  [ ] Milk  !low  due Tomorrow\n\
         \n\
         Arbeit\n\
         \x20     No open Tasks.\n"
    );
    let paths: Vec<String> = requests.iter().map(|r| r.path).collect();
    assert_eq!(
        paths,
        [
            "/api/lists?timeZone=Europe%2FBerlin",
            "/api/lists/3f9a0000-1111/tasks?timeZone=Europe%2FBerlin",
            "/api/lists/b21c0000-2222/tasks?timeZone=Europe%2FBerlin",
        ]
    );
}

#[test]
fn show_names_lists_and_asks_for_completed_ones() {
    let body = list_tasks_body("Einkäufe", json!([]));
    let (url, requests) = fake_server(vec![(200, vec![CURRENT], body.clone())]);
    let (_dir, env) = machine("en_US.UTF-8", Some(&url));

    let result = tasks(env, &["show", "Einkäufe", "--completed", "--json"]);

    assert_eq!(result.code, 0, "{}", result.err);
    let printed: Value = serde_json::from_str(&result.out).unwrap();
    assert_eq!(
        printed,
        json!({ "lists": [serde_json::from_str::<Value>(&body).unwrap()] })
    );
    assert_eq!(
        requests.recv().unwrap().path,
        "/api/lists/Eink%C3%A4ufe/tasks?completed=true&timeZone=UTC"
    );
}

#[test]
fn show_looks_up_a_task_when_no_list_has_that_name() {
    let not_found = json!({ "message": "List not found", "code": "list_not_found" }).to_string();
    let mut task = read_task("c0de", "Milk");
    task["description"] = json!("Oat, please.");
    task["parentTitle"] = json!("Groceries run");
    let (url, requests) = fake_server(vec![
        (404, vec![CURRENT], not_found),
        (
            200,
            vec![CURRENT, ("content-language", "de")],
            json!({ "task": task }).to_string(),
        ),
    ]);
    let (_dir, env) = machine_in_berlin("en_US.UTF-8", &url);

    let result = tasks(env, &["show", "c0de"]);

    assert_eq!(result.code, 0, "{}", result.err);
    assert_eq!(
        result.out,
        "c0de  [ ] Groceries run › Milk  !niedrig  fällig Morgen\n\
         \x20     Oat, please.\n"
    );
    let paths: Vec<String> = requests.iter().map(|r| r.path).collect();
    assert_eq!(paths[1], "/api/tasks/c0de?timeZone=Europe%2FBerlin");
}

#[test]
fn show_of_something_that_is_neither_fails() {
    let not_found = |code: &str| json!({ "message": "Not found", "code": code }).to_string();
    let (url, _requests) = fake_server(vec![
        (404, vec![CURRENT], not_found("list_not_found")),
        (404, vec![CURRENT], not_found("task_not_found")),
    ]);
    let (_dir, env) = machine("en_US.UTF-8", Some(&url));

    let result = tasks(env, &["show", "nope", "--json"]);

    assert_eq!(result.code, 1);
    let printed: Value = serde_json::from_str(&result.err).unwrap();
    assert_eq!(printed["error"]["code"], "not_found");
}

#[test]
fn an_ambiguous_list_exits_1_with_the_candidates() {
    let ambiguous = json!({
        "message": "“work” could mean 2 things; use a longer id",
        "code": "ambiguous",
        "candidates": [
            { "id": "3f9a0000-1111", "shortId": "3f9a", "name": "Work" },
            { "id": "b21c0000-2222", "shortId": "b21c", "name": "work" }
        ]
    })
    .to_string();
    let (url, _requests) = fake_server(vec![
        (400, vec![CURRENT], ambiguous.clone()),
        (400, vec![CURRENT, ("content-language", "de")], ambiguous),
    ]);
    let (_dir, env) = machine("en_US.UTF-8", Some(&url));

    let result = tasks(env.clone(), &["show", "work", "--json"]);

    assert_eq!((result.code, result.out.as_str()), (1, ""));
    let printed: Value = serde_json::from_str(&result.err).unwrap();
    assert_eq!(printed["error"]["code"], "ambiguous");
    assert_eq!(printed["error"]["candidates"][1]["shortId"], "b21c");

    let result = tasks(env, &["show", "work"]);

    assert_eq!(result.code, 1);
    assert_eq!(
        result.err,
        "Nicht eindeutig; nimm stattdessen eine dieser IDs:\n  3f9a  Work\n  b21c  work\n"
    );
}

#[test]
fn priority_and_agenda_print_the_server_s_answer() {
    let priority = json!({ "groups": [
        { "priority": "high", "tasks": [] },
        { "priority": "medium", "tasks": [] },
        { "priority": "low", "tasks": [read_task("c0de", "Milk")] }
    ]});
    let agenda = json!({
        "from": "2026-12-09", "to": "2026-12-16", "overdue": [],
        "days": [{ "date": "2026-12-10", "tasks": [read_task("c0de", "Milk")] }]
    });
    let (url, requests) = fake_server(vec![
        (200, vec![CURRENT], priority.to_string()),
        (200, vec![CURRENT], agenda.to_string()),
        (200, vec![CURRENT], agenda.to_string()),
    ]);
    let (_dir, env) = machine("en_US.UTF-8", Some(&url));

    let result = tasks(env.clone(), &["priority", "--json"]);
    assert_eq!(result.code, 0, "{}", result.err);
    assert_eq!(
        serde_json::from_str::<Value>(&result.out).unwrap(),
        priority
    );

    let result = tasks(env.clone(), &["agenda", "--json"]);
    assert_eq!(result.code, 0, "{}", result.err);
    assert_eq!(serde_json::from_str::<Value>(&result.out).unwrap(), agenda);

    let result = tasks(env, &["agenda"]);
    assert_eq!(result.out, "Tomorrow\nc0de  [ ] Milk  !low  due Tomorrow\n");

    let paths: Vec<String> = requests.iter().map(|r| r.path).collect();
    assert_eq!(
        paths,
        [
            "/api/priority?timeZone=UTC",
            "/api/agenda?timeZone=UTC",
            "/api/agenda?timeZone=UTC"
        ]
    );
}

fn answer(language: &'static str, status: u16, body: Value) -> Canned {
    (
        status,
        vec![CURRENT, ("content-language", language)],
        body.to_string(),
    )
}

fn ok(body: Value) -> Canned {
    answer("en", 200, body)
}

/// A Task as `GET /api/tasks/[ref]` answers it, with its id `<short_id>-0000`.
fn one_task(short_id: &str, title: &str, extra: Value) -> Value {
    let mut task = json!({
        "id": format!("{short_id}-0000"), "shortId": short_id, "title": title,
        "description": "", "listId": "3f9a0000-1111", "parentId": null, "planned": null,
        "due": null, "priority": null, "completedAt": null, "recurrence": null,
        "parentTitle": null, "subtasks": []
    });
    task.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    json!({ "task": task })
}

/// The Task of [`one_task`] as a `TaskChanges` answer has it: no short id.
fn changed(short_id: &str, title: &str, extra: Value) -> Value {
    let mut task = one_task(short_id, title, extra)["task"].clone();
    let fields = task.as_object_mut().unwrap();
    for field in ["shortId", "parentTitle", "subtasks"] {
        fields.remove(field);
    }
    task
}

fn completed() -> Value {
    json!({ "completedAt": "2026-12-09T09:00:00Z" })
}

fn weekly() -> Value {
    json!({ "due": { "kind": "date", "date": "2026-12-09" },
            "recurrence": { "frequency": "weekly", "interval": 1, "weekdays": [3],
                            "end": { "kind": "never" }, "anchor": "schedule" } })
}

fn not_found() -> Canned {
    answer(
        "en",
        404,
        json!({ "message": "Task not found", "code": "task_not_found" }),
    )
}

fn requests_of(requests: mpsc::Receiver<Received>) -> Vec<Received> {
    requests.try_iter().collect()
}

fn calls(requests: &[Received]) -> Vec<String> {
    requests
        .iter()
        .map(|r| format!("{} {}", r.method, r.path))
        .collect()
}

#[test]
fn done_handles_each_task_on_its_own() {
    let (url, requests) = fake_server(vec![
        ok(one_task("aaaa", "Milk", json!({}))),
        ok(
            json!({ "upserted": [changed("aaaa", "Milk", completed())], "deleted": [],
                   "undo": "u1" }),
        ),
        not_found(),
        ok(one_task("bbbb", "Bread", json!({}))),
        ok(
            json!({ "upserted": [changed("bbbb", "Bread", completed())], "deleted": [],
                   "undo": "u2" }),
        ),
    ]);
    let (_dir, env) = machine_in_berlin("en_US.UTF-8", &url);

    let result = tasks(env, &["done", "aaaa", "zzzz", "bbbb"]);

    assert_eq!(result.code, 1);
    // Several Tasks: no undo hint, though each answer has an id.
    assert_eq!(result.out, "aaaa  [x] Milk\nbbbb  [x] Bread\n");
    assert_eq!(
        result.err,
        "zzzz: No Task is called “zzzz”.\n1 of 3 failed.\n"
    );
    let requests = requests_of(requests);
    assert_eq!(
        calls(&requests),
        [
            "GET /api/tasks/aaaa?timeZone=Europe%2FBerlin",
            "POST /api/tasks/aaaa-0000/complete",
            "GET /api/tasks/zzzz?timeZone=Europe%2FBerlin",
            "GET /api/tasks/bbbb?timeZone=Europe%2FBerlin",
            "POST /api/tasks/bbbb-0000/complete",
        ]
    );
    assert_eq!(
        requests[1].body,
        Some(json!({ "timeZone": "Europe/Berlin" }))
    );
}

#[test]
fn done_json_has_an_entry_per_task() {
    let done = json!({ "upserted": [changed("aaaa", "Milk", completed())], "deleted": [],
                       "undo": "u1" });
    let (url, _requests) = fake_server(vec![
        ok(one_task("aaaa", "Milk", json!({}))),
        ok(done.clone()),
        not_found(),
    ]);
    let (_dir, env) = machine("de_DE.UTF-8", Some(&url));

    let result = tasks(env, &["done", "aaaa", "zzzz", "--json"]);

    assert_eq!(result.code, 1);
    let printed: Value = serde_json::from_str(&result.out).unwrap();
    assert_eq!(printed[0], done);
    assert_eq!(printed[1]["error"]["code"], "task_not_found");
    assert_eq!(printed[1]["error"]["ref"], "zzzz");
    // stderr holds one error, as with any command.
    let error: Value = serde_json::from_str(&result.err).unwrap();
    assert_eq!(error["error"]["code"], "some_failed");
}

#[test]
fn edit_of_a_recurring_task_needs_this_or_future() {
    let (url, requests) = fake_server(vec![answer(
        "de",
        200,
        one_task("3f9a", "Standup", weekly()),
    )]);
    let (_dir, env) = machine("en_US.UTF-8", Some(&url));

    let result = tasks(env, &["edit", "3f9a", "--title", "Daily"]);

    assert_eq!(result.code, 1);
    assert_eq!(result.out, "");
    assert_eq!(
        result.err,
        "„Standup“ wiederholt sich. Gib an, welche Termine sich ändern:\n  \
         --this    nur dieser Termin\n  \
         --future  dieser und alle folgenden Termine\n"
    );
    // Nothing was changed.
    assert_eq!(calls(&requests_of(requests)).len(), 1);
}

#[test]
fn edit_sends_the_chosen_scope() {
    let (url, requests) = fake_server(vec![
        ok(one_task("3f9a", "Standup", weekly())),
        ok(json!({ "upserted": [changed("3f9a", "Daily", weekly())], "deleted": [] })),
    ]);
    let (_dir, env) = machine("en_US.UTF-8", Some(&url));

    let result = tasks(
        env,
        &[
            "edit",
            "3f9a",
            "--title",
            "Daily",
            "--priority",
            "none",
            "--this",
        ],
    );

    assert_eq!(result.code, 0, "{}", result.err);
    assert_eq!(result.out, "3f9a  [ ] Daily  due Today  ↻\n");
    let requests = requests_of(requests);
    assert_eq!(requests[1].method, "PATCH");
    assert_eq!(requests[1].path, "/api/tasks/3f9a-0000");
    assert_eq!(
        requests[1].body,
        Some(json!({ "title": "Daily", "priority": null, "applyTo": "occurrence" }))
    );
}

#[test]
fn rm_of_a_one_off_task_sends_what_the_app_sends() {
    let (url, requests) = fake_server(vec![
        ok(one_task("3f9a", "Milk", json!({}))),
        ok(json!({ "upserted": [], "deleted": ["3f9a-0000"], "undo": "u1" })),
    ]);
    let (_dir, env) = machine("en_US.UTF-8", Some(&url));

    let result = tasks(env, &["rm", "3f9a"]);

    assert_eq!(result.code, 0, "{}", result.err);
    assert_eq!(
        result.out,
        "3f9a  [ ] Milk  (deleted)\nundo: tasks undo u1\n"
    );
    let requests = requests_of(requests);
    assert_eq!(requests[1].method, "DELETE");
    assert_eq!(
        requests[1].path,
        "/api/tasks/3f9a-0000?applyTo=future&timeZone=UTC"
    );
}

#[test]
fn add_goes_to_the_first_list_with_a_description_from_stdin() {
    let (url, requests) = fake_server(vec![
        ok(serde_json::from_str(&lists_body()).unwrap()),
        answer(
            "en",
            201,
            json!({ "upserted": [changed("77ab", "Buy milk", json!({}))], "deleted": [] }),
        ),
        ok(one_task("77ab", "Buy milk", json!({}))),
    ]);
    let (_dir, env) = machine("en_US.UTF-8", Some(&url));

    let result = tasks_with_input(
        env,
        &["add", "Buy milk", "--description", "-"],
        "Oat, not cow.\nTwo of them.\n",
    );

    assert_eq!(result.code, 0, "{}", result.err);
    assert_eq!(result.out, "77ab  [ ] Buy milk\n");
    let requests = requests_of(requests);
    assert_eq!(
        calls(&requests),
        [
            "GET /api/lists?timeZone=UTC",
            "POST /api/tasks",
            "GET /api/tasks/77ab-0000?timeZone=UTC",
        ]
    );
    assert_eq!(
        requests[1].body,
        Some(json!({
            "listId": "3f9a0000-1111", "title": "Buy milk", "applyTo": "future",
            "description": "Oat, not cow.\nTwo of them."
        }))
    );
}

#[test]
fn add_a_subtask_of_a_recurring_task_needs_this_or_future() {
    let (url, requests) = fake_server(vec![
        ok(one_task("3f9a", "Standup", weekly())),
        ok(one_task("3f9a", "Standup", weekly())),
        answer(
            "en",
            201,
            json!({ "upserted": [changed("77ab", "Notes",
                    json!({ "parentId": "3f9a-0000" }))], "deleted": [] }),
        ),
        ok(one_task(
            "77ab",
            "Notes",
            json!({ "parentId": "3f9a-0000" }),
        )),
    ]);
    let (_dir, env) = machine("en_US.UTF-8", Some(&url));

    let refused = tasks(env.clone(), &["add", "Notes", "--parent", "3f9a"]);
    assert_eq!(refused.code, 1);
    assert!(
        refused.err.starts_with("“Standup” repeats."),
        "{}",
        refused.err
    );

    let result = tasks(env, &["add", "Notes", "--parent", "3f9a", "--future"]);
    assert_eq!(result.code, 0, "{}", result.err);
    assert_eq!(result.out, "77ab  [ ] Standup › Notes\n");
    let requests = requests_of(requests);
    assert_eq!(
        requests[2].body,
        Some(json!({
            "listId": "3f9a0000-1111", "title": "Notes", "parentId": "3f9a-0000",
            "applyTo": "future"
        }))
    );
}

#[test]
fn mv_needs_exactly_one_destination() {
    let (_dir, env) = machine("en_US.UTF-8", None);
    for args in [
        vec!["mv", "3f9a"],
        vec!["mv", "3f9a", "--top", "-l", "Work"],
        vec!["mv", "3f9a", "--parent", "b21c", "--top"],
    ] {
        let result = tasks(env.clone(), &args);
        assert_eq!(result.code, 2, "{args:?}");
    }
}

#[test]
fn other_usage_errors_of_the_writes() {
    let (_dir, env) = machine("en_US.UTF-8", None);
    for args in [
        // Nothing to change.
        vec!["edit", "3f9a"],
        vec!["edit", "3f9a", "--title", "x", "--this", "--future"],
        vec!["edit", "3f9a", "--priority", "urgent"],
        vec!["add", "Milk", "-l", "Groceries", "--parent", "3f9a"],
        vec!["done"],
        vec!["rm"],
        vec!["lists", "rename", "Work"],
    ] {
        let result = tasks(env.clone(), &args);
        assert_eq!(result.code, 2, "{args:?}");
    }
}

#[test]
fn mv_to_another_list_resolves_it_first() {
    let (url, requests) = fake_server(vec![
        ok(one_task("3f9a", "Milk", json!({}))),
        ok(json!({ "list": { "id": "b21c0000-2222", "name": "Arbeit" }, "tasks": [] })),
        ok(json!({ "upserted": [changed("3f9a", "Milk",
                   json!({ "listId": "b21c0000-2222" }))], "deleted": [], "undo": "u1" })),
    ]);
    let (_dir, env) = machine("en_US.UTF-8", Some(&url));

    let result = tasks(env, &["mv", "3f9a", "-l", "Arbeit"]);

    assert_eq!(result.code, 0, "{}", result.err);
    assert_eq!(result.out, "3f9a  [ ] Milk\nundo: tasks undo u1\n");
    let requests = requests_of(requests);
    assert_eq!(requests[1].path, "/api/lists/Arbeit/tasks?timeZone=UTC");
    assert_eq!(requests[2].path, "/api/tasks/3f9a-0000/move");
    assert_eq!(
        requests[2].body,
        Some(json!({ "listId": "b21c0000-2222", "parentId": null }))
    );
}

#[test]
fn done_of_one_task_ends_with_the_undo_hint_in_the_server_s_language() {
    let (url, _requests) = fake_server(vec![
        answer("de", 200, one_task("aaaa", "Milch", json!({}))),
        answer(
            "de",
            200,
            json!({ "upserted": [changed("aaaa", "Milch", completed())], "deleted": [],
                   "undo": "u1" }),
        ),
    ]);
    let (_dir, env) = machine("en_US.UTF-8", Some(&url));

    let result = tasks(env, &["done", "aaaa"]);

    assert_eq!(result.code, 0, "{}", result.err);
    assert_eq!(result.out, "aaaa  [x] Milch\nrückgängig: tasks undo u1\n");
}

#[test]
fn a_move_within_a_list_has_no_undo_hint() {
    let (url, _requests) = fake_server(vec![
        ok(one_task(
            "b21c",
            "Bread",
            json!({ "parentId": "3f9a-0000" }),
        )),
        ok(one_task("3f9a", "Groceries", json!({}))),
        ok(
            json!({ "upserted": [changed("b21c", "Bread", json!({}))], "deleted": [],
                   "undo": null }),
        ),
    ]);
    let (_dir, env) = machine("en_US.UTF-8", Some(&url));

    let result = tasks(env, &["mv", "b21c", "--top"]);

    assert_eq!(result.code, 0, "{}", result.err);
    assert_eq!(result.out, "b21c  [ ] Bread\n");
}

#[test]
fn undo_names_the_next_occurrence_it_deletes_from_the_open_tasks_read_first() {
    let (url, requests) = fake_server(vec![
        ok(
            json!({ "lists": [{ "id": "3f9a0000-1111", "name": "Chores", "shortId": "3f9a",
                              "openCount": 1, "totalCount": 1 }] }),
        ),
        ok(json!({ "list": { "id": "3f9a0000-1111", "name": "Chores" },
                   "tasks": [one_task("77ab", "Water plants", json!({}))["task"]] })),
        ok(
            json!({ "upserted": [changed("aaaa", "Water plants", json!({}))],
                   "deleted": ["77ab-0000"] }),
        ),
        ok(one_task("aaaa", "Water plants", json!({}))),
    ]);
    let (_dir, env) = machine("en_US.UTF-8", Some(&url));

    let result = tasks(env, &["undo", "u1"]);

    assert_eq!(result.code, 0, "{}", result.err);
    assert_eq!(
        result.out,
        "aaaa  [ ] Water plants\n77ab  [ ] Water plants  (deleted)\n"
    );
    let requests = requests_of(requests);
    assert_eq!(
        calls(&requests),
        [
            "GET /api/lists?timeZone=UTC",
            "GET /api/lists/3f9a0000-1111/tasks?timeZone=UTC",
            "POST /api/undo",
            "GET /api/tasks/aaaa-0000?timeZone=UTC",
        ]
    );
    assert_eq!(requests[2].body, Some(json!({ "undoId": "u1" })));
}

#[test]
fn undo_json_prints_the_answer_without_reading_first() {
    let undone = json!({ "upserted": [changed("aaaa", "Milk", json!({}))], "deleted": [] });
    let (url, requests) = fake_server(vec![ok(undone.clone())]);
    let (_dir, env) = machine("en_US.UTF-8", Some(&url));

    let result = tasks(env, &["undo", "u1", "--json"]);

    assert_eq!(result.code, 0, "{}", result.err);
    assert_eq!(serde_json::from_str::<Value>(&result.out).unwrap(), undone);
    assert_eq!(calls(&requests_of(requests)), ["POST /api/undo"]);
}

#[test]
fn undo_says_why_it_was_refused() {
    let refusal = |status, code| {
        answer(
            "de",
            status,
            json!({ "message": "server text", "code": code }),
        )
    };
    let no_lists = || ok(json!({ "lists": [] }));
    let (url, _requests) = fake_server(vec![
        no_lists(),
        refusal(404, "undo_unavailable"),
        no_lists(),
        refusal(409, "undo_state_changed"),
        refusal(409, "undo_list_gone"),
    ]);
    let (_dir, env) = machine("en_US.UTF-8", Some(&url));

    let used = tasks(env.clone(), &["undo", "u1"]);
    assert_eq!(used.code, 1);
    assert_eq!(
        used.err,
        "Nichts rückgängig zu machen: eine spätere Aktion hat es ersetzt, oder es wurde schon \
         verwendet\n"
    );

    let changed = tasks(env.clone(), &["undo", "u2"]);
    assert_eq!(changed.code, 1);
    assert_eq!(changed.err, "Rückgängig nicht möglich: seitdem geändert\n");

    let gone = tasks(env, &["undo", "u3", "--json"]);
    assert_eq!(gone.code, 1);
    let error: Value = serde_json::from_str(&gone.err).unwrap();
    assert_eq!(
        error,
        json!({ "error": {
            "code": "undo_list_gone", "message": "Can’t undo: changed since", "status": 409
        }})
    );
}

#[test]
fn bare_undo_is_a_usage_error_and_help_tells_it_from_reopen() {
    let (_dir, env) = machine("en_US.UTF-8", None);
    assert_eq!(tasks(env.clone(), &["undo"]).code, 2);

    let undo = tasks(env.clone(), &["undo", "--help"]);
    assert_eq!(undo.code, 0);
    assert!(undo.out.contains("exact previous state"), "{}", undo.out);
    let reopen = tasks(env, &["reopen", "--help"]);
    assert_eq!(reopen.code, 0);
    assert!(reopen.out.contains("one-off Task"), "{}", reopen.out);
}

fn resolved_list() -> Canned {
    ok(json!({ "list": { "id": "3f9a0000-1111", "name": "Einkäufe" }, "tasks": [] }))
}

#[test]
fn lists_rm_refuses_a_list_with_tasks_without_force() {
    let lists = || ok(serde_json::from_str(&lists_body()).unwrap());
    let (url, requests) = fake_server(vec![
        resolved_list(),
        lists(),
        resolved_list(),
        lists(),
        (
            204,
            vec![CURRENT, ("content-language", "en")],
            String::new(),
        ),
    ]);
    let (_dir, env) = machine("en_US.UTF-8", Some(&url));

    let refused = tasks(env.clone(), &["lists", "rm", "einkäufe"]);
    assert_eq!(refused.code, 1);
    assert_eq!(
        refused.err,
        "“Einkäufe” still has 5 Tasks (Completed and Subtasks included), which would be \
         deleted with it. Add --force to delete it anyway.\n"
    );

    let forced = tasks(env, &["lists", "rm", "einkäufe", "--force"]);
    assert_eq!(forced.code, 0, "{}", forced.err);
    assert_eq!(forced.out, "Deleted the List “Einkäufe” and its 5 Tasks.\n");
    let requests = requests_of(requests);
    assert_eq!(
        calls(&requests),
        [
            "GET /api/lists/eink%C3%A4ufe/tasks?timeZone=UTC",
            "GET /api/lists?timeZone=UTC",
            "GET /api/lists/eink%C3%A4ufe/tasks?timeZone=UTC",
            "GET /api/lists?timeZone=UTC",
            "DELETE /api/lists/3f9a0000-1111",
        ]
    );
}

#[test]
fn lists_add_and_rename_say_what_they_did() {
    let (url, requests) = fake_server(vec![
        answer(
            "de",
            201,
            json!({ "list": { "id": "3f9a0000-1111", "name": "Einkäufe" } }),
        ),
        answer("de", 200, serde_json::from_str(&lists_body()).unwrap()),
        answer(
            "de",
            200,
            json!({ "list": { "id": "3f9a0000-1111", "name": "Laden" } }),
        ),
    ]);
    let (_dir, env) = machine("de_DE.UTF-8", Some(&url));

    let added = tasks(env.clone(), &["lists", "add", "Einkäufe"]);
    assert_eq!(added.out, "Liste „Einkäufe“ angelegt (3f9a).\n");
    let renamed = tasks(env, &["lists", "rename", "3f9a", "Laden"]);
    assert_eq!(renamed.out, "Liste in „Laden“ umbenannt.\n");

    let requests = requests_of(requests);
    assert_eq!(requests[0].body, Some(json!({ "name": "Einkäufe" })));
    assert_eq!(
        (requests[2].method.as_str(), requests[2].path.as_str()),
        ("PATCH", "/api/lists/3f9a")
    );
    assert_eq!(requests[2].body, Some(json!({ "name": "Laden" })));
}

#[test]
fn done_of_a_recurring_task_labels_the_next_occurrence() {
    let next = || {
        let due = json!({ "due": { "kind": "date", "date": "2026-12-16" } });
        let mut task = weekly();
        task.as_object_mut()
            .unwrap()
            .extend(due.as_object().unwrap().clone());
        task
    };
    let (url, requests) = fake_server(vec![
        ok(one_task("3f9a", "Standup", weekly())),
        ok(json!({ "upserted": [
            changed("3f9a", "Standup", {
                let mut done = weekly();
                done["completedAt"] = json!("2026-12-09T09:00:00Z");
                done
            }),
            changed("77ab", "Standup", next())
        ], "deleted": [], "undo": "u1" })),
        ok(one_task("77ab", "Standup", next())),
    ]);
    let (_dir, env) = machine("en_US.UTF-8", Some(&url));

    let result = tasks(env, &["done", "3f9a"]);

    assert_eq!(result.code, 0, "{}", result.err);
    assert_eq!(
        result.out,
        "3f9a  [x] Standup  due Today  ↻\n\
         77ab  [ ] Standup  due Wed 16 Dec  ↻  (next Occurrence)\n\
         undo: tasks undo u1\n"
    );
    assert_eq!(
        calls(&requests_of(requests))[2],
        "GET /api/tasks/77ab-0000?timeZone=UTC"
    );
}

#[test]
fn one_task_that_fails_reads_like_any_error() {
    let (url, _requests) = fake_server(vec![not_found(), not_found()]);
    let (_dir, env) = machine("en_US.UTF-8", Some(&url));

    let result = tasks(env.clone(), &["rm", "zzzz"]);
    assert_eq!(result.code, 1);
    assert_eq!(result.err, "No Task is called “zzzz”.\n");

    // With --json too: the error on stderr, nothing on stdout.
    let result = tasks(env, &["rm", "zzzz", "--json"]);
    assert_eq!(result.code, 1);
    assert_eq!(result.out, "");
    let error: Value = serde_json::from_str(&result.err).unwrap();
    assert_eq!(error["error"]["code"], "task_not_found");
}

#[test]
fn one_task_s_json_is_its_answer_as_with_any_command() {
    let done = json!({ "upserted": [changed("aaaa", "Milk", completed())], "deleted": [],
                       "undo": "u1" });
    let (url, _requests) = fake_server(vec![
        ok(one_task("aaaa", "Milk", json!({}))),
        ok(done.clone()),
    ]);
    let (_dir, env) = machine("en_US.UTF-8", Some(&url));

    let result = tasks(env, &["done", "aaaa", "--json"]);

    assert_eq!(result.code, 0, "{}", result.err);
    assert_eq!(serde_json::from_str::<Value>(&result.out).unwrap(), done);
}

#[test]
fn a_write_answer_of_another_shape_is_unexpected_with_json_too() {
    let (url, _requests) = fake_server(vec![
        ok(one_task("aaaa", "Milk", json!({}))),
        ok(json!({ "upserted": [{ "id": "aaaa-0000" }], "deleted": [] })),
        ok(json!({ "restored": true })),
    ]);
    let (_dir, env) = machine("en_US.UTF-8", Some(&url));

    for args in [vec!["done", "aaaa", "--json"], vec!["undo", "u1", "--json"]] {
        let result = tasks(env.clone(), &args);
        assert_eq!(result.code, 1, "{args:?}");
        assert_eq!(result.out, "", "{args:?}");
        let error: Value = serde_json::from_str(&result.err).unwrap();
        assert_eq!(error["error"]["code"], "unexpected_answer", "{args:?}");
    }
}

#[test]
fn mv_top_puts_a_subtask_right_after_its_parent_as_the_app_does() {
    let (url, requests) = fake_server(vec![
        ok(one_task("b21c", "Cake", json!({ "parentId": "3f9a-0000" }))),
        ok(one_task("3f9a", "Party", json!({}))),
        ok(
            json!({ "upserted": [changed("b21c", "Cake", json!({}))], "deleted": [],
                   "undo": null }),
        ),
        ok(one_task("3f9a", "Party", json!({}))),
    ]);
    let (_dir, env) = machine("en_US.UTF-8", Some(&url));

    let moved = tasks(env.clone(), &["mv", "b21c", "--top"]);
    assert_eq!(moved.code, 0, "{}", moved.err);
    assert_eq!(moved.out, "b21c  [ ] Cake\n");

    // A top-level Task has no parent to leave: nothing is sent.
    let refused = tasks(env, &["mv", "3f9a", "--top"]);
    assert_eq!(refused.code, 1);
    assert_eq!(
        refused.err,
        "“Party” isn’t a Subtask, so --top has no parent to take it out of.\n"
    );

    let requests = requests_of(requests);
    assert_eq!(requests.len(), 4);
    assert_eq!(requests[2].path, "/api/tasks/b21c-0000/move");
    assert_eq!(
        requests[2].body,
        Some(json!({ "listId": "3f9a0000-1111", "parentId": null, "after": "3f9a-0000" }))
    );
}

#[test]
fn add_with_dates_and_a_recurrence_sends_the_server_s_shapes() {
    let (url, requests) = fake_server(vec![
        ok(serde_json::from_str(&lists_body()).unwrap()),
        answer(
            "en",
            201,
            json!({ "upserted": [changed("77ab", "Standup", json!({}))], "deleted": [] }),
        ),
        ok(one_task("77ab", "Standup", json!({}))),
    ]);
    // Wednesday 9 December 2026, 10:00 in Berlin.
    let (_dir, env) = machine_in_berlin("en_US.UTF-8", &url);

    let result = tasks(
        env,
        &[
            "add",
            "Standup",
            "--planned",
            "tomorrow 10:00",
            "--duration",
            "1h",
            "--due",
            "fri",
            "--every",
            "2w",
            "--on",
            "thu,mon",
            "--times",
            "6",
        ],
    );

    assert_eq!(result.code, 0, "{}", result.err);
    let requests = requests_of(requests);
    assert_eq!(
        requests[1].body,
        Some(json!({
            "listId": "3f9a0000-1111", "title": "Standup", "applyTo": "future",
            "planned": { "kind": "timed", "dateTime": "2026-12-10T10:00",
                         "timeZone": "Europe/Berlin", "durationMinutes": 60 },
            "due": { "kind": "date", "date": "2026-12-11" },
            "recurrence": { "frequency": "weekly", "interval": 2, "weekdays": [1, 4],
                            "end": { "kind": "count", "count": 6 }, "anchor": "schedule" }
        }))
    );
}

#[test]
fn tz_decides_today_and_the_zone_sent() {
    let (url, requests) = fake_server(vec![
        ok(serde_json::from_str(&lists_body()).unwrap()),
        answer(
            "en",
            201,
            json!({ "upserted": [changed("77ab", "Call", json!({}))], "deleted": [] }),
        ),
        ok(one_task("77ab", "Call", json!({}))),
    ]);
    // 09:00 UTC on Wednesday is still Tuesday in Honolulu.
    let (_dir, env) = machine_in_berlin("en_US.UTF-8", &url);

    let result = tasks(
        env,
        &[
            "add",
            "Call",
            "--planned",
            "today 8:00",
            "--tz",
            "Pacific/Honolulu",
        ],
    );

    assert_eq!(result.code, 0, "{}", result.err);
    let requests = requests_of(requests);
    assert_eq!(requests[0].path, "/api/lists?timeZone=Pacific%2FHonolulu");
    assert_eq!(
        requests[1].body.as_ref().unwrap()["planned"],
        json!({ "kind": "timed", "dateTime": "2026-12-08T08:00",
                "timeZone": "Pacific/Honolulu", "durationMinutes": 30 })
    );
}

#[test]
fn edit_keeps_the_duration_and_clears_a_date_with_none() {
    let timed = json!({ "planned": { "kind": "timed", "dateTime": "2026-12-09T10:00",
                                     "timeZone": "Europe/Berlin", "durationMinutes": 45 },
                        "due": { "kind": "date", "date": "2026-12-10" } });
    let (url, requests) = fake_server(vec![
        ok(one_task("3f9a", "Call", timed.clone())),
        ok(json!({ "upserted": [changed("3f9a", "Call", timed)], "deleted": [] })),
    ]);
    let (_dir, env) = machine_in_berlin("en_US.UTF-8", &url);

    let result = tasks(
        env,
        &[
            "edit",
            "3f9a",
            "--planned",
            "2027-01-04 9:00",
            "--due",
            "none",
        ],
    );

    assert_eq!(result.code, 0, "{}", result.err);
    assert_eq!(
        requests_of(requests)[1].body,
        Some(json!({
            "planned": { "kind": "timed", "dateTime": "2027-01-04T09:00",
                         "timeZone": "Europe/Berlin", "durationMinutes": 45 },
            "due": null,
            "applyTo": "future"
        }))
    );
}

#[test]
fn changing_only_every_needs_no_scope_but_with_other_fields_it_does() {
    let (url, requests) = fake_server(vec![
        ok(one_task("3f9a", "Standup", weekly())),
        ok(json!({ "upserted": [changed("3f9a", "Standup", json!({}))], "deleted": [] })),
        ok(one_task("3f9a", "Standup", weekly())),
    ]);
    let (_dir, env) = machine("en_US.UTF-8", Some(&url));

    let result = tasks(env.clone(), &["edit", "3f9a", "--every", "none"]);
    assert_eq!(result.code, 0, "{}", result.err);

    let refused = tasks(env, &["edit", "3f9a", "--every", "day", "--due", "fri"]);
    assert_eq!(refused.code, 1);
    assert!(
        refused.err.starts_with("“Standup” repeats."),
        "{}",
        refused.err
    );

    let requests = requests_of(requests);
    assert_eq!(
        requests[1].body,
        Some(json!({ "recurrence": null, "applyTo": "future" }))
    );
    assert_eq!(requests.len(), 3);
}

#[test]
fn every_on_a_task_without_dates_fails_with_the_server_s_message_translated() {
    let (url, _requests) = fake_server(vec![
        answer("de", 200, one_task("3f9a", "Milch", json!({}))),
        answer(
            "de",
            400,
            json!({ "message": "A recurring Task needs a Planned Date or a Due Date",
                    "code": "recurrence_needs_date" }),
        ),
    ]);
    let (_dir, env) = machine("en_US.UTF-8", Some(&url));

    let result = tasks(env, &["edit", "3f9a", "--every", "week"]);

    assert_eq!(result.code, 1);
    assert_eq!(
        result.err,
        "Eine Aufgabe mit Wiederholung braucht ein Datum bei „Geplant“ oder „Fällig“\n"
    );
}

#[test]
fn agenda_asks_for_the_range() {
    let agenda = json!({ "from": "2026-12-14", "to": "2026-12-31", "overdue": [], "days": [] });
    let (url, requests) = fake_server(vec![ok(agenda.clone()), ok(agenda)]);
    let (_dir, env) = machine("en_US.UTF-8", Some(&url));

    let result = tasks(
        env.clone(),
        &["agenda", "--from", "mon", "--to", "2026-12-31"],
    );
    assert_eq!(result.code, 0, "{}", result.err);
    assert_eq!(result.out, "Nothing planned or due.\n");
    let result = tasks(env, &["agenda", "--to", "+1w"]);
    assert_eq!(result.code, 0, "{}", result.err);

    assert_eq!(
        calls(&requests_of(requests)),
        [
            "GET /api/agenda?from=2026-12-14&to=2026-12-31&timeZone=UTC",
            "GET /api/agenda?to=2026-12-16&timeZone=UTC",
        ]
    );
}

#[test]
fn date_and_recurrence_usage_errors_exit_2_with_the_accepted_forms() {
    let (_dir, env) = machine("en_US.UTF-8", None);
    for args in [
        vec!["add", "x", "--due", "someday"],
        vec!["add", "x", "--planned", "tomorrow 25:00"],
        vec!["add", "x", "--duration", "1h"],
        vec!["add", "x", "--planned", "fri", "--duration", "1h"],
        vec!["add", "x", "--planned", "fri 9:00", "--duration", "an hour"],
        vec!["add", "x", "--due", "fri", "--on", "mon"],
        vec![
            "add", "x", "--due", "fri", "--every", "month", "--on", "mon",
        ],
        vec!["add", "x", "--due", "fri", "--every", "fortnightly"],
        vec![
            "add", "x", "--due", "fri", "--every", "week", "--times", "0",
        ],
        vec![
            "add", "x", "--due", "fri", "--every", "week", "--times", "2", "--until", "+4w",
        ],
        vec!["edit", "3f9a", "--every", "none", "--from-completion"],
        vec!["edit", "3f9a", "--due", "fri", "--tz", "Mars/Olympus"],
        vec!["agenda", "--from", "today 10:00"],
        vec!["agenda", "--to", "none"],
    ] {
        let result = tasks(env.clone(), &args);
        assert_eq!(result.code, 2, "{args:?}");
        assert!(
            result.err.starts_with("error: "),
            "{args:?}: {}",
            result.err
        );
    }

    let result = tasks(env.clone(), &["add", "x", "--due", "someday"]);
    assert!(
        result
            .err
            .contains("today, tomorrow, mon…sun (the next one after today), +Nd, +Nw"),
        "{}",
        result.err
    );

    let help = tasks(env, &["add", "--help"]);
    assert_eq!(help.code, 0);
    assert!(help.out.contains("Dates: YYYY-MM-DD"), "{}", help.out);
}
