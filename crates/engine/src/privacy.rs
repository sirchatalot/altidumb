//! What a file says about the people who made it, and about their computers: names, folders, servers, times.
//! Much of that is not on any sheet or panel.
//!
//! This looks at bytes and not at objects, so that it also finds what nobody expects: in fields that we
//! don't know, in pictures and 3D models inside the file, and in parts of it that are no longer in use.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

use altium_io::Contents;
use flate2::read::ZlibDecoder;
use serde::{Deserialize, Serialize};

mod clean;
mod drawing;
pub use clean::clean;

/// What something says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Personal {
    /// The name of a person, a company or an account.
    Name,
    Email,
    /// A folder on somebody's computer.
    Folder,
    /// A computer in a network, or a page that is only there for some.
    Server,
    /// The id of a company's workspace, which is the same in all that comes from it.
    Workspace,
    /// Where a photo was taken.
    Position,
    Time,
    /// What something was made with.
    Program,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    pub kind: Personal,
    pub value: String,
    /// Parts of the file and fields that it is in. Only the first few.
    pub places: Vec<String>,
    pub count: usize,
    /// Whether it is only in parts of the file that are no longer in use, such as from an earlier version.
    pub leftover: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Privacy {
    pub findings: Vec<Finding>,
    /// How many bytes are left over from something that was in the file before.
    pub leftover: usize,
}

/// How many places are named for each finding.
const PLACES: usize = 5;
/// Files in files in files stop here.
const DEEPEST: usize = 4;
/// More than any picture or model has. Damaged data could claim to be endless.
const LARGEST: u64 = 1 << 28;

/// Looks through a file, whatever kind it is.
pub fn inspect(bytes: &[u8]) -> Privacy {
    let mut search = Search::default();
    search.file(bytes, "", 0);
    let mut findings: Vec<_> = search.found.into_values().collect();
    findings.sort_by(|a, b| {
        let key = |f: &Finding| (f.kind, f.leftover, std::cmp::Reverse(f.count));
        key(a).cmp(&key(b)).then_with(|| a.value.cmp(&b.value))
    });
    Privacy {
        findings,
        leftover: search.leftover,
    }
}

#[derive(Default)]
struct Search {
    found: BTreeMap<(Personal, String), Finding>,
    /// Each value in all its spellings.
    values: BTreeSet<(Personal, String)>,
    leftover: usize,
    /// Whether what is looked at is no longer in use.
    in_leftover: bool,
}

impl Search {
    fn add(&mut self, kind: Personal, value: &str, place: &str) {
        let value = value.trim();
        if value.is_empty() || is_nobody(value) || clean::is_masked(kind, value) {
            return;
        }
        self.values.insert((kind, value.to_owned()));
        let leftover = self.in_leftover;
        let key = (kind, value.to_lowercase());
        let own = self.found.entry(key).or_insert_with(|| Finding {
            kind,
            value: value.to_owned(),
            places: Vec::new(),
            count: 0,
            leftover,
        });
        own.count += 1;
        own.leftover &= leftover;
        if own.places.len() < PLACES && !own.places.iter().any(|p| p == place) {
            own.places.push(place.to_owned());
        }
    }

    fn file(&mut self, bytes: &[u8], place: &str, depth: usize) {
        if let Some(package) = (depth == 0).then(|| drawing::open(bytes)).flatten() {
            return drawing::search(self, &package);
        }
        let whole = Contents::read(bytes.to_vec()).ok();
        let Some(contents) = whole.filter(|_| bytes.starts_with(&compound::MAGIC)) else {
            return self.data(bytes, place, depth);
        };
        let inside = |name: &str| match place {
            "" => name.trim_start_matches('/').to_owned(),
            _ => format!("{place} > {}", name.trim_start_matches('/')),
        };
        for (path, stream) in &contents.streams {
            self.data(stream, &inside(path), depth);
        }
        let Some(raw) = compound::Raw::read(bytes) else {
            return;
        };
        for (name, time) in &raw.times {
            self.add(Personal::Time, time, &inside(name));
        }
        let was = std::mem::replace(&mut self.in_leftover, true);
        for part in &raw.unused {
            self.leftover += part.iter().filter(|b| **b != 0).count();
            self.data(part, &inside("(no longer in use)"), DEEPEST);
        }
        self.in_leftover = was;
    }

    /// Something in a file: text, records, a picture or a model, or several of them.
    fn data(&mut self, bytes: &[u8], place: &str, depth: usize) {
        self.picture(bytes, place);
        // The head of a STEP file, which goes over several lines.
        const HEAD: &[u8] = b"FILE_NAME";
        let limit = bytes.len().min(100_000);
        if bytes.starts_with(b"ISO-10303")
            && let Some(at) = bytes[..limit].windows(HEAD.len()).position(|w| w == HEAD)
        {
            let head = &bytes[at..bytes.len().min(at + 8000)];
            self.model(&altium::encoding::decode_utf8_or_1252(head), place);
        }
        // Letters in fonts look like anything.
        if place.contains("EmbeddedFonts") {
            return;
        }
        let mut at = 0;
        let mut begin = 0;
        while let Some(next) = bytes[at..].iter().position(|b| *b == 0x78) {
            at += next;
            let inner = (depth < DEEPEST).then(|| inflated(&bytes[at..])).flatten();
            let Some((inner, length)) = inner else {
                at += 1;
                continue;
            };
            // What is compressed isn't text.
            self.texts(&bytes[begin..at], place);
            self.file(&inner, place, depth + 1);
            at += length;
            begin = at;
        }
        self.texts(&bytes[begin..], place);
    }

    fn texts(&mut self, bytes: &[u8], place: &str) {
        for text in texts(bytes) {
            self.text(&text, place);
        }
    }

    /// Text without line ends. Records are fields between bars.
    fn text(&mut self, text: &str, place: &str) {
        if !text.contains('|') {
            // Lines of project files are `Key=Value`, or the text is a value on its own.
            match text.split_once('=').filter(|(key, _)| is_key(key)) {
                Some((key, value)) => self.field(key, value, None, place),
                None => self.value(text, place),
            }
            return;
        }
        let fields: Vec<_> = text
            .split('|')
            .map(|field| match field.split_once('=') {
                Some((key, value)) if is_key(key) => (key, value),
                _ => ("", field),
            })
            .collect();
        // A parameter has its name in one field, and what it says in another.
        let get = |key: &str| fields.iter().find(|(k, _)| k.eq_ignore_ascii_case(key));
        let name = get("NAME").map(|(_, name)| *name);
        for (key, value) in &fields {
            self.field(key, value, name, place);
        }
    }

    fn field(&mut self, key: &str, value: &str, parameter: Option<&str>, place: &str) {
        let decoded = from_numbers(value);
        let value = decoded.as_deref().unwrap_or(value);
        let bare = key.rsplit('%').next().unwrap_or(key).to_ascii_uppercase();
        let is_text = matches!(bare.as_str(), "TEXT" | "VALUE" | "PARAMETERVALUE");
        let named = parameter.filter(|_| is_text).unwrap_or(&bare);
        let place = match named {
            "" => place.to_owned(),
            _ if place.is_empty() => named.to_owned(),
            _ => format!("{place}, {named}"),
        };
        if bare.ends_with("VAULTGUID") {
            self.add(Personal::Workspace, value, &place);
        } else if is_about_people(named) && !value.starts_with(['=', '*']) {
            self.add(Personal::Name, value, &place);
        }
        self.value(value, &place);
    }

    /// What can be told from a text alone.
    fn value(&mut self, text: &str, place: &str) {
        for path in paths(text) {
            if let Some(user) = user_of(path) {
                self.add(Personal::Name, user, &format!("{place} (folder of a user)"));
            }
            if let Some(share) = path.strip_prefix(r"\\") {
                let server = share.split('\\').next().unwrap_or_default();
                self.add(Personal::Server, server, place);
            }
            self.add(Personal::Folder, path, place);
        }
        for (at, _) in text.match_indices('@') {
            if let Some(address) = email_at(text, at) {
                self.add(Personal::Email, address, place);
            }
        }
        for start in ["http://", "https://"] {
            for (at, _) in text.match_indices(start) {
                let end = text[at..].find(|c: char| c.is_whitespace() || "\"'<>|".contains(c));
                let address = &text[at..end.map_or(text.len(), |e| at + e)];
                let host = address[start.len()..].split(['/', ':', '?']).next();
                if host.is_some_and(is_private_host) {
                    self.add(Personal::Server, address, place);
                }
            }
        }
    }

    /// The head of a STEP file: `FILE_NAME('name','time',('author'),('company'),'by','system','who');`.
    fn model(&mut self, text: &str, place: &str) {
        let Some(fields) = step_strings(text) else {
            return;
        };
        let place = format!("{place} (3D model)");
        let kinds = [
            None,
            Some(Personal::Time),
            Some(Personal::Name),
            Some(Personal::Name),
            Some(Personal::Program),
            Some(Personal::Program),
            Some(Personal::Name),
        ];
        for (values, kind) in fields.iter().zip(kinds) {
            for value in values {
                match kind {
                    Some(kind) => self.add(kind, value, &place),
                    None => self.value(value, &place),
                }
            }
        }
    }

    fn picture(&mut self, bytes: &[u8], place: &str) {
        let place = format!("{place} (picture)");
        let starts = |mark: &[u8]| {
            let found = bytes.windows(mark.len()).enumerate();
            let found = found.filter(|(_, w)| *w == mark).map(|(at, _)| at);
            found.collect::<Vec<_>>()
        };
        for at in starts(b"Exif\0\0") {
            for (tag, value) in exif(&bytes[at + 6..]).unwrap_or_default() {
                let kind = match tag {
                    0x013B | 0x8298 | 0x9C9D => Personal::Name,
                    0x0132 | 0x9003 | 0x9004 => Personal::Time,
                    0x8825 => Personal::Position,
                    _ => Personal::Program,
                };
                self.add(kind, &value, &place);
            }
        }
        if !bytes.starts_with(b"\x89PNG") && starts(b"\x89PNG\r\n\x1a\n").is_empty() {
            return;
        }
        for at in starts(b"tEXt") {
            let length = at.checked_sub(4).and_then(|from| bytes.get(from..at));
            let length = length.and_then(|l| Some(u32::from_be_bytes(l.try_into().ok()?) as usize));
            let text = length.and_then(|l| bytes.get(at + 4..at.checked_add(4 + l)?));
            let Some((key, value)) = text.and_then(|t| {
                let end = t.iter().position(|b| *b == 0)?;
                Some((String::from_utf8_lossy(&t[..end]), &t[end + 1..]))
            }) else {
                continue;
            };
            let value = altium::encoding::decode_utf8_or_1252(value);
            let kind = match &*key {
                "Author" | "Copyright" => Personal::Name,
                "Creation Time" => Personal::Time,
                "Software" | "Source" => Personal::Program,
                _ => continue,
            };
            self.add(kind, &value, &place);
        }
    }
}

/// What programs put where a name should be.
fn is_nobody(value: &str) -> bool {
    let value = value
        .trim()
        .trim_matches(['\'', '"', '.', '-', '?', '*', ' ']);
    let known = [
        "",
        "none",
        "unknown",
        "unspecified",
        "author",
        "organization",
        "not specified",
        "n/a",
        "public",
        "default",
        "all users",
        "true",
        "false",
        "00000000-0000-0000-0000-000000000000",
        "company",
    ];
    known.contains(&value.to_lowercase().as_str())
}

fn is_key(key: &str) -> bool {
    let is_part = |c: char| c.is_alphanumeric() || "_.%#+- ".contains(c);
    !key.is_empty() && key.len() < 60 && key.chars().all(is_part)
}

/// Whether a field or a parameter has the name of a person or a company, by its own name.
fn is_about_people(name: &str) -> bool {
    let name: String = name.chars().filter(|c| c.is_alphanumeric()).collect();
    let name = name.to_ascii_uppercase();
    let whole = [
        "AUTHOR",
        // Who accepted a violation of a rule.
        "AUTHORTITLE",
        "DRAWNBY",
        "CHECKEDBY",
        "APPROVEDBY",
        "DESIGNEDBY",
        "CREATEDBY",
        "MODIFIEDBY",
        "ENGINEER",
        "DESIGNER",
        "DRAFTSMAN",
        "ORGANIZATION",
        "ORGANISATION",
        "COMPANY",
        "COMPANYNAME",
        "USER",
        "USERNAME",
        "OWNER",
        "OWNERNAME",
        "CUSTOMER",
        "CLIENT",
        "ADDRESS1",
        "ADDRESS2",
        "ADDRESS3",
        "ADDRESS4",
        "PHONE",
        "TELEPHONE",
        "EMAIL",
        "COMPUTERNAME",
        "MACHINENAME",
        "HOSTNAME",
        "LASTSAVEDBY",
        "RELEASEDBY",
        "REVIEWEDBY",
    ];
    whole.contains(&name.as_str())
}

/// Text that is written as numbers: `71,78,68` is `GND`.
fn from_numbers(value: &str) -> Option<String> {
    if value.len() < 8 || !value.bytes().all(|b| b.is_ascii_digit() || b == b',') {
        return None;
    }
    let letters = value.split(',').map(|n| {
        let letter = char::from_u32(n.parse().ok()?)?;
        (letter >= ' ').then_some(letter)
    });
    letters.collect()
}

/// Folders and files on a computer: `C:\...`, `\\server\...`, `/Users/...` and `/home/...`.
fn paths(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let ends = |c: char| c.is_control() || "\"<>|*?;".contains(c);
    let mut from = 0;
    while let Some(start) = text[from..].find(['\\', '/']).map(|at| from + at) {
        from = start + 1;
        let rest = &text[start..];
        let before = &text.as_bytes()[..start];
        let drive = match before {
            [.., letter, b':'] if rest.starts_with('\\') && letter.is_ascii_alphabetic() => {
                // `http:\\` is not on a drive.
                let is_word = before.len() > 2 && before[before.len() - 3].is_ascii_alphanumeric();
                (!is_word).then(|| start - 2)
            }
            _ => None,
        };
        let is_share = rest.starts_with(r"\\") && !before.ends_with(b":") && {
            let mut parts = rest[2..].split('\\');
            let is_name = |p: &str| {
                p.len() > 1
                    && p.chars()
                        .all(|c| c.is_alphanumeric() || "-_.$ ".contains(c))
            };
            parts.next().is_some_and(is_name) && parts.next().is_some_and(is_name)
        };
        let is_home = rest.starts_with("/Users/") || rest.starts_with("/home/");
        let begin = match drive {
            Some(begin) => begin,
            None if is_share || (is_home && !before.ends_with(b":") && !is_in_word(before)) => {
                start
            }
            None => continue,
        };
        let end = text[start..].find(ends).map_or(text.len(), |e| start + e);
        // Texts in STEP files end like this. Names can have an apostrophe.
        let end = ["',", "')"]
            .iter()
            .filter_map(|e| Some(start + text[start..end].find(e)?))
            .min()
            .unwrap_or(end);
        from = end.max(from);
        let path = without_rest(text[begin..end].trim_end());
        let lower = path.to_lowercase();
        // These are the same for everybody.
        let is_common = [r":\program files", r":\programdata", r":\windows"];
        // Data that isn't text has more signs than letters.
        let is_text = |c: char| c.is_ascii() || c.is_alphabetic();
        // Numbers can look like a drive with a letter or two behind it.
        if path.chars().count() > 5
            && path.chars().all(is_text)
            && !is_common
                .iter()
                .any(|c| lower[1.min(lower.len())..].starts_with(c))
        {
            found.push(path);
        }
    }
    found
}

/// A path without what comes after the file's name, where no sign is between them.
fn without_rest(path: &str) -> &str {
    let Some(dot) = path.rfind('.') else {
        return path;
    };
    let is_ending = |c: char| c.is_ascii_alphanumeric();
    let rest = path[dot + 1..].find(|c| !is_ending(c));
    match rest {
        Some(rest) if rest > 1 && !path[dot + 1 + rest..].is_ascii() => &path[..dot + 1 + rest],
        _ => path,
    }
}

fn is_in_word(before: &[u8]) -> bool {
    before
        .last()
        .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'.')
}

/// Whose folder a path goes through.
fn user_of(path: &str) -> Option<&str> {
    let mut parts = path.split(['\\', '/']).filter(|p| !p.is_empty());
    let is_home =
        |p: &str| ["users", "home", "documents and settings"].contains(&&*p.to_lowercase());
    parts.find(|p| is_home(p))?;
    // The last part is a file, not a folder.
    let user = parts.next()?;
    parts.next().map(|_| user)
}

fn email_at(text: &str, at: usize) -> Option<&str> {
    let is_name = |c: char| c.is_ascii_alphanumeric() || "._%+-".contains(c);
    let is_host = |c: char| c.is_ascii_alphanumeric() || ".-".contains(c);
    let start = text[..at].rfind(|c| !is_name(c)).map_or(0, |p| {
        p + text[p..].chars().next().map_or(1, char::len_utf8)
    });
    let end = text[at + 1..]
        .find(|c| !is_host(c))
        .map_or(text.len(), |e| at + 1 + e);
    let host = text[at + 1..end].trim_end_matches(['.', '-']);
    let (name, last) = host.rsplit_once('.')?;
    let is_real = start < at
        && !name.is_empty()
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && (2..=12).contains(&last.len())
        && last.bytes().all(|b| b.is_ascii_alphabetic());
    is_real.then(|| &text[start..at + 1 + host.len()])
}

/// A computer that isn't there for everybody, or somebody's place on one that is.
fn is_private_host(host: &str) -> bool {
    let host = host.to_lowercase();
    let is_number =
        host.split('.').count() == 4 && host.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    let is_local = !host.contains('.')
        || [".local", ".lan", ".corp", ".internal", ".intra"]
            .iter()
            .any(|e| host.ends_with(e));
    let shared = [
        "365.altium.com",
        "sharepoint.com",
        "drive.google.com",
        "docs.google.com",
        "dropbox.com",
        "onedrive.live.com",
        "1drv.ms",
    ];
    host.len() > 1 && (is_number || is_local || shared.iter().any(|s| host.ends_with(s)))
}

/// Data that is compressed, if it is, and how long it was before.
fn inflated(bytes: &[u8]) -> Option<(Vec<u8>, usize)> {
    let head = u16::from_be_bytes([*bytes.first()?, *bytes.get(1)?]);
    if head % 31 != 0 {
        return None;
    }
    let mut decoder = ZlibDecoder::new(bytes);
    let mut inner = Vec::new();
    decoder
        .by_ref()
        .take(LARGEST)
        .read_to_end(&mut inner)
        .ok()?;
    let length = decoder.total_in() as usize;
    (inner.len() > 16 && length > 0).then_some((inner, length))
}

/// Readable text, of one byte for each letter and of two.
fn texts(bytes: &[u8]) -> Vec<String> {
    const SHORTEST: usize = 5;
    let is_letter = |b: &u8| (0x20..0x7F).contains(b) || *b >= 0x80 || *b == b'\t';
    let mut found: Vec<String> = bytes
        .split(|b| !is_letter(b))
        .filter(|run| run.len() >= SHORTEST && run.iter().any(u8::is_ascii_alphanumeric))
        // Each field can have its own encoding.
        .map(|run| {
            let fields = run.split(|b| *b == b'|');
            let fields = fields.map(altium::encoding::decode_utf8_or_1252);
            fields.collect::<Vec<_>>().join("|")
        })
        .collect();
    for start in [0, 1] {
        let mut run = String::new();
        let (pairs, _) = bytes.get(start..).unwrap_or_default().as_chunks::<2>();
        for pair in pairs.iter().copied().chain([[0, 0]]) {
            // Letters of most languages, and only runs with some of the first ones.
            let letter = char::from_u32(u16::from_le_bytes(pair).into());
            match letter.filter(|c| (' '..'\u{250}').contains(c) && *c != '\u{7F}') {
                Some(letter) => run.push(letter),
                None if run.chars().count() >= SHORTEST => found.push(std::mem::take(&mut run)),
                None => run.clear(),
            }
        }
    }
    found
}

/// The texts of each of a STEP record's fields.
fn step_strings(record: &str) -> Option<Vec<Vec<String>>> {
    let open = record.find('(')?;
    let mut fields = vec![Vec::new()];
    let mut depth = 0;
    let mut letters = record[open + 1..].chars().peekable();
    while let Some(letter) = letters.next() {
        match letter {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => fields.push(Vec::new()),
            '\'' => {
                let mut text = String::new();
                while let Some(letter) = letters.next() {
                    match letter {
                        // Two of them are one that belongs to the text.
                        '\'' if letters.peek() == Some(&'\'') => text.extend(letters.next()),
                        '\'' => break,
                        letter => text.push(letter),
                    }
                }
                fields.last_mut()?.push(text);
            }
            _ => {}
        }
        if depth < 0 {
            break;
        }
    }
    Some(fields)
}

/// Texts in a photo's own data, and that it has a position if it does.
fn exif(bytes: &[u8]) -> Option<Vec<(u16, String)>> {
    let is_little = bytes.starts_with(b"II");
    let word = |at: usize| -> Option<u16> {
        let own = bytes.get(at..at + 2)?.try_into().ok()?;
        Some(if is_little {
            u16::from_le_bytes(own)
        } else {
            u16::from_be_bytes(own)
        })
    };
    let long = |at: usize| -> Option<usize> {
        let own = bytes.get(at..at + 4)?.try_into().ok()?;
        let own = if is_little {
            u32::from_le_bytes(own)
        } else {
            u32::from_be_bytes(own)
        };
        Some(own as usize)
    };
    let mut found = Vec::new();
    let mut lists = vec![long(4)?];
    let mut seen = 0;
    while let Some(list) = lists.pop() {
        seen += 1;
        for entry in 0..usize::from(word(list)?.min(200)) {
            let at = list + 2 + 12 * entry;
            let (Some(tag), Some(kind), Some(count)) = (word(at), word(at + 2), long(at + 4))
            else {
                break;
            };
            match tag {
                0x8769 if seen < 4 => lists.extend(long(at + 8)),
                0x8825 => found.push((tag, "A photo says where it was taken".to_owned())),
                0x010F | 0x0110 | 0x0131 | 0x0132 | 0x013B | 0x8298 | 0x9003 | 0x9004 | 0x9C9D => {
                    let from = if count <= 4 { at + 8 } else { long(at + 8)? };
                    let Some(own) = bytes.get(from..from.checked_add(count)?) else {
                        continue;
                    };
                    let text = match kind {
                        2 => altium::encoding::decode_utf8_or_1252(own),
                        _ => texts(own).pop().unwrap_or_default(),
                    };
                    found.push((tag, text.trim_end_matches('\0').to_owned()));
                }
                _ => {}
            }
        }
    }
    Some(found)
}

/// What the library for compound files doesn't tell: times, and data that nothing refers to.
mod compound {
    pub const MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    const FREE: u32 = 0xFFFF_FFFF;
    /// Sectors from here on aren't real ones.
    const LAST: u32 = 0xFFFF_FFFA;

    pub struct Raw {
        /// Of storages and streams, by name.
        pub times: Vec<(String, String)>,
        pub unused: Vec<Vec<u8>>,
    }

    impl Raw {
        /// Where the entries of storages and streams are in a file with small sectors, as `cfb` writes it.
        fn entries(bytes: &[u8]) -> Option<Vec<usize>> {
            let word =
                |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
            const SECTOR: usize = 512;
            let place = |number: u32| (number as usize + 1) * SECTOR;
            // A table of sectors says for each which one comes next, and the head where those tables are.
            let mut tables: Vec<u32> = (0..109).filter_map(|i| word(76 + 4 * i)).collect();
            let mut more = word(68)?;
            while more < LAST && tables.len() < bytes.len() / SECTOR {
                tables.extend((0..127).filter_map(|i| word(place(more) + 4 * i)));
                more = word(place(more) + 4 * 127)?;
            }
            tables.retain(|t| *t < LAST);
            let mut found = Vec::new();
            let mut at = word(48)?;
            while at < LAST && found.len() < bytes.len() / 128 {
                found.extend((0..4).map(|i| place(at) + 128 * i));
                let table = *tables.get(at as usize / 128)?;
                at = word(place(table) + 4 * (at as usize % 128))?;
            }
            Some(found)
        }

        pub fn read(bytes: &[u8]) -> Option<Self> {
            let word =
                |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
            let shift = u16::from_le_bytes(bytes.get(30..32)?.try_into().ok()?);
            let size = 1usize << (9..=12).contains(&shift).then_some(shift)?;
            let sector = |number: u32| {
                let from = (number as usize + 1).checked_mul(size)?;
                Some(bytes.get(from..)?).map(|rest| &rest[..rest.len().min(size)])
            };
            let words = |part: &[u8]| -> Vec<u32> {
                let (four, _) = part.as_chunks::<4>();
                four.iter().map(|w| u32::from_le_bytes(*w)).collect()
            };
            // Where the table of sectors is: a list in the head, which goes on in sectors of its own.
            let mut tables: Vec<u32> = (0..109).filter_map(|i| word(76 + 4 * i)).collect();
            let mut more = word(68)?;
            let most = bytes.len() / size + 1;
            for _ in 0..most {
                let Some(list) = sector(more).filter(|_| more < LAST) else {
                    break;
                };
                let mut list = words(list);
                more = list.pop()?;
                tables.extend(list);
            }
            let tables = tables.into_iter().filter(|t| *t < LAST);
            let next: Vec<u32> = tables.filter_map(sector).flat_map(words).collect();
            let chain = |start: u32| {
                let mut all = Vec::new();
                let mut at = start;
                while at < LAST && all.len() < most {
                    let Some(own) = sector(at) else { break };
                    all.extend_from_slice(own);
                    at = next.get(at as usize).copied().unwrap_or(FREE);
                }
                all
            };
            let mut times = Vec::new();
            let mut unused = Vec::new();
            let small = word(56)? as usize;
            for entry in chain(word(48)?).as_chunks::<128>().0 {
                let length = usize::from(u16::from_le_bytes([entry[64], entry[65]])).min(64);
                let name: Vec<u16> = entry[..length.saturating_sub(2)]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|l| u16::from_le_bytes(*l))
                    .collect();
                let name = String::from_utf16_lossy(&name);
                for (at, what) in [(100, "created"), (108, "modified")] {
                    let time = entry[at..at + 8].try_into().map(u64::from_le_bytes).ok()?;
                    times.extend(date(time).map(|d| (format!("{name}, {what}"), d)));
                }
                // What is after the end of a stream in its last sector.
                let first = u32::from_le_bytes(entry[116..120].try_into().ok()?);
                let own = u32::from_le_bytes(entry[120..124].try_into().ok()?) as usize;
                if entry[66] == 2 && own >= small {
                    let rest = chain(first).get(own..).map(<[u8]>::to_vec);
                    unused.extend(rest.filter(|r| r.iter().any(|b| *b != 0)));
                }
            }
            // Free sectors that are next to each other can have one text.
            let mut run = Vec::new();
            for (number, state) in next.iter().enumerate().chain([(0, &0)]) {
                match sector(number as u32).filter(|_| *state == FREE) {
                    Some(own) => run.extend_from_slice(own),
                    None if run.iter().any(|b| *b != 0) => unused.push(std::mem::take(&mut run)),
                    None => run.clear(),
                }
            }
            Some(Self { times, unused })
        }
    }

    /// Takes the times out of all entries.
    pub fn forget_times(bytes: &mut [u8]) -> Option<()> {
        for at in Raw::entries(bytes)? {
            bytes.get_mut(at + 100..at + 116)?.fill(0);
        }
        Some(())
    }

    /// A time in tenths of microseconds since 1601 as a date, if it makes sense.
    fn date(time: u64) -> Option<String> {
        let seconds = (time / 10_000_000).checked_sub(11_644_473_600)?;
        let days = (seconds / 86_400) as i64;
        // Days since the first of March of year 0, so that leap days come last.
        let day = days + 719_468;
        let era = day.div_euclid(146_097);
        let of_era = day.rem_euclid(146_097);
        let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
        let of_year = of_era - (365 * year + year / 4 - year / 100);
        let month = (5 * of_year + 2) / 153;
        let day = of_year - (153 * month + 2) / 5 + 1;
        let month = if month < 10 { month + 3 } else { month - 9 };
        let year = year + era * 400 + i64::from(month <= 2);
        let (hour, minute) = (seconds / 3600 % 24, seconds / 60 % 60);
        let is_real = (1990..2100).contains(&year);
        is_real.then(|| format!("{year}-{month:02}-{day:02} {hour:02}:{minute:02} UTC"))
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn times_are_dates() {
            let of = |unix: u64| super::date((unix + 11_644_473_600) * 10_000_000);
            assert_eq!(of(951_782_400).unwrap(), "2000-02-29 00:00 UTC");
            assert_eq!(of(1_798_545_600).unwrap(), "2026-12-29 12:00 UTC");
            assert_eq!(super::date(0), None);
        }
    }
}
