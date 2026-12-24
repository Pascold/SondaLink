//! Names and paths as text that loses nothing.
//!
//! A server may give names that are not UTF-8, and they must still be found
//! again when the user renames or deletes them. So bytes that are no text
//! become characters from the very end of Unicode, which nobody uses, one
//! for each byte. [`unescape`] turns them back.

use std::ffi::{OsStr, OsString};

/// The character that stands for the byte 0.
const FIRST: u32 = 0x10_FF00;

fn escaped(byte: u8) -> char {
    char::from_u32(FIRST + u32::from(byte)).unwrap_or(char::REPLACEMENT_CHARACTER)
}

/// The byte a character stands for, if it stands for one.
fn byte_of(c: char) -> Option<u8> {
    u8::try_from(u32::from(c).checked_sub(FIRST)?).ok()
}

/// The text of a name. Different names give different texts.
pub fn escape(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        for c in chunk.valid().chars() {
            if byte_of(c).is_some() {
                // The character itself, so it is not taken for a byte.
                let mut buffer = [0; 4];
                text.extend(c.encode_utf8(&mut buffer).bytes().map(escaped));
            } else {
                text.push(c);
            }
        }
        text.extend(chunk.invalid().iter().copied().map(escaped));
    }
    text
}

/// The bytes [`escape`] made `text` of.
pub fn unescape(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(text.len());
    for c in text.chars() {
        match byte_of(c) {
            Some(byte) => bytes.push(byte),
            None => bytes.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
    bytes
}

/// The text of a name on this computer.
#[cfg(unix)]
pub fn from_os(name: &OsStr) -> String {
    use std::os::unix::ffi::OsStrExt as _;
    escape(name.as_bytes())
}

#[cfg(unix)]
pub fn to_os(text: &str) -> OsString {
    use std::os::unix::ffi::OsStringExt as _;
    OsString::from_vec(unescape(text))
}

/// The text of a name on this computer. Windows takes names that are no
/// text too: halves of a character without the other half.
#[cfg(windows)]
pub fn from_os(name: &OsStr) -> String {
    use std::os::windows::ffi::OsStrExt as _;
    let mut text = String::with_capacity(name.len());
    let half = |text: &mut String, unit: u16| {
        text.extend(unit.to_be_bytes().map(escaped));
    };
    for c in char::decode_utf16(name.encode_wide()) {
        match c {
            Ok(c) if byte_of(c).is_none() => text.push(c),
            Ok(c) => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    half(&mut text, *unit);
                }
            }
            Err(error) => half(&mut text, error.unpaired_surrogate()),
        }
    }
    text
}

#[cfg(windows)]
pub fn to_os(text: &str) -> OsString {
    use std::os::windows::ffi::OsStringExt as _;
    let mut units = Vec::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match byte_of(c) {
            Some(high) => {
                let low = chars.next().and_then(byte_of).unwrap_or_default();
                units.push(u16::from_be_bytes([high, low]));
            }
            None => units.extend_from_slice(c.encode_utf16(&mut [0; 2])),
        }
    }
    OsString::from_wide(&units)
}

/// True if `name` names something in a folder and leads nowhere else. Also
/// asked about names a server gives.
pub fn is_plain(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && !name.contains(['/', '\0'])
}

/// True if a file on this kind of system can have the name. Windows takes
/// some names for devices or streams, and changes others silently.
pub fn is_allowed(name: &str, windows: bool) -> bool {
    if !is_plain(name) {
        return false;
    }
    if !windows {
        return true;
    }
    let odd = |c: char| c.is_ascii_control() || "\\:*?\"<>|".contains(c);
    if name.contains(odd) || name.ends_with(['.', ' ']) {
        return false;
    }
    // Also with an extension: `nul.txt` is the device.
    let stem = name.split('.').next().unwrap_or_default();
    let stem = stem.trim_end().to_uppercase();
    let numbered = |device: &str| {
        stem.strip_prefix(device).is_some_and(|number| {
            matches!(
                number,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    };
    !(matches!(&*stem, "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || numbered("COM")
        || numbered("LPT"))
}

/// A name Windows takes, as close to `name` as it can be.
pub fn for_windows(name: &str) -> String {
    let odd = |c: char| c.is_ascii_control() || "\\:*?\"<>|".contains(c);
    let mut changed = name.replace(odd, "_");
    if changed.ends_with(['.', ' ']) {
        changed.pop();
        changed.push('_');
    }
    if !is_allowed(&changed, true) {
        // A device.
        let end = changed.find('.').unwrap_or(changed.len());
        changed.insert(end, '_');
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_name_is_lost() {
        let names: [&[u8]; 6] = [
            "zażółć 🦀.txt".as_bytes(),
            b"za\xbf\xf3\xb3\xe6",
            b"\xff\xfe\x80",
            b"cut \xf0\x9f\xa6",
            "\u{10FFBF}".as_bytes(),
            b"",
        ];
        for name in names {
            assert_eq!(unescape(&escape(name)), name, "{name:?}");
        }
        assert_eq!(escape("zażółć".as_bytes()), "zażółć");
        // The byte and the character that stands for it stay apart.
        assert_ne!(escape(b"\xbf"), escape("\u{10FFBF}".as_bytes()));
    }

    #[cfg(windows)]
    #[test]
    fn halves_of_characters_are_kept() {
        use std::os::windows::ffi::OsStringExt as _;
        for units in [
            &[0x61, 0xD83E, 0x62][..],
            &[0xDC00],
            &[0xDBFF, 0xDFBF],
            &[0xD83E, 0xDD80],
        ] {
            let name = OsString::from_wide(units);
            assert_eq!(to_os(&from_os(&name)), name);
        }
        assert_eq!(from_os(OsStr::new("ż🦀")), "ż🦀");
    }

    #[test]
    fn names_lead_nowhere_else() {
        for name in ["", ".", "..", "a/b", "/", "../x", "a\0b"] {
            assert!(!is_plain(name), "{name:?}");
        }
        for name in ["...", ".x", "a\\b", " ", "-rf"] {
            assert!(is_plain(name), "{name:?}");
        }
    }

    #[test]
    fn windows_has_its_own_rules() {
        for name in [
            "CON", "nul", "NUL.txt", "com1", "LPT9.x.y", "COM¹", "nul .txt", "a:b", "a\\b", "a.",
            "a ", "a?", "tab\t", "conin$", "..",
        ] {
            assert!(!is_allowed(name, true), "{name:?}");
        }
        for name in ["CONSOLE", "com", "com10", "nulls.txt", ".git", "a b", "ż"] {
            assert!(is_allowed(name, true), "{name:?}");
        }
        assert!(is_allowed("a:b ", false));
    }
}
