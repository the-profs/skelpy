//! What the page calls of the module. It writes what it gives into the buffer `input` makes room for, calls a function
//! with how long that is, and reads what the window asks of the page (`crate::ops`) from where `output` says, `flush`
//! long. A text it gives is its length in bytes, little-endian, and its UTF-8; a list of texts is how many, then each.
//! The functions are named for the page, which Rust counts unsafe; they do nothing unsafe.
#![allow(unsafe_code)]

use crate::window::Window;
use std::cell::RefCell;

thread_local! {
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
    static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static OUTPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

// What the page gave, read in order.
struct Reader {
    bytes: Vec<u8>,
    at: usize,
}

impl Reader {
    fn take(len: u32) -> Reader {
        let bytes = INPUT.with_borrow(|input| input[..(len as usize).min(input.len())].to_vec());
        Reader { bytes, at: 0 }
    }

    fn int(&mut self) -> u32 {
        let Some(four) = self.bytes.get(self.at..self.at + 4) else { return 0 };
        self.at += 4;
        u32::from_le_bytes([four[0], four[1], four[2], four[3]])
    }

    fn bytes(&mut self) -> &[u8] {
        let len = self.int() as usize;
        let start = self.at.min(self.bytes.len());
        let end = (start + len).min(self.bytes.len());
        self.at = end;
        &self.bytes[start..end]
    }

    fn text(&mut self) -> String {
        String::from_utf8_lossy(self.bytes()).into_owned()
    }

    fn texts(&mut self) -> Vec<String> {
        let count = self.int();
        (0..count).map(|_| self.text()).collect()
    }
}

fn with<T: Default>(act: impl FnOnce(&mut Window) -> T) -> T {
    WINDOW.with_borrow_mut(|window| window.as_mut().map(act).unwrap_or_default())
}

/// Room for what the page gives, `len` bytes: where it is.
#[unsafe(no_mangle)]
pub extern "C" fn input(len: u32) -> usize {
    INPUT.with_borrow_mut(|input| {
        input.resize(len as usize, 0);
        input.as_ptr() as usize
    })
}

/// What the window asks of the page since it last asked, taken: how many bytes, at `output`.
#[unsafe(no_mangle)]
pub extern "C" fn flush() -> u32 {
    OUTPUT.with_borrow_mut(|output| {
        with(|window| window.take_ops_into(output));
        u32::try_from(output.len()).unwrap_or(u32::MAX)
    })
}

/// Where what `flush` took is.
#[unsafe(no_mangle)]
pub extern "C" fn output() -> usize {
    OUTPUT.with_borrow(|output| output.as_ptr() as usize)
}

/// The time zones, their names and their offsets, for a program whose window reads one, before the window is made.
#[unsafe(no_mangle)]
pub extern "C" fn zones(len: u32) {
    skelpy_core::zones::give(Reader::take(len).text());
}

/// The window made: the seed of its calls' ids, and what a page loaded again kept for it.
#[unsafe(no_mangle)]
pub extern "C" fn start(len: u32) {
    let mut given = Reader::take(len);
    let seed = given.text();
    let kept = given.bytes().to_vec();
    WINDOW.with_borrow_mut(|window| *window = Some(Window::new(&kept, &seed)));
}

/// The socket opened: where the window is, its trail, and the languages of the browser.
#[unsafe(no_mangle)]
pub extern "C" fn opened(len: u32) {
    let mut given = Reader::take(len);
    let path = given.text();
    let trail = given.texts();
    let languages = given.texts();
    with(|window| window.opened(&path, &trail, &languages));
}

/// The socket closed.
#[unsafe(no_mangle)]
pub extern "C" fn closed() {
    with(Window::closed);
}

/// The page is shown, or hidden.
#[unsafe(no_mangle)]
pub extern "C" fn visible(shown: u32) {
    with(|window| window.visible(shown != 0));
}

/// A moment passed since the window heard an answer.
#[unsafe(no_mangle)]
pub extern "C" fn heard() {
    with(Window::say_heard);
}

/// The browser moved through its history: the address, the trail, and whether back.
#[unsafe(no_mangle)]
pub extern "C" fn visit(len: u32, back: u32) {
    let mut given = Reader::take(len);
    let path = given.text();
    let trail = given.texts();
    with(|window| window.visit(&path, &trail, back != 0));
}

/// What the page found under `skelpy dev`: its lines.
#[unsafe(no_mangle)]
pub extern "C" fn audit(len: u32) {
    let lines = Reader::take(len).texts();
    with(|window| window.audit(&lines));
}

/// A message of the server, its bytes.
#[unsafe(no_mangle)]
pub extern "C" fn receive(len: u32) {
    // The message is read where the page put it, and the room it was given is kept for the next.
    let message = INPUT.take();
    with(|window| window.receive(&message[..(len as usize).min(message.len())]));
    INPUT.set(message);
}

/// The screen drawn now.
#[unsafe(no_mangle)]
pub extern "C" fn paint() {
    with(Window::paint);
}

/// The last paint took more than a frame.
#[unsafe(no_mangle)]
pub extern "C" fn late() {
    with(Window::late);
}

/// An event on an element: whether the page does nothing more of its own.
#[unsafe(no_mangle)]
pub extern "C" fn fire(id: u32, len: u32) -> u32 {
    let event = Reader::take(len).text();
    u32::from(with(|window| window.fire(id, &event)))
}

/// What a control a person changed holds now: `true` or `false` of a checkbox, and the value of any other.
#[unsafe(no_mangle)]
pub extern "C" fn model(id: u32, len: u32) {
    let typed = Reader::take(len).text();
    with(|window| window.model(id, &typed));
}

/// An event a widget gave: its name, and its values as JSON.
#[unsafe(no_mangle)]
pub extern "C" fn widget_event(id: u32, len: u32) {
    let mut given = Reader::take(len);
    let name = given.text();
    let args = given.text();
    with(|window| window.widget_event(id, &name, &args));
}

/// Where the window of a flow is.
#[unsafe(no_mangle)]
pub extern "C" fn offset(len: u32) -> f64 {
    let flow = Reader::take(len).text();
    // A row's place is far below 2⁵³, which a double holds exactly.
    #[allow(clippy::cast_precision_loss)]
    with(|window| window.offset(&flow) as f64)
}

/// Whether the window of a flow is known to show the last of its rows.
#[unsafe(no_mangle)]
pub extern "C" fn ended(len: u32) -> u32 {
    let flow = Reader::take(len).text();
    u32::from(with(|window| window.ended(&flow)))
}

/// The window of a flow moved by the person.
#[unsafe(no_mangle)]
pub extern "C" fn move_window(len: u32, next: f64) {
    let flow = Reader::take(len).text();
    // What the page gives is a whole number of rows, kept in the range of an `Int`.
    #[allow(clippy::cast_possible_truncation)]
    let next = next.clamp(0.0, 9_007_199_254_740_991.0) as i64;
    with(|window| window.move_window(&flow, next));
}
