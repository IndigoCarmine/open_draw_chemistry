//! Long calculations shared between the processor and the graphics card, by how fast each turns
//! out to be ([`share`]), with the card reached through molecule_optimizer_rs ([`gpu`]).
//!
//! The processor always starts, alone: most calculations are over before a card would be ready.
//! The card joins one that will take a while yet, and stays only if it helps. What it cannot do,
//! or fails at, the processor does, so a calculation never depends on it.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, Ordering};

pub mod gpu;
pub mod share;

/// What long calculations may use (a setting of the app). One a later version added reads as
/// the default (see [`crate::serde_compat`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(remote = "Self")]
pub enum Devices {
    /// The processor, and the graphics card where it makes the calculation faster.
    #[default]
    Automatic,
    CpuOnly,
}
crate::serde_compat::lenient_unit_enum!(Devices);

impl Devices {
    pub const ALL: [Devices; 2] = [Devices::Automatic, Devices::CpuOnly];

    pub fn label(self) -> &'static str {
        match self {
            Devices::Automatic => t!("compute.devices.automatic"),
            Devices::CpuOnly => t!("compute.devices.cpu_only"),
        }
    }
}

/// Why the graphics card is not used, or no longer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Off {
    /// The calculation has terms the card's code lacks.
    Unsupported,
    /// It was tried, and is too slow beside this processor.
    Slower,
    /// The least it can be given of so many atoms would keep it from drawing the screen.
    TooLarge,
    /// None that can compute (or only one simulated by the processor).
    Missing,
    /// The computer runs on its battery.
    Battery,
    /// It failed; the processor did its part again.
    Failed,
    /// The app ended without warning while the card was computing, the last time.
    Crashed,
    /// Its use cannot be noted (see [`gpu`]): should it end the app, it would do so every time.
    Unnoted,
}

impl Off {
    pub fn text(self) -> &'static str {
        match self {
            Off::Unsupported => t!("compute.off.unsupported"),
            Off::Slower => t!("compute.off.slower"),
            Off::TooLarge => t!("compute.off.too_large"),
            Off::Missing => t!("compute.off.missing"),
            Off::Battery => t!("compute.off.battery"),
            Off::Failed => t!("compute.off.failed"),
            Off::Crashed => t!("compute.off.crashed"),
            Off::Unnoted => t!("compute.off.unnoted"),
        }
    }
}

/// What a calculation runs on.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Status {
    /// The card's name, once it computes.
    pub gpu: Option<String>,
    /// The part of the calculation done so far that the card did, 0 to 1.
    pub share: f64,
    /// Why the card is not in use, if there is anything to say about it.
    pub off: Option<Off>,
}

impl Status {
    /// The line under the progress while the calculation is `running`, and under what it found.
    pub fn text(&self, running: bool) -> String {
        let percent = format!("{:.0}", (100.0 * self.share).max(1.0));
        // Did the card do any of it?
        let helped = self.gpu.is_some() && self.share > 0.0;
        // One let go is spoken of after the processor.
        let mut text = match (&self.gpu, self.off, running) {
            (Some(gpu), None, true) => {
                let percent = format!("{:.0}", 100.0 * self.share);
                t!("compute.on_both", gpu = gpu, percent = percent)
            }
            (Some(gpu), None, false) if helped => {
                t!("compute.ran_on_both", gpu = gpu, percent = percent)
            }
            (_, _, true) => t!("compute.on_cpu").to_owned(),
            (_, _, false) => t!("compute.ran_on_cpu").to_owned(),
        };
        let Some(off) = self.off else {
            return text;
        };
        text.push_str(t!("compute.off.separator"));
        match (helped, off) {
            (true, Off::Slower) => {
                text.push_str(&t!("compute.dropped.slower", percent = percent));
            }
            (true, Off::Failed) => {
                text.push_str(&t!("compute.dropped.failed", percent = percent));
            }
            _ => text.push_str(off.text()),
        }
        text
    }
}

/// Whether the computer runs on its battery. `false` where that is not known.
fn on_battery() -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
        let mut status = SYSTEM_POWER_STATUS::default();
        // SAFETY: fills in the structure it is given.
        let known = unsafe { GetSystemPowerStatus(&mut status) }.is_ok();
        // 0: unplugged, 1: plugged in, 255: unknown.
        known && status.ACLineStatus == 0
    }
    #[cfg(target_os = "linux")]
    {
        let read = |dir: &std::path::Path, name: &str| {
            std::fs::read_to_string(dir.join(name)).unwrap_or_default()
        };
        let Ok(supplies) = std::fs::read_dir("/sys/class/power_supply") else {
            return false;
        };
        let mains: Vec<bool> = supplies
            .flatten()
            .map(|s| s.path())
            .filter(|s| read(s, "type").trim() == "Mains")
            .map(|s| read(&s, "online").trim() == "1")
            .collect();
        !mains.is_empty() && !mains.contains(&true)
    }
    #[cfg(target_os = "macos")]
    {
        // Part of every macOS; takes a few milliseconds, on the card's thread.
        std::process::Command::new("/usr/bin/pmset")
            .args(["-g", "batt"])
            .output()
            .is_ok_and(|out| pmset_says_battery(&String::from_utf8_lossy(&out.stdout)))
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    false
}

/// Whether `pmset -g batt` answered that a Mac runs on its battery.
#[cfg(any(target_os = "macos", test))]
fn pmset_says_battery(answer: &str) -> bool {
    let first = answer.lines().next().unwrap_or_default();
    first.contains("'Battery Power'")
}

/// [`Devices`] as the user has set it, for the calculations to read.
static DEVICES: AtomicU8 = AtomicU8::new(0);

/// What calculations started from now on may use.
pub fn devices() -> Devices {
    match DEVICES.load(Ordering::Relaxed) {
        0 => Devices::Automatic,
        _ => Devices::CpuOnly,
    }
}

pub fn set_devices(devices: Devices) {
    DEVICES.store(u8::from(devices == Devices::CpuOnly), Ordering::Relaxed);
}

/// Calculations the card proved too slow for in this run of the app: their kind and number of
/// atoms. Not to be tried again.
static SLOWER: Mutex<Vec<(&'static str, usize)>> = Mutex::new(Vec::new());

/// Whether the card was too slow for a calculation of this `kind` with about as many atoms.
pub fn known_slower(kind: &str, atoms: usize) -> bool {
    let near = |known: usize| known.abs_diff(atoms) * 4 <= known;
    let slower = SLOWER.lock().unwrap_or_else(|e| e.into_inner());
    slower.iter().any(|&(k, n)| k == kind && near(n))
}

pub fn note_slower(kind: &'static str, atoms: usize) {
    let mut slower = SLOWER.lock().unwrap_or_else(|e| e.into_inner());
    slower.push((kind, atoms));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_later_versions_choice_reads_as_automatic() {
        for devices in Devices::ALL {
            let text = serde_json::to_string(&devices).unwrap();
            assert_eq!(serde_json::from_str::<Devices>(&text).unwrap(), devices);
        }
        let later: Devices = serde_json::from_str("\"GpuOnly\"").unwrap();
        assert_eq!(later, Devices::Automatic);
    }

    /// Nothing is in use once a search has ended, and a card let go is not said to be in use, but
    /// what it did is.
    #[test]
    fn the_status_says_what_is_in_use_and_what_was() {
        let of = |gpu: bool, share, off, running| {
            let gpu = gpu.then(|| "Card".to_owned());
            Status { gpu, share, off }.text(running)
        };
        let (on, ran) = (t!("compute.on_cpu"), t!("compute.ran_on_cpu"));
        let between = t!("compute.off.separator");
        assert_ne!(on, ran);
        assert_eq!(of(false, 0.0, None, true), on);
        assert_eq!(of(false, 0.0, None, false), ran);
        // At work, then done.
        let both = |key: &str| assert!(key.contains("Card") && key.contains("63"), "{key}");
        both(&of(true, 0.626, None, true));
        both(&of(true, 0.626, None, false));
        assert_ne!(of(true, 0.626, None, true), of(true, 0.626, None, false));
        // It was opened, but the processor had done everything first.
        assert_eq!(of(true, 0.0, None, false), ran);
        // Never used.
        let never = Off::TooLarge.text();
        assert_eq!(
            of(false, 0.0, Some(Off::TooLarge), true),
            format!("{on}{between}{never}")
        );
        // Let go after it did some, or before.
        let some = t!("compute.dropped.slower", percent = "15");
        assert_eq!(
            of(true, 0.15, Some(Off::Slower), true),
            format!("{on}{between}{some}")
        );
        let text = of(true, 0.15, Some(Off::Slower), false);
        assert_eq!(text, format!("{ran}{between}{some}"));
        let slower = Off::Slower.text();
        assert_eq!(
            of(true, 0.0, Some(Off::Slower), false),
            format!("{ran}{between}{slower}")
        );
        let failed = t!("compute.dropped.failed", percent = "15");
        assert!(of(true, 0.15, Some(Off::Failed), false).ends_with(&failed));
    }

    #[test]
    fn a_mac_on_its_battery_is_told_by_pmset() {
        let on =
            |power| format!("Now drawing from '{power}'\n -InternalBattery-0 80%; Battery Power\n");
        assert!(pmset_says_battery(&on("Battery Power")));
        assert!(!pmset_says_battery(&on("AC Power")));
        assert!(!pmset_says_battery(""));
    }

    #[test]
    fn a_card_too_slow_is_not_tried_again_for_the_like() {
        note_slower("test", 100);
        assert!(known_slower("test", 100) && known_slower("test", 120));
        assert!(!known_slower("test", 200) && !known_slower("other", 100));
    }
}
