//! What's new: the changelog section of the running version.
//!
//! The release workflow writes `CHANGELOG.md`, the binary carries it
//! (`include_str!`), and the popup reads the one section the running build
//! needs — no network, no Forgejo (`odd/tasks/whats-new.md`, S3). Only the
//! user-facing sections reach the dialog: documentation, tests, CI and
//! internal refactors stay in the file (the project's history) but are not
//! news for whoever just updated the app.

use serde::{Deserialize, Serialize};

/// The release workflow's changelog, embedded so the popup never asks anyone.
pub const CHANGELOG: &str = include_str!("../../CHANGELOG.md");

/// One `#### Heading` of a release with the items under it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WhatsNewGroup {
    pub heading: String,
    pub items: Vec<String>,
}

/// The notes of one release: its version and its groups.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WhatsNew {
    pub version: String,
    pub sections: Vec<WhatsNewGroup>,
}

/// A release heading or a caller's version without its markdown `v`.
fn bare_version(text: &str) -> &str {
    let text = text.trim();
    // `## v9.9.9 - 2026-12-03`: the date is not part of the version.
    let text = text.split_whitespace().next().unwrap_or_default();
    text.strip_prefix('v').or_else(|| text.strip_prefix('V')).unwrap_or(text)
}

/// Whether a line is one of cog's `- - -` separators rather than an item.
fn is_separator(line: &str) -> bool {
    line.starts_with('-')
        && !line.is_empty()
        && line.trim_matches(|c: char| c == '-' || c.is_whitespace()).is_empty()
}

/// The item without cog's trailing `- (abc1234) - Author` metadata.
fn without_metadata(text: &str) -> &str {
    let Some(at) = text.rfind(" - (") else {
        return text;
    };
    let Some((hash, author)) = text[at + 3..].split_once(") - ") else {
        return text;
    };
    let hash = hash.trim_start_matches('(');
    let looks_like_a_commit = !hash.is_empty() && hash.bytes().all(|b| b.is_ascii_alphanumeric());
    if !looks_like_a_commit || author.trim().is_empty() {
        return text;
    }
    &text[..at]
}

/// The text the dialog shows for one `- ` line: no metadata, no markdown
/// emphasis (S4 renders plain text, never HTML).
fn item_text(line: &str) -> String {
    without_metadata(line.trim())
        .replace("**", "")
        .replace("__", "")
        .trim()
        .to_owned()
}

/// The notes of `version` in `changelog`, or `None` when the release has no
/// section (or nothing worth showing).
///
/// Tolerated on purpose: the `# Changelog` preamble, the `- - -` separators
/// cog writes between releases, a heading with no items (dropped), an item
/// before the first heading (nothing to title it, so it is dropped), and the
/// trailing `- (hash) - author` metadata. Silence is the contract: a version
/// with nothing to show is `None`, not an empty dialog.
pub fn parse(changelog: &str, version: &str) -> Option<WhatsNew> {
    let wanted = bare_version(version).to_owned();
    if wanted.is_empty() {
        return None;
    }
    let mut sections: Vec<WhatsNewGroup> = Vec::new();
    let mut inside = false;
    for line in changelog.lines() {
        let line = line.trim_end();
        if let Some(heading) = line.strip_prefix("## ") {
            // A new release ends the one being read.
            if inside {
                break;
            }
            inside = bare_version(heading) == wanted;
            continue;
        }
        if !inside {
            continue;
        }
        if let Some(heading) = line
            .strip_prefix("#### ")
            .or_else(|| line.strip_prefix("### "))
        {
            sections.push(WhatsNewGroup {
                heading: heading.trim().to_owned(),
                items: Vec::new(),
            });
            continue;
        }
        if let Some(item) = line.strip_prefix("- ") {
            if is_separator(line) {
                continue;
            }
            let text = item_text(item);
            // An item before the first heading has no group to live in.
            if let (Some(group), false) = (sections.last_mut(), text.is_empty()) {
                group.items.push(text);
            }
        }
    }
    // A heading with nothing under it is not worth a group.
    sections.retain(|section| !section.items.is_empty());
    if sections.is_empty() {
        return None;
    }
    Some(WhatsNew {
        version: wanted,
        sections,
    })
}

/// The sections the dialog announces. The release workflow's other headings
/// (Documentation, Tests, Continuous Integration, Refactoring) are the
/// project's internal bookkeeping: kept in `CHANGELOG.md`, never shown.
const USER_FACING: [&str; 3] = ["Features", "Bug Fixes", "Performance"];

/// The notes without the internal sections; `None` when a release has
/// nothing user-facing to announce — silence, never an empty dialog.
fn user_facing(notes: WhatsNew) -> Option<WhatsNew> {
    let WhatsNew { version, sections } = notes;
    let sections: Vec<_> = sections
        .into_iter()
        .filter(|section| USER_FACING.contains(&section.heading.as_str()))
        .collect();
    if sections.is_empty() {
        None
    } else {
        Some(WhatsNew { version, sections })
    }
}

/// [`parse`] over the embedded changelog, with only the sections the user
/// faces — the popup's only source.
pub fn for_version(version: &str) -> Option<WhatsNew> {
    parse(CHANGELOG, version).and_then(user_facing)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shape the release workflow writes: preamble, `- - -` separators, a
    /// `## vX - date` heading, `####` groups and `- (scope) text - (hash) - author`.
    const SAMPLE: &str = "\
# Changelog
All notable changes to this project will be documented in this file.

- - -
## v9.9.9 - 2026-12-03
#### Features
- (**ui**) show what changed - (abc1234) - White Knight
- (**player**) play the new format - (def5678) - White Knight
#### Bug Fixes
- (**ui**) stop repainting twice - (0a0b0c1) - White Knight

- - -

## v9.9.8 - 2026-12-01
#### Features
#### Bug Fixes
- (**ui**) older fix - (1111111) - White Knight

- - -

## Unreleased
- (**odd**) not a version - (2222222) - White Knight
";

    #[test]
    fn parses_the_section_of_one_version() {
        let notes = parse(SAMPLE, "9.9.9").expect("v9.9.9 has a section");
        assert_eq!(notes.version, "9.9.9");
        assert_eq!(notes.sections.len(), 2);
        assert_eq!(notes.sections[0].heading, "Features");
        // The commit hash and the author are metadata, not the sentence: the
        // popup shows `(ui) show what changed`, not the cog suffix.
        assert_eq!(
            notes.sections[0].items,
            vec!["(ui) show what changed", "(player) play the new format"]
        );
        assert_eq!(notes.sections[1].heading, "Bug Fixes");
        assert_eq!(notes.sections[1].items, vec!["(ui) stop repainting twice"]);
    }

    #[test]
    fn only_the_requested_version_is_parsed() {
        // The older release is right there, and none of it leaks into 9.9.9.
        let notes = parse(SAMPLE, "9.9.9").expect("v9.9.9 has a section");
        let everything = notes
            .sections
            .iter()
            .flat_map(|section| section.items.iter())
            .cloned()
            .collect::<Vec<_>>();
        assert!(!everything.iter().any(|item| item.contains("older fix")));
    }

    #[test]
    fn the_version_may_carry_the_markdown_v() {
        assert!(parse(SAMPLE, "v9.9.9").is_some());
    }

    #[test]
    fn a_version_without_a_section_is_silent() {
        assert_eq!(parse(SAMPLE, "9.9.7"), None);
        assert_eq!(parse("# Changelog\n", "9.9.7"), None);
        assert_eq!(parse("", "9.9.7"), None);
    }

    #[test]
    fn a_group_with_no_items_is_dropped() {
        // 9.9.8 has an empty `#### Features` above its one Bug Fixes item.
        let notes = parse(SAMPLE, "9.9.8").expect("v9.9.8 has a section");
        assert_eq!(notes.sections.len(), 1);
        assert_eq!(notes.sections[0].heading, "Bug Fixes");
        assert_eq!(notes.sections[0].items, vec!["(ui) older fix"]);
    }

    #[test]
    fn a_release_with_nothing_to_show_is_silent() {
        let empty = "## v1.0.0 - 2020-01-01\n#### Features\n#### Bug Fixes\n\n- - -\n";
        assert_eq!(parse(empty, "1.0.0"), None);
    }

    #[test]
    fn the_separators_are_not_items() {
        let notes = parse(SAMPLE, "9.9.8").expect("v9.9.8 has a section");
        let items = notes
            .sections
            .iter()
            .flat_map(|section| section.items.iter())
            .collect::<Vec<_>>();
        assert_eq!(items.len(), 1);
        assert!(!items[0].contains("- - -"));
    }

    #[test]
    fn the_embedded_changelog_has_the_running_version() {
        // The release workflow writes the section and the version bump in the
        // same commit, so the build always ships notes for its own version.
        let version = env!("CARGO_PKG_VERSION");
        let notes = parse(CHANGELOG, version).unwrap_or_else(|| {
            panic!("CHANGELOG.md has no section for the running version {version}")
        });
        assert_eq!(notes.version, version);
        assert!(!notes.sections.is_empty());
        for section in &notes.sections {
            assert!(!section.heading.is_empty());
            assert!(!section.items.is_empty());
            for item in &section.items {
                assert!(!item.trim().is_empty());
                // The cog suffix never reaches the dialog.
                assert!(!item.contains(") - "), "metadata left in {item:?}");
                assert!(!item.contains('*'), "markdown left in {item:?}");
            }
        }
    }

    /// The release workflow files internal work under its own headings; the
    /// dialog must never show it.
    #[test]
    fn internal_sections_never_reach_the_dialog() {
        let sample = "\
## v1.2.3 - 2026-12-10
#### Features
- (**theme**) new palette - (aaaaaaa) - White Knight
#### Documentation
- (**odd**) park the measurement list - (bbbbbbb) - White Knight
#### Tests
- (**e2e**) reads wait for the repaint - (ccccccc) - White Knight
#### Continuous Integration
- cache cargo - (ddddddd) - White Knight
#### Refactoring
- (**player**) split the sink setup - (eeeeeee) - White Knight
";
        let notes = parse(sample, "1.2.3").expect("the section is there");
        let shown = user_facing(notes).expect("one user-facing group remains");
        assert_eq!(
            shown
                .sections
                .iter()
                .map(|section| section.heading.as_str())
                .collect::<Vec<_>>(),
            vec!["Features"]
        );
        assert_eq!(shown.sections[0].items, vec!["(theme) new palette"]);
    }

    /// A release whose every commit is internal is not news: silence, not an
    /// empty dialog.
    #[test]
    fn a_release_of_only_internal_work_is_silent() {
        let sample = "\
## v1.2.4 - 2026-12-11
#### Documentation
- (**agents**) a note for us - (abcdef1) - White Knight
";
        let notes = parse(sample, "1.2.4").expect("the parser keeps it");
        assert_eq!(user_facing(notes), None);
    }

    /// `for_version` is what the dialog reads: whatever it returns is
    /// user-facing, never the project's internal bookkeeping.
    #[test]
    fn for_version_only_returns_user_facing_sections() {
        let version = env!("CARGO_PKG_VERSION");
        if let Some(shown) = for_version(version) {
            for section in &shown.sections {
                assert!(
                    USER_FACING.contains(&section.heading.as_str()),
                    "internal section {:?} reached the dialog",
                    section.heading
                );
            }
        }
    }
}
