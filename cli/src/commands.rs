//! `tasks lists` and `tasks logout`.

use serde::Deserialize;
use serde_json::json;

use crate::api::Method;
use crate::app::App;
use crate::config;
use crate::error::Error;
use crate::i18n::Language;
use crate::login;

/// What `tasks lists` shows of a List from `GET /api/lists`; other fields are ignored.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListSummary {
    pub name: String,
    pub short_id: String,
    pub open_count: u64,
}

#[derive(Debug, Deserialize)]
struct ListsAnswer {
    lists: Vec<ListSummary>,
}

/// `tasks lists`: each List's short id, name and open Tasks, in List order.
pub fn lists(app: &mut App) -> Result<(), Error> {
    let config = app.signed_in()?;
    let client = app.client(&config.url, Some(&config.token));
    let body = app.call(&client, Method::Get, "/api/lists", None)?;
    let unexpected = || Error::UnexpectedAnswer {
        url: config.url.clone(),
    };
    let body = body.ok_or_else(unexpected)?;
    let answer: ListsAnswer = serde_json::from_value(body.clone()).map_err(|_| unexpected())?;

    if app.json {
        app.print_json(&body)
    } else {
        write!(
            app.out,
            "{}",
            render_lists(&answer.lists, app.language, app.color)
        )
    }
    .map_err(Error::from)
}

const DIM: &str = "\x1b[2m";
const RESET: &str = "\x1b[0m";

/// The readable `tasks lists`: one line per List, columns aligned.
pub fn render_lists(lists: &[ListSummary], language: Language, color: bool) -> String {
    if lists.is_empty() {
        return format!("{}\n", language.t("lists.none", &[]));
    }
    let width = |text: &str| text.chars().count();
    let id_width = lists.iter().map(|l| width(&l.short_id)).max().unwrap_or(0);
    let name_width = lists.iter().map(|l| width(&l.name)).max().unwrap_or(0);
    lists
        .iter()
        .map(|list| {
            let id = format!("{:<id_width$}", list.short_id);
            let id = if color {
                format!("{DIM}{id}{RESET}")
            } else {
                id
            };
            let open = language.t("lists.open", &[("count", &list.open_count.to_string())]);
            format!("{id}  {:<name_width$}  {open}\n", list.name)
        })
        .collect()
}

/// `tasks logout`: revokes the Access Token on the server, then forgets it. A token the server
/// no longer accepts is forgotten all the same; one it couldn't be asked about is kept, so it
/// isn't left working with no way to sign out but Settings.
pub fn logout(app: &mut App) -> Result<(), Error> {
    let dir = app.config_dir()?;
    let Some(config) = config::load(&dir)? else {
        return if app.json {
            app.print_json(&json!({ "signedOut": false }))
        } else {
            writeln!(app.out, "{}", app.t("logout.not_signed_in", &[]))
        }
        .map_err(Error::from);
    };

    login::revoke(app, &config.url, &config.token)?;
    config::remove(&dir)?;

    if app.json {
        app.print_json(&json!({ "signedOut": true, "url": config.url }))
    } else {
        writeln!(app.out, "{}", app.t("logout.done", &[("url", &config.url)]))
    }
    .map_err(Error::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<ListSummary> {
        let list = |id: &str, name: &str, open| ListSummary {
            name: name.into(),
            short_id: id.into(),
            open_count: open,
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
            render_lists(&sample(), Language::En, false),
            "3f9a    Groceries  4 open\n\
             b21c12  Work       12 open\n\
             0c4e    Einkäufe   0 open\n"
        );
        assert_eq!(render_lists(&[], Language::En, false), "No Lists.\n");
    }

    #[test]
    fn lists_in_german() {
        assert_eq!(
            render_lists(&sample(), Language::De, false),
            "3f9a    Groceries  4 offen\n\
             b21c12  Work       12 offen\n\
             0c4e    Einkäufe   0 offen\n"
        );
        assert_eq!(render_lists(&[], Language::De, false), "Keine Listen.\n");
    }

    #[test]
    fn colour_dims_the_short_ids() {
        let text = render_lists(&sample()[..1], Language::En, true);
        assert_eq!(text, "\x1b[2m3f9a\x1b[0m  Groceries  4 open\n");
    }
}
