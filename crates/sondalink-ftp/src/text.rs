//! The letters of names. FTP does not say which ones a server uses.

use std::io;

use encoding_rs::{ISO_8859_2, WINDOWS_1250};
use sondalink_core::files::name::{escape, unescape};
use sondalink_core::session::Charset;
use suppaftp::Encoding;

/// Turns names into text without losing any: bytes that are no UTF-8 are
/// kept as [`sondalink_core::files::name`] does it, and the old sets have a
/// letter for every byte.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Letters(pub Charset);

impl Letters {
    fn table(self) -> Option<&'static encoding_rs::Encoding> {
        match self.0 {
            Charset::Utf8 => None,
            Charset::Windows1250 => Some(WINDOWS_1250),
            Charset::Iso88592 => Some(ISO_8859_2),
        }
    }
}

impl Encoding for Letters {
    fn decode(&self, bytes: &[u8]) -> String {
        match self.table() {
            None => escape(bytes),
            Some(table) => table.decode_without_bom_handling(bytes).0.into_owned(),
        }
    }

    fn encode(&self, text: &str) -> io::Result<Vec<u8>> {
        let Some(table) = self.table() else {
            return Ok(unescape(text));
        };
        let (bytes, _, lost) = table.encode(text);
        match lost {
            false => Ok(bytes.into_owned()),
            true => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the server cannot have these letters",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_byte_comes_back() {
        let all: Vec<u8> = (0..=255).collect();
        for charset in [Charset::Utf8, Charset::Windows1250, Charset::Iso88592] {
            let letters = Letters(charset);
            let text = letters.decode(&all);
            assert_eq!(letters.encode(&text).unwrap(), all, "{charset:?}");
        }
    }

    #[test]
    fn polish_letters_are_right() {
        let windows = Letters(Charset::Windows1250);
        assert_eq!(windows.decode(b"za\xbf\xf3\xb3\xe6 \x9c\x9f"), "zażółć śź");
        let iso = Letters(Charset::Iso88592);
        assert_eq!(iso.decode(b"za\xbf\xf3\xb3\xe6 \xb6\xbc"), "zażółć śź");
        assert!(windows.encode("🦀").is_err());
        assert_eq!(Letters(Charset::Utf8).encode("ż").unwrap(), "ż".as_bytes());
    }
}
