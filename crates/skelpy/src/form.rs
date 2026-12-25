//! How a file of a program is written on the disk, with a byte order mark or none and with which line endings, which a
//! command that writes the file again keeps.

use skelpy_core::syntax::lexer::read_source;

/// The byte order mark and the line endings of a file.
#[derive(Clone, Copy, Default)]
pub struct Form {
    mark: bool,
    crlf: bool,
}

impl Form {
    /// The text of a file as the compiler reads it, and the form it is written in.
    pub fn read(raw: &str) -> (String, Form) {
        (read_source(raw), Form { mark: raw.starts_with('\u{feff}'), crlf: raw.contains("\r\n") })
    }

    /// The form of a new file beside one of this form: its line endings, and no mark, which says something of the file
    /// it is in and not of the program.
    pub fn beside(self) -> Form {
        Form { mark: false, ..self }
    }

    /// A text written in this form.
    pub fn write(self, text: &str) -> String {
        let text = if self.crlf { text.replace('\n', "\r\n") } else { text.to_string() };
        if self.mark { format!("\u{feff}{text}") } else { text }
    }
}

#[cfg(test)]
mod tests {
    use super::Form;

    #[test]
    fn a_file_written_again_keeps_its_mark_and_its_line_endings() {
        for raw in ["a\nb\n", "a\r\nb\r\n", "\u{feff}a\nb\n", "\u{feff}a\r\nb\r\n"] {
            let (text, form) = Form::read(raw);
            assert_eq!(text, "a\nb\n");
            assert_eq!(form.write(&text), raw);
            assert_eq!(form.beside().write(&text), raw.trim_start_matches('\u{feff}'));
        }
    }
}
