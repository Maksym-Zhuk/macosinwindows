//! Ranking programs against what the user typed. Pure logic.

use config::AppTarget;

/// A lower score is a better match.
pub fn score(name: &str, alias: &str, query: &str) -> Option<u8> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Some(0);
    }
    let lower = name.to_lowercase();
    let words = words(name);
    if lower.starts_with(&query) {
        Some(0)
    } else if alias.to_lowercase().starts_with(&query) {
        // Typing the English name of a localised program means that program.
        Some(1)
    } else if words.iter().any(|word| word.starts_with(&query)) || begins_words(&words, &query) {
        Some(2)
    } else if lower.contains(&query) {
        Some(3)
    } else if initials(&words).starts_with(&query) {
        Some(4)
    } else if self::words(alias)
        .iter()
        .any(|word| word.starts_with(&query))
    {
        Some(5)
    } else {
        alias.to_lowercase().contains(&query).then_some(6)
    }
}

/// Several words typed, each the beginning of one of the name's: "new desk" or
/// "новий стіл" for "Новий робочий стіл".
fn begins_words(words: &[String], query: &str) -> bool {
    let typed: Vec<&str> = query.split_whitespace().collect();
    typed.len() > 1
        && typed
            .iter()
            .all(|part| words.iter().any(|word| word.starts_with(part)))
}

/// Lower-cased words, split also inside `CamelCase`.
fn words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut previous_lower = false;
    for character in text.chars() {
        let boundary = !character.is_alphanumeric() || (character.is_uppercase() && previous_lower);
        if boundary && !word.is_empty() {
            words.push(std::mem::take(&mut word));
        }
        if character.is_alphanumeric() {
            word.extend(character.to_lowercase());
        }
        previous_lower = character.is_lowercase();
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

fn initials(words: &[String]) -> String {
    words
        .iter()
        .filter_map(|word| word.chars().next())
        .collect()
}

/// A second, usually English, name taken from the target: the shortcut's file
/// name, or the package's name. It lets "note" find a localised Notepad.
pub fn alias(target: &AppTarget) -> String {
    match target {
        AppTarget::Path { path } => path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default(),
        AppTarget::Aumid { id } => {
            let family = id.split(['_', '!']).next().unwrap_or_default();
            let name = family.rsplit('.').next().unwrap_or_default();
            // Nobody types the vendor: "WindowsNotepad" is found as "Notepad".
            let name = name.strip_prefix("Microsoft").unwrap_or(name);
            name.strip_prefix("Windows").unwrap_or(name).to_owned()
        }
        AppTarget::Uri { .. } => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn better_matches_score_lower() {
        let name = "Visual Studio Code";
        assert_eq!(score(name, "", "vis"), Some(0));
        assert_eq!(score(name, "", "stu"), Some(2));
        assert_eq!(score(name, "", "udio"), Some(3));
        assert_eq!(score(name, "", "vsc"), Some(4));
        assert_eq!(score(name, "", "vis code"), Some(2));
        assert_eq!(score("Новий робочий стіл", "", "новий стіл"), Some(2));
        assert_eq!(score(name, "", "vis word"), None);
        assert_eq!(score(name, "", "word"), None);
        assert_eq!(score(name, "", "  "), Some(0));
    }

    #[test]
    fn ignores_case_in_any_alphabet() {
        assert_eq!(score("Блокнот", "", "БЛОК"), Some(0));
        assert_eq!(score("Диспетчер завдань", "", "зав"), Some(2));
    }

    #[test]
    fn the_alias_finds_localised_programs() {
        let notepad = AppTarget::Aumid {
            id: "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App".into(),
        };
        assert_eq!(alias(&notepad), "Notepad");
        assert_eq!(score("Блокнот", &alias(&notepad), "note"), Some(1));
        // It comes before a program that merely has the word in its name.
        assert_eq!(score("Git Release Notes", "", "note"), Some(2));
        let manager = AppTarget::Path {
            path: PathBuf::from(r"C:\x\Task Manager.lnk"),
        };
        assert_eq!(
            score("Диспетчер завдань", &alias(&manager), "task"),
            Some(1)
        );
        assert_eq!(score("Диспетчер завдань", &alias(&manager), "man"), Some(5));
    }
}
