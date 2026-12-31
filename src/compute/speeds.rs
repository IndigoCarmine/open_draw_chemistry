//! How fast this computer's processor and graphics card were, by kind and size of calculation and
//! number of atoms: a calculation is shared out by what the last like it showed
//! ([`super::share`]), and corrected as it runs.
//!
//! Kept in [`FILE`] in the app's [`crate::user_dir`], on this computer only. All of it is
//! forgotten when the app's version, the processor, the number of its threads, the card or its
//! driver is another. A file that is missing or cannot be read is an empty one, and one that cannot
//! be written means that the speeds last until the app is closed. Several running apps add to the
//! same file: each takes in what is there before it writes.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const FILE: &str = "compute-speeds.json";
/// Molecules whose atoms differ by at most this part count as alike.
const ALIKE: f64 = 0.25;
/// A card found too slow is tried again after so long: something else may have kept it busy.
const TRY_AGAIN: Duration = Duration::from_secs(7 * 24 * 3600);
/// Speeds kept.
const MOST: usize = 200;

/// What each device did in a second, of whatever the kind of calculation counts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Speed {
    pub cpu: f64,
    /// `None` if the card has not been measured.
    pub gpu: Option<f64>,
}

impl Speed {
    /// Whether the card is too slow to be of use beside the processor.
    pub fn slower(&self) -> bool {
        self.gpu
            .is_some_and(|gpu| gpu < super::share::HELPS * self.cpu)
    }

    /// The same with `per` of the units in one.
    pub fn per(self, per: f64) -> Speed {
        Speed {
            cpu: self.cpu / per,
            gpu: self.gpu.map(|gpu| gpu / per),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct Entry {
    kind: String,
    atoms: usize,
    cpu: f64,
    gpu: Option<f64>,
    /// When the card was measured (seconds since 1970).
    at: u64,
    /// When either was.
    noted: u64,
}

impl Entry {
    fn sound(&self) -> bool {
        let good = |speed: f64| speed.is_finite() && speed > 0.0;
        good(self.cpu) && self.gpu.is_none_or(good)
    }

    /// Whether it is of the same `kind` with as many `atoms`, or nearly.
    fn same(&self, kind: &str, atoms: usize) -> bool {
        self.kind == kind && self.atoms.abs_diff(atoms) * 20 <= atoms
    }
}

/// What the speeds were measured with.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
struct Computer {
    app: String,
    /// The processor's name, where it tells it ([`processor`]).
    processor: Option<String>,
    threads: usize,
    /// What the window is drawn with, which is known without opening the card.
    window: Option<String>,
    /// The card that computes, once it has been opened.
    card: Option<String>,
}

#[derive(Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct Speeds {
    computer: Computer,
    speeds: Vec<Entry>,
    #[serde(skip)]
    file: Option<PathBuf>,
}

impl Speeds {
    /// Those in `dir`, if they are of this `computer` (whose card is not known yet).
    fn load(dir: Option<&Path>, computer: Computer) -> Speeds {
        let mut speeds = Speeds {
            computer,
            speeds: Vec::new(),
            file: dir.map(|dir| dir.join(FILE)),
        };
        speeds.take_in();
        speeds
    }

    /// Take in what the file has of this computer: another running app may have added to it. Of
    /// the same measured twice the later counts.
    fn take_in(&mut self) {
        let read = || {
            let text = std::fs::read(self.file.as_ref()?).ok()?;
            serde_json::from_slice::<Speeds>(&text).ok()
        };
        let Some(theirs) = read() else {
            return;
        };
        let card = self.computer.card.clone().or(theirs.computer.card.clone());
        let ours = Computer {
            card: theirs.computer.card.clone().and(card.clone()),
            ..self.computer.clone()
        };
        if theirs.computer != ours {
            return;
        }
        self.computer.card = card;
        for entry in theirs.speeds.into_iter().filter(Entry::sound) {
            let known = |e: &Entry| e.same(&entry.kind, entry.atoms) && e.noted >= entry.noted;
            if !self.speeds.iter().any(known) {
                self.put(entry);
            }
        }
    }

    /// In the place of that for as many atoms, or nearly.
    fn put(&mut self, entry: Entry) {
        self.speeds.retain(|e| !e.same(&entry.kind, entry.atoms));
        self.speeds.push(entry);
        // The oldest go.
        self.speeds.sort_by_key(|e| e.noted);
        let more = self.speeds.len().saturating_sub(MOST);
        self.speeds.drain(..more);
    }

    fn save(&mut self) {
        self.take_in();
        let Some(file) = &self.file else {
            return;
        };
        if let Ok(text) = serde_json::to_vec_pretty(self) {
            let _ = crate::fs_util::write_atomically(file, &text);
        }
    }

    fn card_is(&mut self, card: &str) {
        if self.computer.card.as_deref().is_some_and(|c| c != card) {
            self.speeds.clear();
        }
        self.computer.card = Some(card.to_owned());
    }

    fn of(&self, kind: &str, atoms: usize, now: u64) -> Option<Speed> {
        let apart = |e: &Entry| e.atoms.abs_diff(atoms);
        let entry = (self.speeds.iter())
            .filter(|e| e.kind == kind && apart(e) as f64 <= ALIKE * e.atoms as f64)
            .min_by_key(|e| apart(e))?;
        let mut speed = Speed {
            cpu: entry.cpu,
            gpu: entry.gpu,
        };
        // (A clock set back makes it old too.)
        let old = now
            .checked_sub(entry.at)
            .is_none_or(|age| age > TRY_AGAIN.as_secs());
        if old && speed.slower() {
            speed.gpu = None;
        }
        Some(speed)
    }

    fn note(&mut self, kind: &str, atoms: usize, speed: Speed, now: u64) {
        let mut entry = Entry {
            kind: kind.to_owned(),
            atoms,
            cpu: speed.cpu,
            gpu: speed.gpu,
            at: now,
            noted: now,
        };
        if !entry.sound() {
            return;
        }
        if let Some(last) = self.speeds.iter().find(|e| e.same(kind, atoms))
            && entry.gpu.is_none()
        {
            // The card took no part this time.
            (entry.gpu, entry.at) = (last.gpu, last.at);
        }
        self.put(entry);
    }
}

/// The processor's name as it gives it itself. `None` for one that is not of the x86 family: a
/// Mac's then has the name of its graphics, which is looked at too.
fn processor() -> Option<String> {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::__cpuid;
        // SAFETY: every x86-64 processor has the instruction; which leaves it knows is asked first.
        #[allow(unused_unsafe)] // Safe to call in later versions of Rust.
        let leaf = |leaf| unsafe { __cpuid(leaf) };
        if leaf(0x8000_0000).eax < 0x8000_0004 {
            return None;
        }
        let name: Vec<u8> = (0x8000_0002..=0x8000_0004)
            .map(leaf)
            .flat_map(|r| [r.eax, r.ebx, r.ecx, r.edx])
            .flat_map(u32::to_le_bytes)
            .take_while(|&b| b != 0)
            .collect();
        Some(String::from_utf8_lossy(&name).trim().to_owned())
    }
    #[cfg(not(target_arch = "x86_64"))]
    None
}

static SPEEDS: Mutex<Option<Speeds>> = Mutex::new(None);

fn lock() -> MutexGuard<'static, Option<Speeds>> {
    SPEEDS.lock().unwrap_or_else(|e| e.into_inner())
}

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |d| d.as_secs())
}

/// Remember the speeds in `dir` from now on. `window` is what the window is drawn with. (Until the
/// app's start says so, as in tests and tools, they last as long as the process.)
pub fn keep_in(dir: Option<&Path>, window: Option<String>) {
    let computer = Computer {
        app: crate::APP_VERSION.to_owned(),
        processor: processor(),
        threads: std::thread::available_parallelism().map_or(0, usize::from),
        window,
        card: None,
    };
    *lock() = Some(Speeds::load(dir, computer));
}

/// The card that computes is `card`, with its driver.
pub(super) fn card_is(card: &str) {
    lock().get_or_insert_default().card_is(card);
}

/// How fast calculations of this `kind` were with about as many atoms.
pub fn of(kind: &str, atoms: usize) -> Option<Speed> {
    lock().as_ref()?.of(kind, atoms, now())
}

pub fn note(kind: &str, atoms: usize, speed: Speed) {
    let mut speeds = lock();
    let speeds = speeds.get_or_insert_default();
    speeds.note(kind, atoms, speed, now());
    speeds.save();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn computer() -> Computer {
        Computer {
            app: "1.0.0".to_owned(),
            processor: Some("Processor 1".to_owned()),
            threads: 8,
            window: Some("Card, driver 1".to_owned()),
            card: None,
        }
    }

    fn speed(cpu: f64, gpu: f64) -> Speed {
        Speed {
            cpu,
            gpu: Some(gpu),
        }
    }

    #[test]
    fn like_calculations_are_known_and_others_not() {
        let mut speeds = Speeds::default();
        speeds.note("a", 100, speed(10.0, 40.0), 1000);
        speeds.note("a", 120, speed(8.0, 30.0), 1000);
        assert_eq!(speeds.of("a", 104, 1000), Some(speed(10.0, 40.0)));
        assert_eq!(speeds.of("a", 119, 1000), Some(speed(8.0, 30.0)));
        assert_eq!(speeds.of("a", 200, 1000), None);
        assert_eq!(speeds.of("b", 100, 1000), None);
        // Measured again: the later counts; without the card, what is known of that stays.
        speeds.note("a", 101, speed(12.0, 44.0), 2000);
        assert_eq!(speeds.of("a", 100, 2000), Some(speed(12.0, 44.0)));
        let alone = Speed {
            cpu: 13.0,
            gpu: None,
        };
        speeds.note("a", 100, alone, 3000);
        assert_eq!(speeds.of("a", 100, 3000), Some(speed(13.0, 44.0)));
        assert_eq!(speeds.speeds.len(), 2);
        // What makes no sense is not noted.
        speeds.note("c", 100, speed(f64::NAN, 1.0), 1000);
        speeds.note("c", 100, speed(0.0, 1.0), 1000);
        assert_eq!(speeds.of("c", 100, 1000), None);
        for atoms in 0..=MOST {
            speeds.note(&format!("d{atoms}"), 100, speed(1.0, 1.0), 1000);
        }
        assert_eq!(speeds.speeds.len(), MOST);
    }

    #[test]
    fn a_card_too_slow_is_tried_again_after_a_while() {
        let mut speeds = Speeds::default();
        let slow = speed(100.0, 10.0);
        assert!(slow.slower() && !speed(100.0, 90.0).slower());
        speeds.note("a", 50, slow, 1_000_000);
        let week = TRY_AGAIN.as_secs();
        let untried = Speed {
            cpu: 100.0,
            gpu: None,
        };
        assert_eq!(speeds.of("a", 50, 1_000_000 + week), Some(slow));
        assert_eq!(speeds.of("a", 50, 1_000_001 + week), Some(untried));
        assert_eq!(speeds.of("a", 50, 999_999), Some(untried));
        // A search without the card does not make it younger.
        speeds.note("a", 50, untried, 1_000_000 + week);
        assert_eq!(speeds.of("a", 50, 1_000_001 + week), Some(untried));
        // A useful one stays known.
        speeds.note("a", 50, speed(100.0, 300.0), 0);
        assert!(speeds.of("a", 50, 100 * week).unwrap().gpu.is_some());
    }

    #[test]
    fn they_are_kept_for_the_same_computer_only() {
        let dir = tempfile::tempdir().unwrap();
        let load = |computer| Speeds::load(Some(dir.path()), computer);
        // None yet.
        let mut speeds = load(computer());
        assert!(speeds.speeds.is_empty());
        speeds.card_is("Card 1");
        speeds.note("a", 100, speed(10.0, 40.0), 1000);
        speeds.save();
        assert_eq!(load(computer()), speeds);
        let others = [
            Computer {
                app: "1.0.1".to_owned(),
                ..computer()
            },
            Computer {
                threads: 4,
                ..computer()
            },
            Computer {
                processor: Some("Processor 2".to_owned()),
                ..computer()
            },
            Computer {
                window: Some("Card, driver 2".to_owned()),
                ..computer()
            },
        ];
        for other in others {
            let loaded = load(other.clone());
            assert!(loaded.speeds.is_empty());
            assert_eq!(loaded.computer, other);
        }
        // The same card opened, and another.
        let mut again = load(computer());
        again.card_is("Card 1");
        assert_eq!(again.speeds.len(), 1);
        again.card_is("Card 2");
        assert!(again.speeds.is_empty());
        // Another app still has the first: neither spoils what the other knows.
        again.save();
        assert!(again.speeds.is_empty());
        speeds.save();
        assert_eq!(load(computer()), speeds);
    }

    #[test]
    fn apps_running_side_by_side_add_to_the_same_file() {
        let dir = tempfile::tempdir().unwrap();
        let load = || Speeds::load(Some(dir.path()), computer());
        let (mut one, mut other) = (load(), load());
        one.card_is("Card 1");
        one.note("a", 100, speed(10.0, 40.0), 1000);
        one.note("b", 100, speed(1.0, 4.0), 1000);
        one.save();
        // This one has not opened the card.
        let alone = Speed {
            cpu: 7.0,
            gpu: None,
        };
        other.note("c", 100, alone, 1500);
        other.note("a", 100, speed(12.0, 44.0), 2000);
        other.save();
        one.note("d", 100, speed(2.0, 3.0), 3000);
        one.save();
        for speeds in [one, load()] {
            assert_eq!(speeds.of("a", 100, 3000), Some(speed(12.0, 44.0)));
            assert_eq!(speeds.of("b", 100, 3000), Some(speed(1.0, 4.0)));
            assert_eq!(speeds.of("c", 100, 3000), Some(alone));
            assert_eq!(speeds.of("d", 100, 3000), Some(speed(2.0, 3.0)));
            assert_eq!(speeds.speeds.len(), 4);
        }
        // One that cannot write to it still knows its own.
        other.note("e", 100, alone, 4000);
        other.take_in();
        assert!(other.of("e", 100, 4000).is_some() && other.of("d", 100, 4000).is_some());
    }

    #[test]
    fn a_processor_of_the_x86_family_has_a_name() {
        let name = processor();
        assert_eq!(name.is_some(), cfg!(target_arch = "x86_64"));
        assert!(name.is_none_or(|n| n.len() > 3));
    }

    #[test]
    fn a_damaged_or_unwritable_file_does_no_harm() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        let mut good = Speeds::load(Some(dir.path()), computer());
        good.note("a", 100, speed(10.0, 40.0), 1000);
        good.save();
        let whole = std::fs::read_to_string(&file).unwrap();
        let negative = whole.replace("10.0", "-10.0");
        assert_ne!(negative, whole);
        for text in [
            "",
            "{",
            "[1, 2]",
            "\u{0}\u{1}",
            &whole[..whole.len() / 2],
            &negative,
        ] {
            std::fs::write(&file, text).unwrap();
            assert!(
                Speeds::load(Some(dir.path()), computer()).speeds.is_empty(),
                "{text}"
            );
        }
        // No folder, or a folder in the file's place: they are known all the same.
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        for dir in [None, Some(dir.path())] {
            let mut speeds = Speeds::load(dir, computer());
            speeds.note("a", 100, speed(10.0, 40.0), 1000);
            speeds.save();
            assert!(speeds.of("a", 100, 1000).is_some());
        }
    }
}
