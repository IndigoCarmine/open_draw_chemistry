//! The graphics card for calculations: a device of its own, opened when a calculation first
//! wants it and kept.
//!
//! Not the window's device: the library cannot be given one, and a calculation that loses its
//! device then leaves the window's alone. On Windows it is a Vulkan one, whatever the window is
//! drawn with: Direct3D 12's shader compiler (FXC) refuses the library's minimiser. A broken
//! Vulkan driver or layer can end the process (see `graphics.rs`), so each use is noted in a
//! file of the process's own beforehand and the note cleared after ([`Note`]); one left over
//! keeps the card from being used, however often the app is started, until the user asks for it
//! again ([`allow_again`]). Where no note can be made the card is not used at all.
//!
//! wgpu reports a lost device or memory run out by panicking, in the thread that uses it. Those
//! are caught ([`Session::run`]), and the card is then left alone until the app is restarted.

use std::fs::File;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, TryLockError};
use std::time::{Duration, Instant};

use eframe::wgpu;
use molecule_optimizer_rs::fast::FastForceField;
use molecule_optimizer_rs::fast::gpu::{
    GpuContext, GpuContextOptions, GpuMinimizeOptions, GpuMinimizer,
};
use molecule_optimizer_rs::tasks::{Engine, EngineConfig, JobContext, JobHandle};

use super::Off;

/// The files in the app's [`crate::user_dir`] that are there while the card computes, one of
/// each running app: this, its process's number and [`NOTE_END`].
const NOTE_FILE: &str = "gpu-compute";
const NOTE_END: &str = ".txt";

/// The card, opened.
#[derive(Clone)]
pub struct Card {
    pub minimizer: Arc<GpuMinimizer>,
    pub name: String,
    /// Part of the processor: it shares its power and memory, and mostly draws the screen.
    pub integrated: bool,
}

impl Card {
    /// The longest one submission may keep the card from drawing the screen. (Windows resets a
    /// card that does not answer for 2 s.)
    pub fn longest_submission(&self) -> Duration {
        Duration::from_millis(if self.integrated { 25 } else { 50 })
    }
}

enum State {
    Unopened,
    Open(Card),
    Off(Off),
}

/// One calculation at a time uses the card.
static CARD: Mutex<State> = Mutex::new(State::Unopened);

/// Where the notes go; none until [`note_in`].
static NOTES: OnceLock<Option<PathBuf>> = OnceLock::new();

/// Note uses of the card in `dir`, or do not use it if there is no such folder. (The app's own
/// start says so; tests and tools leave no notes.)
pub fn note_in(dir: Option<PathBuf>) {
    if dir.as_deref().is_some_and(|dir| !left_over(dir).is_empty()) {
        *lock() = State::Off(Off::Crashed);
    }
    let _ = NOTES.set(dir);
}

/// The notes in `dir` nobody holds: of apps that ended while the card computed.
fn left_over(dir: &Path) -> Vec<PathBuf> {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
    files
        .filter(|file| {
            let name = file.file_name();
            let name = name.to_string_lossy();
            name.starts_with(NOTE_FILE) && name.ends_with(NOTE_END)
        })
        .map(|file| file.path())
        .filter(|note| File::open(note).is_ok_and(|file| file.try_lock().is_ok()))
        .collect()
}

/// The app is closing as it should, whatever the card is doing.
pub fn closing() {
    clear_note();
}

/// The user asks for the card again: try it afresh, whatever became of it.
pub fn allow_again() {
    // In use: then there is nothing to forget.
    let Ok(mut state) = CARD.try_lock() else {
        return;
    };
    if matches!(*state, State::Off(_)) {
        *state = State::Unopened;
        for note in NOTES
            .get()
            .iter()
            .flat_map(|dir| dir.iter())
            .flat_map(|dir| left_over(dir))
        {
            let _ = std::fs::remove_file(note);
        }
    }
}

fn lock() -> MutexGuard<'static, State> {
    CARD.lock().unwrap_or_else(|e| e.into_inner())
}

/// The use of the card by one calculation, until dropped.
pub struct Session {
    state: MutexGuard<'static, State>,
    pub card: Card,
}

impl Session {
    /// Open the card, or say why not. `None` while another calculation has it.
    pub fn open() -> Option<Result<Session, Off>> {
        let state = match CARD.try_lock() {
            Ok(state) => state,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => return None,
        };
        Some(Self::from(state))
    }

    fn from(mut state: MutexGuard<'static, State>) -> Result<Session, Off> {
        if let State::Off(off) = *state {
            return Err(off);
        }
        if super::on_battery() {
            return Err(Off::Battery);
        }
        write_note()?;
        if matches!(*state, State::Unopened) {
            *state = match catch_unwind(open_card) {
                Ok(Some(card)) => State::Open(card),
                Ok(None) => State::Off(Off::Missing),
                Err(_) => State::Off(Off::Failed),
            };
        }
        match &*state {
            State::Open(card) => {
                let card = card.clone();
                Ok(Session { state, card })
            }
            State::Off(off) => {
                let off = *off;
                clear_note();
                Err(off)
            }
            State::Unopened => unreachable!("opened above"),
        }
    }

    /// Run `work` on the card. It failed when `work` panics or returns `None`: the card is not
    /// used again then.
    pub fn run<T>(&mut self, work: impl FnOnce(&Card) -> Option<T>) -> Result<T, Off> {
        let card = self.card.clone();
        match catch_unwind(AssertUnwindSafe(|| work(&card))) {
            Ok(Some(done)) => Ok(done),
            _ => {
                // Never dropped: what a lost device does then is anyone's guess.
                std::mem::forget(card);
                let failed = std::mem::replace(&mut *self.state, State::Off(Off::Failed));
                std::mem::forget(failed);
                Err(Off::Failed)
            }
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        clear_note();
    }
}

/// A note of this process, locked while it is there. Dropping it takes it away, and no other.
struct Note {
    file: Option<File>,
    path: PathBuf,
}

impl Note {
    /// `None` where it cannot be written or locked.
    fn write(dir: &Path) -> Option<Note> {
        let name = format!("{NOTE_FILE}-{}", std::process::id());
        // It gets its name once it is locked: until then it would look left over.
        let unlocked = dir.join(format!("{name}.tmp"));
        let path = dir.join(name + NOTE_END);
        std::fs::create_dir_all(dir).ok()?;
        let file = File::create(&unlocked).ok()?;
        if file.try_lock().is_err() || std::fs::rename(&unlocked, &path).is_err() {
            drop(file);
            let _ = std::fs::remove_file(&unlocked);
            return None;
        }
        Some(Note {
            file: Some(file),
            path,
        })
    }
}

impl Drop for Note {
    fn drop(&mut self) {
        // While it is still locked, for the same reason; where that is not possible, after.
        let removed = std::fs::remove_file(&self.path).is_ok();
        drop(self.file.take());
        if !removed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// The note of the use under way.
static HELD: Mutex<Option<Note>> = Mutex::new(None);

fn write_note() -> Result<(), Off> {
    clear_note();
    if let Some(dir) = NOTES.get() {
        *HELD.lock().unwrap_or_else(|e| e.into_inner()) = Some(noted(dir.as_deref())?);
    }
    Ok(())
}

/// A note in `dir`, without which the card is not to be used.
fn noted(dir: Option<&Path>) -> Result<Note, Off> {
    dir.and_then(Note::write).ok_or(Off::Unnoted)
}

/// Take this process's own note away. One an earlier process left stays: [`allow_again`].
fn clear_note() {
    HELD.lock().unwrap_or_else(|e| e.into_inner()).take();
}

fn open_card() -> Option<Card> {
    let mut options = GpuContextOptions {
        allow_software: false,
        ..GpuContextOptions::default()
    };
    if cfg!(windows) && wgpu::Backends::from_env().is_none() {
        options.backends = wgpu::Backends::VULKAN;
    }
    let context = GpuContext::new_blocking_with(&options).ok()?;
    if context.is_software() {
        return None;
    }
    let info = context.adapter_info();
    let (driver, version) = (&info.driver, &info.driver_info);
    super::speeds::card_is(&format!("{}, {driver} {version}", info.name));
    Some(Card {
        name: info.name.clone(),
        integrated: info.device_type != wgpu::DeviceType::DiscreteGpu,
        minimizer: Arc::new(GpuMinimizer::new(&context)),
    })
}

/// Evaluations of every structure in one submission of the library's minimiser.
const EVALUATIONS: usize = 40;
/// Iterations of the first look at a card.
const GLANCE: usize = 5;
/// Iterations of the further ones: few enough that nearly all are made in one submission, though
/// some take two evaluations.
const TRIAL: usize = 30;
/// How often a trial that took too long is repeated: a busy processor may have been slow to ask.
const REPEATS: usize = 2;

/// How many structures of `tables`' molecule, like `coords`, the card minimises at once without
/// one submission taking longer than `budget`; at most `wanted`. 0: not even one.
///
/// How long a submission takes is known only once it is done, and a card that does not answer
/// for 2 s is reset. The library's always are [`EVALUATIONS`] of every structure, each with all
/// pairs of atoms. So this begins with one structure and an eighth of a submission, and tries
/// twice as many at once only while so many are within the budget: whatever the card, no step
/// takes much more than twice the budget. (Molecules of 300 atoms or more are not brought here.)
pub fn at_once(
    session: &mut Session,
    tables: &FastForceField,
    coords: &[f64],
    budget: Duration,
    wanted: usize,
    stop: &AtomicBool,
) -> Result<usize, Off> {
    largest(budget, wanted, stop, &mut |count, iterations| {
        trial(session, tables, coords, count, iterations)
    })
}

/// How long the card takes for `iterations` of `count` structures (see [`at_once`]).
pub fn trial(
    session: &mut Session,
    tables: &FastForceField,
    coords: &[f64],
    count: usize,
    iterations: usize,
) -> Result<Duration, Off> {
    let starts: Vec<Vec<f64>> = (0..count).map(|k| shaken(coords, k)).collect();
    let systems: Vec<_> = starts.iter().map(|at| (tables, at.as_slice())).collect();
    // Never converged: a submission's evaluations are all made.
    let options = GpuMinimizeOptions {
        max_iters: iterations,
        grad_tol: 0.0,
        ..Default::default()
    };
    // On one thread: the library hands the last structures of a call to its other threads.
    static ONE: OnceLock<Engine> = OnceLock::new();
    session.run(|card| {
        ONE.get_or_init(|| prompt_engine(1)).install(|| {
            let begun = Instant::now();
            card.minimizer.minimize(&systems, &options).ok()?;
            Some(begun.elapsed())
        })
    })
}

/// [`at_once`], with `trial` telling how long so many structures take for so many iterations.
fn largest(
    budget: Duration,
    wanted: usize,
    stop: &AtomicBool,
    trial: &mut dyn FnMut(usize, usize) -> Result<Duration, Off>,
) -> Result<usize, Off> {
    // How long a submission takes with so many structures, from one of fewer `iterations`.
    let mut whole = |count: usize, iterations: usize, most: Duration| {
        let mut least = Duration::MAX;
        for _ in 0..=REPEATS {
            let part = EVALUATIONS as f64 / iterations as f64;
            let took = trial(count, iterations)?.mul_f64(part);
            least = least.min(took);
            if least <= most {
                break;
            }
        }
        Ok(least)
    };
    // Once to have the programs compiled.
    whole(1, GLANCE, Duration::MAX)?;
    if whole(1, GLANCE, 2 * budget)? > 2 * budget {
        return Ok(0);
    }
    let (mut good, mut took) = (0, Duration::ZERO);
    while good < wanted && !stop.load(Ordering::Relaxed) {
        let next = (2 * good).clamp(1, wanted);
        let long = whole(next, TRIAL, budget)?;
        if long > budget {
            // As many as the times on either side say.
            let part = (budget - took).as_secs_f64() / (long - took).as_secs_f64();
            return Ok(good + ((next - good) as f64 * part) as usize);
        }
        (good, took) = (next, long);
    }
    Ok(good)
}

/// `coords` with every atom moved a little, differently for each `k`: away from a minimum.
fn shaken(coords: &[f64], k: usize) -> Vec<f64> {
    let mut state = k as u64 + 1;
    let mut random = || {
        // An LCG's upper bits are enough for this.
        state = state
            .wrapping_mul(0x5851_F42D_4C95_7F2D)
            .wrapping_add(0x1405_7B7E_F767_814F);
        (state >> 40) as f64 / (1u64 << 24) as f64 - 0.5
    };
    coords.iter().map(|x| x + 0.4 * random()).collect()
}

/// Threads beside the library's own pool ([`Engine::global`]), for what waits for the card (one
/// calculation at a time) and for short steps: in that pool a waiting one would keep a processor
/// from the work.
pub fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| prompt_engine(prompt_threads(Engine::global().num_threads())))
}

/// How many threads wait for the card, of a processor with `threads`: few enough that the window
/// is not kept waiting, and one more than a card that hangs can hold up.
fn prompt_threads(threads: usize) -> usize {
    (threads / 2).max(2)
}

/// An engine whose threads run as soon as they have something to do. They mostly wait for the
/// card; with the processor busy on every thread, Windows would let one that the card has answered
/// wait for tens of milliseconds, and the card with it. So the others stand back.
fn prompt_engine(threads: usize) -> Engine {
    super::stand_back();
    Engine::new(EngineConfig {
        num_threads: Some(threads),
        ..EngineConfig::default()
    })
    .expect("thread pool")
}

/// [`Engine::spawn`] on a thread of its own, for a calculation that mostly waits for the devices
/// it is shared between: from a pool it would take a thread to its end, and once there is none
/// left the next would neither start nor hear that it is cancelled.
pub fn spawn<R, S>(
    initial: S,
    total: usize,
    work: impl FnOnce(JobContext<S>) -> molecule_optimizer_rs::Result<R> + Send + 'static,
) -> JobHandle<R, S>
where
    R: Send + 'static,
    S: Clone + Send + Sync + 'static,
{
    let own = Engine::new(EngineConfig {
        num_threads: Some(1),
        ..EngineConfig::default()
    });
    match own {
        // The thread ends with the job.
        Ok(own) => own.spawn(initial, total, work),
        Err(_) => engine().spawn(initial, total, work),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A note stays until its own process takes it away, or the user asks for the card again.
    #[test]
    fn only_a_process_takes_its_own_note_away() {
        let dir = std::env::temp_dir().join(format!("odc-gpu-note-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(left_over(&dir).is_empty());
        let crashed = dir.join(format!("{NOTE_FILE}-1{NOTE_END}"));
        File::create(&crashed).unwrap();
        assert_eq!(left_over(&dir), std::slice::from_ref(&crashed));
        // Another app that computes, and this one: neither is left over.
        let other = dir.join(format!("{NOTE_FILE}-2{NOTE_END}"));
        let computing = File::create(&other).unwrap();
        computing.lock().unwrap();
        let own = Note::write(&dir).unwrap();
        assert!(own.path.exists());
        assert_eq!(left_over(&dir), std::slice::from_ref(&crashed));
        // Done, or the app closing.
        let path = own.path.clone();
        drop(own);
        assert!(!path.exists());
        assert!(crashed.exists() && other.exists());
        drop(computing);
        assert_eq!(left_over(&dir).len(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn without_a_note_the_card_is_not_used() {
        assert_eq!(noted(None).err(), Some(Off::Unnoted));
        let dir = std::env::temp_dir().join(format!("odc-gpu-unnoted-{}", std::process::id()));
        // The app's folder is made at the first start.
        let own = dir.join("new");
        assert!(noted(Some(&own)).is_ok());
        assert!(own.is_dir());
        // A file is in its place: nothing can be written there.
        let file = dir.join("file");
        File::create(&file).unwrap();
        assert_eq!(noted(Some(&file)).err(), Some(Off::Unnoted));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Whatever the card, no submission is more than twice the budget.
    #[test]
    fn a_card_is_tried_step_by_step() {
        let budget = Duration::from_millis(25);
        // `one`: a submission of one structure (µs); `side`: so many take no longer than one.
        let go = |one: u64, side: usize, wanted: usize| {
            let mut longest = Duration::ZERO;
            let mut trial = |count: usize, iterations: usize| {
                let took = one * count.div_ceil(side) as u64 * iterations as u64 / 40;
                longest = longest.max(Duration::from_micros(took));
                Ok(Duration::from_micros(took))
            };
            let most = largest(budget, wanted, &AtomicBool::new(false), &mut trial);
            (most.unwrap(), longest)
        };
        assert_eq!(go(300, 1, 64).0, 64);
        assert_eq!(go(1000, 1, 64).0, 25);
        assert_eq!(go(20_000, 40, 40).0, 40);
        for one in [100, 1000, 10_000, 24_000, 40_000] {
            for side in [1, 40] {
                let (most, longest) = go(one, side, 4096);
                assert!(
                    most <= 4096 && longest <= 2 * budget,
                    "{one} {side} {longest:?}"
                );
                assert!(one * most.div_ceil(side) as u64 <= 25_000 || side > 1);
            }
        }
        // A molecule far too large for it: only an eighth of a submission is made.
        let (most, longest) = go(800_000, 1, 64);
        assert_eq!((most, longest), (0, Duration::from_millis(100)));
        // The processor was busy once: that is not the card's doing.
        let mut times = 0;
        let mut trial = |_: usize, iterations: usize| {
            times += 1;
            let late = if times == 4 { 60 } else { 0 };
            Ok(Duration::from_micros(100 * iterations as u64) + Duration::from_millis(late))
        };
        let most = largest(budget, 64, &AtomicBool::new(false), &mut trial);
        assert_eq!(most, Ok(64));
        let lost = largest(budget, 64, &AtomicBool::new(false), &mut |_, _| {
            Err(Off::Failed)
        });
        assert_eq!(lost, Err(Off::Failed));
    }

    /// wgpu panics when the device is lost.
    #[test]
    #[ignore = "needs a graphics card"]
    fn a_failed_card_is_left_alone_until_asked_for_again() {
        let Ok(mut session) = Session::open().unwrap() else {
            panic!("no card");
        };
        assert_eq!(session.run(|_| Some(1)), Ok(1));
        let lost = session.run(|_| -> Option<i32> { panic!("the device is lost") });
        assert_eq!(lost, Err(Off::Failed));
        drop(session);
        assert_eq!(Session::open().unwrap().err(), Some(Off::Failed));
        allow_again();
        assert!(Session::open().unwrap().is_ok());
    }
}
