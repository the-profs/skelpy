//! The kinds of numbers besides `Int` (docs/design/numbers.md): whole numbers of a fixed size, exact decimals, and
//! `Float`s, with the arithmetic each keeps to. A result a kind does not hold is none here, and stops the effect where
//! it is asked for; nothing is rounded but where the program says how.

// The bits of a number taken in another width are what the casts of this file are for, each where its range is known.
#![allow(
    clippy::cast_lossless,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::unnecessary_cast,
    trivial_numeric_casts
)]

use super::Value;
use super::json::js_number;
use std::cmp::Ordering;
use std::fmt::Write as _;

// The same code over the machine's own number of a width, named `$t`.
macro_rules! of_width {
    ($width:expr, $t:ident => $body:expr) => {
        match $width {
            Width::I8 => {
                type $t = i8;
                $body
            }
            Width::I16 => {
                type $t = i16;
                $body
            }
            Width::I32 => {
                type $t = i32;
                $body
            }
            Width::I128 => {
                type $t = i128;
                $body
            }
            Width::U8 => {
                type $t = u8;
                $body
            }
            Width::U16 => {
                type $t = u16;
                $body
            }
            Width::U32 => {
                type $t = u32;
                $body
            }
            Width::U64 => {
                type $t = u64;
                $body
            }
            Width::U128 => {
                type $t = u128;
                $body
            }
        }
    };
}

/// A kind of number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Number {
    /// `Int`, of 64 bits with its sign.
    Int,
    /// A whole number of a fixed size.
    Fixed(Width),
    /// An exact decimal.
    Decimal,
    /// A `Float`.
    Float,
}

/// The kinds of numbers, as a program names them.
pub const NUMBERS: [&str; 12] =
    ["Int", "i8", "i16", "i32", "i128", "u8", "u16", "u32", "u64", "u128", "Decimal", "Float"];

impl Number {
    /// The kind a program names.
    #[must_use]
    pub fn of(name: &str) -> Option<Number> {
        Some(match name {
            "Int" => Number::Int,
            "Decimal" => Number::Decimal,
            "Float" => Number::Float,
            _ => Number::Fixed(Width::of(name)?),
        })
    }

    /// The kind of a value that is a number.
    #[must_use]
    pub fn of_value(value: &Value) -> Option<Number> {
        Some(match value {
            Value::Int(_) => Number::Int,
            Value::Fixed(n) => Number::Fixed(n.width),
            Value::Decimal(_) => Number::Decimal,
            Value::Float(_) => Number::Float,
            _ => return None,
        })
    }

    /// Its name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Number::Int => "Int",
            Number::Fixed(width) => width.name(),
            Number::Decimal => "Decimal",
            Number::Float => "Float",
        }
    }

    /// Whether it holds whole numbers only.
    #[must_use]
    pub fn is_whole(self) -> bool {
        matches!(self, Number::Int | Number::Fixed(_))
    }

    /// The least and the largest of a kind of whole numbers.
    #[must_use]
    pub fn ends(self) -> Option<(String, String)> {
        match self {
            Number::Int => Some((i64::MIN.to_string(), i64::MAX.to_string())),
            Number::Fixed(width) => Some(of_width!(width, T => (T::MIN.to_string(), T::MAX.to_string()))),
            Number::Decimal | Number::Float => None,
        }
    }

    /// What it holds, as a mistake says it.
    #[must_use]
    pub fn range(self) -> String {
        match self.ends() {
            Some((least, most)) => format!("{least} to {most}"),
            None if self == Number::Decimal => format!("up to {DIGITS} digits"),
            None => "finite numbers up to about 1.8e308".into(),
        }
    }

    /// Its zero.
    #[must_use]
    pub fn zero(self) -> Value {
        match self {
            Number::Int => Value::Int(0),
            Number::Fixed(width) => Value::Fixed(Fixed::keep(width, 0)),
            Number::Decimal => Value::Decimal(Decimal::ZERO),
            Number::Float => Value::Float(Float::ZERO),
        }
    }

    /// The value of this kind a text writes, as a program writes a number without `_`: digits, with a minus before
    /// them; for a `Decimal` and a `Float` a point and digits after it; and for a `Float` an exponent. None for
    /// anything else, and for a number the kind does not hold.
    #[must_use]
    pub fn parse(self, text: &str) -> Option<Value> {
        match self {
            Number::Decimal => Decimal::parse(text).map(Value::Decimal),
            Number::Float => Float::parse(text).map(Value::Float),
            _ => self.parse_in(text, 10),
        }
    }

    /// The whole number of this kind that a text writes in a base from 2 to 36, whose digits after 9 are letters, large
    /// or small, `ff`, with a minus before them.
    #[must_use]
    pub fn parse_in(self, text: &str, base: u32) -> Option<Value> {
        let digits = text.strip_prefix('-').unwrap_or(text);
        // The digits of 128 bits in base 2, which zeros before a number are of, as a person may type them.
        if digits.len() > 128 || !digits.chars().all(|digit| digit.is_digit(base)) {
            return None;
        }
        self.of_whole(Whole { minus: digits.len() < text.len(), size: u128::from_str_radix(digits, base).ok()? })
    }

    /// The value of this kind that a number written in any form is, `1.5e3` or `1500.0`, when the kind holds it; the
    /// nearest for a `Float`.
    #[must_use]
    pub fn read(self, digits: &str) -> Option<Value> {
        // Nearly every number is written as its kind writes it.
        self.parse(digits).or_else(|| self.parse(&written_out(digits)?))
    }

    /// A whole number in this kind, when it holds it; the nearest for a `Float`.
    #[must_use]
    pub fn of_whole(self, n: Whole) -> Option<Value> {
        match self {
            Number::Int => n.signed().and_then(|n| i64::try_from(n).ok()).map(Value::Int),
            Number::Fixed(width) => Fixed::of(width, n).map(Value::Fixed),
            Number::Decimal => Decimal::made(n.minus, n.size, 0).map(Value::Decimal),
            Number::Float => {
                let size = n.size as f64;
                Float::of(if n.minus { -size } else { size }).map(Value::Float)
            }
        }
    }

    /// A number in this kind, `K.of(x)`: itself when the kind holds it, the nearest for a `Float`, and none when the
    /// kind does not hold it. A `Float` in a `Decimal` is the number it is shown as.
    #[must_use]
    pub fn convert(self, value: &Value) -> Option<Value> {
        if let Some(whole) = Whole::of_value(value) {
            return self.of_whole(whole);
        }
        match (value, self) {
            (Value::Decimal(n), Number::Float) => n.to_float().map(Value::Float),
            (Value::Float(n), Number::Float) => Some(Value::Float(*n)),
            (Value::Decimal(n), Number::Decimal) => Some(Value::Decimal(*n)),
            (Value::Float(n), Number::Decimal) => Decimal::of_float(*n).map(Value::Decimal),
            (Value::Decimal(n), _) => self.of_whole(n.whole()?),
            (Value::Float(n), _) => self.of_whole(n.whole()?),
            _ => None,
        }
    }

    /// The bits of a whole number that fit in this kind, `K.wrap(x)`; none of a number that is not whole, and for a
    /// kind that is not.
    #[must_use]
    pub fn wrap(self, value: &Value) -> Option<Value> {
        let bits = Whole::of_value(value)?.bits();
        match self {
            Number::Int => Some(Value::Int(bits as i64)),
            Number::Fixed(width) => Some(Value::Fixed(Fixed::keep(width, bits))),
            _ => None,
        }
    }
}

/// A kind after its article, `an Int`, `a u8`.
#[must_use]
pub fn an(kind: Number) -> String {
    let name = kind.name();
    format!("{} {name}", if name.starts_with(['I', 'i']) { "an" } else { "a" })
}

/// A number written out, without an exponent and without the zeros that change nothing: `1.50e3` is `1500`. None for a
/// text that is no number, and for one of more zeros than any kind reads.
#[must_use]
pub fn written_out(text: &str) -> Option<String> {
    const MOST: i64 = 400;
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let bare = text.strip_prefix('-').unwrap_or(text);
    let (number, power) = match bare.split_once(['e', 'E']) {
        Some((number, power)) => (number, power.parse::<i64>().ok().filter(|power| power.abs() <= MOST)?),
        None => (bare, 0),
    };
    let (whole, part) = match number.split_once('.') {
        Some((whole, part)) if digits(part) => (whole, part),
        Some(_) => return None,
        None => (number, ""),
    };
    if !digits(whole) {
        return None;
    }
    let mut all = format!("{whole}{part}");
    // Where the point is among the digits, with zeros put where it is past one of their ends.
    let mut point = i64::try_from(whole.len()).ok()? + power;
    if point < 0 {
        all.insert_str(0, &"0".repeat(usize::try_from(-point).ok()?));
        point = 0;
    }
    let point = usize::try_from(point).ok()?;
    if point > all.len() {
        all.push_str(&"0".repeat(point - all.len()));
    }
    let (whole, part) = all.split_at(point);
    let (whole, part) = (whole.trim_start_matches('0'), part.trim_end_matches('0'));
    let sign = if bare.len() < text.len() && !(whole.is_empty() && part.is_empty()) { "-" } else { "" };
    let whole = if whole.is_empty() { "0" } else { whole };
    Some(if part.is_empty() { format!("{sign}{whole}") } else { format!("{sign}{whole}.{part}") })
}

/// A whole number of any kind: its size and its sign.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Whole {
    /// Whether it is below zero.
    pub minus: bool,
    /// Its size.
    pub size: u128,
}

impl Whole {
    /// A number with a sign.
    #[must_use]
    pub fn of(n: i128) -> Whole {
        Whole { minus: n < 0, size: n.unsigned_abs() }
    }

    /// The whole number a value of a kind of whole numbers is.
    #[must_use]
    pub fn of_value(value: &Value) -> Option<Whole> {
        match value {
            Value::Int(n) => Some(Whole::of(i128::from(*n))),
            Value::Fixed(n) => Some(n.whole()),
            _ => None,
        }
    }

    /// The number with its sign, when 128 bits hold them both.
    #[must_use]
    pub fn signed(self) -> Option<i128> {
        if self.minus { 0i128.checked_sub_unsigned(self.size) } else { i128::try_from(self.size).ok() }
    }

    /// Its digits in a base from 2 to 36, those after 9 small letters: 255 in base 16 as `ff`.
    #[must_use]
    pub fn in_base(self, base: u32) -> String {
        let (mut left, mut digits) = (self.size, Vec::new());
        while left > 0 || digits.is_empty() {
            digits.push(char::from_digit((left % u128::from(base)) as u32, base).unwrap_or_default());
            left /= u128::from(base);
        }
        digits.extend(self.minus.then_some('-'));
        digits.into_iter().rev().collect()
    }

    // Its 128 bits in two's complement.
    fn bits(self) -> i128 {
        let bits = self.size as i128;
        if self.minus { bits.wrapping_neg() } else { bits }
    }
}

/// The size of a whole number of a fixed size, and whether it has a sign.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Width {
    /// 8 bits with a sign.
    I8,
    /// 16 bits with a sign.
    I16,
    /// 32 bits with a sign.
    I32,
    /// 128 bits with a sign.
    I128,
    /// 8 bits.
    U8,
    /// 16 bits.
    U16,
    /// 32 bits.
    U32,
    /// 64 bits.
    U64,
    /// 128 bits.
    U128,
}

impl Width {
    /// Each of them.
    pub const ALL: [Width; 9] =
        [Width::I8, Width::I16, Width::I32, Width::I128, Width::U8, Width::U16, Width::U32, Width::U64, Width::U128];

    /// The width a program names, `u8`.
    #[must_use]
    pub fn of(name: &str) -> Option<Width> {
        Width::ALL.into_iter().find(|width| width.name() == name)
    }

    /// Its name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Width::I8 => "i8",
            Width::I16 => "i16",
            Width::I32 => "i32",
            Width::I128 => "i128",
            Width::U8 => "u8",
            Width::U16 => "u16",
            Width::U32 => "u32",
            Width::U64 => "u64",
            Width::U128 => "u128",
        }
    }

    /// How many bytes it has.
    #[must_use]
    pub fn bytes(self) -> usize {
        of_width!(self, T => size_of::<T>())
    }

    /// Whether it has a sign.
    #[must_use]
    pub fn is_signed(self) -> bool {
        matches!(self, Width::I8 | Width::I16 | Width::I32 | Width::I128)
    }

    /// The byte that says it in the bytes of a value: how many bytes it has, and 128 more without a sign.
    #[must_use]
    pub fn code(self) -> u8 {
        let bytes = self.bytes() as u8;
        if self.is_signed() { bytes } else { bytes | 0x80 }
    }

    /// The width a byte says.
    #[must_use]
    pub fn of_code(code: u8) -> Option<Width> {
        Width::ALL.into_iter().find(|width| width.code() == code)
    }
}

/// A whole number of a fixed size. Its bytes are kept apart, so that a value holding one stays three words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fixed {
    // 128 bits, little-endian: the number with its sign carried up, or with zeros above it.
    bits: [u8; 16],
    width: Width,
}

impl Fixed {
    /// Its width.
    #[must_use]
    pub fn width(&self) -> Width {
        self.width
    }

    /// A whole number in a width, when the width holds it.
    #[must_use]
    pub fn of(width: Width, n: Whole) -> Option<Fixed> {
        let kept = Fixed::keep(width, n.bits());
        (kept.whole() == n).then_some(kept)
    }

    /// The bits of a number that fit in a width.
    #[must_use]
    pub fn keep(width: Width, n: i128) -> Fixed {
        let bits = of_width!(width, T => (n as T) as i128);
        Fixed { bits: bits.to_le_bytes(), width }
    }

    // Its 128 bits.
    fn raw(&self) -> i128 {
        i128::from_le_bytes(self.bits)
    }

    /// The number, when its width is of 32 bits or fewer, which 64 bits hold with room for what is worked out of two.
    #[must_use]
    #[inline]
    pub fn small(&self) -> Option<i64> {
        use Width::{I8, I16, I32, U8, U16, U32};
        matches!(self.width, I8 | I16 | I32 | U8 | U16 | U32).then(|| self.raw() as i64)
    }

    /// A number in a width of 32 bits or fewer, when the width holds it.
    #[must_use]
    #[inline]
    pub fn of_small(width: Width, n: i64) -> Option<Fixed> {
        let held = match width {
            Width::I8 => i8::try_from(n).is_ok(),
            Width::I16 => i16::try_from(n).is_ok(),
            Width::I32 => i32::try_from(n).is_ok(),
            Width::U8 => u8::try_from(n).is_ok(),
            Width::U16 => u16::try_from(n).is_ok(),
            Width::U32 => u32::try_from(n).is_ok(),
            Width::I128 | Width::U64 | Width::U128 => false,
        };
        held.then(|| Fixed { bits: i128::from(n).to_le_bytes(), width })
    }

    /// The number.
    #[must_use]
    pub fn whole(&self) -> Whole {
        if self.width == Width::U128 { Whole { minus: false, size: self.raw() as u128 } } else { Whole::of(self.raw()) }
    }

    /// Its bytes, as many as its width has, little-endian.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bits[..self.width.bytes()]
    }

    /// The number these bytes are, as many as the width has.
    #[must_use]
    pub fn of_bytes(width: Width, bytes: &[u8]) -> Option<Fixed> {
        if bytes.len() != width.bytes() {
            return None;
        }
        let mut bits = [0; 16];
        bits[..bytes.len()].copy_from_slice(bytes);
        Some(Fixed::keep(width, i128::from_le_bytes(bits)))
    }

    /// The number as a program writes it.
    #[must_use]
    pub fn show(&self) -> String {
        if self.width == Width::U128 { u128::from_le_bytes(self.bits).to_string() } else { self.raw().to_string() }
    }
}

impl Ord for Fixed {
    // Two of one width by their value, which are the two a program compares.
    fn cmp(&self, other: &Fixed) -> Ordering {
        self.width.cmp(&other.width).then_with(|| {
            if self.width == Width::U128 {
                u128::from_le_bytes(self.bits).cmp(&u128::from_le_bytes(other.bits))
            } else {
                self.raw().cmp(&other.raw())
            }
        })
    }
}

impl PartialOrd for Fixed {
    fn partial_cmp(&self, other: &Fixed) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// What two whole numbers of one kind are asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WholeOp {
    /// `+`.
    Add,
    /// `-`.
    Sub,
    /// `*`.
    Mul,
    /// `/`, toward zero.
    Div,
    /// `%`, with the sign of the left side.
    Rem,
    /// `&`.
    And,
    /// `|`.
    Or,
    /// `^`.
    Xor,
    /// `wrapping_add`.
    WrappingAdd,
    /// `wrapping_sub`.
    WrappingSub,
    /// `wrapping_mul`.
    WrappingMul,
}

/// What one whole number is asked for with a count of bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BitsOp {
    /// `<<`, whose bits past the end go.
    Left,
    /// `>>`, which keeps the sign.
    Right,
    /// `rotate_left`.
    RotateLeft,
    /// `rotate_right`.
    RotateRight,
}

/// What one whole number is asked for alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OneOp {
    /// `-`.
    Neg,
    /// `~`.
    Not,
    /// `abs`.
    Abs,
    /// `count_ones`, an `Int`.
    CountOnes,
    /// `leading_zeros`, an `Int`.
    LeadingZeros,
    /// `trailing_zeros`, an `Int`.
    TrailingZeros,
}

// The operators over the machine's own number of a kind.
macro_rules! whole_op {
    ($op:expr, $x:expr, $y:expr) => {{
        let (x, y) = ($x, $y);
        match $op {
            WholeOp::Add => x.checked_add(y),
            WholeOp::Sub => x.checked_sub(y),
            WholeOp::Mul => x.checked_mul(y),
            WholeOp::Div => x.checked_div(y),
            // The remainder of the least number by -1 is 0, though its quotient is not held.
            WholeOp::Rem => (y != 0).then(|| x.wrapping_rem(y)),
            WholeOp::And => Some(x & y),
            WholeOp::Or => Some(x | y),
            WholeOp::Xor => Some(x ^ y),
            WholeOp::WrappingAdd => Some(x.wrapping_add(y)),
            WholeOp::WrappingSub => Some(x.wrapping_sub(y)),
            WholeOp::WrappingMul => Some(x.wrapping_mul(y)),
        }
    }};
}

macro_rules! bits_op {
    ($op:expr, $x:expr, $n:expr) => {{
        let (x, n) = ($x, $n);
        match $op {
            BitsOp::Left => x << n,
            BitsOp::Right => x >> n,
            BitsOp::RotateLeft => x.rotate_left(n),
            BitsOp::RotateRight => x.rotate_right(n),
        }
    }};
}

/// An operator of two whole numbers of one kind; none when they are not, when the kind does not hold the result, and
/// for a division by zero.
#[must_use]
pub fn whole_op(op: WholeOp, left: &Value, right: &Value) -> Option<Value> {
    match (left, right) {
        (Value::Int(x), Value::Int(y)) => whole_op!(op, *x, *y).map(Value::Int),
        (Value::Fixed(x), Value::Fixed(y)) if x.width == y.width => {
            let width = x.width;
            let n = of_width!(width, T => whole_op!(op, x.raw() as T, y.raw() as T).map(|n| n as i128))?;
            Some(Value::Fixed(Fixed { bits: n.to_le_bytes(), width }))
        }
        _ => None,
    }
}

/// How many bits a whole number of the value's kind has.
#[must_use]
pub fn bits_of(value: &Value) -> Option<u32> {
    match value {
        Value::Int(_) => Some(64),
        Value::Fixed(n) => Some(n.width.bytes() as u32 * 8),
        _ => None,
    }
}

/// An operator of a whole number and a count of bits; none when the count is not from 0 to one less than the bits.
#[must_use]
pub fn bits_op(op: BitsOp, a: &Value, count: i64) -> Option<Value> {
    let count = u32::try_from(count).ok().filter(|count| Some(*count) < bits_of(a))?;
    match a {
        Value::Int(x) => Some(Value::Int(bits_op!(op, *x, count))),
        Value::Fixed(x) => {
            let n = of_width!(x.width, T => bits_op!(op, x.raw() as T, count) as i128);
            Some(Value::Fixed(Fixed { bits: n.to_le_bytes(), width: x.width }))
        }
        _ => None,
    }
}

/// An operator of one whole number; none when its kind does not hold the result.
#[must_use]
pub fn one_op(op: OneOp, a: &Value) -> Option<Value> {
    if let (OneOp::Neg, Value::Int(n)) = (op, a) {
        return n.checked_neg().map(Value::Int);
    }
    let zero = Number::of_value(a).filter(|kind| kind.is_whole())?.zero();
    match op {
        OneOp::Neg => whole_op(WholeOp::Sub, &zero, a),
        OneOp::Abs => {
            if Whole::of_value(a)?.minus {
                whole_op(WholeOp::Sub, &zero, a)
            } else {
                Some(a.clone())
            }
        }
        OneOp::Not | OneOp::CountOnes | OneOp::LeadingZeros | OneOp::TrailingZeros => match a {
            Value::Int(n) => Some(Value::Int(match op {
                OneOp::Not => !n,
                OneOp::CountOnes => i64::from(n.count_ones()),
                OneOp::LeadingZeros => i64::from(n.leading_zeros()),
                _ => i64::from(n.trailing_zeros()),
            })),
            Value::Fixed(n) if op == OneOp::Not => Some(Value::Fixed(Fixed::keep(n.width, !n.raw()))),
            Value::Fixed(n) => {
                let count = of_width!(n.width, T => {
                    let bits = n.raw() as T;
                    match op {
                        OneOp::CountOnes => bits.count_ones(),
                        OneOp::LeadingZeros => bits.leading_zeros(),
                        _ => bits.trailing_zeros(),
                    }
                });
                Some(Value::Int(i64::from(count)))
            }
            _ => None,
        },
    }
}

/// How a number is rounded where a program says how: to the nearer, and the even one when halfway; to the nearer, and
/// away from zero when halfway; toward zero; away from zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rounding {
    /// `half_even`.
    HalfEven,
    /// `half_up`.
    HalfUp,
    /// `down`.
    Down,
    /// `up`.
    Up,
}

/// The roundings, as a program names them.
pub const ROUNDINGS: [&str; 4] = ["half_even", "half_up", "down", "up"];

impl Rounding {
    /// The rounding a program names.
    #[must_use]
    pub fn of(name: &str) -> Option<Rounding> {
        Some(match name {
            "half_even" => Rounding::HalfEven,
            "half_up" => Rounding::HalfUp,
            "down" => Rounding::Down,
            "up" => Rounding::Up,
            _ => return None,
        })
    }

    // Whether a size whose last unit is odd or not, with something left over, goes up by one; `half` is what is left
    // over against a half.
    fn goes_up(self, odd: bool, half: Ordering) -> bool {
        match self {
            Rounding::Down => false,
            Rounding::Up => true,
            Rounding::HalfUp => half.is_ge(),
            Rounding::HalfEven => half.is_gt() || (half.is_eq() && odd),
        }
    }
}

/// How many digits a `Decimal` has at most, and how many of them after the point.
pub const DIGITS: u32 = 38;

// One more than the largest size of a `Decimal`'s digits.
const LIMIT: u128 = ten_to(DIGITS);

// Ten to each power up to the digits of a `Decimal`.
const fn ten_to(zeros: u32) -> u128 {
    const TENS: [u128; DIGITS as usize + 1] = {
        let mut tens = [1; DIGITS as usize + 1];
        let mut at = 1;
        while at < tens.len() {
            tens[at] = tens[at - 1] * 10;
            at += 1;
        }
        tens
    };
    TENS[zeros as usize]
}

/// An exact decimal: a whole number of units, each a power of ten below one. It has one form, without zeros at its
/// end after the point, so two equal numbers are the same bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decimal {
    // The units, with their sign, little-endian: kept apart, so that a value holding one stays three words.
    units: [u8; 16],
    // How many digits are after the point.
    scale: u8,
}

impl Decimal {
    /// Zero.
    pub const ZERO: Decimal = Decimal { units: [0; 16], scale: 0 };

    /// Its units, a whole number, and how many digits of it are after the point.
    #[must_use]
    pub fn parts(&self) -> (i128, u8) {
        (i128::from_le_bytes(self.units), self.scale)
    }

    /// The decimal of these parts, when they are its one form.
    #[must_use]
    pub fn of_parts(units: i128, scale: u8) -> Option<Decimal> {
        let made = Decimal::made(units < 0, units.unsigned_abs(), u32::from(scale))?;
        (made.scale == scale).then_some(made)
    }

    // The decimal of a size and a scale in its one form, when it holds it.
    fn made(minus: bool, size: u128, scale: u32) -> Option<Decimal> {
        if size == 0 {
            return Some(Decimal::ZERO);
        }
        let (size, scale) = without_zeros(size, scale);
        if size >= LIMIT || scale > DIGITS {
            return None;
        }
        let units = i128::try_from(size).ok()?;
        let units = if minus { -units } else { units };
        Some(Decimal { units: units.to_le_bytes(), scale: u8::try_from(scale).ok()? })
    }

    // The decimal of a wide size, whose zeros at the end go first.
    fn made_wide(minus: bool, mut size: Wide, mut scale: u32) -> Option<Decimal> {
        while scale > 0 && size.high != 0 {
            let (tenth, left) = size.div_rem(Wide::of(10));
            if left != Wide::ZERO {
                return None;
            }
            (size, scale) = (tenth, scale - 1);
        }
        if size.high != 0 { None } else { Decimal::made(minus, size.low, scale) }
    }

    fn sign(&self) -> (bool, u128) {
        let units = i128::from_le_bytes(self.units);
        (units < 0, units.unsigned_abs())
    }

    // The whole number it is, when nothing is after its point.
    fn whole(&self) -> Option<Whole> {
        let (minus, size) = self.sign();
        (self.scale == 0).then_some(Whole { minus, size })
    }

    /// The decimal a text writes, `-12.50`: digits, and a point with digits on both its sides.
    #[must_use]
    pub fn parse(text: &str) -> Option<Decimal> {
        let digits = text.strip_prefix('-').unwrap_or(text);
        let (whole, part) = digits.split_once('.').unwrap_or((digits, "0"));
        if whole.is_empty() || part.is_empty() || !whole.bytes().chain(part.bytes()).all(|b| b.is_ascii_digit()) {
            return None;
        }
        let (whole, part) = (whole.trim_start_matches('0'), part.trim_end_matches('0'));
        if whole.len() + part.len() > DIGITS as usize {
            return None;
        }
        // Digits that a u64 holds are added up in one, and those of a longer number in a u128, which is slower.
        let all = whole.bytes().chain(part.bytes()).map(|b| b - b'0');
        let size = if whole.len() + part.len() < 20 {
            all.fold(0u64, |size, digit| size * 10 + u64::from(digit)).into()
        } else {
            all.fold(0u128, |size, digit| size * 10 + u128::from(digit))
        };
        Decimal::made(digits.len() < text.len(), size, u32::try_from(part.len()).ok()?)
    }

    /// The decimal a `Float` is shown as: its shortest digits that read back to it.
    #[must_use]
    pub fn of_float(n: Float) -> Option<Decimal> {
        let shown = format!("{:e}", n.get().abs());
        let (digits, exponent) = shown.split_once('e')?;
        let (whole, part) = digits.split_once('.').unwrap_or((digits, ""));
        let size: u128 = format!("{whole}{part}").parse().ok()?;
        let scale = i64::try_from(part.len()).ok()? - exponent.parse::<i64>().ok()?;
        if scale >= 0 {
            return Decimal::made(n.get() < 0.0, size, u32::try_from(scale).ok()?);
        }
        let zeros = 10u128.checked_pow(u32::try_from(-scale).ok()?)?;
        Decimal::made(n.get() < 0.0, size.checked_mul(zeros)?, 0)
    }

    /// The `Float` nearest to it.
    #[must_use]
    pub fn to_float(&self) -> Option<Float> {
        // The powers of ten a `Float` holds to the last digit, and the largest whole number below which it holds them all.
        const HELD: u8 = 22;
        const WHOLE: u128 = 1 << 53;
        let (minus, size) = self.sign();
        if size > WHOLE || self.scale > HELD {
            return Float::parse(&self.show());
        }
        // Two numbers it holds divided are the nearest to what they give.
        #[allow(clippy::cast_precision_loss)]
        let n = size as f64 / ten_to(u32::from(self.scale)) as f64;
        Float::of(if minus { -n } else { n })
    }

    /// Two decimals added.
    #[must_use]
    pub fn add(&self, other: &Decimal) -> Option<Decimal> {
        let (a, b) = if self.scale >= other.scale { (self, other) } else { (other, self) };
        let ((x_minus, x), (y_minus, y)) = (a.sign(), b.sign());
        // A number with fewer digits after its point that does not fit when it is given as many has more digits than a
        // result holds, whose last one is not a zero.
        let y = y.checked_mul(ten_to(u32::from(a.scale - b.scale)))?;
        let (minus, size) = match (x_minus == y_minus, x.cmp(&y)) {
            (true, _) => (x_minus, x.checked_add(y)?),
            (false, Ordering::Less) => (y_minus, y - x),
            (false, _) => (x_minus, x - y),
        };
        Decimal::made(minus, size, u32::from(a.scale))
    }

    /// The number with its sign turned.
    #[must_use]
    pub fn neg(&self) -> Decimal {
        Decimal { units: (-i128::from_le_bytes(self.units)).to_le_bytes(), scale: self.scale }
    }

    /// Its size without its sign.
    #[must_use]
    pub fn abs(&self) -> Decimal {
        if self.sign().0 { self.neg() } else { *self }
    }

    /// Two decimals multiplied.
    #[must_use]
    pub fn mul(&self, other: &Decimal) -> Option<Decimal> {
        let ((x_minus, x), (y_minus, y)) = (self.sign(), other.sign());
        let (minus, scale) = (x_minus != y_minus, u32::from(self.scale) + u32::from(other.scale));
        match x.checked_mul(y) {
            Some(size) => Decimal::made(minus, size, scale),
            None => Decimal::made_wide(minus, Wide::product(x, y), scale),
        }
    }

    /// One divided by another, with this many digits after the point; none by zero.
    #[must_use]
    pub fn divide(&self, by: &Decimal, places: u32, rounding: Rounding) -> Option<Decimal> {
        let ((x_minus, x), (y_minus, y)) = (self.sign(), by.sign());
        if y == 0 || places > DIGITS {
            return None;
        }
        // The units of the result are x / y with the powers of ten of the three points.
        let up = places + u32::from(by.scale);
        let down = u32::from(self.scale);
        // 38 digits and 38 zeros do not go past 256 bits.
        let (d, zeros) = (Wide::product(y, ten_to(down.saturating_sub(up))), up.saturating_sub(down));
        let first = zeros.min(DIGITS);
        let n = Wide::product(x, ten_to(first));
        if let Some(n) = n.with_zeros(zeros - first) {
            return Decimal::made_wide(x_minus != y_minus, rounded(n, d, rounding)?, places);
        }
        // What fills 256 bits over at most 38 digits has more digits than a decimal holds, so the result is held only when
        // it is exact with as many zeros as they hold, and its digits end in zeros.
        let (n, more) = (1..zeros - first).rev().find_map(|more| Some((n.with_zeros(more)?, more))).unwrap_or((n, 0));
        let (size, left) = n.div_rem(d);
        let places = places.checked_sub(zeros - first - more)?;
        if left == Wide::ZERO { Decimal::made_wide(x_minus != y_minus, size, places) } else { None }
    }

    /// The number with this many digits after the point.
    #[must_use]
    pub fn round(&self, places: u32, rounding: Rounding) -> Option<Decimal> {
        if u32::from(self.scale) <= places {
            return (places <= DIGITS).then_some(*self);
        }
        let one = Decimal { units: 1i128.to_le_bytes(), scale: 0 };
        self.divide(&one, places, rounding)
    }

    /// A whole number of the smallest units of an amount times it, over 1 or, for a share in hundredths, 100, rounded to
    /// one of them.
    #[must_use]
    pub fn of_amount(&self, amount: i64, over: u64, rounding: Rounding) -> Option<i64> {
        let (minus, size) = self.sign();
        let size = rounded(
            Wide::product(u128::from(amount.unsigned_abs()), size),
            Wide::product(ten_to(u32::from(self.scale)), u128::from(over)),
            rounding,
        )
        .filter(|size| size.high == 0)?
        .low;
        i64::try_from(Whole { minus: minus != (amount < 0), size }.signed()?).ok()
    }

    /// A whole number of the smallest units of an amount over it, rounded to one of them; none over zero.
    #[must_use]
    pub fn into_amount(&self, amount: i64, rounding: Rounding) -> Option<i64> {
        let (minus, size) = self.sign();
        if size == 0 {
            return None;
        }
        let units = Wide::product(u128::from(amount.unsigned_abs()), ten_to(u32::from(self.scale)));
        let size = rounded(units, Wide { high: 0, low: size }, rounding).filter(|size| size.high == 0)?.low;
        i64::try_from(Whole { minus: minus != (amount < 0), size }.signed()?).ok()
    }

    /// The number as a program writes it, `-12.5`.
    #[must_use]
    pub fn show(&self) -> String {
        self.fixed(u32::from(self.scale))
    }

    /// The number with exactly this many digits after its point, zeros at the end, when it has no more.
    fn fixed(&self, places: u32) -> String {
        let (minus, size) = self.sign();
        let (scale, places) = (usize::from(self.scale), places as usize);
        let one = ten_to(u32::from(self.scale));
        // Two numbers that a u64 holds, as nearly all are, are divided and written several times faster than in a u128.
        let (whole, part) = match (u64::try_from(size), u64::try_from(one)) {
            (Ok(size), Ok(one)) => (u128::from(size / one), u128::from(size % one)),
            _ => (size / one, size % one),
        };
        let mut out = String::with_capacity(places + 24);
        if minus {
            out.push('-');
        }
        let _ = write!(out, "{whole}");
        if places > 0 {
            out.push('.');
        }
        if scale > 0 {
            let _ = write!(out, "{part:0scale$}");
        }
        out.extend(std::iter::repeat_n('0', places.saturating_sub(scale)));
        out
    }

    /// The number rounded, to the even one at a half, and with exactly this many digits after its point.
    #[must_use]
    pub fn fixed_text(&self, places: u32) -> Option<String> {
        Some(self.round(places, Rounding::HalfEven)?.fixed(places))
    }
}

/// A number written in digits, with a text between each two groups of three of those before its point, and another in the
/// place of the point: `-1234567.50` as `-1.234.567,50`.
#[must_use]
pub fn grouped(number: &str, by: &str, point: &str) -> String {
    let (whole, part) = number.split_once('.').map_or((number, None), |(whole, part)| (whole, Some(part)));
    let digits = whole.trim_start_matches('-');
    let mut out = String::with_capacity(number.len() + digits.len() / 3 * by.len() + point.len());
    out.push_str(&whole[..whole.len() - digits.len()]);
    for (at, digit) in digits.char_indices() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push_str(by);
        }
        out.push(digit);
    }
    if let Some(part) = part {
        out.extend([point, part]);
    }
    out
}

impl Ord for Decimal {
    // By their value.
    fn cmp(&self, other: &Decimal) -> Ordering {
        if self.scale == other.scale {
            return i128::from_le_bytes(self.units).cmp(&i128::from_le_bytes(other.units));
        }
        let ((x_minus, x), (y_minus, y)) = (self.sign(), other.sign());
        if x_minus != y_minus {
            return y_minus.cmp(&x_minus);
        }
        let most = self.scale.max(other.scale);
        let sized = |size: u128, scale: u8| Wide::product(size, ten_to(u32::from(most - scale)));
        let held = sized(x, self.scale).cmp(&sized(y, other.scale));
        if x_minus { held.reverse() } else { held }
    }
}

impl PartialOrd for Decimal {
    fn partial_cmp(&self, other: &Decimal) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

// A size, above zero, and its digits after the point, without the zeros at their end.
fn without_zeros(mut size: u128, mut scale: u32) -> (u128, u32) {
    // Most sizes end with no zero, or with one, and are of 64 bits, which are divided by a number known here in the time
    // of a multiplication.
    if let Ok(mut small) = u64::try_from(size) {
        while scale > 0 && small.is_multiple_of(10) {
            (small, scale) = (small / 10, scale - 1);
        }
        return (u128::from(small), scale);
    }
    // Ten to a power has as many zeros at its end in bits.
    let mut most = scale.min(size.trailing_zeros());
    let mut many = 16;
    while many > 0 {
        if many <= most && size.is_multiple_of(ten_to(many)) {
            size /= ten_to(many);
            most -= many;
            scale -= many;
        } else {
            many /= 2;
        }
    }
    (size, scale)
}

// A size divided by another, rounded as it says, when 256 bits hold the result.
fn rounded(n: Wide, d: Wide, rounding: Rounding) -> Option<Wide> {
    let (size, left) = n.div_rem(d);
    if left == Wide::ZERO {
        return Some(size);
    }
    // What is left over against a half is it against the rest of the divisor, which goes past no bits.
    let half = left.cmp(&d.less(left));
    if !rounding.goes_up(size.low % 2 == 1, half) {
        return Some(size);
    }
    let (low, carried) = size.low.overflowing_add(1);
    Some(Wide { high: size.high.checked_add(u128::from(carried))?, low })
}

/// A size of 256 bits, which the product of two decimals and a division need on their way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Wide {
    high: u128,
    low: u128,
}

impl Wide {
    const ZERO: Wide = Wide { high: 0, low: 0 };

    fn of(low: u128) -> Wide {
        Wide { high: 0, low }
    }

    fn product(a: u128, b: u128) -> Wide {
        const HALF: u128 = (1 << 64) - 1;
        if let Some(low) = a.checked_mul(b) {
            return Wide::of(low);
        }
        let (a_high, a_low, b_high, b_low) = (a >> 64, a & HALF, b >> 64, b & HALF);
        let low = a_low * b_low;
        let first = a_high * b_low + (low >> 64);
        let second = a_low * b_high + (first & HALF);
        Wide { high: a_high * b_high + (first >> 64) + (second >> 64), low: (second << 64) | (low & HALF) }
    }

    // This size with so many zeros after it, at most `DIGITS`, when 256 bits hold it.
    fn with_zeros(self, zeros: u32) -> Option<Wide> {
        let ten = ten_to(zeros);
        let low = Wide::product(self.low, ten);
        Some(Wide { high: self.high.checked_mul(ten)?.checked_add(low.high)?, low: low.low })
    }

    // This size less another that is no larger.
    fn less(self, other: Wide) -> Wide {
        let (low, borrowed) = self.low.overflowing_sub(other.low);
        Wide { high: self.high - other.high - u128::from(borrowed), low }
    }

    // Its 64 bits after another, from the lowest.
    fn words(self) -> [u64; 4] {
        [self.low as u64, (self.low >> 64) as u64, self.high as u64, (self.high >> 64) as u64]
    }

    fn of_words([a, b, c, d]: [u64; 4]) -> Wide {
        let two = |low: u64, high: u64| u128::from(low) | u128::from(high) << 64;
        Wide { high: two(c, d), low: two(a, b) }
    }

    fn div_rem(self, by: Wide) -> (Wide, Wide) {
        if self.high == 0 && by.high == 0 {
            return (Wide::of(self.low / by.low), Wide::of(self.low % by.low));
        }
        if self < by {
            return (Wide::ZERO, self);
        }
        // By a divisor of 64 bits, as ten and most of those a program writes are, 64 bits after another.
        if by.high == 0
            && let Ok(small) = u64::try_from(by.low)
        {
            const HALF: u128 = (1 << 64) - 1;
            let small = u128::from(small);
            let mut left = 0;
            let mut part = |bits: u128| {
                let whole = (left << 64) | bits;
                left = whole % small;
                whole / small
            };
            let high = (part(self.high >> 64) << 64) | part(self.high & HALF);
            let low = (part(self.low >> 64) << 64) | part(self.low & HALF);
            return (Wide { high, low }, Wide::of(left));
        }
        self.div_rem_words(by.words())
    }

    // The division of a size by one of more than 64 bits, 64 bits of the result after another, as by hand (Knuth, "The
    // Art of Computer Programming", 4.3.1, algorithm D): the first words of the two tell each to within two of it.
    fn div_rem_words(self, by: [u64; 4]) -> (Wide, Wide) {
        const HALF: u128 = (1 << 64) - 1;
        let many = by.iter().rposition(|word| *word != 0).map_or(0, |last| last + 1);
        // Both moved up until the highest bit of the divisor is set, which leaves the result as it is.
        let up = by[many - 1].leading_zeros();
        let moved = |low: u64, word: u64| if up == 0 { word } else { word << up | low >> (64 - up) };
        let (words, mut left) = (self.words(), [0; 5]);
        let mut divisor = [0; 4];
        for at in 0..4 {
            let before = |words: &[u64; 4]| if at == 0 { 0 } else { words[at - 1] };
            divisor[at] = moved(before(&by), by[at]);
            left[at] = moved(before(&words), words[at]);
        }
        left[4] = moved(words[3], 0);
        let (first, second) = (u128::from(divisor[many - 1]), u128::from(divisor[many - 2]));
        let mut size = [0; 4];
        for at in (0..=4 - many).rev() {
            let top = u128::from(left[at + many]) << 64 | u128::from(left[at + many - 1]);
            let (mut whole, mut rest) = (top / first, top % first);
            while whole > HALF || whole * second > (rest << 64 | u128::from(left[at + many - 2])) {
                whole -= 1;
                rest += first;
                if rest > HALF {
                    break;
                }
            }
            // So many times the divisor taken away, and once given back when that was one too many.
            let (mut carried, mut borrowed) = (0, false);
            for n in 0..=many {
                let taken = whole * u128::from(if n < many { divisor[n] } else { 0 }) + carried;
                carried = taken >> 64;
                let (word, under) = left[at + n].overflowing_sub(taken as u64);
                let (word, again) = word.overflowing_sub(u64::from(borrowed));
                (left[at + n], borrowed) = (word, under || again);
            }
            if borrowed {
                whole -= 1;
                let mut carried = 0;
                for n in 0..=many {
                    let given = u128::from(left[at + n]) + u128::from(if n < many { divisor[n] } else { 0 }) + carried;
                    left[at + n] = given as u64;
                    carried = given >> 64;
                }
            }
            size[at] = whole as u64;
        }
        let back = |at: usize| if up == 0 { left[at] } else { left[at] >> up | left[at + 1] << (64 - up) };
        (Wide::of_words(size), Wide::of_words(std::array::from_fn(back)))
    }
}

/// A `Float`: a 64-bit number that is finite, and whose zero is one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Float(f64);

impl Eq for Float {}

impl PartialOrd for Float {
    fn partial_cmp(&self, other: &Float) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Float {
    fn cmp(&self, other: &Float) -> Ordering {
        // Two finite numbers are always in an order.
        self.0.partial_cmp(&other.0).unwrap_or(Ordering::Equal)
    }
}

impl Float {
    /// Zero.
    pub const ZERO: Float = Float(0.0);

    /// A finite number, its zero without a sign; none of what is no number, or has no end.
    #[must_use]
    pub fn of(n: f64) -> Option<Float> {
        // Zero added to a zero below zero is zero, and to any other number is it.
        n.is_finite().then_some(Float(n + 0.0))
    }

    /// The number.
    #[must_use]
    pub fn get(self) -> f64 {
        self.0
    }

    /// The nearest `Float` to the number a text writes, `-1.5e3`: digits, a point with digits on both its sides or
    /// none, and an exponent or none.
    #[must_use]
    pub fn parse(text: &str) -> Option<Float> {
        let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
        let bare = text.strip_prefix('-').unwrap_or(text);
        let (number, exponent) = bare.split_once(['e', 'E']).unwrap_or((bare, "0"));
        let (whole, part) = number.split_once('.').unwrap_or((number, "0"));
        if !digits(whole) || !digits(part) || !digits(exponent.strip_prefix(['-', '+']).unwrap_or(exponent)) {
            return None;
        }
        Float::of(text.parse().ok()?)
    }

    // The whole number it is, when it is one.
    fn whole(self) -> Option<Whole> {
        // 2 to the 128th, past every size.
        const PAST: f64 = 340_282_366_920_938_463_463_374_607_431_768_211_456.0;
        let size = self.0.abs();
        #[allow(clippy::float_cmp)]
        (size.trunc() == size && size < PAST).then_some(Whole { minus: self.0 < 0.0, size: size as u128 })
    }

    /// The number as a program writes it: its shortest digits that read back to it, `0.1`, `1000`, `1e+21`.
    #[must_use]
    pub fn show(self) -> String {
        js_number(self.0)
    }

    /// The number with exactly this many digits after its point, to the nearest, the even one at a half.
    #[must_use]
    pub fn fixed_text(self, places: u32) -> Option<String> {
        if places > DIGITS {
            return None;
        }
        let shown = format!("{:.*}", places as usize, self.0);
        // What rounds to zero has no sign.
        let zero = shown.bytes().all(|b| matches!(b, b'-' | b'0' | b'.'));
        Some(if zero { shown.trim_start_matches('-').to_string() } else { shown })
    }
}

macro_rules! float_ops {
    ($($op:ident $name:literal $of:expr;)*) => {
        /// A function of a `Float`, or of two.
        ///
        /// Each is Skelpy's own, the same on every machine: what IEEE 754 fixes to the last bit, a square root and the
        /// whole numbers near one, is the processor's, and the rest is compiled into the program and never the system's
        /// library.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum FloatOp {
            $(#[doc = $name] $op,)*
        }

        impl FloatOp {
            /// Each of them.
            pub const ALL: &[FloatOp] = &[$(FloatOp::$op),*];

            /// The function of this name.
            #[must_use]
            pub fn of(name: &str) -> Option<FloatOp> {
                Some(match name {
                    $($name => FloatOp::$op,)*
                    _ => return None,
                })
            }

            /// Its name.
            #[must_use]
            pub fn name(self) -> &'static str {
                match self {
                    $(FloatOp::$op => $name,)*
                }
            }

            /// What it gives of a number, and of another when it takes two.
            #[must_use]
            pub fn of_these(self, x: f64, y: f64) -> f64 {
                match self {
                    $(FloatOp::$op => { let of: fn(f64, f64) -> f64 = $of; of(x, y) })*
                }
            }
        }
    };
}

float_ops! {
    Floor "floor" |x, _| x.floor();
    Ceil "ceil" |x, _| x.ceil();
    Trunc "trunc" |x, _| x.trunc();
    Sqrt "sqrt" |x, _| x.sqrt();
    Cbrt "cbrt" |x, _| libm::cbrt(x);
    Pow "pow" libm::pow;
    Exp "exp" |x, _| libm::exp(x);
    Ln "ln" |x, _| libm::log(x);
    Log2 "log2" |x, _| libm::log2(x);
    Log10 "log10" |x, _| libm::log10(x);
    Sin "sin" |x, _| libm::sin(x);
    Cos "cos" |x, _| libm::cos(x);
    Tan "tan" |x, _| libm::tan(x);
    Asin "asin" |x, _| libm::asin(x);
    Acos "acos" |x, _| libm::acos(x);
    Atan "atan" |x, _| libm::atan(x);
    Atan2 "atan2" libm::atan2;
    Sinh "sinh" |x, _| libm::sinh(x);
    Cosh "cosh" |x, _| libm::cosh(x);
    Tanh "tanh" |x, _| libm::tanh(x);
    Hypot "hypot" libm::hypot;
}

#[cfg(test)]
mod tests {
    use super::Wide;

    // The words of a product and of what is left, put back together; none past 256 bits.
    fn put_back(size: Wide, by: Wide, left: Wide) -> Option<Wide> {
        let (size, by, mut words) = (size.words(), by.words(), [0u64; 8]);
        words[..4].copy_from_slice(&left.words());
        for (at, one) in size.iter().enumerate() {
            let mut carried = 0;
            for n in 0..8 - at {
                let other = by.get(n).copied().unwrap_or(0);
                let sum = u128::from(*one) * u128::from(other) + u128::from(words[at + n]) + carried;
                words[at + n] = sum as u64;
                carried = sum >> 64;
            }
        }
        let (held, past) = words.split_at(4);
        past.iter().all(|word| *word == 0).then(|| Wide::of_words(held.try_into().expect("four words")))
    }

    // The words where the first estimate of a word of the result is one or two too many are few, and are among these.
    #[test]
    fn a_division_of_256_bits_gives_back_what_was_divided() {
        const WORDS: [u64; 5] = [0, 1, 1 << 63, u64::MAX - 1, u64::MAX];
        let all: Vec<Wide> = (0..625usize)
            .map(|n| Wide::of_words([WORDS[n % 5], WORDS[n / 5 % 5], WORDS[n / 25 % 5], WORDS[n / 125]]))
            .collect();
        for by in all.iter().filter(|by| **by != Wide::ZERO) {
            for n in &all {
                let (size, left) = n.div_rem(*by);
                assert!(left < *by, "{n:?} by {by:?} leaves {left:?}");
                assert_eq!(put_back(size, *by, left), Some(*n), "{n:?} by {by:?}");
            }
        }
    }
}
