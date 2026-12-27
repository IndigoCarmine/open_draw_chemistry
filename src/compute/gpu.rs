//! The graphics card for calculations: a device of its own, opened when a calculation first
//! wants it and kept.
//!
//! Not the window's device: the library cannot be given one, and a calculation that loses its
//! device then leaves the window's alone. On Windows it is a Vulkan one, whatever the window is
//! drawn with: Direct3D 12's shader compiler (FXC) refuses the library's minimiser. A broken
//! Vulkan driver or layer can end the process (see `graphics.rs`), so each use is noted in a
//! file beforehand and the note cleared after; one left over keeps the card from being used
//! until the user asks for it again ([`allow_again`]).
//!
//! wgpu reports a lost device or memory run out by panicking, in the thread that uses it. Those
//! are caught ([`Session::run`]), and the card is then left alone until the app is restarted.

use std::fs::File;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, TryLockError};
use std::time::Duration;

use eframe::wgpu;
use molecule_optimizer_rs::fast::gpu::{GpuContext, GpuContextOptions, GpuMinimizer};
use molecule_optimizer_rs::tasks::{Engine, EngineConfig};

use super::Off;

/// The file in the app's [`crate::user_dir`] that is there while the card computes.
const NOTE_FILE: &str = "gpu-compute.txt";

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

/// Where the note goes; none until [`note_in`].
static NOTE: OnceLock<PathBuf> = OnceLock::new();

/// Note uses of the card in `dir` (the app's own start does; tests and tools leave no notes).
pub fn note_in(dir: &Path) {
    let note = dir.join(NOTE_FILE);
    if left_over(&note) {
        *lock() = State::Off(Off::Crashed);
    }
    let _ = NOTE.set(note);
}

/// Whether `note` is there and nobody holds it: another window of the app may be computing.
fn left_over(note: &Path) -> bool {
    File::open(note).is_ok_and(|file| file.try_lock().is_ok())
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
        clear_note();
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
        write_note();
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

/// The note of the use under way, locked while the app runs.
static HELD: Mutex<Option<File>> = Mutex::new(None);

fn write_note() {
    let Some(note) = NOTE.get() else {
        return;
    };
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    // Where it cannot be written or another window of the app holds it, there is none.
    *held = File::create(note)
        .ok()
        .filter(|file| file.try_lock().is_ok());
}

fn clear_note() {
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    let held = held.take().is_some();
    if let Some(note) = NOTE.get()
        && (held || left_over(note))
    {
        let _ = std::fs::remove_file(note);
    }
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
    Some(Card {
        name: info.name.clone(),
        integrated: info.device_type != wgpu::DeviceType::DiscreteGpu,
        minimizer: Arc::new(GpuMinimizer::new(&context)),
    })
}

/// Threads beside the library's own pool ([`Engine::global`]), for what waits for the card and
/// for the calculations sharing their work with it: in that pool each would keep a processor
/// from the work.
pub fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| {
        let threads = (Engine::global().num_threads() / 2).max(4);
        Engine::new(EngineConfig {
            num_threads: Some(threads),
            ..EngineConfig::default()
        })
        .expect("thread pool")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_left_over_says_the_app_ended_while_computing() {
        let dir = std::env::temp_dir().join(format!("odc-gpu-note-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let note = dir.join(NOTE_FILE);
        assert!(!left_over(&note));
        let held = File::create(&note).unwrap();
        held.lock().unwrap();
        assert!(!left_over(&note), "another window of the app computes");
        drop(held);
        assert!(left_over(&note));
        std::fs::remove_dir_all(&dir).unwrap();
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
