//! What a text is asked: parts of it, by their places or by what is between them, another in place of one, and what a
//! pattern finds in it (docs/reference.md, "Texts"). A place is counted in characters, and what is outside a text is not
//! there. Each takes the steps of what it reads and makes before it does so.

use super::Stop;
use super::data::Ask;
use super::library::{held_bytes, step, steps_of, unknown, written};
use crate::bounds::TEXT_BYTES_MOST;
use crate::pattern::{Found, Pattern, Spent};
use crate::value::Value;
use crate::value::order::text_key;
use std::sync::Arc;

/// What a pattern is asked of a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Matching {
    /// Whether it is somewhere in it.
    Contains,
    /// Whether it is all of it.
    Matches,
    /// The first match.
    Find,
    /// Every match.
    FindAll,
    /// The place of the first match.
    IndexOf,
    /// What is between the matches.
    Split,
    /// What is before the first match, and after it.
    SplitOnce,
    /// The text with another in place of each match.
    Replace,
    /// What is between the matches, and the matches, for a function to say what goes in place of each.
    Apart,
}

impl Matching {
    /// The method of a text of this name.
    pub(crate) fn of(name: &str) -> Option<Matching> {
        Some(match name {
            "contains" => Matching::Contains,
            "matches" => Matching::Matches,
            "find" => Matching::Find,
            "find_all" => Matching::FindAll,
            "index_of" => Matching::IndexOf,
            "split" => Matching::Split,
            "split_once" => Matching::SplitOnce,
            "replace" => Matching::Replace,
            "replace_by" => Matching::Apart,
            _ => return None,
        })
    }
}

impl From<Spent> for Stop {
    fn from(_: Spent) -> Stop {
        Stop::Spent
    }
}

fn some(value: Value) -> Value {
    Value::Some(Arc::new(value))
}

fn number(n: usize) -> Value {
    Value::Int(i64::try_from(n).unwrap_or(i64::MAX))
}

// So many characters, none for a number below zero.
fn many(n: i64) -> usize {
    usize::try_from(n.max(0)).unwrap_or(usize::MAX)
}

fn pair(a: &str, b: &str) -> Value {
    Value::Tuple([Value::text(a), Value::text(b)].into())
}

fn list(parts: Vec<Value>) -> Value {
    Value::List(parts.into())
}

// Where the character at a place starts, or the end of a text that has fewer.
fn byte_of(text: &str, place: usize, left: &mut u64) -> Result<usize, Stop> {
    if place == 0 {
        return Ok(0);
    }
    let read = text.len().min(place.saturating_mul(4));
    step(left, steps_of(read))?;
    if text.as_bytes()[..read].is_ascii() {
        return Ok(place.min(text.len()));
    }
    step(left, written(read))?;
    Ok(text.char_indices().nth(place).map_or(text.len(), |(byte, _)| byte))
}

fn part(text: &str, from: usize, to: usize, left: &mut u64) -> Result<Value, Stop> {
    let start = byte_of(text, from, left)?;
    let end = start + byte_of(&text[start..], to.saturating_sub(from), left)?;
    step(left, steps_of(end - start))?;
    Ok(Value::text(&text[start..end]))
}

fn chars(text: &str, left: &mut u64) -> Result<Value, Stop> {
    step(left, text.len() as u64)?;
    let mut held = [0; 4];
    Ok(list(text.chars().map(|c| Value::text(&*c.encode_utf8(&mut held))).collect()))
}

// The parts of a text between others, one of which may be empty.
fn split(text: &str, by: &str, left: &mut u64) -> Result<Value, Stop> {
    if by.is_empty() {
        return chars(text, left);
    }
    step(left, steps_of(text.len()))?;
    let parts: Vec<Value> = text.split(by).map(Value::text).collect();
    step(left, parts.len() as u64)?;
    Ok(list(parts))
}

fn replaced(text: &str, part: &str, with: &str, left: &mut u64) -> Result<Value, Stop> {
    step(left, steps_of(text.len()))?;
    let n = text.matches(part).count();
    let bytes = (text.len() - n * part.len()).saturating_add(n.saturating_mul(with.len()));
    held_bytes(bytes)?;
    step(left, n as u64 / 4 + steps_of(bytes))?;
    Ok(Value::text(text.replace(part, with)))
}

// What is missing of a text for it to be of so many characters, of another repeated.
fn padding(text: &str, to: i64, with: &str, left: &mut u64) -> Result<String, Stop> {
    step(left, steps_of(text.len() + with.len()))?;
    let missing = many(to).saturating_sub(text.chars().count());
    let size = with.chars().count();
    if missing == 0 || size == 0 {
        return Ok(String::new());
    }
    let whole = missing / size;
    let rest = byte_of(with, missing % size, left)?;
    let bytes = with.len().saturating_mul(whole).saturating_add(rest);
    held_bytes(bytes.saturating_add(text.len()))?;
    step(left, steps_of(2 * bytes + text.len()))?;
    let mut made = with.repeat(whole);
    made.push_str(&with[..rest]);
    Ok(made)
}

/// A method asked of a text with these arguments, each revealed; none when a text has no such method.
pub(crate) fn ask(text: &str, what: Ask, args: &[Value], left: &mut u64) -> Result<Option<Value>, Stop> {
    Ok(Some(match (what, args) {
        (Ask::Take, [Value::Int(n)]) => part(text, 0, many(*n), left)?,
        (Ask::Skip, [Value::Int(n)]) => part(text, many(*n), usize::MAX, left)?,
        (Ask::Slice, [Value::Int(from), Value::Int(to)]) => part(text, many(*from), many(*to), left)?,
        (Ask::Chars, []) => chars(text, left)?,
        (Ask::Lines, []) => {
            step(left, steps_of(text.len()))?;
            let lines: Vec<Value> = text.lines().map(Value::text).collect();
            step(left, lines.len() as u64)?;
            list(lines)
        }
        (Ask::Codes, []) => {
            step(left, 1 + text.len() as u64 / 4)?;
            list(text.chars().map(|c| Value::Int(u32::from(c).into())).collect())
        }
        (Ask::Bytes, []) => {
            step(left, steps_of(text.len()))?;
            Value::Bytes(text.as_bytes().into())
        }
        (Ask::Plain, []) => {
            step(left, text.len() as u64 / 4)?;
            Value::text(text_key(text))
        }
        (Ask::Split, [Value::Text(by)]) => split(text, by, left)?,
        (Ask::SplitOnce, [Value::Text(by)]) => {
            step(left, 2 * steps_of(text.len()))?;
            text.split_once(&**by).map_or(Value::None, |(before, after)| some(pair(before, after)))
        }
        (Ask::IndexOf, [Value::Text(part)]) => {
            step(left, steps_of(text.len()))?;
            text.find(&**part).map_or(Value::None, |at| some(number(text[..at].chars().count())))
        }
        (Ask::Replace, [Value::Text(part), Value::Text(with)]) => replaced(text, part, with, left)?,
        (Ask::Repeat, [Value::Int(n)]) => {
            let bytes = text.len().saturating_mul(many(*n));
            held_bytes(bytes)?;
            step(left, steps_of(bytes))?;
            Value::text(if bytes == 0 { String::new() } else { text.repeat(many(*n)) })
        }
        (Ask::PadStart, [Value::Int(to)]) => Value::text(padding(text, *to, " ", left)? + text),
        (Ask::PadStart, [Value::Int(to), Value::Text(with)]) => Value::text(padding(text, *to, with, left)? + text),
        (Ask::PadEnd, [Value::Int(to)]) => Value::text([text, &padding(text, *to, " ", left)?].concat()),
        (Ask::PadEnd, [Value::Int(to), Value::Text(with)]) => {
            Value::text([text, &padding(text, *to, with, left)?].concat())
        }
        (_, args) if args.iter().any(|arg| unknown(&[arg])) => Value::Forgotten,
        _ => return Ok(None),
    }))
}

// What a match is to the program: its text, or what its groups take, one by itself and more as a tuple.
fn found(pattern: &Pattern, found: &Found) -> Value {
    let mut groups = found.groups().zip(&pattern.groups).map(|(taken, may_take_nothing)| match taken {
        Some(taken) if *may_take_nothing => some(Value::text(taken)),
        Some(taken) => Value::text(taken),
        None => Value::None,
    });
    match (pattern.groups.len(), groups.next()) {
        (0, _) | (_, None) => Value::text(found.text()),
        (1, Some(one)) => one,
        (_, Some(one)) => Value::Tuple(std::iter::once(one).chain(groups).collect()),
    }
}

/// What a pattern is asked of a text, revealed, with what goes in place of each match for a `Replace`.
pub(crate) fn matched(
    text: &Value,
    pattern: &Pattern,
    asks: Matching,
    with: Option<&Value>,
    left: &mut u64,
) -> Result<Value, Stop> {
    let text = match text {
        Value::Text(text) => &**text,
        Value::Forgotten if matches!(asks, Matching::Contains | Matching::Matches) => return Ok(Value::Bool(false)),
        Value::Forgotten => return Ok(Value::Forgotten),
        other => return Err(Stop::said(format!("a pattern is asked of a Text, and not of {}", other.kind_name()))),
    };
    let with = match (asks, with) {
        (Matching::Replace, Some(Value::Text(with))) => &**with,
        (Matching::Replace, Some(Value::Forgotten)) => return Ok(Value::Forgotten),
        (Matching::Replace, _) => return Err(Stop::said("replace puts a Text in place of what a pattern finds")),
        _ => "",
    };
    let (mut end, mut one, mut between, mut all) = (0, None, Vec::new(), Vec::new());
    let (mut made, mut no_parts) = (String::new(), false);
    match asks {
        Matching::Contains | Matching::Matches => return Ok(Value::Bool(pattern.is_in(text, left)?)),
        Matching::Find | Matching::IndexOf | Matching::SplitOnce => pattern.each(text, left, |it| {
            one = Some(match asks {
                Matching::Find => found(pattern, it),
                Matching::IndexOf => number(text[..it.start].chars().count()),
                _ => pair(&text[..it.start], &text[it.end..]),
            });
            false
        })?,
        Matching::FindAll => pattern.each(text, left, |it| {
            all.push(found(pattern, it));
            true
        })?,
        // Where nothing is found at an end of the text, nothing is parted from the rest.
        Matching::Split => pattern.each(text, left, |it| {
            if it.start < it.end || (it.start > 0 && it.end < text.len()) {
                between.push(Value::text(&text[end..it.start]));
                end = it.end;
            } else if text.is_empty() {
                no_parts = true;
            }
            true
        })?,
        Matching::Apart => pattern.each(text, left, |it| {
            between.push(Value::text(&text[end..it.start]));
            all.push(found(pattern, it));
            end = it.end;
            true
        })?,
        Matching::Replace => pattern.each(text, left, |it| {
            made.push_str(&text[end..it.start]);
            made.push_str(with);
            end = it.end;
            made.len() <= TEXT_BYTES_MOST
        })?,
    }
    step(left, (between.len() + all.len() * (1 + pattern.groups.len())) as u64 + steps_of(text.len() + made.len()))?;
    Ok(match asks {
        Matching::FindAll => list(all),
        Matching::Split if no_parts => list(between),
        Matching::Split => {
            between.push(Value::text(&text[end..]));
            list(between)
        }
        Matching::Apart => {
            between.push(Value::text(&text[end..]));
            Value::Tuple([list(between), list(all)].into())
        }
        Matching::Replace => {
            held_bytes(made.len() + text.len() - end)?;
            made.push_str(&text[end..]);
            Value::text(made)
        }
        _ => one.map_or(Value::None, some),
    })
}

/// A text of what was between the matches of a pattern (`Matching::Apart`), and between each two of them a text that was
/// made of the match there.
pub(crate) fn woven(apart: &Value, made: &[Value], left: &mut u64) -> Result<Value, Stop> {
    let Value::Tuple(parts) = apart else { return Ok(Value::Forgotten) };
    let [Value::List(between), ..] = &**parts else { return Ok(Value::Forgotten) };
    let mut out = String::new();
    for (at, before) in between.iter().enumerate() {
        for part in std::iter::once(before).chain(made.get(at)) {
            match part.reveal() {
                Value::Text(part) => {
                    held_bytes(out.len() + part.len())?;
                    step(left, 1 + steps_of(part.len()))?;
                    out.push_str(part);
                }
                Value::Forgotten => return Ok(Value::Forgotten),
                other => {
                    let kind = other.kind_name();
                    return Err(Stop::said(format!(
                        "replace puts a Text in place of what a pattern finds, and not {kind}"
                    )));
                }
            }
        }
    }
    Ok(Value::text(out))
}
