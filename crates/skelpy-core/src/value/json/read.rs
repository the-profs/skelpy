//! A text of JSON read as a kind: the value is made as the text is gone through, with no tree of JSON between them, and a
//! mistake says where it is, `total of item 3 of the JSON is "x", where Int is asked for`. What each kind is read from is
//! what `write` writes of it, and what any service may write of it too: a number of any form its kind holds, an `Id` as a
//! uuid, a field that is missing or null for an `Option`.

use super::kinds::{Kind, Named, Parts, Reads};
use super::scan::Scan;
use super::{JSON, NotJson, quote};
use crate::syntax::show::show_many;
use crate::text::own_name;
use crate::value::codec::{VALUE_DEPTH, too_deep};
use crate::value::key::{Key, map_of, set_of};
use crate::value::number::{Number, written_out};
use crate::value::{Currency, Held, Rec, Shape, Value, unbase64};
use std::borrow::Cow;
use std::sync::{Arc, LazyLock};

/// What is done of a field of an object that the record it is read as does not have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extra {
    /// It is passed by, since a service adds fields to what it answers and says so to no one.
    Passed,
    /// It is a mistake, as in what a person writes.
    Refused,
}

/// How a text is read as a kind.
#[derive(Clone, Copy)]
pub struct How<'r> {
    /// What a mistake calls the text, `the JSON`, `the answer of rates`.
    pub at: &'r str,
    /// What is done of a field that a record does not have.
    pub extra: Extra,
    /// Whether a mistake shows what the text says there, `"x"`, or only what it is, `a text`: what a service answers may
    /// be a person's, and a mistake of it goes to the server's log.
    pub shows: bool,
    /// The version of a record of the program, by its name.
    pub version: &'r dyn Fn(&str) -> i64,
}

impl Reads {
    /// The value a text of JSON says, of the kind.
    ///
    /// # Errors
    ///
    /// Where the text stops being JSON, or what in it is of another kind, said with where it is.
    pub fn read(&self, text: &str, how: How) -> Result<Value, String> {
        // How many places a mistake says where it is by, those next to it, when it is nested deeper.
        const PLACES: usize = 8;
        let forms = vec![Form::default(); self.named.len()];
        let mut reader = Reader { named: &self.named, how, scan: Scan::new(text), forms, held: Vec::new() };
        let read = reader.value(&self.kind, VALUE_DEPTH);
        // What is wrong of a text that is not JSON is said first: a mistake of a kind may be of what broke it.
        let wrong = match read {
            Ok(value) if reader.scan.next().is_none() => return Ok(value),
            Ok(_) | Err(Miss::NotJson) => Wrong::default(),
            Err(Miss::Wrong(wrong)) => *wrong,
        };
        if let Err(not) = Scan::new(text).whole(Scan::skip) {
            return Err(not_json(how.at, not));
        }
        let mut within = wrong.within.iter().take(PLACES).fold(String::new(), |all, place| all + place + " of ");
        if wrong.within.len() > PLACES {
            within.push_str("… of ");
        }
        Err(format!("{within}{} {}", how.at, wrong.said))
    }
}

/// What a mistake says of a text that is not JSON.
#[must_use]
pub fn not_json(at: &str, not: NotJson) -> String {
    format!("{at} is {not}")
}

/// What a mistake says of a tag that is given without the values it holds, by how many they are.
#[must_use]
pub fn form_of(tag: &str, holds: usize) -> String {
    let places = vec!["..."; holds].join(", ");
    let held = if holds == 1 { places } else { format!("[{places}]") };
    format!("holds {}, and is written {{\"{}\": {held}}}", show_many(holds), own_name(tag))
}

// Why no value was read.
enum Miss {
    // The text is not JSON; where is found by reading it again.
    NotJson,
    // It is JSON of another kind.
    Wrong(Box<Wrong>),
}

// What is wrong, and where: the innermost place first, `total`, `item 3`.
#[derive(Default)]
struct Wrong {
    within: Vec<String>,
    said: String,
}

type Read<T> = Result<T, Miss>;

fn wrong<T>(said: String) -> Read<T> {
    Err(Miss::Wrong(Box::new(Wrong { within: Vec::new(), said })))
}

// What the scanner reads, which is none where the text is not JSON.
fn json<T>(read: Option<T>) -> Read<T> {
    read.ok_or(Miss::NotJson)
}

// What is read at a place of what holds it.
fn within<T>(read: Read<T>, place: impl FnOnce() -> String) -> Read<T> {
    read.map_err(|miss| match miss {
        Miss::NotJson => Miss::NotJson,
        Miss::Wrong(mut wrong) => {
            wrong.within.push(place());
            Miss::Wrong(wrong)
        }
    })
}

impl How<'_> {
    // What the text says at a place as a mistake shows it, or else what it is.
    fn shown<'s>(self, said: impl Into<Cow<'s, str>>, is: &'s str) -> Cow<'s, str> {
        if self.shows { said.into() } else { is.into() }
    }

    fn quoted<'s>(self, text: &str, is: &'s str) -> Cow<'s, str> {
        if self.shows { quoted(text).into() } else { is.into() }
    }
}

// A text as a mistake shows it, cut where it is long.
fn quoted(text: &str) -> String {
    const MOST: usize = 60;
    let end = text.char_indices().nth(MOST).map(|(at, _)| at);
    let shown = end.map_or(Cow::Borrowed(text), |end| Cow::Owned(format!("{}…", &text[..end])));
    let mut out = String::new();
    quote(&shown, &mut out);
    out
}

// What the records of one kind share: their shape, once one is made, and the order the text last gave their fields in,
// where each is looked for first.
#[derive(Clone, Default)]
struct Form {
    shape: Option<Arc<Shape>>,
    order: Vec<usize>,
}

struct Reader<'t, 'r> {
    named: &'r [Named],
    how: How<'r>,
    scan: Scan<'t>,
    forms: Vec<Form>,
    // The fields read of the records that are not closed, each at its place in its record.
    held: Vec<Option<Value>>,
}

// The names of the tags of `Json`, each once for every value that is one.
static TAGS: LazyLock<[Arc<str>; 6]> =
    LazyLock::new(|| ["Null", "Bool", "Number", "Text", "List", "Object"].map(|tag| format!("{JSON}.{tag}").into()));

fn tagged(at: usize, held: Value) -> Value {
    Value::Held(Held::new(TAGS[at].clone(), std::iter::once(held)))
}

impl<'t, 'r> Reader<'t, 'r> {
    // What is wrong of a value that is not of the kind asked for, with how JSON writes one that has a form of its own.
    fn asked<T>(&self, is: impl std::fmt::Display, kind: &Kind) -> Read<T> {
        let form = match kind {
            Kind::Written(name) => Value::typed_form(name).map_or_else(String::new, |form| format!(", {form}")),
            Kind::Bytes => ", bytes in base64, AAEC".into(),
            Kind::Id => ", 32 hex digits".into(),
            Kind::Money(currency) => {
                format!(", {{\"amount\": \"{}\", \"currency\": \"{}\"}}", currency.write(1250), currency.as_str())
            }
            _ => String::new(),
        };
        wrong(format!("is {is}, where {} is asked for{form}", kind.shown(self.named)))
    }

    // The value that comes next, which nests at most so deep.
    fn value(&mut self, kind: &'r Kind, left: usize) -> Read<Value> {
        let Some(left) = left.checked_sub(1) else {
            return wrong(too_deep());
        };
        if let Kind::Option(of) = kind {
            let none = self.scan.next() == Some(b'n');
            return if none { json(self.scan.word("null")).map(|()| Value::None) } else { self.some(of, left) };
        }
        if *kind == Kind::Json {
            return self.any(left);
        }
        match json(self.scan.next())? {
            b'"' => {
                let text = json(self.scan.string())?;
                self.of_text(kind, &text)
            }
            b'-' | b'0'..=b'9' => {
                let digits = json(self.scan.number())?;
                self.of_number(kind, digits)
            }
            b'[' => self.list(kind, left),
            b'{' => self.object(kind, left),
            b't' | b'f' => {
                let truth = self.scan.word("true").is_some();
                if !truth {
                    json(self.scan.word("false"))?;
                }
                if *kind == Kind::Bool {
                    return Ok(Value::Bool(truth));
                }
                self.asked(self.how.shown(if truth { "true" } else { "false" }, "true or false"), kind)
            }
            _ => {
                json(self.scan.word("null"))?;
                self.asked("null", kind)
            }
        }
    }

    fn some(&mut self, of: &'r Kind, left: usize) -> Read<Value> {
        Ok(Value::Some(Arc::new(self.value(of, left)?)))
    }

    // A text as a kind that is written in one: itself, the digits of a number that a double holds only nearly, a tag that
    // holds nothing, and what a text writes of the others.
    fn of_text(&self, kind: &Kind, text: &str) -> Read<Value> {
        let read = match kind {
            Kind::Text => Some(Value::text(text)),
            Kind::Number(number) => match number.parse(text) {
                None if written_out(text).is_some() => {
                    let said = self.how.quoted(text, "a number");
                    return wrong(format!("is {said}, which {} does not hold", number.name()));
                }
                read => read,
            },
            Kind::Id => Value::id_of_hex(text).or_else(|| Value::id_of_uuid(text)),
            Kind::Written(name) => Value::typed(name, text),
            Kind::Bytes => unbase64(text).map(|bytes| Value::Bytes(bytes.into())),
            Kind::Named(at) if let Parts::Tags(tags) = &self.named[*at].of => {
                let Some((tag, holds)) = tags.iter().find(|(tag, _)| own_name(tag) == text) else {
                    let said = self.how.quoted(text, "a text");
                    return wrong(format!("is {said}, which is not a tag of {}", self.named[*at].shown));
                };
                if !holds.is_empty() {
                    return wrong(format!("is \"{text}\", which {}", form_of(tag, holds.len())));
                }
                Some(Value::Tag(tag.clone()))
            }
            _ => None,
        };
        read.map_or_else(|| self.asked(self.how.quoted(text, "a text"), kind), Ok)
    }

    fn of_number(&self, kind: &Kind, digits: &str) -> Read<Value> {
        let said = self.how.shown(digits, "a number");
        match kind {
            Kind::Number(number) => {
                let past = || wrong(format!("is {said}, which {} does not hold", number.name()));
                number.read(digits).map_or_else(past, Ok)
            }
            _ => self.asked(said, kind),
        }
    }

    // JSON of any form, as the enum of the language for it.
    fn any(&mut self, left: usize) -> Read<Value> {
        // A list and an object nest in their tag.
        let Some(inner) = left.checked_sub(1) else {
            return wrong(too_deep());
        };
        Ok(match json(self.scan.next())? {
            b'"' => tagged(3, Value::text(&*json(self.scan.string())?)),
            b'-' | b'0'..=b'9' => {
                let digits = json(self.scan.number())?;
                match Number::Decimal.read(digits) {
                    Some(n) => tagged(2, n),
                    None => {
                        return wrong(format!(
                            "is {}, which Decimal does not hold",
                            self.how.shown(digits, "a number")
                        ));
                    }
                }
            }
            b'[' => tagged(4, self.items(&Kind::Json, inner)?),
            b'{' => tagged(5, self.entries(&Kind::Text, &Kind::Json, inner)?),
            b't' => tagged(1, json(self.scan.word("true")).map(|()| Value::Bool(true))?),
            b'f' => tagged(1, json(self.scan.word("false")).map(|()| Value::Bool(false))?),
            _ => json(self.scan.word("null")).map(|()| Value::Tag(TAGS[0].clone()))?,
        })
    }

    // The items of a list, each of a kind, at the `[` it starts with.
    fn each(&mut self, kind: &'r Kind, left: usize) -> Read<Vec<Value>> {
        let mut items = Vec::new();
        self.scan.eat(b'[');
        let mut more = !self.scan.eat(b']');
        while more {
            items.push(within(self.value(kind, left), || format!("item {}", items.len() + 1))?);
            more = json(self.scan.more(b']'))?;
        }
        Ok(items)
    }

    fn items(&mut self, kind: &'r Kind, left: usize) -> Read<Value> {
        Ok(Value::List(self.each(kind, left)?.into()))
    }

    fn list(&mut self, kind: &'r Kind, left: usize) -> Read<Value> {
        match kind {
            Kind::List(of) => self.items(of, left),
            Kind::Set(of) => {
                let keys: Option<Vec<Key>> = self.each(of, left)?.into_iter().map(Key::of).collect();
                // The checker lets a set hold keys alone.
                keys.map_or_else(|| self.asked("a list of what is no key", kind), |keys| Ok(Value::Set(set_of(keys))))
            }
            Kind::Tuple(of) => match self.places(of, left, None)? {
                Ok(items) => Ok(Value::Tuple(items.into())),
                Err(many) => self.asked(format!("a list of {many}"), kind),
            },
            _ => self.asked("a list", kind),
        }
    }

    // The items of a list of as many as there are kinds, each of its own; how many there are when that is another number.
    // In a mistake, one of a tag is `item 2 of Rect`, and one of a tuple is by the name of its place, `1`.
    fn places(&mut self, kinds: &'r [Kind], left: usize, tag: Option<&str>) -> Read<Result<Vec<Value>, usize>> {
        let mut items = Vec::with_capacity(kinds.len());
        let mut many = 0;
        self.scan.eat(b'[');
        let mut more = !self.scan.eat(b']');
        while more {
            match kinds.get(many) {
                Some(kind) => items.push(within(self.value(kind, left), || match tag {
                    Some(tag) => format!("item {} of {tag}", many + 1),
                    None => many.to_string(),
                })?),
                None => json(self.scan.skip())?,
            }
            many += 1;
            more = json(self.scan.more(b']'))?;
        }
        Ok(if many == kinds.len() { Ok(items) } else { Err(many) })
    }

    fn object(&mut self, kind: &'r Kind, left: usize) -> Read<Value> {
        match kind {
            Kind::Map(of) => self.entries(&of[0], &of[1], left),
            Kind::Named(at) => match &self.named[*at].of {
                Parts::Fields(fields) => self.record(*at, fields, left),
                Parts::Tags(tags) => self.tag(kind, tags, left),
            },
            Kind::Money(currency) => self.money(*currency, kind),
            Kind::Result(of) => self.result(kind, of, left),
            _ => self.asked("an object", kind),
        }
    }

    fn entries(&mut self, key: &'r Kind, of: &'r Kind, left: usize) -> Read<Value> {
        let mut entries = Vec::new();
        self.scan.eat(b'{');
        let mut more = !self.scan.eat(b'}');
        while more {
            let name = json(self.scan.name())?;
            let read = self.key(key, &name, left)?;
            let how = self.how;
            entries.push((read, within(self.value(of, left), || how.quoted(&name, "a value").into_owned())?));
            more = json(self.scan.more(b'}'))?;
        }
        Ok(Value::Map(map_of(entries)))
    }

    // The key of a map that a name writes: what a text writes of its kind, and else the JSON of it, `["a",1]`.
    fn key(&self, kind: &'r Kind, name: &str, left: usize) -> Read<Key> {
        let held = matches!(kind, Kind::Bool | Kind::Money(_) | Kind::Tuple(_));
        let read = if held || (matches!(kind, Kind::Named(_)) && name.starts_with('{')) {
            let (named, how, forms) = (self.named, self.how, self.forms.clone());
            let mut reader = Reader { named, how, scan: Scan::new(name), forms, held: Vec::new() };
            reader.value(kind, left).ok().filter(|_| reader.scan.next().is_none())
        } else {
            self.of_text(kind, name).ok()
        };
        let no_key = || {
            let said = if self.how.shows { format!("the key {}", quoted(name)) } else { "a key".into() };
            format!("has {said}, where {} is asked for", kind.shown(self.named))
        };
        read.and_then(Key::of).map_or_else(|| wrong(no_key()), Ok)
    }

    fn record(&mut self, at: usize, fields: &'r [(Arc<str>, Kind)], left: usize) -> Read<Value> {
        let shown = &self.named[at].shown;
        let base = self.held.len();
        self.held.resize(base + fields.len(), None);
        let mut nth = 0;
        self.scan.eat(b'{');
        let mut more = !self.scan.eat(b'}');
        while more {
            let name = json(self.scan.name())?;
            if let Some(place) = self.forms[at].place(nth, fields, &name) {
                let (field, kind) = &fields[place];
                self.held[base + place] = Some(within(self.value(kind, left), || field.to_string())?);
                nth += 1;
            } else if self.how.extra == Extra::Refused {
                return wrong(format!("has {}, which is not a field of {shown}", quoted(&name)));
            } else {
                json(self.scan.skip())?;
            }
            more = json(self.scan.more(b'}'))?;
        }
        for (value, (field, kind)) in self.held[base..].iter_mut().zip(fields) {
            if value.is_none() {
                if !matches!(kind, Kind::Option(_)) {
                    return wrong(format!("has no {field}, which {shown} asks for"));
                }
                *value = Some(Value::None);
            }
        }
        let shape = self.forms[at].shape.get_or_insert_with(|| {
            let name = &self.named[at].name;
            let names: Vec<&Arc<str>> = fields.iter().map(|(field, _)| field).collect();
            Shape::of(&names, Some(&(name.clone(), (self.how.version)(name))))
        });
        Ok(Value::Rec(Rec::of(shape.clone(), self.held.drain(base..).map(Option::unwrap_or_default))))
    }

    // A tag that holds values, from an object of its name alone: with what it holds, `{"Circle": 2}`, or a list of them
    // when they are more, `{"Rect": [3, 4]}`.
    fn tag(&mut self, kind: &'r Kind, tags: &'r [(Arc<str>, Vec<Kind>)], left: usize) -> Read<Value> {
        let Some(name) = self.only_name()? else {
            return self.asked("an object of no name", kind);
        };
        let Some((tag, holds)) = tags.iter().find(|(tag, _)| own_name(tag) == name) else {
            let said = self.how.quoted(&name, "a name");
            return wrong(format!("has {said}, which is not a tag of {}", kind.shown(self.named)));
        };
        let held = match holds.as_slice() {
            [] => return wrong(format!("is {name} with a value, which holds none, and is written \"{name}\"")),
            [one] => Ok(vec![within(self.value(one, left), || name.to_string())?]),
            many if self.scan.next() == Some(b'[') => self.places(many, left, Some(&name))?,
            _ => Err(0),
        };
        let Ok(held) = held else {
            return wrong(format!("is {name}, which {}", form_of(tag, holds.len())));
        };
        self.closed(kind)?;
        Ok(Value::Held(Held::new(tag.clone(), held.into_iter())))
    }

    fn result(&mut self, kind: &'r Kind, of: &'r [Kind; 2], left: usize) -> Read<Value> {
        let name = self.only_name()?;
        let ok = match name.as_deref() {
            Some("ok") => true,
            Some("err") => false,
            _ => return self.asked("an object of neither ok nor err", kind),
        };
        let held = within(self.value(&of[usize::from(!ok)], left), || if ok { "ok".into() } else { "err".into() })?;
        self.closed(kind)?;
        Ok(if ok { Value::Ok(Arc::new(held)) } else { Value::Err(Arc::new(held)) })
    }

    // The first name of an object that is to have one alone; none of an object that has none.
    fn only_name(&mut self) -> Read<Option<Cow<'t, str>>> {
        self.scan.eat(b'{');
        if self.scan.eat(b'}') { Ok(None) } else { json(self.scan.name()).map(Some) }
    }

    // The end of an object of one name.
    fn closed(&mut self, kind: &Kind) -> Read<()> {
        if json(self.scan.more(b'}'))? { self.asked("an object of several names", kind) } else { Ok(()) }
    }

    // An amount from its digits and its currency, `{"amount":"12.50","currency":"EUR"}`: a number is not taken for one,
    // since some write there how many cents there are.
    fn money(&mut self, asked: Currency, kind: &Kind) -> Read<Value> {
        let (mut amount, mut code) = (None, None);
        self.scan.eat(b'{');
        let mut more = !self.scan.eat(b'}');
        while more {
            let name = json(self.scan.name())?;
            let text = self.scan.next() == Some(b'"');
            match &*name {
                "amount" if text => amount = Some(json(self.scan.string())?),
                "currency" if text => code = Some(json(self.scan.string())?),
                "amount" | "currency" => json(self.scan.skip())?,
                _ if self.how.extra == Extra::Refused => {
                    return wrong(format!("has {}, which is not of an amount", quoted(&name)));
                }
                _ => json(self.scan.skip())?,
            }
            more = json(self.scan.more(b'}'))?;
        }
        let kind = kind.shown(self.named);
        match (amount, code) {
            (_, None) => wrong(format!("says no currency, where {kind} is asked for")),
            (_, Some(code)) if !code.eq_ignore_ascii_case(asked.as_str()) => {
                wrong(format!("is in {}, where {kind} is asked for", self.how.shown(code, "another currency")))
            }
            (Some(amount), _) if let Some(units) = asked.read(&amount) => {
                Ok(Value::Money { amount: units, currency: asked })
            }
            _ => wrong(format!(
                "has no amount that is a text of digits, \"{}\", where {kind} is asked for",
                asked.write(1250)
            )),
        }
    }
}

impl Form {
    // The place of the field of a name, looked for first where the last record of the kind had it.
    fn place(&mut self, nth: usize, fields: &[(Arc<str>, Kind)], name: &str) -> Option<usize> {
        if let Some(place) = self.order.get(nth).filter(|place| *fields[**place].0 == *name) {
            return Some(*place);
        }
        let place = fields.iter().position(|(field, _)| **field == *name)?;
        self.order.truncate(nth);
        self.order.push(place);
        Some(place)
    }
}

#[cfg(test)]
mod tests {
    use super::{Extra, How, Kind, Named, Parts, Reads};
    use crate::value::json::{Private, json_of, write_json};
    use crate::value::number::Number;
    use crate::value::{Currency, Value};
    use std::sync::Arc;

    fn read_as(reads: &Reads, text: &str, extra: Extra) -> Result<Value, String> {
        reads.read(text, How { at: "the JSON", extra, shows: true, version: &|_| 3 })
    }

    fn read(kind: Kind, text: &str) -> Result<Value, String> {
        read_as(&Reads { named: shapes(), kind }, text, Extra::Passed)
    }

    fn list(of: Kind) -> Kind {
        Kind::List(Box::new(of))
    }

    fn option(of: Kind) -> Kind {
        Kind::Option(Box::new(of))
    }

    const INT: Kind = Kind::Number(Number::Int);

    // `record Part { label: Text, size: Shape, within: Option[Part] }`, `enum Shape { Dot, Circle(Float), Rect(Int, Int) }`
    fn shapes() -> Vec<Named> {
        let float = Kind::Number(Number::Float);
        let tag = |name: &str, holds: Vec<Kind>| (Arc::from(format!("plan.{name}")), holds);
        let tags = vec![tag("Dot", vec![]), tag("Circle", vec![float]), tag("Rect", vec![INT, INT])];
        let fields = vec![
            ("label".into(), Kind::Text),
            ("size".into(), Kind::Named(1)),
            ("within".into(), option(Kind::Named(0))),
        ];
        vec![
            Named { name: "Part".into(), shown: "Part".into(), of: Parts::Fields(fields) },
            Named { name: "plan.Shape".into(), shown: "Shape".into(), of: Parts::Tags(tags) },
        ]
    }

    fn written(value: &Value) -> String {
        let line = json_of(value, &mut |_| Private::Open).line();
        assert_eq!(write_json(value, line.len(), &mut |_| Private::Open).as_deref(), Some(&*line));
        assert_eq!(write_json(value, line.len() - 1, &mut |_| Private::Open), None);
        line
    }

    #[test]
    fn what_is_written_of_a_value_is_read_back() {
        let written_as = |name: &str| Kind::Written(name.into());
        let pair = || Kind::Tuple(vec![INT, Kind::Text]);
        for (kind, text) in [
            (INT, "-12"),
            (INT, "\"9007199254740993\""),
            (Kind::Number(Number::Decimal), "\"12.5\""),
            (Kind::Number(Number::Float), "0.1"),
            (Kind::Number(Number::of("u8").expect("a kind")), "255"),
            (Kind::Text, r#""Late \"one\"\n\u0001 è 🎈""#),
            (Kind::Bool, "true"),
            (Kind::Id, "\"000102030405060708090a0b0c0d0e0f\""),
            (Kind::Money(Currency::of("JPY").expect("a currency")), r#"{"amount":"-1200","currency":"JPY"}"#),
            (written_as("Time"), "\"2026-12-25T09:30:00.250Z\""),
            (written_as("Duration"), "\"PT25H1M1.001S\""),
            (written_as("Date"), "\"2026-12-25\""),
            (written_as("TimeOfDay"), "\"09:30\""),
            (written_as("Zoned"), "\"2026-12-25T09:30:00+01:00 Europe/Rome\""),
            (written_as("Zone"), "\"Europe/Rome\""),
            (Kind::Bytes, "\"AAEC\""),
            (list(option(INT)), "[1,null,3]"),
            (Kind::Set(Box::new(Kind::Text)), r#"["a","b"]"#),
            (pair(), r#"[1,"x"]"#),
            (Kind::Map([Kind::Text, INT].into()), r#"{"":1,"a b":2}"#),
            (Kind::Map([pair(), INT].into()), r#"{"[1,\"x\"]":1}"#),
            (Kind::Map([Kind::Bool, INT].into()), r#"{"false":1,"true":2}"#),
            (Kind::Map([INT, Kind::Bool].into()), r#"{"-1":true,"9007199254740993":false}"#),
            (Kind::Map([Kind::Named(1), INT].into()), r#"{"{\"Circle\":2.5}":1,"Dot":2}"#),
            (Kind::Result([INT, Kind::Text].into()), r#"{"ok":3}"#),
            (Kind::Result([INT, Kind::Text].into()), r#"{"err":"none left"}"#),
            (
                list(Kind::Named(0)),
                r#"[{"label":"door","size":{"Rect":[8,20]},"within":{"label":"wall","size":"Dot","within":null}}]"#,
            ),
            (Kind::Json, r#"{"a":[1,2.50,null,true,"x",{}],"b":12345678901234567890}"#),
        ] {
            let value = read(kind.clone(), text).unwrap_or_else(|why| panic!("{text}: {why}"));
            assert_eq!(written(&value), text.replace("2.50", "2.5"), "{kind:?}");
            let reads = Reads { kind, named: shapes() };
            assert_eq!(Reads::of_value(&reads.value()), Some(reads));
        }
    }

    #[test]
    fn json_is_read_in_any_form_that_says_the_same() {
        assert_eq!(read(INT, " 1.5e3 "), Ok(Value::Int(1500)));
        assert_eq!(read(INT, "2.0"), Ok(Value::Int(2)));
        assert_eq!(read(Kind::Number(Number::Decimal), "12.50"), read(Kind::Number(Number::Decimal), "\"12.5\""));
        assert_eq!(
            read(Kind::Id, "\"00010203-0405-0607-0809-0A0B0C0D0E0F\""),
            read(Kind::Id, "\"000102030405060708090a0b0c0d0e0f\"")
        );
        assert_eq!(read(Kind::Written("Duration".into()), "\"1h 30min\""), Ok(Value::Duration(5_400_000)));
        // Of a name given twice the last counts, a field that is not of the record is passed by, and one that may be
        // missing is.
        let part = r#"[{"size":"Dot","new":{"a":[1]},"label":"x","label":"y"},{"label":"z","size":"Dot"}]"#;
        let read = read(list(Kind::Named(0)), part).expect("it reads");
        let Value::List(parts) = &read else { panic!("a list") };
        let labels: Vec<_> = parts.iter().map(|part| part.field("label").expect("a label").show()).collect();
        assert_eq!(labels, ["y", "z"]);
        let Some(Value::Rec(first)) = parts.iter().next() else { panic!("a record") };
        assert_eq!(first.ty(), &Some(("Part".into(), 3)));
        assert_eq!(first.names().iter().map(|name| &**name).collect::<Vec<_>>(), ["label", "size", "within"]);
        assert_eq!(first.get("within"), Some(&Value::None));
    }

    #[test]
    fn a_mistake_says_where_it_is_and_what_is_asked_for() {
        let shape = |text: &str| read(Kind::Named(1), text);
        let money = |text: &str| read(Kind::Money(Currency::of("EUR").expect("a currency")), text);
        let part = |text: &str| read(list(Kind::Named(0)), text);
        let pair = Kind::Tuple(vec![INT, Kind::Text]);
        for (read, says) in [
            (read(INT, "[1,"), "the JSON is not JSON: it ends too soon, at line 1, column 4"),
            (read(INT, ""), "the JSON is not JSON: it is empty"),
            (read(INT, "1 2"), "the JSON is not JSON: \"2\" at line 1, column 3"),
            // A text that is not JSON is said to be none, whatever is wrong before.
            (read(list(INT), "[\"a\", tru]"), "the JSON is not JSON: \"t\" at line 1, column 7"),
            (read(INT, "\"x\""), "the JSON is \"x\", where Int is asked for"),
            (read(INT, "1.5"), "the JSON is 1.5, which Int does not hold"),
            (read(INT, "null"), "the JSON is null, where Int is asked for"),
            (read(Kind::Text, "true"), "the JSON is true, where Text is asked for"),
            (read(Kind::Text, "{}"), "the JSON is an object, where Text is asked for"),
            (read(Kind::Text, "[1, {}]"), "the JSON is a list, where Text is asked for"),
            (
                read(Kind::Id, &format!("\"{}\"", "è".repeat(99))),
                &format!("the JSON is \"{}…\", where Id is asked for, 32 hex digits", "è".repeat(60)),
            ),
            (read(list(option(INT)), "[1, null, {}]"), "item 3 of the JSON is an object, where Int is asked for"),
            (
                read(Kind::Written("Time".into()), "1766655000"),
                "the JSON is 1766655000, where Time is asked for, a time with its zone, 2026-12-25T09:30:00Z",
            ),
            (read(pair.clone(), "[1]"), "the JSON is a list of 1, where (Int, Text) is asked for"),
            (read(pair.clone(), "[1, \"a\", 2]"), "the JSON is a list of 3, where (Int, Text) is asked for"),
            (read(pair, "[1, 2]"), "1 of the JSON is 2, where Text is asked for"),
            (read(Kind::Map([INT, INT].into()), "{\"a\": 1}"), "the JSON has the key \"a\", where Int is asked for"),
            (
                read(Kind::Map([Kind::Text, INT].into()), "{\"a\": \"1.5\"}"),
                "\"a\" of the JSON is \"1.5\", which Int does not hold",
            ),
            (
                read(Kind::Result([INT, INT].into()), "{\"done\": 1}"),
                "the JSON is an object of neither ok nor err, where Result[Int, Int] is asked for",
            ),
            (
                read(Kind::Result([INT, INT].into()), "{\"ok\": 1, \"err\": 2}"),
                "the JSON is an object of several names, where Result[Int, Int] is asked for",
            ),
            (read(Kind::Json, "[1e99]"), "item 1 of the JSON is 1e99, which Decimal does not hold"),
            (part("[{\"label\": \"a\"}]"), "item 1 of the JSON has no size, which Part asks for"),
            (
                part(r#"[{"label":"a","size":"Dot","within":{"label":2}}]"#),
                "label of within of item 1 of the JSON is 2, where Text is asked for",
            ),
            (shape("\"Star\""), "the JSON is \"Star\", which is not a tag of Shape"),
            (shape("{\"Star\": 1}"), "the JSON has \"Star\", which is not a tag of Shape"),
            (shape("\"Rect\""), "the JSON is \"Rect\", which holds 2 values, and is written {\"Rect\": [..., ...]}"),
            (shape("{\"Rect\": 1}"), "the JSON is Rect, which holds 2 values, and is written {\"Rect\": [..., ...]}"),
            (shape("{\"Rect\": [1]}"), "the JSON is Rect, which holds 2 values, and is written {\"Rect\": [..., ...]}"),
            (shape("{\"Rect\": [1, \"a\"]}"), "item 2 of Rect of the JSON is \"a\", where Int is asked for"),
            (shape("{\"Circle\": \"a\"}"), "Circle of the JSON is \"a\", where Float is asked for"),
            (shape("{\"Dot\": 1}"), "the JSON is Dot with a value, which holds none, and is written \"Dot\""),
            (shape("{}"), "the JSON is an object of no name, where Shape is asked for"),
            (shape("3"), "the JSON is 3, where Shape is asked for"),
            (
                money("12.5"),
                r#"the JSON is 12.5, where Money[eur] is asked for, {"amount": "12.50", "currency": "EUR"}"#,
            ),
            (money(r#"{"amount":"1","currency":"USD"}"#), "the JSON is in USD, where Money[eur] is asked for"),
            (money(r#"{"amount":"1"}"#), "the JSON says no currency, where Money[eur] is asked for"),
            (
                money(r#"{"amount":1250,"currency":"eur"}"#),
                "the JSON has no amount that is a text of digits, \"12.50\", where Money[eur] is asked for",
            ),
        ] {
            assert_eq!(read, Err(says.into()));
        }
        let extra = r#"{"label":"a","size":"Dot","new":1}"#;
        assert_eq!(
            read_as(&Reads { kind: Kind::Named(0), named: shapes() }, extra, Extra::Refused),
            Err("the JSON has \"new\", which is not a field of Part".into())
        );
    }

    #[test]
    fn a_mistake_that_goes_to_a_log_shows_nothing_of_what_the_text_says() {
        let how = How { at: "the answer of maps", extra: Extra::Passed, shows: false, version: &|_| 1 };
        let read = |kind: Kind, text: &str| Reads { named: shapes(), kind }.read(text, how).expect_err(text);
        let euros = Kind::Money(Currency::of("EUR").expect("a currency"));
        for (kind, text, says) in [
            (INT, "\"x\"", "is a text, where Int is asked for"),
            (Kind::Text, "7", "is a number, where Text is asked for"),
            (Kind::Text, "true", "is true or false, where Text is asked for"),
            (Kind::Json, "1e99", "is a number, which Decimal does not hold"),
            (Kind::Named(1), "\"Star\"", "is a text, which is not a tag of Shape"),
            (Kind::Named(1), "{\"Star\":1}", "has a name, which is not a tag of Shape"),
            (Kind::Map([INT, INT].into()), "{\"a\":1}", "has a key, where Int is asked for"),
            (euros, r#"{"amount":"1","currency":"USD"}"#, "is in another currency, where Money[eur] is asked for"),
        ] {
            assert_eq!(read(kind, text), format!("the answer of maps {says}"));
        }
        let map = Kind::Map([Kind::Text, INT].into());
        assert_eq!(read(map, "{\"a\":null}"), "a value of the answer of maps is null, where Int is asked for");
    }

    #[test]
    fn a_value_nests_only_as_deep_as_a_program_may_keep() {
        let nested = |many: usize| format!("{}1{}", "[".repeat(many), "]".repeat(many));
        assert!(read(Kind::Json, &nested(200)).is_ok());
        let deep = read(Kind::Json, &nested(100_000)).expect_err("too deep");
        assert!(
            deep.ends_with("item 1 of item 1 of … of the JSON nests deeper than 448 values, each inside another"),
            "{deep}"
        );
        assert!(deep.len() < 200, "{deep}");
        assert!(read(Kind::Json, &"[".repeat(100_000)).expect_err("no JSON").contains("is not JSON: it ends too soon"));
        let within = |many: usize| {
            let part = r#"{"label":"a","size":"Dot","within":"#;
            format!("{}null{}", part.repeat(many), "}".repeat(many))
        };
        let kept = read(Kind::Named(0), &within(200)).expect("it nests less");
        assert!(kept.depth() <= 448);
        assert!(read(Kind::Named(0), &within(300)).is_err());
    }
}
