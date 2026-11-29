//! Light highlighting for the project notes (SPEC.md 3, Notes): headings,
//! list markers and checkboxes. The notes stay plain text; this only picks
//! fonts and colors for parts of it.

use std::ops::Range;

use eframe::egui::{
    Color32, FontFamily, FontId, Stroke,
    text::{LayoutJob, TextFormat},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Plain,
    /// A `#` to `######` heading: the whole line, the `#`s included.
    Heading(u8),
    /// `-`, `*`, `+`, `1.` or `1)` starting a list item.
    Bullet,
    /// `[ ]`, or `[x]` when `done`.
    Checkbox {
        done: bool,
    },
    /// The text after a ticked checkbox.
    Done,
}

/// Splits `text` into marked byte ranges that cover all of it, in order.
pub fn spans(text: &str) -> Vec<(Range<usize>, Mark)> {
    let mut out = Vec::new();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        mark_line(body, offset, &mut out);
        if body.len() < line.len() {
            out.push((offset + body.len()..offset + line.len(), Mark::Plain));
        }
        offset += line.len();
    }
    out
}

fn mark_line(line: &str, at: usize, out: &mut Vec<(Range<usize>, Mark)>) {
    if line.is_empty() {
        return;
    }
    let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
    let rest = &line[indent..];
    let hashes = rest.bytes().take_while(|&b| b == b'#').count();
    if indent < 4
        && (1..=6).contains(&hashes)
        && (rest.len() == hashes || rest[hashes..].starts_with(' '))
    {
        out.push((at..at + line.len(), Mark::Heading(hashes as u8)));
        return;
    }
    let mut pos = indent;
    if pos > 0 {
        out.push((at..at + pos, Mark::Plain));
    }
    if let Some(len) = bullet_len(rest) {
        out.push((at + pos..at + pos + len, Mark::Bullet));
        pos += len;
    }
    let after = &line[pos..];
    let spaces = after.len() - after.trim_start_matches(' ').len();
    let boxed = &after[spaces..];
    let done = match boxed.get(..3) {
        Some("[ ]") => Some(false),
        Some("[x]" | "[X]") => Some(true),
        _ => None,
    };
    if let Some(done) = done.filter(|_| boxed.len() == 3 || boxed[3..].starts_with(' ')) {
        if spaces > 0 {
            out.push((at + pos..at + pos + spaces, Mark::Plain));
        }
        pos += spaces;
        out.push((at + pos..at + pos + 3, Mark::Checkbox { done }));
        pos += 3;
        // The gap before the item's text isn't struck through.
        let gap = line[pos..].len() - line[pos..].trim_start_matches(' ').len();
        if gap > 0 {
            out.push((at + pos..at + pos + gap, Mark::Plain));
            pos += gap;
        }
        if pos < line.len() {
            let mark = if done { Mark::Done } else { Mark::Plain };
            out.push((at + pos..at + line.len(), mark));
        }
    } else if pos < line.len() {
        out.push((at + pos..at + line.len(), Mark::Plain));
    }
}

/// The length of a list marker at the start of `s`, without the space after it.
fn bullet_len(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let followed_by_space = |n: usize| b.len() == n || b[n] == b' ';
    match b.first()? {
        b'-' | b'*' | b'+' if followed_by_space(1) => Some(1),
        b'0'..=b'9' => {
            let digits = b.iter().take_while(|c| c.is_ascii_digit()).count();
            (digits <= 9
                && matches!(b.get(digits), Some(b'.' | b')'))
                && followed_by_space(digits + 1))
            .then_some(digits + 1)
        }
        _ => None,
    }
}

/// Fonts and colors for [`layout_job`].
pub struct Look {
    pub size: f32,
    pub text: Color32,
    pub weak: Color32,
    pub accent: Color32,
    pub strong_family: FontFamily,
}

/// The notes as an egui layout job, wrapped at `wrap_width`.
pub fn layout_job(text: &str, look: &Look, wrap_width: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap_width;
    let body = FontId::new(look.size, FontFamily::Proportional);
    for (range, mark) in spans(text) {
        let format = match mark {
            Mark::Plain => TextFormat::simple(body.clone(), look.text),
            Mark::Heading(level) => {
                let scale = match level {
                    1 => 1.45,
                    2 => 1.25,
                    _ => 1.1,
                };
                TextFormat::simple(
                    FontId::new(look.size * scale, look.strong_family.clone()),
                    look.text,
                )
            }
            Mark::Bullet => TextFormat::simple(body.clone(), look.accent),
            Mark::Checkbox { done: false } => TextFormat::simple(body.clone(), look.accent),
            Mark::Checkbox { done: true } => TextFormat::simple(body.clone(), look.weak),
            Mark::Done => TextFormat {
                strikethrough: Stroke::new(1.0, look.weak),
                ..TextFormat::simple(body.clone(), look.weak)
            },
        };
        job.append(&text[range], 0.0, format);
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marks(text: &str) -> Vec<(&str, Mark)> {
        let spans = spans(text);
        // The spans cover the text exactly, in order.
        let mut next = 0;
        for (r, _) in &spans {
            assert_eq!(r.start, next, "{text:?}");
            next = r.end;
        }
        assert_eq!(next, text.len(), "{text:?}");
        spans
            .into_iter()
            .map(|(r, m)| (&text[r], m))
            .filter(|(s, _)| !s.trim().is_empty())
            .collect()
    }

    #[test]
    fn headings_lists_and_checkboxes() {
        use Mark::*;
        assert_eq!(marks("# Plan\n"), vec![("# Plan", Heading(1))]);
        assert_eq!(marks("### Later"), vec![("### Later", Heading(3))]);
        assert_eq!(marks("#hashtag"), vec![("#hashtag", Plain)]);
        assert_eq!(marks("####### seven"), vec![("####### seven", Plain)]);
        assert_eq!(marks("- milk"), vec![("-", Bullet), (" milk", Plain)]);
        assert_eq!(marks("  12. step"), vec![("12.", Bullet), (" step", Plain)]);
        assert_eq!(marks("3) step"), vec![("3)", Bullet), (" step", Plain)]);
        assert_eq!(
            marks("- [ ] write tests"),
            vec![
                ("-", Bullet),
                ("[ ]", Checkbox { done: false }),
                ("write tests", Plain)
            ]
        );
        assert_eq!(
            marks("* [x] ship it\r\nnext"),
            vec![
                ("*", Bullet),
                ("[x]", Checkbox { done: true }),
                ("ship it", Done),
                ("next", Plain)
            ]
        );
        assert_eq!(
            marks("[X] bare"),
            vec![("[X]", Checkbox { done: true }), ("bare", Done)]
        );
        assert_eq!(marks("-not a list"), vec![("-not a list", Plain)]);
        assert_eq!(marks("1.5h estimate"), vec![("1.5h estimate", Plain)]);
        assert_eq!(
            marks("- [link](x)"),
            vec![("-", Bullet), (" [link](x)", Plain)]
        );
        assert_eq!(
            marks("ü # not a heading"),
            vec![("ü # not a heading", Plain)]
        );
        assert!(marks("").is_empty());
        assert!(marks("\n\n").is_empty());
    }
}
