//! The documentation that ships with this version of skelpy, in sections an agent reads one at a time: how to write
//! Skelpy, the reference and the guide, cut at their headings, and the pages of the mistakes.

use crate::agents::skill_text;
use crate::explain::error_pages;

const REFERENCE: &str = include_str!("../../../docs/reference.md");
const GUIDE: &str = include_str!("../../../docs/guide.md");

/// A section of the documentation.
pub struct Section {
    /// What it is asked for by: `reference/types/match`.
    pub id: String,
    /// Its title.
    pub title: String,
    /// Its text; of one with parts, what comes before them and the id of each.
    pub text: String,
}

impl Section {
    /// Its line in the list of the sections: the first of its body that says something, neither code nor a table, cut at
    /// 160 characters.
    pub fn first_line(&self) -> String {
        let mut code = false;
        let is_said = |line: &&str| {
            let fence = line.starts_with("```");
            code ^= fence;
            !fence && !code && !line.trim().is_empty() && !line.starts_with(['#', '|'])
        };
        let body = self.text.lines().skip(1).find(is_said).unwrap_or_default();
        if body.chars().count() <= 160 {
            return body.to_string();
        }
        format!("{}...", body.chars().take(157).collect::<String>())
    }
}

// A text cut before each line that starts with a mark, which code between fences does not: what comes before the first,
// and each part.
fn cut<'a>(doc: &'a str, mark: &str) -> (&'a str, Vec<&'a str>) {
    let mut starts = Vec::new();
    let (mut at, mut code) = (0, false);
    for line in doc.split_inclusive('\n') {
        if line.starts_with("```") {
            code = !code;
        } else if !code && line.starts_with(mark) {
            starts.push(at);
        }
        at += line.len();
    }
    let ends = starts.iter().skip(1).copied().chain([doc.len()]);
    let parts = starts.iter().zip(ends).map(|(from, to)| &doc[*from..to]).collect();
    (&doc[..starts.first().copied().unwrap_or(doc.len())], parts)
}

// A heading as an id says it: `What may be missing, and what may fail` is `what-may-be-missing-and-what-may-fail`.
fn id_of(title: &str) -> String {
    let words = title.split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !word.is_empty());
    words.collect::<Vec<_>>().join("-").to_lowercase()
}

/// The documentation: how to write Skelpy, each section of the reference with its parts after it, then the guide's, and
/// the pages of the kinds of mistakes after them.
#[must_use]
pub fn sections() -> Vec<Section> {
    let heading = |part: &str, mark: &str| part.lines().next().unwrap_or_default()[mark.len()..].trim().to_string();
    let mut out = vec![Section { id: "skill".into(), title: "Writing Skelpy".into(), text: skill_text() }];
    for (doc, prefix, named) in [(REFERENCE, "reference", "Reference"), (GUIDE, "guide", "Guide")] {
        for section in cut(doc, "## ").1 {
            let title = heading(section, "## ");
            let id = format!("{prefix}/{}", id_of(&title));
            let (own, parts) = cut(section, "### ");
            let parts: Vec<Section> = parts
                .into_iter()
                .map(|part| {
                    let inner = heading(part, "### ");
                    Section {
                        id: format!("{id}/{}", id_of(&inner)),
                        title: format!("{named}: {title}: {inner}"),
                        text: part.trim().to_string(),
                    }
                })
                .collect();
            let mut text = own.trim().to_string();
            if !parts.is_empty() {
                let ids: Vec<String> = parts.iter().map(|part| format!("- `{}`", part.id)).collect();
                text += "\n\nThe sections that go on from here:\n\n";
                text += &ids.join("\n");
            }
            out.push(Section { id, title: format!("{named}: {title}"), text });
            out.extend(parts);
        }
    }
    for page in error_pages() {
        out.push(Section {
            id: format!("errors/{}", page.code),
            title: format!("Mistake: {}", page.code),
            text: page.text,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::sections;

    #[test]
    fn a_section_is_short_enough_to_be_read_for_one_thing() {
        let long: Vec<String> = sections()
            .iter()
            .filter(|section| section.text.len() > 12_000)
            .map(|section| format!("{}: {} bytes", section.id, section.text.len()))
            .collect();
        assert_eq!(long, Vec::<String>::new());
    }

    // What the skill sends an agent to read is there, by the id it is asked for by.
    #[test]
    fn each_section_that_the_skill_names_is_there() {
        let all = sections();
        let named: Vec<&str> = all[0].text.split('`').filter(|part| part.starts_with("reference/")).collect();
        assert!(named.len() > 5, "{named:?}");
        for id in named {
            assert!(all.iter().any(|section| section.id == id), "{id}");
        }
    }

    #[test]
    fn each_section_has_an_id_of_its_own_and_a_line_that_says_it() {
        let all = sections();
        for section in &all {
            assert_eq!(all.iter().filter(|other| other.id == section.id).count(), 1, "{}", section.id);
            assert!(!section.first_line().is_empty(), "{}", section.id);
        }
    }

    #[test]
    fn a_section_with_parts_says_them() {
        let types = sections().into_iter().find(|section| section.id == "reference/types").expect("the types");
        assert!(types.text.contains("- `reference/types/match`"), "{}", types.text);
    }
}
