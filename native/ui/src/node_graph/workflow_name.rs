//! What a workflow can be called. The names are all that tells workflows apart in the lists, and
//! the core saves none under a name that is empty, too long or has control characters.

use astarot_core::controller::messages::plan::{MAX_NAME_CHARS, Project};
use astarot_i18n::keys::{io_flow as flow_text, node_graph as ng};
use astarot_i18n::{Key, tr};

use super::edit_session::EditSession;

/// Whether a workflow other than `renamed` is called `name`: a saved one, or the open one, whose
/// new name may not be saved yet.
pub(super) fn is_taken(name: &str, saved: &[Project], open: Option<&EditSession>, renamed: Option<u64>) -> bool {
    let others = saved.iter().map(|p| (p.id, p)).chain(open.map(|open| (open.id(), &open.project)));
    others.into_iter().any(|(id, p)| Some(id) != renamed && p.name.trim() == name.trim())
}

/// Why a workflow cannot be called `name`.
pub(super) fn refusal(name: &str, taken: bool) -> Option<Key> {
    let name = name.trim();
    if name.is_empty() {
        Some(ng::sidebar::MISSING)
    } else if taken {
        Some(ng::sidebar::DUPLICATE)
    } else if name.chars().count() > MAX_NAME_CHARS {
        Some(ng::stage2::TEMPLATE_NAME_TOO_LONG)
    } else if name.chars().any(char::is_control) {
        Some(ng::stage2::TEMPLATE_NAME_INVALID)
    } else {
        None
    }
}

/// `name` for the first workflow called so, with its number for a later one.
fn numbered(name: String, number: usize) -> String {
    if number == 1 { name } else { format!("{name} {number}") }
}

/// `name`, with the first number that is free where another workflow has it.
pub(super) fn first_free(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let mut number = 1;
    loop {
        let candidate = numbered(name.to_owned(), number);
        if !taken(&candidate) {
            return candidate;
        }
        number += 1;
    }
}

/// The name of a copy of the workflow called `source`: one no workflow in `saved` has, with the
/// end of `source` left out where the whole would be too long to save.
pub(super) fn of_copy(source: &str, saved: &[Project]) -> String {
    let copy = |source: &str, number: usize| numbered(tr!(flow_text::COPY_NAME, name = source).to_string(), number);
    let mut number = 1;
    loop {
        let mut name = copy(source, number);
        let over = name.chars().count().saturating_sub(MAX_NAME_CHARS);
        if over > 0 {
            let kept = source.chars().count().saturating_sub(over + 1);
            let start: String = source.chars().take(kept).collect();
            name = copy(&format!("{}…", start.trim_end()), number);
        }
        if !is_taken(&name, saved, None, None) {
            return name;
        }
        number += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node_graph::tests::sample_projects;

    fn saved(names: &[&str]) -> Vec<Project> {
        let default = sample_projects().default;
        let named = |(id, name): (u64, &&str)| {
            let mut project = default.duplicate((*name).to_owned());
            project.id = id;
            project
        };
        (1..).zip(names).map(named).collect()
    }

    #[test]
    fn a_copy_takes_the_first_free_number() {
        let _language = astarot_i18n::testing::use_language("ja");
        assert_eq!(of_copy("会話", &saved(&["会話"])), "会話のコピー");
        assert_eq!(of_copy("会話", &saved(&["会話", "会話のコピー"])), "会話のコピー 2");
        assert_eq!(of_copy("会話", &saved(&["会話のコピー", "会話のコピー 2", "会話のコピー 4"])), "会話のコピー 3");
        assert_eq!(of_copy("会話", &saved(&["会話のコピー 2"])), "会話のコピー");
    }

    #[test]
    fn only_a_name_too_long_to_save_loses_its_end() {
        let _language = astarot_i18n::testing::use_language("ja");
        let fits = "話".repeat(60);
        assert_eq!(of_copy(&fits, &[]), format!("{fits}のコピー"));
        let copy = of_copy(&"話".repeat(61), &[]);
        assert_eq!((copy.chars().count(), copy.as_str()), (64, format!("{}…のコピー", "話".repeat(59)).as_str()));
        // The number needs room of its own.
        let second = of_copy(&fits, &saved(&[&format!("{fits}のコピー")]));
        assert_eq!((second.chars().count(), second.as_str()), (64, format!("{}…のコピー 2", "話".repeat(57)).as_str()));
        // No space is left before the mark.
        let words = format!("{} {}", "話".repeat(58), "声".repeat(5));
        assert_eq!(of_copy(&words, &[]), format!("{}…のコピー", "話".repeat(58)));
    }

    #[test]
    fn a_name_is_refused_for_what_the_core_would_not_save() {
        assert_eq!(refusal(" ", true), Some(ng::sidebar::MISSING));
        assert_eq!(refusal("会話", true), Some(ng::sidebar::DUPLICATE));
        assert_eq!(refusal(&"話".repeat(65), false), Some(ng::stage2::TEMPLATE_NAME_TOO_LONG));
        assert_eq!(refusal("会\t話", false), Some(ng::stage2::TEMPLATE_NAME_INVALID));
        // The core drops the spaces around it.
        assert_eq!(refusal(&format!(" {} ", "話".repeat(64)), false), None);
    }

    #[test]
    fn a_name_is_taken_by_any_other_workflow_also_before_it_is_saved() {
        let library = saved(&["会話", "配信"]);
        let mut open = EditSession::open(library[1].clone());
        open.project.name = "練習".to_owned();
        assert!(is_taken(" 会話", &library, Some(&open), None));
        assert!(is_taken("練習", &library, Some(&open), Some(1)));
        // Its own names stay open to the workflow that gets a new one.
        assert!(!is_taken("練習", &library, Some(&open), Some(2)) && !is_taken("配信", &library, Some(&open), Some(2)));
        assert!(is_taken("配信", &library, Some(&open), None));
        assert!(!is_taken("歌", &library, Some(&open), None));
    }
}
