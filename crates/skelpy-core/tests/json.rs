//! JSON in a program (docs/design/library.md): a text read as a kind that the program names, a value written as JSON, and
//! `Json`, the enum for JSON of any form.

use skelpy_core::check::compile::compile;
use skelpy_core::eval::code::Code;
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{NoHooks, NoNames, Stop};
use skelpy_core::syntax::parser::parse;
use skelpy_core::value::Value;

const DECLARED: &str = "enum Shape { Circle(Float), Rect(Int, Int), Of(List[Shape]), Named(Option[Text]), Dot }
record Part { label: Text, shape: Shape, weight: Option[Decimal], made: Date }
record Page[T] { items: List[T], next: Option[Int] }
";

// What a pure `p` of a program gives of a text, as a program writes it.
fn run(text: &str, given: &str) -> Result<Value, Stop> {
    let prog = parse(text, None).and_then(compile).unwrap_or_else(|why| panic!("{why}\n{text}"));
    let code = Code::new(&prog);
    let func = code.pure("p").expect("a pure p");
    Machine::new().run(&code, func, [Value::text(given)], &mut NoHooks, &NoNames)
}

// What a text is read as in a kind, or what is wrong with it.
fn read(kind: &str, json: &str) -> Result<String, String> {
    let text = format!("{DECLARED}pure p(text: Text) -> Result[{kind}, Text] {{ Json.read[{kind}](text) }}");
    match run(&text, json) {
        Ok(Value::Ok(value)) => Ok(value.written(4_000)),
        Ok(Value::Err(why)) => Err(why.show()),
        other => panic!("{other:?}"),
    }
}

// The JSON of what an expression gives.
fn written(e: &str) -> String {
    let text = format!("{DECLARED}pure p(text: Text) -> Text {{ Json.write({e}) }}");
    run(&text, "").unwrap_or_else(|why| panic!("{e}: {why:?}")).show()
}

// What the compiler says of a program.
fn says(text: &str) -> String {
    let text = format!("{DECLARED}{text}");
    parse(&text, None).and_then(compile).map_or_else(|why| why.to_string(), |_| "it compiles".into())
}

#[test]
fn a_number_is_read_by_its_digits() {
    for (kind, json, want) in [
        ("Decimal", "0.1", "0.1"),
        ("Decimal", "\"12.50\"", "12.5"),
        ("Decimal", "9007199254740993", "9007199254740993"),
        ("Decimal", "1.23456789012345678901E+5", "123456.789012345678901"),
        ("Decimal", "12345678901234567890e-22", "0.001234567890123456789"),
        ("Float", "12.50", "12.5"),
        ("Float", "-0.0", "0.0"),
        // JSON writes a double, and a Float takes the nearest, as a text of its digits does.
        ("Float", "9007199254740993", "9007199254740992.0"),
        ("Float", "\"0.10000000000000001\"", "0.1"),
        ("Int", "1e3", "1000"),
        ("Int", "9007199254740993", "9007199254740993"),
        ("Int", "\"9007199254740993\"", "9007199254740993"),
        ("Int", "9007199254740993.0", "9007199254740993"),
        ("u64", "1.8446744073709551615e19", "18446744073709551615"),
        // The double nearest to it is 99999999999999991611392, which is not what the text says.
        ("u128", "1e23", "100000000000000000000000"),
        ("u8", "42.0", "42"),
    ] {
        assert_eq!(read(kind, json), Ok(want.into()), "{json} as {kind}");
    }
    for (kind, json, said) in [
        ("u8", "300", "300, which u8 does not hold"),
        ("u8", "\"300\"", "\"300\", which u8 does not hold"),
        ("u64", "-1", "-1, which u64 does not hold"),
        ("Int", "0.5", "0.5, which Int does not hold"),
        ("Int", "9223372036854775808", "9223372036854775808, which Int does not hold"),
        ("Float", "1e400", "1e400, which Float does not hold"),
        ("Decimal", "1e99999999999", "1e99999999999, which Decimal does not hold"),
        ("Decimal", "true", "true, where Decimal is asked for"),
        ("Float", "\"NaN\"", "\"NaN\", where Float is asked for"),
    ] {
        assert_eq!(read(kind, json), Err(format!("the JSON is {said}")), "{json} as {kind}");
    }
}

#[test]
fn a_kind_of_data_is_read_from_the_text_that_shows_it() {
    for (kind, json, want) in [
        ("Time", "\"2026-12-23T12:12:00+01:00\"", "Time.parse(\"2026-12-23T11:12:00Z\")"),
        ("Duration", "\"PT90S\"", "1.min + 30.s"),
        ("Date", "\"2026-12-25\"", "2026-12-25"),
    ] {
        let got = read(kind, json).unwrap_or_else(|why| panic!("{json} as {kind}: {why}"));
        let same = format!("pure p(text: Text) -> Bool {{ Json.read[{kind}](text) == ok({want}) }}");
        if kind == "Duration" {
            assert_eq!(run(&same, json), Ok(Value::Bool(true)), "{got}");
        }
    }
    for (kind, json) in [
        ("TimeOfDay", "\"09:30\""),
        ("Zone", "\"Europe/Rome\""),
        ("Zoned", "\"2026-12-25T09:30:00+01:00 Europe/Rome\""),
        ("Bytes", "\"AP+A\""),
        ("Bytes", "\"\""),
        ("Money[jpy]", r#"{"amount":"-1200","currency":"JPY"}"#),
        ("List[Option[Int]]", "[1,null]"),
        ("(Int, Text, Bool)", "[1,\"a\",true]"),
        ("Map[(Int, Bool), Decimal]", r#"{"[1,true]":"0.5"}"#),
        ("Set[Text]", r#"["a","b"]"#),
        ("Result[Int, Text]", r#"{"err":"none left"}"#),
        ("Page[Shape]", r#"{"items":[{"Rect":[1,2]},"Dot",{"Of":[{"Circle":1.5}]},{"Named":null}],"next":3}"#),
        ("Json", r#"{"a":[1,2.5,null,true,"x",{}]}"#),
    ] {
        let text = format!(
            "{DECLARED}pure p(text: Text) -> Text {{ match Json.read[{kind}](text) {{ ok(it) -> Json.write(it), err(why) -> why }} }}"
        );
        assert_eq!(run(&text, json).expect("a text").show(), json, "{kind} goes as it came");
    }
    for (kind, json, said) in [
        (
            "Time",
            "\"2026-12-23T11:12:00\"",
            "\"2026-12-23T11:12:00\", where Time is asked for, a time with its zone, 2026-12-25T09:30:00Z",
        ),
        ("Time", "1766655000", "1766655000, where Time is asked for, a time with its zone, 2026-12-25T09:30:00Z"),
        ("Duration", "90", "90, where Duration is asked for, a length of time by its units, 1h 30min"),
        ("Zone", "\"CEST\"", "\"CEST\", where Zone is asked for, a time zone, Europe/Rome"),
        ("Bytes", "\"AP8\"", "\"AP8\", where Bytes is asked for, bytes in base64, AAEC"),
        ("Money[eur]", "1200", "1200, where Money[eur] is asked for, {\"amount\": \"12.50\", \"currency\": \"EUR\"}"),
    ] {
        assert_eq!(read(kind, json), Err(format!("the JSON is {said}")), "{json} as {kind}");
    }
}

#[test]
fn a_record_is_read_field_by_field_and_a_tag_by_its_name() {
    let door = r#"{"label":"door","shape":{"Rect":[8,20]},"made":"2026-12-25","colour":"red"}"#;
    let text = format!(
        "{DECLARED}pure p(text: Text) -> Text {{ match Json.read[Part](text) {{ ok(Part {{ label, shape: Rect(w, h), weight: none }}) -> \"{{label}} {{w * h}}\", ok(_) -> \"another\", err(why) -> why }} }}"
    );
    assert_eq!(run(&text, door).expect("a text").show(), "door 160");
    for (json, said) in [
        (r#"{"label":"door"}"#, "the JSON has no made, which Part asks for"),
        (r#"{"label":1}"#, "label of the JSON is 1, where Text is asked for"),
        (
            r#"{"shape":"Circle"}"#,
            "shape of the JSON is \"Circle\", which holds one value, and is written {\"Circle\": ...}",
        ),
        (
            r#"{"shape":{"Rect":3}}"#,
            "shape of the JSON is Rect, which holds 2 values, and is written {\"Rect\": [..., ...]}",
        ),
        (r#"{"shape":{"Rect":[3,"a"]}}"#, "item 2 of Rect of shape of the JSON is \"a\", where Int is asked for"),
        (
            r#"{"shape":{"Dot":null}}"#,
            "shape of the JSON is Dot with a value, which holds none, and is written \"Dot\"",
        ),
        (r#"{"shape":{"Disc":1}}"#, "shape of the JSON has \"Disc\", which is not a tag of Shape"),
        (r#"{"label":"door""#, "the JSON is not JSON: it ends too soon, at line 1, column 16"),
        (r#"{"label":'door'}"#, "the JSON is not JSON: \"'\" at line 1, column 10"),
        ("", "the JSON is not JSON: it is empty"),
    ] {
        assert_eq!(read("Part", json), Err(said.to_string()), "{json}");
    }
}

#[test]
fn json_of_any_form_is_an_enum_a_program_matches() {
    const TITLES: &str = "pure titles(json: Json) -> List[Text] {
  match json {
    Json.Object(fields) -> fields.values().flat_map(|value| titles(value))
    Json.List(items) -> items.flat_map(|item| titles(item))
    Json.Text(text) -> [text]
    _ -> []
  }
}
pure p(text: Text) -> Text {
  match Json.read[Json](text) { ok(json) -> titles(json).join(\", \"), err(why) -> why }
}";
    let json = r#"{"a": ["one", 2, {"b": "two"}], "c": null, "first-name": "three"}"#;
    assert_eq!(run(TITLES, json).expect("a text").show(), "one, two, three");
    assert_eq!(
        written(
            "Json.Object([\"a\": Json.List([Json.Number(1.50), Json.Null, Json.Bool(true)]), \"b\": Json.Text(\"x\")])"
        ),
        r#"{"a":[1.5,null,true],"b":"x"}"#
    );
    let own = says("enum Json { Yes, No }");
    assert!(own.ends_with("Json is a kind of the language, and no enum takes its name"), "{own}");
}

#[test]
fn a_value_is_written_as_what_reads_it_back() {
    for (e, want) in [
        ("1.50", "\"1.5\""),
        ("9007199254740991", "9007199254740991"),
        ("9007199254740993", "\"9007199254740993\""),
        ("\"a \\\"b\\\"\\n\"", r#""a \"b\"\n""#),
        ("Circle(2.5)", r#"{"Circle":2.5}"#),
        ("[Dot, Rect(1, 2)]", r#"["Dot",{"Rect":[1,2]}]"#),
        ("(1, \"a\", 1250 eur)", r#"[1,"a",{"amount":"12.50","currency":"EUR"}]"#),
        ("1.hour + 30.min", "\"PT1H30M\""),
        ("Time.of_unix(1766655000)", "\"2025-12-25T09:30:00.000Z\""),
        ("Page { items: [some(1), none], next: none }", r#"{"items":[1,null],"next":null}"#),
    ] {
        assert_eq!(written(e), want, "{e}");
    }
}

#[test]
fn a_time_is_made_of_the_seconds_since_1970_and_gives_them() {
    let gives = |e: &str| run(&format!("pure p(text: Text) -> Int {{ {e} }}"), "");
    assert_eq!(gives("Time.of_unix(1766655000).unix()"), Ok(Value::Int(1_766_655_000)));
    assert_eq!(gives("(Time.epoch - 1.ms).unix()"), Ok(Value::Int(-1)));
    let past = gives("Time.of_unix(9223372036854775807).unix()");
    assert!(matches!(&past, Err(Stop::Said(why)) if why.contains("past what a Time holds")), "{past:?}");
}

// `Json.read[Move](sent.data)`: a part that is held as JSON, until what stands beside it says its kind.
#[test]
fn a_part_of_json_is_read_as_a_kind() {
    let text = "record Move { piece: Text  to: (Int, Int) }
record Sent { kind: Text  data: Json }
pure p(json: Text) -> Result[Move, Text] {
  let sent = Json.read[Sent](json)?
  if sent.kind != \"move\" { return err(\"no {sent.kind} is known\") }
  Json.read[Move](sent.data)
}";
    for (given, gives) in [
        (r#"{"kind": "move", "data": {"to": [3, 4], "piece": "rook"}}"#, "ok(Move { piece: \"rook\", to: (3, 4) })"),
        (
            r#"{"kind": "move", "data": {"to": [3]}}"#,
            "err(\"to of the JSON is a list of 1, where (Int, Int) is asked for\")",
        ),
        (r#"{"kind": "move", "data": null}"#, "err(\"the JSON is null, where Move is asked for\")"),
        (r#"{"kind": "word", "data": null}"#, "err(\"no word is known\")"),
    ] {
        assert_eq!(run(text, given).expect("it ends").written(400), gives);
    }
}

#[test]
fn a_kind_json_says_nothing_of_is_a_mistake() {
    for (text, want) in [
        ("pure p(t: Text) -> Text { Json.write(p) }", "a function is not a value to keep, to show, or to compare"),
        ("pure p(t: Text) -> Int { Json.read(t) }", "Json.read says the kind that it reads a text as"),
        ("pure p(t: Text) -> Result[Int, Text] { Json.read[Int](t, 1) }", "Json.read takes the Text to read"),
        ("pure p(t: Text) -> Result[Int, Text] { Json.read[Int](3) }", "Text"),
        ("pure p(t: Text) -> Text { Json.write() }", "Json.write takes the value to write"),
        ("pure p(t: Text) -> Text { Json.parse(t) }", "Json has read and write, and not parse"),
        ("pure p(t: Text) -> Result[Nothing, Text] { Json.read[Nothing](t) }", "Nothing"),
        ("pure p[T](t: Text) -> Result[T, Text] { Json.read[T](t) }", "T is another in each call"),
    ] {
        let said = says(text);
        assert!(said.contains(want), "{text}: {said}");
    }
}

#[test]
fn json_made_of_what_is_personal_is_personal() {
    let notes = "record Note { id: Id, owner: Id, personal body of owner: Text, colour: Text }
shared notes: List[Note] = []
shared lines: List[Text] = []
pure told(read: Result[Int, Text]) -> Text { match read { ok(_) -> \"fine\", err(why) -> why } }
";
    let keep = |e: &str| {
        says(&format!(
            "{notes}effect keep(id: Id) locks lines {{
  allow anyone
  let some(note) = notes[id] else {{ reject \"none\" }}
  lines <- lines + [{e}]
}}"
        ))
    };
    assert_eq!(keep("Json.write((note.colour, 1))"), "it compiles");
    // The JSON of a record holds each of its fields, and a mistake quotes the text.
    for e in ["Json.write(note)", "Json.write([note.body])", "told(Json.read[Int](note.body))"] {
        let said = keep(e);
        assert!(said.contains("a personal value needs a personal field"), "{e}: {said}");
    }
    let said = keep("Json.read[List[Text]](note.body).default([]).join(\", \")");
    assert!(said.contains("a personal value needs a personal field"), "{said}");
}
