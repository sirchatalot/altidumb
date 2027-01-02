//! Files where everything is well formed, and some values are wrong: what somebody would send who wants to end the
//! program, or who just has a damaged file. Opening, looking, changing and saving may fail, but never panic, take
//! forever or fill the memory (#75).
//!
//! Each round is the same every time. `TAMPER_ROUNDS=500 cargo test -p engine --test tampered` tries more of them,
//! `TAMPER_FROM=500` others, and `TAMPER_ONLY=Name.PcbDoc:17` only the one that a failure names.

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use altium_io::Package;
use engine::{Clipboard, Edit, Editor, Motion, Page};

/// More than any of these small files may need, for all threads together.
const MOST_MEMORY: usize = 3 << 30;
/// Tests aren't optimized, and others run at the same time.
const MOST_TIME: Duration = Duration::from_secs(30);

/// Counts what is used, and refuses too much before the computer has none left.
struct Counted;

static USED: AtomicUsize = AtomicUsize::new(0);
static IS_FULL: AtomicBool = AtomicBool::new(false);

thread_local! {
    static NOW: RefCell<String> = const { RefCell::new(String::new()) };
}

// SAFETY: everything is passed on to the system's allocator as it came.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let used = USED.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
        // Saying so needs some, too.
        if used > MOST_MEMORY && !IS_FULL.swap(true, Ordering::Relaxed) {
            let _ = NOW.try_with(|now| {
                if let Ok(now) = now.try_borrow() {
                    eprintln!(
                        "{now} needs too much memory: {} bytes at once",
                        layout.size()
                    );
                }
            });
            std::process::abort();
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        USED.fetch_sub(layout.size(), Ordering::Relaxed);
        unsafe { System.dealloc(at, layout) }
    }
}

#[global_allocator]
static MEMORY: Counted = Counted;

/// Numbers that are the same each time.
struct Dice(u64);

impl Dice {
    fn next(&mut self, count: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % count.max(1)
    }
}

const TEXTS: [&str; 14] = [
    "0",
    "-1",
    "1",
    "2147483647",
    "-2147483648",
    "4294967295",
    "9223372036854775807",
    "99999999999999999999",
    "1e308",
    "-1e308",
    "NaN",
    "inf",
    "",
    "65536",
];
const NUMBERS: [u32; 10] = [
    0,
    1,
    u32::MAX,
    i32::MAX as u32,
    i32::MIN as u32,
    0xFFFF,
    0x7FF0_0000,
    0x7F80_0000,
    0x0100_0000,
    1000,
];

/// Puts another number in the place of one that is written as text, in records or XML. `None` if there is none.
fn change_text(data: &[u8], dice: &mut Dice) -> Option<Vec<u8>> {
    let is_digit = |b: u8| b.is_ascii_digit() || b"+-.eE".contains(&b);
    let start = dice.next(data.len());
    let begins = |i: &usize| {
        matches!(data[*i], b'=' | b'>') && data.get(i + 1).is_some_and(u8::is_ascii_digit)
    };
    let from = (start..data.len()).chain(0..start).find(begins)? + 1;
    let length = data[from..].iter().take_while(|b| is_digit(**b)).count();
    let new = TEXTS[dice.next(TEXTS.len())].as_bytes();
    Some([&data[..from], new, &data[from + length..]].concat())
}

fn change_number(data: &[u8], dice: &mut Dice) -> Option<Vec<u8>> {
    let at = dice.next(data.len().checked_sub(3)?);
    let mut data = data.to_vec();
    data[at..at + 4].copy_from_slice(&NUMBERS[dice.next(NUMBERS.len())].to_le_bytes());
    Some(data)
}

/// The file with some of its values changed.
fn tampered(bytes: &[u8], dice: &mut Dice) -> Option<Vec<u8>> {
    let mut package = Package::open(bytes.to_vec()).ok()?;
    let names: Vec<String> = package.contents().streams.keys().cloned().collect();
    for _ in 0..1 + dice.next(6) {
        let name = &names[dice.next(names.len())];
        let data = package.contents().streams[name].to_vec();
        let new = match dice.next(3) {
            0 => change_number(&data, dice),
            // Texts can't get longer without their records, so the length before them is right again only sometimes.
            _ => change_text(&data, dice).map(|new| with_length(&data, new)),
        };
        if new.is_some() {
            package.put(name, new);
        }
    }
    package.save().ok()
}

/// A record begins with its length. If a text in it got longer, the record has to say so, or only its end is missing.
fn with_length(before: &[u8], mut after: Vec<u8>) -> Vec<u8> {
    let same = before
        .iter()
        .zip(&after)
        .take_while(|(a, b)| a == b)
        .count();
    let mut at = 0;
    while let Some(head) = before.get(at..at + 4) {
        let length = u32::from_le_bytes([head[0], head[1], head[2], 0]) as usize;
        let end = at + 4 + length;
        if length == 0 || end > before.len() {
            break;
        }
        if (at + 4..end).contains(&same) {
            let length = (length + after.len()).saturating_sub(before.len()) as u32;
            after[at..at + 3].copy_from_slice(&length.to_le_bytes()[..3]);
            break;
        }
        at = end;
    }
    after
}

fn look_at(page: &Page) {
    let count = page.objects.len() as u32;
    for object in (0..count).step_by(count as usize / 12 + 1) {
        page.properties(object);
        page.box_of(object);
    }
    page.hit([100.0, 100.0], 10.0, Some);
    page.in_area(page.area, true, |_| true);
    let solid = page.solid();
    let models: Vec<String> = solid
        .bodies
        .iter()
        .filter_map(|b| Some(b.model.as_ref()?.id.clone()))
        .collect();
    page.models(&models);
}

/// What somebody does with a file. Errors are fine.
fn use_it(path: &Path, bytes: Vec<u8>) -> bool {
    let Ok(Some(mut editor)) = Editor::open(path, bytes) else {
        return false;
    };
    let pages = editor.pages();
    for page in pages.iter().take(3) {
        look_at(page);
    }
    if path.extension().is_some_and(|e| e == "PcbDoc") {
        pages[0].check_rules();
        editor.drawing_facts(None, None, &["ISOTop".to_owned()]);
    }
    let none = Clipboard::default();
    for (page, shown) in pages.iter().enumerate().take(2) {
        let count = shown.objects.len() as u32;
        for object in (0..count).step_by(count as usize / 3 + 1) {
            let edit = Edit::Transform {
                objects: vec![object],
                motions: vec![Motion::Move { by: [50.0, -20.0] }],
                keep: true,
                side: false,
            };
            // A page that is gone afterwards is no trouble here.
            let _ = editor.apply(page, &edit, &none);
        }
        let all = Edit::Delete {
            objects: (0..count.min(5)).collect(),
        };
        let _ = editor.apply(page, &all, &none);
        let _ = editor.undo();
    }
    editor.to_bytes().is_ok()
}

/// A few of each kind. None is large, as there are many rounds.
fn chosen() -> Vec<std::path::PathBuf> {
    let mut all = Vec::new();
    for (extension, most, count) in [
        ("SchDoc", 300_000, 6),
        ("SchLib", 200_000, 6),
        ("PcbLib", 400_000, 6),
        ("PcbDoc", 2_500_000, 5),
        ("PCBDwf", 600_000, 2),
    ] {
        let mut files = common::files_in("", extension);
        files.retain(|p| std::fs::metadata(p).unwrap().len() < most);
        assert!(files.len() >= count, "{extension}: {}", files.len());
        // Spread over the whole list, because those next to each other are alike.
        all.extend((0..count).map(|i| files[i * files.len() / count].clone()));
    }
    all
}

/// A file by its name, and what is in it.
type Sample = (String, Vec<u8>);

fn number(name: &str, usual: usize) -> usize {
    let own = std::env::var(name).ok().and_then(|n| n.parse().ok());
    own.unwrap_or(usual)
}

/// Changes each of the files again and again, and uses the results.
fn try_all(
    files: &[Sample],
    rounds: usize,
    change: impl Fn(&[u8], &mut Dice) -> Option<Vec<u8>> + Sync,
    work: impl Fn(&str, Vec<u8>) -> bool + Sync,
) {
    let (from, rounds) = (number("TAMPER_FROM", 0), number("TAMPER_ROUNDS", rounds));
    let only = std::env::var("TAMPER_ONLY").unwrap_or_default();
    let jobs: Vec<_> = (from..from + rounds)
        .flat_map(|round| files.iter().map(move |f| (f, round)))
        .collect();
    let next = AtomicUsize::new(0);
    let (tried, worked) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let problems = Mutex::new(Vec::new());
    // What each thread is doing, and since when.
    let current: [Mutex<Option<(String, Instant)>>; 4] = Default::default();
    let working = AtomicUsize::new(current.len());
    let go_on = |current: &Mutex<Option<(String, Instant)>>| {
        while let Some(((file, bytes), round)) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
            let name = format!("{file}:{round}");
            if !only.is_empty() && only != name {
                continue;
            }
            NOW.with(|now| now.borrow_mut().clone_from(&name));
            let seed = bytes.len() as u64 * 7919 + *round as u64 * 104_729 + 1;
            let Some(wrong) = change(bytes, &mut Dice(seed)) else {
                continue;
            };
            tried.fetch_add(1, Ordering::Relaxed);
            let started = Instant::now();
            *current.lock().unwrap() = Some((name.clone(), started));
            match catch_unwind(AssertUnwindSafe(|| work(file, wrong))) {
                Ok(done) => _ = worked.fetch_add(done.into(), Ordering::Relaxed),
                Err(_) => problems.lock().unwrap().push(format!("{name} panics")),
            }
            *current.lock().unwrap() = None;
            if started.elapsed() > MOST_TIME {
                let long = format!("{name} takes {:?}", started.elapsed());
                problems.lock().unwrap().push(long);
            }
        }
        working.fetch_sub(1, Ordering::Relaxed);
    };
    let go_on = &go_on;
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while working.load(Ordering::Relaxed) > 0 {
                std::thread::sleep(Duration::from_millis(100));
                for one in &current {
                    if let Some((name, since)) = &*one.lock().unwrap()
                        && since.elapsed() > 2 * MOST_TIME
                    {
                        // Nothing else can stop it.
                        eprintln!("{name} takes too long");
                        std::process::abort();
                    }
                }
            }
        });
        for current in &current {
            scope.spawn(move || go_on(current));
        }
    });
    let problems = problems.into_inner().unwrap();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    if only.is_empty() {
        let (tried, worked) = (tried.into_inner(), worked.into_inner());
        assert!(tried * 10 >= jobs.len() * 9, "{tried} of {}", jobs.len());
        // If nothing can be opened any more, the changes are too rough to show anything.
        assert!(worked * 3 >= tried, "only {worked} of {tried} worked");
    }
}

#[test]
fn wrong_values_give_errors() {
    let read = |path: std::path::PathBuf| {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        (name, std::fs::read(path).unwrap())
    };
    let files: Vec<Sample> = chosen().into_iter().map(read).collect();
    try_all(&files, 6, tampered, |name, bytes| {
        use_it(Path::new(name), bytes)
    });
}

/// Changes a few numbers or references in a text of records, such as a STEP file or one of KiCad's.
fn change_numbers(data: &[u8], dice: &mut Dice) -> Option<Vec<u8>> {
    let mut data = data.to_vec();
    for _ in 0..1 + dice.next(6) {
        let start = dice.next(data.len());
        let begins = |i: &usize| {
            b"(, #".contains(&data[*i]) && data.get(i + 1).is_some_and(u8::is_ascii_digit)
        };
        let from = (start..data.len()).chain(0..start).find(begins)? + 1;
        let is_part = |b: &&u8| b.is_ascii_digit() || b"+-.eE".contains(b);
        let length = data[from..].iter().take_while(is_part).count();
        // Another record is as likely as a number that is too large.
        let other = dice.next(3000).to_string();
        let new = if dice.next(2) == 0 {
            other.as_str()
        } else {
            TEXTS[dice.next(TEXTS.len())]
        };
        data.splice(from..from + length, new.bytes());
    }
    Some(data)
}

/// 3D models come from many programs, and boards bring them along.
#[test]
fn wrong_numbers_in_models_give_errors() {
    let mut models = Vec::new();
    for path in common::files_in("", "PcbLib") {
        let package = Package::open(std::fs::read(&path).unwrap()).unwrap();
        for (name, data) in &package.contents().streams {
            if !name.starts_with("/Library/Models/") || data.len() > 60_000 {
                continue;
            }
            if let Ok(text) = altium::sch::binary::zlib_decompress(data) {
                let file = path.file_name().unwrap().to_string_lossy();
                models.push((format!("{file}{name}"), text));
            }
        }
    }
    assert!(models.len() > 50, "{}", models.len());
    let step = models.len() / 12;
    let models: Vec<Sample> = models.into_iter().step_by(step).collect();
    try_all(&models, 8, change_numbers, |_, text| {
        engine::step::read(&text).is_some()
    });
}

#[test]
fn wrong_numbers_in_kicad_sheets_give_errors() {
    let mut sheets: Vec<Sample> = Vec::new();
    for path in common::files_in("kicad", "kicad_sch") {
        let bytes = std::fs::read(&path).unwrap();
        if bytes.len() < 120_000 {
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            sheets.push((name, bytes));
        }
    }
    assert!(sheets.len() >= 3, "{}", sheets.len());
    let folder = std::env::temp_dir().join(format!("altidumb-tampered-{}", std::process::id()));
    let count = AtomicUsize::new(0);
    try_all(&sheets, 8, change_numbers, |name, text| {
        let own = folder.join(count.fetch_add(1, Ordering::Relaxed).to_string());
        std::fs::create_dir_all(&own).unwrap();
        let from = own.join(name).with_extension("kicad_sch");
        std::fs::write(&from, text).unwrap();
        let done = engine::kicad::import(&from, &own.join("Made.PrjPcb"));
        std::fs::remove_dir_all(&own).unwrap();
        done.is_ok()
    });
    std::fs::remove_dir_all(&folder).unwrap();
}
