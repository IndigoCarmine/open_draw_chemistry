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
    /// None that can compute (or only one simulated by the processor).
    Missing,
    /// The computer runs on its battery.
    Battery,
    /// It failed; the processor did its part again.
    Failed,
    /// The app ended without warning while the card was computing, the last time.
    Crashed,
}

impl Off {
    pub fn text(self) -> &'static str {
        match self {
            Off::Unsupported => t!("compute.off.unsupported"),
            Off::Slower => t!("compute.off.slower"),
            Off::Missing => t!("compute.off.missing"),
            Off::Battery => t!("compute.off.battery"),
            Off::Failed => t!("compute.off.failed"),
            Off::Crashed => t!("compute.off.crashed"),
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
    /// The line the progress shows.
    pub fn text(&self) -> String {
        let mut text = match &self.gpu {
            Some(gpu) => t!(
                "compute.on_both",
                gpu = gpu,
                percent = format!("{:.0}", 100.0 * self.share)
            ),
            None => t!("compute.on_cpu").to_owned(),
        };
        if let Some(off) = self.off {
            text.push_str(t!("compute.off.separator"));
            text.push_str(off.text());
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
    #[cfg(not(any(windows, target_os = "linux")))]
    false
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

    #[test]
    fn the_status_names_the_card_and_what_became_of_it() {
        assert_eq!(Status::default().text(), t!("compute.on_cpu"));
        let status = Status {
            gpu: Some("Card".into()),
            share: 0.626,
            off: Some(Off::Failed),
        };
        let text = status.text();
        assert!(text.contains("Card") && text.contains("63"), "{text}");
        assert!(text.ends_with(Off::Failed.text()), "{text}");
    }

    #[test]
    fn a_card_too_slow_is_not_tried_again_for_the_like() {
        note_slower("test", 100);
        assert!(known_slower("test", 100) && known_slower("test", 120));
        assert!(!known_slower("test", 200) && !known_slower("other", 100));
    }
}
