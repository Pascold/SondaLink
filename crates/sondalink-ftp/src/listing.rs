//! Reading the lists of folders. `MLSD` is made for programs; `LIST` is
//! made for people, and every server writes it a little differently.

use sondalink_core::files::{Entry, Kind, Meta};

/// A line of a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Line {
    pub entry: Entry,
    /// Where a link leads, if the list says it.
    pub target: Option<String>,
    /// The date is in the time zone of the server, whatever that is.
    pub local: bool,
}

/// Days from 1970 to a date of the Gregorian calendar.
fn days(year: i64, month: i64, day: i64) -> i64 {
    // The year starts in March, so that a leap day is its last one.
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

/// The year of a number of seconds since 1970.
fn year_of(seconds: i64) -> i64 {
    let day = seconds.div_euclid(86_400);
    let mut year = 1970 + day.div_euclid(366);
    while days(year + 1, 1, 1) <= day {
        year += 1;
    }
    year
}

/// Seconds since 1970; `None` for a date that does not exist.
fn seconds(year: i64, month: i64, day: i64, hour: i64, minute: i64, second: i64) -> Option<i64> {
    let exists = (1..=9999).contains(&year)
        && (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && (0..24).contains(&hour)
        && (0..60).contains(&minute)
        && (0..=60).contains(&second);
    exists.then(|| ((days(year, month, day) * 24 + hour) * 60 + minute) * 60 + second)
}

fn number(text: &str) -> Option<i64> {
    let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    digits.then(|| text.parse().ok()).flatten()
}

/// `20261224153000` with or without a fraction, as `MLSD` and `MDTM` give
/// it, always in UTC.
pub(crate) fn stamp(text: &str) -> Option<i64> {
    let text = text.split('.').next()?.trim();
    // Some servers wrote 19100 for the year 2000, and nobody needs that.
    if text.len() != 14 {
        return None;
    }
    let part = |from: usize, to: usize| number(text.get(from..to)?);
    seconds(
        part(0, 4)?,
        part(4, 6)?,
        part(6, 8)?,
        part(8, 10)?,
        part(10, 12)?,
        part(12, 14)?,
    )
}

/// The other way round, for `MFMT`.
pub(crate) fn to_stamp(time: i64) -> Option<String> {
    let day = time.div_euclid(86_400);
    let rest = time.rem_euclid(86_400);
    let year = year_of(time);
    if !(1..=9999).contains(&year) {
        return None;
    }
    let month = (1..=12).rfind(|&month| days(year, month, 1) <= day)?;
    let of_month = day - days(year, month, 1) + 1;
    Some(format!(
        "{year:04}{month:02}{of_month:02}{:02}{:02}{:02}",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    ))
}

/// A line of `MLSD` or `MLST`: facts, a space and the name.
pub(crate) fn machine(line: &str) -> Option<Line> {
    let (facts, name) = line.split_once(' ')?;
    let mut meta = Meta {
        kind: Kind::File,
        size: None,
        modified: None,
        mode: None,
    };
    let mut target = None;
    for fact in facts.split(';') {
        let Some((key, value)) = fact.split_once('=') else {
            continue;
        };
        match &*key.to_ascii_lowercase() {
            "type" => {
                let kind = value.to_ascii_lowercase();
                meta.kind = match &*kind {
                    "file" => Kind::File,
                    "dir" | "cdir" | "pdir" => Kind::Folder,
                    _ if kind.starts_with("os.unix=slink") || kind == "os.unix=symlink" => {
                        target = value.split_once(':').map(|(_, target)| target.to_owned());
                        Kind::Link
                    }
                    _ => Kind::Other,
                };
                if matches!(&*kind, "cdir" | "pdir") {
                    return None;
                }
            }
            "size" => meta.size = value.parse().ok(),
            "modify" => meta.modified = stamp(value),
            "unix.mode" => meta.mode = u32::from_str_radix(value, 8).ok().map(|m| m & 0o7777),
            _ => {}
        }
    }
    if meta.kind != Kind::File {
        meta.size = None;
    }
    if meta.kind == Kind::Link {
        // Those of a link mean nothing.
        meta.mode = None;
    }
    Some(Line {
        entry: Entry::new(name.to_owned(), meta),
        target,
        local: false,
    })
}

/// A line of `LIST`. `now` tells the year where it is left out.
pub(crate) fn human(line: &str, now: i64) -> Option<Line> {
    unix(line, now).or_else(|| windows(line))
}

/// The words of a line and where they end.
fn words(line: &str) -> Vec<(&str, usize)> {
    let mut words = Vec::new();
    let mut from = 0;
    for part in line.split(' ') {
        let to = from + part.len();
        if !part.is_empty() {
            words.push((part, to));
        }
        from = to + 1;
    }
    words
}

fn month(word: &str) -> Option<i64> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let word = word.trim_end_matches('.').to_lowercase();
    let index = MONTHS.iter().position(|&name| name == word)?;
    i64::try_from(index + 1).ok()
}

/// `15:30` or `15:30:59`.
fn clock(word: &str) -> Option<(i64, i64, i64)> {
    let mut parts = word.split(':');
    let hour = number(parts.next()?)?;
    let minute = number(parts.next()?)?;
    let second = match parts.next() {
        Some(second) => number(second.split('.').next()?)?,
        None => 0,
    };
    Some((hour, minute, second))
}

/// The date that starts at `words[0]`, and how many words it has.
fn date(words: &[(&str, usize)], now: i64) -> Option<(i64, usize)> {
    let word = |index: usize| words.get(index).map(|(word, _)| *word);
    let first = word(0)?;
    // 2026-12-24 15:30, sometimes with seconds and a time zone.
    if let Some((year, rest)) = first.split_once('-') {
        let (month, day) = rest.split_once('-')?;
        let (hour, minute, second) = clock(word(1)?)?;
        let time = seconds(
            number(year)?,
            number(month)?,
            number(day)?,
            hour,
            minute,
            second,
        )?;
        let zone = word(2).filter(|w| {
            w.len() == 5 && w.starts_with(['+', '-']) && w.get(1..).and_then(number).is_some()
        });
        return Some((time, if zone.is_some() { 3 } else { 2 }));
    }
    // Dec 24, and on some servers 24 Dec.
    let second = word(1)?;
    let (month, day) = match month(first) {
        Some(month) => (month, number(second.trim_end_matches([',', '.']))?),
        None => (month(second)?, number(first.trim_end_matches('.'))?),
    };
    let third = word(2)?;
    if let Some((hour, minute, second)) = clock(third) {
        // Without a year it is less than one old. A clock or time zone a
        // little ahead does not make a file one year older.
        let year = year_of(now);
        let this = seconds(year, month, day, hour, minute, second)?;
        let time = match this > now + 2 * 86_400 {
            true => seconds(year - 1, month, day, hour, minute, second)?,
            false => this,
        };
        return Some((time, 3));
    }
    // `4 Dec 25 15:30` is a size and a date, not the year 25.
    let year = number(third).filter(|year| *year >= 1900)?;
    Some((seconds(year, month, day, 0, 0, 0)?, 3))
}

/// `rwsr-xr-t` as a number.
fn mode(letters: &str) -> Option<u32> {
    let mut mode = 0;
    for (index, letter) in letters.chars().take(9).enumerate() {
        let bit = 0o400 >> index;
        // The bits for the user, the group and the folder.
        let special = 0o4000 >> (index / 3);
        mode |= match letter {
            '-' => 0,
            'r' | 'w' | 'x' => bit,
            's' | 't' => bit | special,
            'S' | 'T' => special,
            _ => return None,
        };
    }
    (letters.chars().count() >= 9).then_some(mode)
}

/// `-rw-r--r-- 1 me me 12 Dec 24 15:30 name`, as `ls -l` writes it.
fn unix(line: &str, now: i64) -> Option<Line> {
    let words = words(line);
    let (first, _) = *words.first()?;
    let kind = match first.chars().next()? {
        '-' => Kind::File,
        'd' => Kind::Folder,
        'l' => Kind::Link,
        'b' | 'c' | 'p' | 's' | 'D' => Kind::Other,
        _ => return None,
    };
    let mode = mode(first.get(1..)?)?;
    // Some servers leave out the links or the group, and names of groups
    // have spaces. But the size is always in front of the date.
    for index in 2..words.len().min(12) {
        let Some((modified, length)) = date(words.get(index..)?, now) else {
            continue;
        };
        let (before, _) = *words.get(index - 1)?;
        // A device has two numbers instead.
        let Some(size) = number(before) else {
            continue;
        };
        let (_, end) = *words.get(index + length - 1)?;
        // Exactly one space; more of them belong to the name.
        let name = line.get(end + 1..)?;
        let (name, target) = match name.split_once(" -> ") {
            Some((name, target)) if kind == Kind::Link => (name, Some(target.to_owned())),
            _ => (name, None),
        };
        if name.is_empty() {
            return None;
        }
        let meta = Meta {
            kind,
            size: u64::try_from(size).ok().filter(|_| kind == Kind::File),
            modified: Some(modified),
            mode: (kind != Kind::Link).then_some(mode),
        };
        return Some(Line {
            entry: Entry::new(name.to_owned(), meta),
            target,
            local: true,
        });
    }
    None
}

/// `12-24-26  03:30PM  <DIR>  name`, as Windows writes it.
fn windows(line: &str) -> Option<Line> {
    let words = words(line);
    let word = |index: usize| words.get(index).copied();
    let (date, _) = word(0)?;
    let mut parts = date.split(['-', '/']);
    let mut part = || number(parts.next()?);
    let (first, second, third) = (part()?, part()?, part()?);
    let (year, month, day) = match (first, third) {
        (1000.., _) => (first, second, third),
        (_, 1000..) => (third, first, second),
        (_, 70..) => (1900 + third, first, second),
        _ => (2000 + third, first, second),
    };
    let (time, _) = word(1)?;
    let upper = time.to_ascii_uppercase();
    let (clock_part, noon) = match (upper.strip_suffix("AM"), upper.strip_suffix("PM")) {
        (Some(time), _) => (time, Some(0)),
        (_, Some(time)) => (time, Some(12)),
        _ => (&*upper, None),
    };
    let (hour, minute, second) = clock(clock_part)?;
    let hour = noon.map_or(hour, |noon| hour % 12 + noon);
    let modified = seconds(year, month, day, hour, minute, second)?;
    let (what, end) = word(2)?;
    let mut target = None;
    let mut name = line.get(end + 1..)?;
    let (kind, size) = match what {
        "<DIR>" => {
            name = name.trim_start();
            (Kind::Folder, None)
        }
        "<JUNCTION>" | "<SYMLINKD>" | "<SYMLINK>" => {
            name = name.trim_start();
            if let Some((link, rest)) = name.split_once(" [") {
                target = rest.strip_suffix(']').map(str::to_owned);
                name = link;
            }
            (Kind::Link, None)
        }
        size => (
            Kind::File,
            Some(u64::try_from(number(&size.replace([',', '.'], ""))?).ok()?),
        ),
    };
    if name.is_empty() {
        return None;
    }
    let meta = Meta {
        kind,
        size,
        modified: Some(modified),
        mode: None,
    };
    Some(Line {
        entry: Entry::new(name.to_owned(), meta),
        target,
        local: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-25 12:00.
    const NOW: i64 = 1_798_200_000;

    fn time(text: &str) -> i64 {
        stamp(text).unwrap()
    }

    #[test]
    fn dates_are_understood() {
        assert_eq!(stamp("19700101000000"), Some(0));
        assert_eq!(stamp("20261225120000"), Some(NOW));
        assert_eq!(stamp("20261225120000.123"), Some(NOW));
        assert_eq!(stamp("20000229000001"), Some(951_782_401));
        for wrong in [
            "",
            "2026",
            "20261325120000",
            "2026122512000x",
            "191001225120000",
        ] {
            assert_eq!(stamp(wrong), None, "{wrong}");
        }
        for text in [
            "19691231235959",
            "20000229000001",
            "20261231235959",
            "21000301000000",
        ] {
            assert_eq!(to_stamp(time(text)).as_deref(), Some(text));
        }
    }

    #[test]
    fn lists_for_programs() {
        let line =
            "modify=20261225120000.5;perm=adfrw;size=12;type=file;UNIX.mode=0644;  two  spaces ";
        let line = machine(line).unwrap();
        assert_eq!(line.entry.name, " two  spaces ");
        let expected = Meta {
            kind: Kind::File,
            size: Some(12),
            modified: Some(NOW),
            mode: Some(0o644),
        };
        assert_eq!(line.entry.meta, expected);
        assert!(!line.local);
        for (facts, kind, target) in [
            ("Type=DIR;Size=4096;", Kind::Folder, None),
            ("type=OS.unix=symlink;size=4;", Kind::Link, None),
            ("type=OS.UNIX=slink:/a/b;", Kind::Link, Some("/a/b")),
            ("type=OS.unix=chr-1/3;", Kind::Other, None),
            ("", Kind::File, None),
        ] {
            let line = machine(&format!("{facts} x")).unwrap();
            assert_eq!((line.entry.meta.kind, line.entry.meta.size), (kind, None));
            assert_eq!(line.target.as_deref(), target);
        }
        assert_eq!(machine("type=cdir; ."), None);
        assert_eq!(machine("type=pdir; /home"), None);
        assert_eq!(machine("nothing"), None);
    }

    #[test]
    fn lists_of_unix_servers() {
        for (line, name, size, modified) in [
            (
                "-rw-r--r--    1 1000     1000            0 Dec 25 11:39  two  spaces ",
                " two  spaces ",
                0,
                "20261225113900",
            ),
            (
                "-rw-r--r--   1 me  domain users  5 Dec 31 23:59 Mar 12 2020 x",
                "Mar 12 2020 x",
                5,
                "20251231235900",
            ),
            // The size looks like a day, and the owner like a size.
            (
                "-rw-r--r--    1 1000     1000            4 Dec 25 10:52 small",
                "small",
                4,
                "20261225105200",
            ),
            // A clock that is a little ahead.
            (
                "-rw-r--r-- 1 me me 7 Dec 26 01:00 a",
                "a",
                7,
                "20261226010000",
            ),
            (
                "-rwxr-xr-x+ 1 me me 4294967296 Feb 29  2024 zażółć.txt",
                "zażółć.txt",
                4_294_967_296,
                "20240229000000",
            ),
            (
                "-rw-r--r-- 1 me 9 24 Dec 10:00 no group -> x",
                "no group -> x",
                9,
                "20261224100000",
            ),
            (
                "-rw-r--r-- 1 me me 9 2024-01-02 03:04 iso",
                "iso",
                9,
                "20240102030400",
            ),
            (
                "-rw-r--r-- 1 me me 9 2024-01-02 03:04:05.123 +0100 full",
                "full",
                9,
                "20240102030405",
            ),
        ] {
            let read = human(line, NOW).unwrap_or_else(|| panic!("{line}"));
            assert_eq!(read.entry.name, name);
            assert_eq!(read.entry.meta.size, Some(size), "{line}");
            assert_eq!(read.entry.meta.modified, Some(time(modified)), "{line}");
            assert!(read.local);
        }
        let folder = human("drwxrwsr-t 3 me me 4096 Dec 25 10:39 .git", NOW).unwrap();
        assert_eq!(folder.entry.meta.kind, Kind::Folder);
        assert_eq!(folder.entry.meta.size, None);
        assert_eq!(folder.entry.meta.mode, Some(0o3775));
        assert!(folder.entry.hidden);
        let link = human("lrwxrwxrwx 1 me me 6 Dec 25 10:39 a b -> real/f", NOW).unwrap();
        assert_eq!(link.entry.name, "a b");
        assert_eq!(link.target.as_deref(), Some("real/f"));
        assert_eq!(link.entry.meta.kind, Kind::Link);
        let device = human("crw-rw-rw- 1 root root 1, 3 Dec 25 10:39 null", NOW).unwrap();
        assert_eq!(device.entry.meta.kind, Kind::Other);
    }

    #[test]
    fn lists_of_windows_servers() {
        for (line, name, size, modified) in [
            (
                "12-24-26  03:30PM                 1024 a b.txt",
                "a b.txt",
                Some(1024),
                "20261224153000",
            ),
            (
                "01-02-2025  12:05AM       <DIR>          inetpub",
                "inetpub",
                None,
                "20250102000500",
            ),
            (
                "2025-01-02  13:05       1,024  lead",
                " lead",
                Some(1024),
                "20250102130500",
            ),
            ("06-07-99  12:00PM  5 old", "old", Some(5), "19990607120000"),
        ] {
            let read = human(line, NOW).unwrap_or_else(|| panic!("{line}"));
            assert_eq!(read.entry.name, name);
            assert_eq!(read.entry.meta.size, size, "{line}");
            assert_eq!(read.entry.meta.modified, Some(time(modified)), "{line}");
        }
        let link = human("12-24-26  03:30PM  <JUNCTION>  Docs [C:\\Users\\me]", NOW).unwrap();
        assert_eq!(link.entry.name, "Docs");
        assert_eq!(link.target.as_deref(), Some("C:\\Users\\me"));
        assert_eq!(link.entry.meta.kind, Kind::Link);
    }

    #[test]
    fn nonsense_is_no_file() {
        for line in [
            "",
            " ",
            "total 12",
            "-",
            "drwx",
            "-rw-r--r--",
            "-rw-r--r-- 1 me me 5 Dec 25 10:39",
            "-rw-r--r-- 1 me me 5 Dec 25 10:39 ",
            "-rw-r--r-- 1 me me 5 Foo 25 10:39 x",
            "żółw 1 me me 5 Dec 25 10:39 x",
            "-żółwżółwż 1 me me 5 Dec 25 10:39 x",
            "12-24-26  03:30PM",
            "12-24-26  03:30PM  <DIR>",
            "99-99-26  03:30PM  5 x",
            "Permission denied",
        ] {
            assert_eq!(human(line, NOW), None, "{line:?}");
        }
    }
}
