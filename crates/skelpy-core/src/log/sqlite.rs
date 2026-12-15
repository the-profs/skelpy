//! A database of SQLite read from its bytes (<https://www.sqlite.org/fileformat2.html>), as the first build kept a log
//! and its keys: its pages, the pages its write-ahead log holds of commits that are whole, and the rows of a table,
//! found in its b-tree by the schema. Only reading: what a log of SQLite holds is taken over into the store of the
//! Rust build ([design](../../../../docs/design/storage.md#the-store-of-the-rust-build)).

use std::collections::HashMap;

/// The first bytes of a database of SQLite.
pub const MAGIC: &[u8; 16] = b"SQLite format 3\0";

/// A value of a column.
#[derive(Clone, Debug, PartialEq)]
pub enum Column {
    /// `NULL`.
    Null,
    /// A whole number.
    Int(i64),
    /// A number with a fraction.
    Real(f64),
    /// A text.
    Text(String),
    /// Bytes.
    Blob(Vec<u8>),
}

impl Column {
    /// The number a column holds.
    #[must_use]
    pub fn int(&self) -> Option<i64> {
        if let Column::Int(n) = self { Some(*n) } else { None }
    }

    /// The bytes a column holds.
    #[must_use]
    pub fn blob(&self) -> Option<&[u8]> {
        if let Column::Blob(bytes) = self { Some(bytes) } else { None }
    }

    /// The text a column holds.
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        if let Column::Text(text) = self { Some(text) } else { None }
    }
}

/// A row of a table: its rowid, and its columns in their order. A column that is the table's `INTEGER PRIMARY KEY`
/// holds the rowid.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// The rowid.
    pub rowid: i64,
    /// The columns.
    pub columns: Vec<Column>,
}

/// Why a database does not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unread(pub String);

fn unread<T>(why: impl Into<String>) -> Result<T, Unread> {
    Err(Unread(why.into()))
}

fn be16(bytes: &[u8], at: usize) -> usize {
    usize::from(u16::from_be_bytes([bytes[at], bytes[at + 1]]))
}

fn be32(bytes: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

// A variable integer of SQLite at a place: its value and its length.
fn varint(bytes: &[u8], at: usize) -> Result<(u64, usize), Unread> {
    let mut value: u64 = 0;
    for i in 0..9 {
        let Some(&byte) = bytes.get(at + i) else { return unread("a number cut short") };
        if i == 8 {
            return Ok(((value << 8) | u64::from(byte), 9));
        }
        value = (value << 7) | u64::from(byte & 0x7F);
        if byte & 0x80 == 0 {
            return Ok((value, i + 1));
        }
    }
    unreachable!("a variable integer has at most nine bytes")
}

/// A database of SQLite, read.
pub struct Database<'a> {
    file: &'a [u8],
    page_size: usize,
    usable: usize,
    pages: usize,
    // The pages the write-ahead log holds of commits that are whole, the last of each.
    logged: HashMap<u32, &'a [u8]>,
}

impl<'a> Database<'a> {
    /// A database from its file's bytes, and those of its write-ahead log when there is one.
    ///
    /// # Errors
    /// When the bytes are not a database of SQLite.
    pub fn open(file: &'a [u8], wal: Option<&'a [u8]>) -> Result<Database<'a>, Unread> {
        if file.len() < 100 || &file[..16] != MAGIC {
            return unread("not a database of SQLite");
        }
        let page_size = match be16(file, 16) {
            1 => 65_536,
            size if size >= 512 && size.is_power_of_two() => size,
            size => return unread(format!("a page of {size} bytes")),
        };
        let usable = page_size - usize::from(file[20]);
        // The count of pages in the header holds when the counter it was written with is the database's.
        let counted = be32(file, 28) as usize;
        let mut pages = if counted > 0 && be32(file, 92) == be32(file, 24) { counted } else { file.len() / page_size };
        let mut logged = HashMap::new();
        if let Some(wal) = wal
            && let Some((frames, size)) = wal_pages(wal, page_size)?
        {
            logged = frames;
            pages = size;
        }
        Ok(Database { file, page_size, usable, pages, logged })
    }

    fn page(&self, n: u32) -> Result<&'a [u8], Unread> {
        if n == 0 || n as usize > self.pages {
            return unread(format!("no page {n}"));
        }
        if let Some(page) = self.logged.get(&n) {
            return Ok(page);
        }
        let start = (n as usize - 1) * self.page_size;
        match self.file.get(start..start + self.page_size) {
            Some(page) => Ok(page),
            None => unread(format!("page {n} is past the end of the file")),
        }
    }

    /// The rows of a table, by its name, in the order of their rowids; none when there is no such table.
    ///
    /// # Errors
    /// When a page of it does not read.
    pub fn table(&self, name: &str) -> Result<Option<Vec<Row>>, Unread> {
        for row in self.rows(1)? {
            let column = |at: usize| row.columns.get(at).cloned().unwrap_or(Column::Null);
            if column(0).text() == Some("table") && column(1).text() == Some(name) {
                let Some(root) = column(3).int().and_then(|root| u32::try_from(root).ok()) else {
                    return unread(format!("the table {name} has no root page"));
                };
                return self.rows(root).map(Some);
            }
        }
        Ok(None)
    }

    /// Whether the database has a table of this name.
    ///
    /// # Errors
    /// When the schema does not read.
    pub fn has_table(&self, name: &str) -> Result<bool, Unread> {
        Ok(self.rows(1)?.iter().any(|row| {
            row.columns.first().and_then(Column::text) == Some("table")
                && row.columns.get(1).and_then(Column::text) == Some(name)
        }))
    }

    // The rows of the table whose b-tree starts at the page.
    fn rows(&self, root: u32) -> Result<Vec<Row>, Unread> {
        let mut out = Vec::new();
        let mut walk = vec![root];
        // A b-tree that loops is damage, and a page is never read twice.
        let mut seen = 0usize;
        while let Some(n) = walk.pop() {
            seen += 1;
            if seen > self.pages {
                return unread("a table whose pages loop");
            }
            let page = self.page(n)?;
            let head = if n == 1 { 100 } else { 0 };
            let cells = be16(page, head + 3);
            match page[head] {
                // A leaf of a table: its rows.
                0x0D => {
                    for cell in 0..cells {
                        let at = be16(page, head + 8 + cell * 2);
                        out.push(self.leaf_row(page, at)?);
                    }
                }
                // An inner page: its children, the left of each cell and then the right-most, read in their order.
                0x05 => {
                    let mut children = Vec::with_capacity(cells + 1);
                    for cell in 0..cells {
                        let at = be16(page, head + 12 + cell * 2);
                        children.push(be32(page, at));
                    }
                    children.push(be32(page, head + 8));
                    walk.extend(children.into_iter().rev());
                }
                kind => return unread(format!("page {n} is of kind {kind}, not of a table")),
            }
        }
        Ok(out)
    }

    fn leaf_row(&self, page: &[u8], at: usize) -> Result<Row, Unread> {
        let (size, a) = varint(page, at)?;
        let (rowid, b) = varint(page, at + a)?;
        let size = usize::try_from(size).map_err(|_| Unread("a row too large".into()))?;
        let start = at + a + b;
        let payload = self.payload(page, start, size)?;
        Ok(Row { rowid: rowid.cast_signed(), columns: record(&payload)? })
    }

    // The bytes of a row, the part on its page and the rest on its pages of overflow.
    fn payload(&self, page: &[u8], start: usize, size: usize) -> Result<Vec<u8>, Unread> {
        let usable = self.usable;
        let most = usable - 35;
        let local = if size <= most {
            size
        } else {
            let least = ((usable - 12) * 32 / 255) - 23;
            let local = least + ((size - least) % (usable - 4));
            if local <= most { local } else { least }
        };
        let Some(here) = page.get(start..start + local) else { return unread("a row past its page") };
        let mut out = Vec::with_capacity(size);
        out.extend_from_slice(here);
        if local < size {
            let mut next = be32(page, start + local);
            let mut hops = 0usize;
            while out.len() < size {
                hops += 1;
                if next == 0 || hops > self.pages {
                    return unread("a row whose overflow ends early or loops");
                }
                let over = self.page(next)?;
                let take = (size - out.len()).min(usable - 4);
                out.extend_from_slice(&over[4..4 + take]);
                next = be32(over, 0);
            }
        }
        Ok(out)
    }
}

// The columns of a record: its header of kinds, then each value.
fn record(bytes: &[u8]) -> Result<Vec<Column>, Unread> {
    let (header, mut at) = varint(bytes, 0)?;
    let header = usize::try_from(header).map_err(|_| Unread("a record's header too large".into()))?;
    let mut kinds = Vec::new();
    while at < header {
        let (kind, n) = varint(bytes, at)?;
        kinds.push(kind);
        at += n;
    }
    let mut body = header;
    let mut columns = Vec::with_capacity(kinds.len());
    for kind in kinds {
        let int = |width: usize, body: usize| -> Result<i64, Unread> {
            let Some(bytes) = bytes.get(body..body + width) else { return unread("a number cut short") };
            let mut n: i64 = if bytes[0] & 0x80 == 0 { 0 } else { -1 };
            for byte in bytes {
                n = (n << 8) | i64::from(*byte);
            }
            Ok(n)
        };
        let (column, width) = match kind {
            0 => (Column::Null, 0),
            1..=4 => {
                let width = usize::try_from(kind).unwrap_or(0);
                (Column::Int(int(width, body)?), width)
            }
            5 => (Column::Int(int(6, body)?), 6),
            6 => (Column::Int(int(8, body)?), 8),
            7 => (Column::Real(f64::from_bits(int(8, body)?.cast_unsigned())), 8),
            8 => (Column::Int(0), 0),
            9 => (Column::Int(1), 0),
            10 | 11 => return unread(format!("a column of the kind {kind}, kept for SQLite's own use")),
            _ => {
                let width = usize::try_from((kind - 12) / 2).map_err(|_| Unread("a column too large".into()))?;
                let Some(held) = bytes.get(body..body + width) else { return unread("a column cut short") };
                if kind % 2 == 0 {
                    (Column::Blob(held.to_vec()), width)
                } else {
                    let text =
                        String::from_utf8(held.to_vec()).map_err(|_| Unread("a text that is not UTF-8".into()))?;
                    (Column::Text(text), width)
                }
            }
        };
        columns.push(column);
        body += width;
    }
    Ok(columns)
}

// The pages a write-ahead log holds, by their numbers, and the size of the database it says.
type Logged<'a> = (HashMap<u32, &'a [u8]>, usize);

// The pages a write-ahead log holds of commits that are whole, the last of each, and the size of the database after
// the last of them; none when it holds no commit.
fn wal_pages(wal: &[u8], page_size: usize) -> Result<Option<Logged<'_>>, Unread> {
    if wal.len() < 32 {
        return Ok(None);
    }
    let magic = be32(wal, 0);
    if magic != 0x377F_0682 && magic != 0x377F_0683 {
        return unread("a write-ahead log that is not SQLite's");
    }
    // The sums are of numbers in the order the magic says: its last bit set, most significant byte first.
    let big = magic & 1 == 1;
    if be32(wal, 8) as usize != page_size {
        return unread("a write-ahead log of another size of page");
    }
    let salts = (be32(wal, 16), be32(wal, 20));
    let mut sum = checksum(&wal[..24], (0, 0), big);
    if sum != (be32(wal, 24), be32(wal, 28)) {
        return Ok(None);
    }
    let mut frames: HashMap<u32, &[u8]> = HashMap::new();
    let mut pending: Vec<(u32, &[u8])> = Vec::new();
    let mut size = None;
    let mut at = 32;
    while at + 24 + page_size <= wal.len() {
        let head = &wal[at..at + 24];
        if (be32(head, 8), be32(head, 12)) != salts {
            break;
        }
        sum = checksum(&head[..8], sum, big);
        let page = &wal[at + 24..at + 24 + page_size];
        sum = checksum(page, sum, big);
        if sum != (be32(head, 16), be32(head, 20)) {
            break;
        }
        pending.push((be32(head, 0), page));
        // A frame that says the size of the database ends a commit, which is whole: its pages are the database's.
        let after = be32(head, 4);
        if after != 0 {
            frames.extend(pending.drain(..));
            size = Some(after as usize);
        }
        at += 24 + page_size;
    }
    Ok(size.map(|size| (frames, size)))
}

fn checksum(bytes: &[u8], (mut s0, mut s1): (u32, u32), big: bool) -> (u32, u32) {
    let word = |at: usize| {
        let four = [bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]];
        if big { u32::from_be_bytes(four) } else { u32::from_le_bytes(four) }
    };
    for at in (0..bytes.len()).step_by(8) {
        s0 = s0.wrapping_add(word(at)).wrapping_add(s1);
        s1 = s1.wrapping_add(word(at + 4)).wrapping_add(s0);
    }
    (s0, s1)
}

#[cfg(test)]
mod tests {
    use super::{Column, record, varint};

    #[test]
    fn a_variable_integer_reads_as_sqlite_writes_it() {
        assert_eq!(varint(&[0x05], 0), Ok((5, 1)));
        assert_eq!(varint(&[0x81, 0x00], 0), Ok((128, 2)));
        assert_eq!(varint(&[0xFF; 9], 0), Ok((u64::MAX, 9)));
    }

    #[test]
    fn a_record_reads_its_columns() {
        // A header of five bytes, its size and then NULL, an int of one byte, a blob of two bytes, a text of one byte.
        let bytes = [5, 0, 1, 16, 15, 0xFE, 0xAB, 0xCD, b'x'];
        assert_eq!(
            record(&bytes),
            Ok(vec![Column::Null, Column::Int(-2), Column::Blob(vec![0xAB, 0xCD]), Column::Text("x".into())])
        );
    }
}
