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
            reader
                .take(length as u64)
                .read_to_end(&mut Vec::new())
                .unwrap();

            let mut answer = format!(
                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n",
                body.len()
            );
            for (name, value) in headers {
                answer.push_str(&format!("{name}: {value}\r\n"));
            }
            answer.push_str("\r\n");
            answer.push_str(&body);
            stream.write_all(answer.as_bytes()).unwrap();
            sender
                .send(Received {
                    method,
                    path,
                    headers: received,
                })
                .unwrap();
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
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = crate::run(
        std::iter::once("tasks").chain(args.iter().copied()),
        env,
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
        ("GET", "/api/lists")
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
    assert!(help.out.lines().count() < 20, "short help:\n{}", help.out);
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
        "planned": null, "due": { "kind": "date", "date": "2026-12-10" }, "priority": "low",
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
        "c0de  [ ] Groceries run › Milk  !low  fällig Morgen\n\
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
