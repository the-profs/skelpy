//! The kinds of numbers (docs/design/numbers.md): exact decimals held against sums and products worked out digit by
//! digit, whole numbers of a fixed size against 128 bits, and the functions of a `Float` against the bits the suite
//! keeps, which are the same on every machine.

use skelpy_core::value::Value;
use skelpy_core::value::codec::{decode, encode};
use skelpy_core::value::json::{Json, Private, json_of, parse_json};
use skelpy_core::value::number::{
    BitsOp, Decimal, Fixed, Float, FloatOp, Number, OneOp, Rounding, Whole, WholeOp, Width, bits_op, one_op, whole_op,
};
use std::cmp::Ordering;
use std::path::Path;

// Numbers drawn in an order of their own, the same in every run.
struct Draw(u64);

impl Draw {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn wide(&mut self) -> u128 {
        u128::from(self.next()) << 64 | u128::from(self.next())
    }

    fn decimal(&mut self) -> Decimal {
        let digits = 1 + self.below(38);
        let mut text = if self.below(2) == 0 { String::from("-") } else { String::new() };
        let point = self.below(digits + 1);
        for at in 0..digits {
            if at == point {
                text.push_str(if at == 0 { "0." } else { "." });
            }
            // Zeros and nines often, where a carry and a form of its own are found.
            let digit = match self.below(4) {
                0 => 0,
                1 => 9,
                _ => self.below(10),
            };
            text.push(char::from(b'0' + u8::try_from(digit).expect("a digit")));
        }
        Decimal::parse(&text).unwrap_or_else(|| panic!("{text} is a decimal"))
    }
}

// A size as its digits, the last first, without zeros at its head: what the sums of the tests are worked out on.
type Digits = Vec<u8>;

fn trimmed(mut digits: Digits) -> Digits {
    while digits.last() == Some(&0) {
        digits.pop();
    }
    digits
}

fn digits(size: u128) -> Digits {
    trimmed(size.to_string().bytes().rev().map(|b| b - b'0').collect())
}

fn tens(mut of: Digits, zeros: usize) -> Digits {
    of.splice(0..0, std::iter::repeat_n(0, zeros));
    trimmed(of)
}

fn sized(a: &Digits, b: &Digits) -> Ordering {
    a.len().cmp(&b.len()).then_with(|| a.iter().rev().cmp(b.iter().rev()))
}

fn plus(a: &Digits, b: &Digits) -> Digits {
    let (mut out, mut carry) = (Vec::new(), 0);
    for at in 0..=a.len().max(b.len()) {
        let sum = a.get(at).unwrap_or(&0) + b.get(at).unwrap_or(&0) + carry;
        out.push(sum % 10);
        carry = sum / 10;
    }
    trimmed(out)
}

fn minus(a: &Digits, b: &Digits) -> Digits {
    let (mut out, mut borrow) = (Vec::new(), 0);
    for (at, digit) in a.iter().enumerate() {
        let take = b.get(at).unwrap_or(&0) + borrow;
        borrow = u8::from(*digit < take);
        out.push(digit + 10 * borrow - take);
    }
    trimmed(out)
}

fn product(a: &Digits, b: &Digits) -> Digits {
    let mut out = vec![0u32; a.len() + b.len() + 1];
    for (i, x) in a.iter().enumerate() {
        for (j, y) in b.iter().enumerate() {
            out[i + j] += u32::from(*x) * u32::from(*y);
        }
    }
    let mut carry = 0;
    let digits = out.iter().map(|sum| {
        let sum = sum + carry;
        carry = sum / 10;
        u8::try_from(sum % 10).expect("a digit")
    });
    trimmed(digits.collect())
}

// A decimal as its sign, its digits, and how many of them are after the point.
fn apart(n: &Decimal) -> (bool, Digits, usize) {
    let (units, scale) = n.parts();
    (units < 0, digits(units.unsigned_abs()), usize::from(scale))
}

// The decimal these are, when 38 digits hold it, worked out without the code that is tested.
fn whole_form(below: bool, mut size: Digits, mut scale: usize) -> Option<String> {
    while scale > 0 && (size.first() == Some(&0) || size.is_empty()) {
        if !size.is_empty() {
            size.remove(0);
        }
        scale -= 1;
    }
    if size.len() > 38 || scale > 38 {
        return None;
    }
    let mut text: String = size.iter().rev().map(|d| char::from(b'0' + d)).collect();
    text = format!("{text:0>width$}", width = scale + 1);
    if scale > 0 {
        text.insert(text.len() - scale, '.');
    }
    Some(if below && !size.is_empty() { format!("-{text}") } else { text })
}

#[test]
#[allow(clippy::many_single_char_names)]
fn decimals_add_and_multiply_as_their_digits_do() {
    let mut draw = Draw(7);
    let (mut held, mut past) = (0, 0);
    for _ in 0..20_000 {
        let (a, b) = (draw.decimal(), draw.decimal());
        let ((a_below, x, p), (b_below, y, q)) = (apart(&a), apart(&b));
        let most = p.max(q);
        let (x_up, y_up) = (tens(x.clone(), most - p), tens(y.clone(), most - q));
        let (below, sum) = match (a_below == b_below, sized(&x_up, &y_up)) {
            (true, _) => (a_below, plus(&x_up, &y_up)),
            (false, Ordering::Less) => (b_below, minus(&y_up, &x_up)),
            (false, _) => (a_below, minus(&x_up, &y_up)),
        };
        let added = whole_form(below, sum, most);
        assert_eq!(a.add(&b).map(|n| n.show()), added, "{} + {}", a.show(), b.show());
        let times = whole_form(a_below != b_below, product(&x, &y), p + q);
        assert_eq!(a.mul(&b).map(|n| n.show()), times, "{} * {}", a.show(), b.show());
        if times.is_some() {
            held += 1;
        } else {
            past += 1;
        }
        let order = match (a_below, b_below) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => sized(&x_up, &y_up),
            (true, true) => sized(&y_up, &x_up),
        };
        assert_eq!(a.cmp(&b), order, "{} and {}", a.show(), b.show());
    }
    assert!(held > 1000 && past > 1000, "{held} held, {past} past 38 digits");
}

#[test]
#[allow(clippy::many_single_char_names)]
fn a_division_is_the_nearest_its_rounding_says() {
    let mut draw = Draw(11);
    let mut held = 0;
    for _ in 0..20_000 {
        let (a, b) = (draw.decimal(), draw.decimal());
        let places = u32::try_from(draw.below(39)).expect("few");
        if b == Decimal::ZERO {
            assert_eq!(a.divide(&b, places, Rounding::Down), None);
            continue;
        }
        let ((_, x, p), (_, y, q)) = (apart(&a), apart(&b));
        // Units of the result are x 10^(places + q) over y 10^p.
        let (n, d) = (tens(x, places as usize + q), tens(y, p));
        for rounding in [Rounding::Down, Rounding::Up, Rounding::HalfUp, Rounding::HalfEven] {
            let Some(given) = a.divide(&b, places, rounding) else {
                // Past 38 digits: one more than the largest is reached.
                let past = product(&d, &tens(vec![1], 38));
                assert!(sized(&plus(&n, &d), &past).is_ge(), "{} over {} at {places}", a.show(), b.show());
                continue;
            };
            held += 1;
            let (_, size, scale) = apart(&given);
            let size = tens(size, places as usize - scale);
            let back = product(&size, &d);
            let (left, over) = match sized(&back, &n) {
                Ordering::Greater => (minus(&back, &n), true),
                _ => (minus(&n, &back), false),
            };
            let half = sized(&plus(&left, &left), &d);
            let odd = size.first().is_some_and(|d| d % 2 == 1);
            let right = left.is_empty()
                || match rounding {
                    Rounding::Down => !over && sized(&left, &d).is_lt(),
                    Rounding::Up => over && sized(&left, &d).is_lt(),
                    Rounding::HalfUp => half.is_lt() || (half.is_eq() && over),
                    Rounding::HalfEven => half.is_lt() || (half.is_eq() && !odd),
                };
            assert!(right, "{} over {} at {places}, {rounding:?}: {}", a.show(), b.show(), given.show());
        }
    }
    assert!(held > 10_000);
}

#[test]
fn a_division_keeps_a_result_whose_digits_end_in_zeros() {
    let small = format!("0.{}125", "0".repeat(35));
    let large = format!("96{}", "0".repeat(36));
    let (third, sixth) = ("3".repeat(38), format!("{}7", "6".repeat(37)));
    for (a, b, places, gives) in [
        ("10.5", "3", 38, Some("3.5")),
        ("-100", "8", 38, Some("-12.5")),
        // Its units have 114 digits on the way, and 38 when it is there.
        ("120", small.as_str(), 38, Some(large.as_str())),
        ("1200", small.as_str(), 38, None),
        ("1", "3", 38, Some(&*format!("0.{third}"))),
        ("2", "3", 38, Some(&*format!("0.{sixth}"))),
        ("100", "3", 38, None),
        ("100", "3", 36, Some(&*format!("33.{}", "3".repeat(36)))),
    ] {
        let of = |text: &str| Decimal::parse(text).unwrap_or_else(|| panic!("{text}"));
        let given = of(a).divide(&of(b), places, Rounding::HalfEven).map(|n| n.show());
        assert_eq!(given.as_deref(), gives, "{a} by {b} at {places}");
    }
}

#[test]
fn a_decimal_gives_the_float_its_digits_read_as() {
    let mut draw = Draw(13);
    for _ in 0..20_000 {
        let whole = i128::from(draw.next() >> (1 + draw.below(60)));
        let scale = u8::try_from(draw.below(39)).expect("few");
        for n in [Some(draw.decimal()), Decimal::of_parts(whole, scale), Decimal::of_parts(-whole, scale)] {
            let Some(n) = n else { continue };
            let near: f64 = n.show().parse().expect("a number");
            assert_eq!(n.to_float().map(Float::get), Some(near), "{}", n.show());
        }
    }
}

#[test]
fn a_decimal_has_one_form() {
    for (written, shown) in [("1.50", "1.5"), ("-0.0", "0"), ("007", "7"), ("100", "100"), ("0.10", "0.1")] {
        assert_eq!(Decimal::parse(written).map(|n| n.show()), Some(shown.to_string()));
    }
    for wrong in ["", "-", ".5", "5.", "1.2.3", "+1", "1e3", " 1", "1_000", "١"] {
        assert_eq!(Decimal::parse(wrong), None, "{wrong}");
    }
    let most = "9".repeat(38);
    assert_eq!(Decimal::parse(&most).map(|n| n.show()), Some(most.clone()));
    assert_eq!(Decimal::parse(&format!("{most}9")), None);
    assert_eq!(Decimal::parse(&format!("0.{}1", "0".repeat(37))).map(|n| n.parts()), Some((1, 38)));
    assert_eq!(Decimal::parse(&format!("0.{}1", "0".repeat(38))), None);
    assert_eq!(Decimal::of_parts(150, 2), None);
    let n = Decimal::parse("2.345").expect("a decimal");
    assert_eq!(n.fixed_text(2).as_deref(), Some("2.34"));
    assert_eq!(n.fixed_text(5).as_deref(), Some("2.34500"));
    assert_eq!(n.fixed_text(0).as_deref(), Some("2"));
    assert_eq!(Decimal::parse("-0.004").expect("a decimal").fixed_text(2).as_deref(), Some("0.00"));
}

#[test]
fn an_amount_times_a_rate_is_rounded_once() {
    let rate = |text: &str| Decimal::parse(text).expect("a decimal");
    assert_eq!(rate("0.22").of_amount(1050, 1, Rounding::HalfEven), Some(231));
    assert_eq!(rate("0.5").of_amount(5, 1, Rounding::HalfEven), Some(2));
    assert_eq!(rate("0.5").of_amount(5, 1, Rounding::HalfUp), Some(3));
    assert_eq!(rate("0.5").of_amount(-5, 1, Rounding::HalfUp), Some(-3));
    assert_eq!(rate("-0.1").of_amount(i64::MIN, 1, Rounding::Down), Some(922_337_203_685_477_580));
    assert_eq!(rate("2").of_amount(i64::MAX, 1, Rounding::Down), None);
    assert_eq!(rate("1").of_amount(i64::MIN, 1, Rounding::Down), Some(i64::MIN));
    // A share in hundredths of as many digits as a decimal holds.
    let share = "0.12345678901234567890123456789012345678";
    assert_eq!(rate(share).of_amount(100_000, 100, Rounding::HalfEven), Some(123));
    assert_eq!(rate("22").of_amount(1050, 100, Rounding::HalfEven), Some(231));
    // And an amount over one, rounded once.
    for (by, amount, rounding, made) in [
        ("1.22", 12_200, Rounding::HalfEven, Some(10_000)),
        ("1.22", 9_999, Rounding::HalfEven, Some(8_196)),
        ("1.22", -9_999, Rounding::Down, Some(-8_195)),
        ("2", 5, Rounding::HalfEven, Some(2)),
        ("2", 5, Rounding::HalfUp, Some(3)),
        ("-2", 5, Rounding::HalfUp, Some(-3)),
        ("3", 0, Rounding::Up, Some(0)),
        ("0", 5, Rounding::HalfEven, None),
        ("-1", i64::MIN, Rounding::Down, None),
        ("1", i64::MIN, Rounding::Down, Some(i64::MIN)),
        ("0.1", i64::MAX, Rounding::Down, None),
        ("0.00000000000000000000000000000000000001", 1, Rounding::Down, None),
        ("99999999999999999999999999999999999999", i64::MAX, Rounding::Up, Some(1)),
    ] {
        assert_eq!(rate(by).into_amount(amount, rounding), made, "{amount} over {by}");
    }
}

// The value of a number that 128 bits with a sign hold, and none of one of `u128` they do not.
fn signed(value: &Value) -> Option<i128> {
    let whole = Whole::of_value(value)?;
    let size = i128::try_from(whole.size).ok()?;
    Some(if whole.minus { -size } else { size })
}

#[test]
fn whole_numbers_of_a_fixed_size_hold_what_their_bits_hold() {
    let ops = [WholeOp::Add, WholeOp::Sub, WholeOp::Mul, WholeOp::Div, WholeOp::Rem];
    // Every two numbers of 8 bits, against 128.
    for width in [Width::I8, Width::U8] {
        let range = if width == Width::I8 { -128..=127 } else { 0..=255 };
        let of = |n: i128| Fixed::of(width, Whole::of(n)).map(Value::Fixed);
        assert_eq!(of(range.start() - 1), None);
        assert_eq!(of(range.end() + 1), None);
        for x in range.clone() {
            for y in range.clone() {
                let (a, b) = (of(x).expect("held"), of(y).expect("held"));
                for op in ops {
                    let wide = match op {
                        WholeOp::Add => Some(x + y),
                        WholeOp::Sub => Some(x - y),
                        WholeOp::Mul => Some(x * y),
                        WholeOp::Div => x.checked_div(y),
                        _ => x.checked_rem(y),
                    };
                    let given = whole_op(op, &a, &b);
                    assert_eq!(given.as_ref().and_then(signed), wide.filter(|n| range.contains(n)), "{x} {op:?} {y}");
                }
                assert_eq!(a.show().parse::<i128>().ok(), Some(x));
            }
        }
    }
    // The ends of each width.
    for width in Width::ALL {
        let kind = Number::Fixed(width);
        let (least, most) = kind.ends().expect("two");
        let (least, most) = (kind.parse(&least).expect("held"), kind.parse(&most).expect("held"));
        let one = kind.parse("1").expect("held");
        assert_eq!(whole_op(WholeOp::Add, &most, &one), None);
        assert_eq!(whole_op(WholeOp::Sub, &least, &one), None);
        assert_eq!(whole_op(WholeOp::WrappingAdd, &most, &one), Some(least.clone()));
        assert_eq!(one_op(OneOp::Neg, &one).is_some(), width.is_signed());
        assert_eq!(whole_op(WholeOp::Mul, &most, &most), None);
        let bits = i64::try_from(width.bytes()).expect("few") * 8;
        assert_eq!(bits_op(BitsOp::Left, &one, bits), None);
        assert_eq!(bits_op(BitsOp::Left, &one, -1), None);
        assert_eq!(one_op(OneOp::LeadingZeros, &one), Some(Value::Int(bits - 1)));
        assert_eq!(one_op(OneOp::Not, &least), Some(most.clone()));
        let top = bits_op(BitsOp::Left, &one, bits - 1).expect("a shift");
        assert_eq!(bits_op(BitsOp::RotateLeft, &top, 1), Some(one.clone()));
        // `>>` keeps the sign.
        let down = bits_op(BitsOp::Right, &top, bits - 1).expect("a shift");
        assert_eq!(signed(&down), Some(if width.is_signed() { -1 } else { 1 }));
    }
}

#[test]
fn every_number_is_read_from_its_bytes_its_text_and_its_json() {
    let mut draw = Draw(23);
    for _ in 0..5_000 {
        let mut values = vec![Value::Decimal(draw.decimal())];
        for width in Width::ALL {
            values.push(Value::Fixed(Fixed::keep(width, draw.wide().cast_signed())));
        }
        if let Some(n) = Float::of(f64::from_bits(draw.next())) {
            values.push(Value::Float(n));
        }
        for value in values {
            let kind = Number::of_value(&value).expect("a number");
            assert_eq!(decode(&encode(&value).expect("bytes")), Ok(value.clone()));
            assert_eq!(kind.parse(&value.show()), Some(value.clone()), "{}", value.show());
            let line = json_of(&value, &mut |_| Private::Open).line();
            let back = match parse_json(&line).expect("JSON") {
                Json::Int(n) => kind.convert(&Value::Int(n)),
                Json::Number(n) => Float::of(n).map(Value::Float),
                Json::Text(digits) | Json::Digits(digits) => kind.parse(&digits),
                _ => None,
            };
            assert_eq!(back, Some(value), "{line}");
        }
    }
}

#[test]
fn a_number_of_json_a_double_does_not_hold_is_its_digits() {
    let read = |text: &str| parse_json(text).expect("JSON");
    for held in ["0.1", "1e21", "1E-7", "123456789.123456", "0.30000000000000004", "5e-324", "1.7976931348623157e308"] {
        assert!(matches!(read(held), Json::Number(_)), "{held}: {:?}", read(held));
    }
    for whole in ["0", "-0", "1.0", "1e3", "9007199254740991", "0.0e5"] {
        assert!(matches!(read(whole), Json::Int(_)), "{whole}: {:?}", read(whole));
    }
    for past in ["9007199254740993", "9007199254740994", "0.1000000000000000055511151231257827", "1e400", "1e-400"] {
        assert_eq!(read(past), Json::Digits(past.into()));
        assert_eq!(read(past).line(), past);
    }
}

#[test]
fn a_float_is_finite_and_has_one_zero() {
    assert_eq!(Float::of(f64::NAN), None);
    assert_eq!(Float::of(f64::INFINITY), None);
    assert_eq!(Float::of(-0.0).map(|n| n.get().to_bits()), Some(0));
    assert_eq!(Float::parse("-0").map(|n| n.get().to_bits()), Some(0));
    assert_eq!(Float::parse("1e400"), None);
    for wrong in ["", "nan", "inf", "Infinity", "1.", ".5", "+1", "1e", "0x10", "1_0", " 1"] {
        assert_eq!(Float::parse(wrong), None, "{wrong}");
    }
    // The bytes of what is no `Float` are no value.
    for wrong in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.0] {
        assert!(decode(&[&[19][..], &wrong.to_le_bytes()].concat()).is_err());
    }
    assert_eq!(Float::parse("0.125").and_then(|n| n.fixed_text(2)).as_deref(), Some("0.12"));
    assert_eq!(Float::parse("-0.001").and_then(|n| n.fixed_text(2)).as_deref(), Some("0.00"));
}

// The numbers each function is asked of: around its corners, of every size, and drawn.
fn inputs() -> Vec<f64> {
    let mut out: Vec<f64> = [
        0.0, 1e-300, 1e-17, 1e-8, 0.1, 0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 2.5, 3.0, 4.0, 7.0, 10.0, 42.0, 100.0, 709.0,
        1e3, 1e6, 1e15, 1e22, 1e100, 1e300,
    ]
    .into();
    out.extend([std::f64::consts::PI, std::f64::consts::FRAC_PI_2, std::f64::consts::FRAC_PI_4, std::f64::consts::E]);
    let mut draw = Draw(101);
    #[allow(clippy::cast_precision_loss)]
    for scale in [1.0, 10.0, 700.0, 1e9] {
        for _ in 0..12 {
            out.push((draw.next() >> 11) as f64 / (1u64 << 53) as f64 * scale);
        }
    }
    let below: Vec<f64> = out.iter().skip(1).map(|n| -n).collect();
    out.extend(below);
    out
}

#[test]
fn the_functions_of_a_float_give_the_bits_the_suite_keeps() {
    use std::fmt::Write as _;
    let mut record = String::new();
    for op in FloatOp::ALL {
        let two = matches!(op, FloatOp::Pow | FloatOp::Atan2 | FloatOp::Hypot);
        let of = inputs();
        for (at, x) in of.iter().enumerate() {
            // The other of two is the one as far from the end.
            let y = if two { of[(at * 7 + 3) % of.len()] } else { 0.0 };
            let said = Float::of(op.of_these(*x, y)).map_or("none".into(), |n| format!("{:016x}", n.get().to_bits()));
            let other = if two { format!(" {:016x}", y.to_bits()) } else { String::new() };
            let _ = writeln!(record, "{} {:016x}{other} {said}", op.name(), x.to_bits());
        }
    }
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/spec/floats.txt");
    if std::env::var_os("SKELPY_WRITE").is_some() {
        std::fs::write(&path, &record).expect("the record is written");
    }
    let kept = std::fs::read_to_string(&path).expect("the record");
    for (given, kept) in record.lines().zip(kept.lines()) {
        assert_eq!(given, kept);
    }
    assert_eq!(record.lines().count(), kept.lines().count());
}

#[test]
fn the_functions_of_a_float_are_near_the_true_ones() {
    // The system's own, which are within a unit or two of the last digit of the true value.
    let system = |op: FloatOp, x: f64, y: f64| match op {
        FloatOp::Floor => x.floor(),
        FloatOp::Ceil => x.ceil(),
        FloatOp::Trunc => x.trunc(),
        FloatOp::Sqrt => x.sqrt(),
        FloatOp::Cbrt => x.cbrt(),
        FloatOp::Pow => x.powf(y),
        FloatOp::Exp => x.exp(),
        FloatOp::Ln => x.ln(),
        FloatOp::Log2 => x.log2(),
        FloatOp::Log10 => x.log10(),
        FloatOp::Sin => x.sin(),
        FloatOp::Cos => x.cos(),
        FloatOp::Tan => x.tan(),
        FloatOp::Asin => x.asin(),
        FloatOp::Acos => x.acos(),
        FloatOp::Atan => x.atan(),
        FloatOp::Atan2 => x.atan2(y),
        FloatOp::Sinh => x.sinh(),
        FloatOp::Cosh => x.cosh(),
        FloatOp::Tanh => x.tanh(),
        FloatOp::Hypot => x.hypot(y),
    };
    let of = inputs();
    for op in FloatOp::ALL {
        for (at, x) in of.iter().enumerate() {
            let y = of[(at * 7 + 3) % of.len()];
            let (given, true_one) = (Float::of(op.of_these(*x, y)), Float::of(system(*op, *x, y)));
            let (Some(given), Some(true_one)) = (given, true_one) else {
                assert_eq!(given, true_one, "{} of {x} and {y}", op.name());
                continue;
            };
            let (given, true_one) = (given.get(), true_one.get());
            let apart = (given - true_one).abs();
            assert!(apart <= true_one.abs() * 1e-15 + 5e-324 * 4.0, "{} of {x}: {given}, {true_one}", op.name());
        }
    }
}
