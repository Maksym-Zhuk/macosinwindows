//! Putting the answers together and ordering them. Pure logic.

use std::path::PathBuf;

use config::AppTarget;
use platform::file_search::Hit;

use super::commands::{self, Command};
use super::settings;
use super::{calc, units};
use crate::launcher::search::score;
use crate::strings;

const PROGRAMS: usize = 5;
const SETTINGS: usize = 4;
const COMMANDS: usize = 4;
const FILES: usize = 6;

/// A program of the launcher's index.
pub struct Program {
    pub name: String,
    pub alias: String,
    pub target: AppTarget,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Open(AppTarget),
    Command(Command),
    File(PathBuf),
    Copy(String),
    Web(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Top,
    Programs,
    Settings,
    Calculation,
    Commands,
    Files,
    Web,
}

impl Group {
    pub fn heading(self) -> &'static str {
        match self {
            Group::Top => strings::get().top_match,
            Group::Programs => strings::get().programs_heading,
            Group::Settings => strings::get().settings_heading,
            Group::Calculation => strings::get().calculation_heading,
            Group::Commands => strings::get().commands_heading,
            Group::Files => strings::get().files_heading,
            Group::Web => strings::get().web_heading,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub title: String,
    pub detail: String,
    pub action: Action,
    pub group: Group,
}

/// Percent-encodes text for the query part of a web address.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(byte).to_string()
            }
            other => format!("%{other:02X}"),
        })
        .collect()
}

/// The best score of a title and its other words against the query.
fn best(title: &str, keywords: &[&str], query: &str) -> Option<u8> {
    let titled = score(title, "", query);
    keywords
        .iter()
        .filter_map(|keyword| score(title, keyword, query))
        .chain(titled)
        .min()
}

/// A lower rank is a better match. A title typed in full beats one that only
/// begins the same way, whatever group it is in.
fn rank(title: &str, score: u8, query: &str) -> u8 {
    if title.to_lowercase() == query.to_lowercase() {
        0
    } else {
        score.saturating_add(1)
    }
}

/// The `limit` best matches, keeping their order when they score the same.
fn ranked<T>(found: impl Iterator<Item = (u8, T)>, limit: usize) -> Vec<(u8, T)> {
    let mut found: Vec<(u8, T)> = found.collect();
    found.sort_by_key(|(score, _)| *score);
    found.truncate(limit);
    found
}

fn calculation(query: &str) -> Option<Item> {
    let (shown, copied) = match calc::evaluate(query) {
        Some(value) => {
            let text = calc::format(value, 10);
            (text.clone(), text)
        }
        None => {
            let (value, symbol) = units::convert(query)?;
            (format!("{value} {symbol}"), value)
        }
    };
    Some(Item {
        title: shown,
        detail: strings::get().copy_hint.into(),
        action: Action::Copy(copied),
        group: Group::Calculation,
    })
}

/// Everything for a query. `web` is the address of a web search with `{}` for
/// the query.
pub fn gather(query: &str, programs: &[Program], files: &[Hit], web: &str) -> Vec<Item> {
    let query = query.trim();
    if query.is_empty() {
        return Vec::new();
    }
    let calculation = calculation(query);

    let programs = ranked(
        programs.iter().filter_map(|program| {
            let score = score(&program.name, &program.alias, query)?;
            Some((rank(&program.name, score, query), program))
        }),
        PROGRAMS,
    )
    .into_iter()
    .map(|(score, program)| {
        let item = Item {
            title: program.name.clone(),
            detail: String::new(),
            action: Action::Open(program.target.clone()),
            group: Group::Programs,
        };
        (score, item)
    });
    let pages = ranked(
        settings::PAGES.iter().filter_map(|page| {
            let elsewhere = score(page.other_title(), "", query);
            let score = best(page.title(), page.keywords, query)
                .into_iter()
                .chain(elsewhere)
                .min()?;
            Some((rank(page.title(), score, query), page))
        }),
        SETTINGS,
    )
    .into_iter()
    .map(|(score, page)| {
        let item = Item {
            title: page.title().into(),
            detail: strings::get().windows_settings.into(),
            action: Action::Open(AppTarget::Uri {
                uri: page.uri.into(),
            }),
            group: Group::Settings,
        };
        (score, item)
    });
    let commands = ranked(
        commands::ALL.iter().filter_map(|&command| {
            let elsewhere = score(command.title_in(strings::other()), "", query);
            let score = best(command.title(), command.keywords(), query)
                .into_iter()
                .chain(elsewhere)
                .min()?;
            Some((rank(command.title(), score, query), command))
        }),
        COMMANDS,
    )
    .into_iter()
    .map(|(score, command)| {
        let item = Item {
            title: command.title().into(),
            detail: String::new(),
            action: Action::Command(command),
            group: Group::Commands,
        };
        (score, item)
    });

    let mut programs: Vec<(u8, Item)> = programs.collect();
    let mut pages: Vec<(u8, Item)> = pages.collect();
    let mut commands: Vec<(u8, Item)> = commands.collect();

    let mut items = Vec::new();
    if let Some(mut calculation) = calculation {
        calculation.group = Group::Calculation;
        items.push(calculation);
    } else {
        // The best of the groups' first answers goes on top; programs win ties.
        let first = [&mut programs, &mut pages, &mut commands]
            .into_iter()
            .filter(|list| !list.is_empty())
            .min_by_key(|list| list[0].0);
        if let Some(list) = first {
            let (_, mut top) = list.remove(0);
            top.group = Group::Top;
            items.push(top);
        }
    }
    for list in [programs, pages, commands] {
        items.extend(list.into_iter().map(|(_, item)| item));
    }
    items.extend(files.iter().take(FILES).map(|hit| {
        Item {
            title: hit.name.clone(),
            // The folder, as Explorer writes it.
            detail: hit
                .shown
                .rsplit_once('\\')
                .map(|(folder, _)| folder.to_owned())
                .unwrap_or_default(),
            action: Action::File(hit.path.clone()),
            group: Group::Files,
        }
    }));
    items.push(Item {
        title: strings::search_web(query),
        detail: String::new(),
        action: Action::Web(web.replace("{}", &encode(query))),
        group: Group::Web,
    });
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    const WEB: &str = "https://example.test/?q={}";

    fn program(name: &str, alias: &str) -> Program {
        Program {
            name: name.into(),
            alias: alias.into(),
            target: AppTarget::Uri {
                uri: format!("app:{name}"),
            },
        }
    }

    fn shape(items: &[Item]) -> Vec<(Group, &str)> {
        items
            .iter()
            .map(|item| (item.group, item.title.as_str()))
            .collect()
    }

    #[test]
    fn a_program_is_the_top_match_and_the_web_comes_last() {
        let programs = [program("Блокнот", "Notepad")];
        let items = gather("notep", &programs, &[], WEB);
        assert_eq!(shape(&items)[0], (Group::Top, "Блокнот"));
        assert_eq!(items.last().map(|item| item.group), Some(Group::Web));
    }

    #[test]
    fn settings_are_found_by_their_other_names() {
        let items = gather("вайфай", &[], &[], WEB);
        assert_eq!(shape(&items)[0], (Group::Top, "Wi-Fi"));
    }

    #[test]
    fn a_title_typed_in_full_beats_a_longer_one() {
        let items = gather("звук", &[program("Звукозаписувач", "")], &[], WEB);
        assert_eq!(shape(&items)[0], (Group::Top, "Звук"));
        assert_eq!(shape(&items)[1], (Group::Programs, "Звукозаписувач"));
    }

    #[test]
    fn a_calculation_comes_first() {
        let items = gather("2+2*3", &[program("2+2 studio", "")], &[], WEB);
        assert_eq!(items[0].group, Group::Calculation);
        assert_eq!(items[0].action, Action::Copy("8".into()));
    }

    #[test]
    fn files_follow_the_rest() {
        let hit = Hit {
            path: PathBuf::from(r"C:\docs\report.txt"),
            name: "report.txt".into(),
            shown: r"C:\docs\report.txt".into(),
        };
        let items = gather("report", &[], &[hit], WEB);
        let files: Vec<&Item> = items.iter().filter(|i| i.group == Group::Files).collect();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].detail, r"C:\docs");
    }

    #[test]
    fn the_web_query_is_encoded() {
        let items = gather("a b&c ї", &[], &[], WEB);
        assert_eq!(
            items.last().map(|item| item.action.clone()),
            Some(Action::Web(
                "https://example.test/?q=a%20b%26c%20%D1%97".into()
            ))
        );
    }

    #[test]
    fn nothing_typed_finds_nothing() {
        assert!(gather("  ", &[], &[], WEB).is_empty());
    }
}
