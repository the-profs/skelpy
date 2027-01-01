//! What the window asks of the page, written as one buffer the JavaScript of the page reads in order: each operation a
//! byte that says what it is, then its numbers, little-endian, and its texts, each its length in bytes and its UTF-8.
//! An element or a text of the page is named by a number the window gives it when it is made; `0` is `#app`.

/// An element made: its number, whether it is of SVG, and its tag.
pub const ELEMENT: u8 = 1;
/// A text made: its number.
pub const TEXT: u8 = 2;
/// What a text holds now: its number, and the text.
pub const DATA: u8 = 3;
/// An attribute set: the element, its name, and its value.
pub const SET_ATTR: u8 = 4;
/// An attribute taken away: the element, and its name.
pub const REMOVE_ATTR: u8 = 5;
/// The children of an element, in order: the element, how many, and each one's number. What it held besides is taken
/// away; what had the focus has it again.
pub const CHILDREN: u8 = 6;
/// What a control bound to a value shows, once its children are there: the element, and the text; `true` ticks a
/// checkbox, and a radio is ticked by the value it stands for.
pub const MODEL: u8 = 7;
/// A node the page no longer holds, whose number is given again to none: its number.
pub const RELEASE: u8 = 8;
/// An element that is the window of a flow, moved by the keyboard, the wheel, and a drag: the element, and the flow, as
/// the window holds its rows; said again when it becomes the window of another.
pub const FLOW: u8 = 9;
/// A frame of a widget made: its number, its name, and the address of its code.
pub const WIDGET: u8 = 10;
/// The props of a widget, as JSON: the frame, and the JSON.
pub const PROPS: u8 = 11;
/// A `<dialog>` made, shown as a dialog of the page once the paint has put it there: its number.
pub const DIALOG: u8 = 12;
/// A message for the server, its bytes: how many, and the bytes.
pub const SEND: u8 = 13;
/// The screen is to be drawn again at the next frame.
pub const PAINT: u8 = 14;
/// What the window says of itself beside what it draws, at the end of a paint where that is no more what it said
/// last: whether its link is slow, whether it came to another place, whether it audits, and the note under the page.
pub const PAINTED: u8 = 15;
/// What an input holds is no value of its kind, or is one again: the element, and what is said of it, or nothing.
pub const INVALID: u8 = 16;
/// An element is given the focus: its number.
pub const FOCUS: u8 = 17;
/// An input that holds no value of its kind is given the focus, and what is said of it is shown: its number.
pub const REPORT: u8 = 18;
/// The window of a flow is scrolled to its top or its bottom: the element, and whether to the bottom.
pub const SCROLL: u8 = 19;
/// A file the program gives the person: its name, and its text.
pub const DOWNLOAD: u8 = 20;
/// The page is loaded again, with what the window had set kept for it: how many bytes, and the bytes.
pub const RELOAD: u8 = 21;
/// The window is at an address the server said, moved as it says: the address, and `push`, `back`, `restore`, or
/// nothing.
pub const ARRIVED: u8 = 22;
/// A line for the console: its level, `info`, `warn`, or `error`, and the line.
pub const LOG: u8 = 23;
/// The window heard the answer of a call, which it says with the next thing it says: the page calls `heard` once a
/// moment passed, so it is said then if nothing else was.
pub const HEARD: u8 = 24;
/// An input whose calls as it is typed wait for a pause: the element, and the pause in milliseconds.
pub const LIVE: u8 = 25;
/// The window is to be told again where it is, as when its socket opened.
pub const AGAIN: u8 = 26;
/// Under `skelpy dev`, what is wrong with the program as it is written now, shown over the page until it is empty.
pub const MISTAKE: u8 = 27;
/// The language the page is in, which a screen reader reads it in: its tag.
pub const LANGUAGE: u8 = 28;
/// What the window says itself, over the page, in place of what it said: the sentence, or nothing.
pub const SAYS: u8 = 29;

/// The operations of one answer of the window, in order.
#[derive(Default)]
pub struct Ops(pub Vec<u8>);

impl Ops {
    fn byte(&mut self, byte: u8) {
        self.0.push(byte);
    }

    fn int(&mut self, n: u32) {
        self.0.extend_from_slice(&n.to_le_bytes());
    }

    fn text(&mut self, text: &str) {
        self.int(u32::try_from(text.len()).unwrap_or(u32::MAX));
        self.0.extend_from_slice(text.as_bytes());
    }

    /// An operation with a node and texts after it.
    pub fn node(&mut self, op: u8, id: u32, texts: &[&str]) {
        self.byte(op);
        self.int(id);
        for text in texts {
            self.text(text);
        }
    }

    /// An operation of texts alone.
    pub fn texts(&mut self, op: u8, texts: &[&str]) {
        self.byte(op);
        for text in texts {
            self.text(text);
        }
    }

    /// An operation alone.
    pub fn bare(&mut self, op: u8) {
        self.byte(op);
    }

    /// An element made.
    pub fn element(&mut self, id: u32, svg: bool, tag: &str) {
        self.byte(ELEMENT);
        self.int(id);
        self.byte(u8::from(svg));
        self.text(tag);
    }

    /// The children of an element.
    pub fn children(&mut self, parent: u32, ids: &[u32]) {
        self.byte(CHILDREN);
        self.int(parent);
        self.int(u32::try_from(ids.len()).unwrap_or(u32::MAX));
        for id in ids {
            self.int(*id);
        }
    }

    /// A node and a flag.
    pub fn flag(&mut self, op: u8, id: u32, on: bool) {
        self.byte(op);
        self.int(id);
        self.byte(u8::from(on));
    }

    /// A node and a number.
    pub fn number(&mut self, op: u8, id: u32, n: u32) {
        self.byte(op);
        self.int(id);
        self.int(n);
    }

    /// Bytes, as a message for the server or what a reload keeps.
    pub fn bytes(&mut self, op: u8, bytes: &[u8]) {
        self.byte(op);
        self.int(u32::try_from(bytes.len()).unwrap_or(u32::MAX));
        self.0.extend_from_slice(bytes);
    }

    /// What the window says of itself beside what a paint drew.
    pub fn painted(&mut self, slow: bool, arrived: bool, audits: bool, note: &str) {
        self.byte(PAINTED);
        self.byte(u8::from(slow));
        self.byte(u8::from(arrived));
        self.byte(u8::from(audits));
        self.text(note);
    }
}

/// An operation, as it is read back: what a page that is not a browser does, as a test's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    /// [`ELEMENT`]: its number, whether it is of SVG, and its tag.
    Element(u32, bool, String),
    /// [`TEXT`].
    Text(u32),
    /// [`DATA`].
    Data(u32, String),
    /// [`SET_ATTR`].
    SetAttr(u32, String, String),
    /// [`REMOVE_ATTR`].
    RemoveAttr(u32, String),
    /// [`CHILDREN`].
    Children(u32, Vec<u32>),
    /// [`MODEL`].
    Model(u32, String),
    /// [`RELEASE`].
    Release(u32),
    /// [`FLOW`].
    Flow(u32, String),
    /// [`WIDGET`]: its number, its name, and its address.
    Widget(u32, String, String),
    /// [`PROPS`].
    Props(u32, String),
    /// [`DIALOG`].
    Dialog(u32),
    /// [`SEND`].
    Send(Vec<u8>),
    /// [`PAINT`].
    Paint,
    /// [`PAINTED`]: slow, arrived, audits, and the note.
    Painted(bool, bool, bool, String),
    /// [`INVALID`].
    Invalid(u32, String),
    /// [`FOCUS`].
    Focus(u32),
    /// [`REPORT`].
    Report(u32),
    /// [`SCROLL`].
    Scroll(u32, bool),
    /// [`DOWNLOAD`]: the name, and the text.
    Download(String, String),
    /// [`RELOAD`].
    Reload(Vec<u8>),
    /// [`ARRIVED`]: the address, and how.
    Arrived(String, String),
    /// [`LOG`]: the level, and the line.
    Log(String, String),
    /// [`HEARD`].
    Heard,
    /// [`LIVE`].
    Live(u32, u32),
    /// [`AGAIN`].
    Again,
    /// [`MISTAKE`].
    Mistake(String),
    /// [`LANGUAGE`].
    Language(String),
    /// [`SAYS`].
    Says(String),
}

/// The operations of a buffer, in order; none when it is not one the window wrote.
#[must_use]
pub fn read(bytes: &[u8]) -> Option<Vec<Op>> {
    struct Reader<'b>(&'b [u8], usize);
    impl Reader<'_> {
        fn byte(&mut self) -> Option<u8> {
            let byte = *self.0.get(self.1)?;
            self.1 += 1;
            Some(byte)
        }
        fn flag(&mut self) -> Option<bool> {
            Some(self.byte()? == 1)
        }
        fn int(&mut self) -> Option<u32> {
            let four = self.0.get(self.1..self.1 + 4)?;
            self.1 += 4;
            Some(u32::from_le_bytes([four[0], four[1], four[2], four[3]]))
        }
        fn raw(&mut self) -> Option<Vec<u8>> {
            let len = self.int()? as usize;
            let raw = self.0.get(self.1..self.1 + len)?.to_vec();
            self.1 += len;
            Some(raw)
        }
        fn text(&mut self) -> Option<String> {
            String::from_utf8(self.raw()?).ok()
        }
    }
    let mut r = Reader(bytes, 0);
    let mut out = Vec::new();
    while r.1 < bytes.len() {
        let op = match r.byte()? {
            ELEMENT => Op::Element(r.int()?, r.flag()?, r.text()?),
            TEXT => Op::Text(r.int()?),
            DATA => Op::Data(r.int()?, r.text()?),
            SET_ATTR => Op::SetAttr(r.int()?, r.text()?, r.text()?),
            REMOVE_ATTR => Op::RemoveAttr(r.int()?, r.text()?),
            CHILDREN => {
                let parent = r.int()?;
                let count = r.int()?;
                Op::Children(parent, (0..count).map(|_| r.int()).collect::<Option<_>>()?)
            }
            MODEL => Op::Model(r.int()?, r.text()?),
            RELEASE => Op::Release(r.int()?),
            FLOW => Op::Flow(r.int()?, r.text()?),
            WIDGET => Op::Widget(r.int()?, r.text()?, r.text()?),
            PROPS => Op::Props(r.int()?, r.text()?),
            DIALOG => Op::Dialog(r.int()?),
            SEND => Op::Send(r.raw()?),
            PAINT => Op::Paint,
            PAINTED => Op::Painted(r.flag()?, r.flag()?, r.flag()?, r.text()?),
            INVALID => Op::Invalid(r.int()?, r.text()?),
            FOCUS => Op::Focus(r.int()?),
            REPORT => Op::Report(r.int()?),
            SCROLL => Op::Scroll(r.int()?, r.flag()?),
            DOWNLOAD => Op::Download(r.text()?, r.text()?),
            RELOAD => Op::Reload(r.raw()?),
            ARRIVED => Op::Arrived(r.text()?, r.text()?),
            LOG => Op::Log(r.text()?, r.text()?),
            HEARD => Op::Heard,
            LIVE => Op::Live(r.int()?, r.int()?),
            AGAIN => Op::Again,
            MISTAKE => Op::Mistake(r.text()?),
            LANGUAGE => Op::Language(r.text()?),
            SAYS => Op::Says(r.text()?),
            _ => return None,
        };
        out.push(op);
    }
    Some(out)
}
