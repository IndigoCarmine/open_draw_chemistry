//! The clipboard of X11: a window that owns the CLIPBOARD selection and a thread that answers
//! what is asked of it (ICCCM 2.6), and, as the app closes, the clipboard manager
//! (<https://freedesktop.org/wiki/ClipboardManager/>).
//!
//! Its connection is its own: neither winit's nor arboard's sees any of this.

use std::error::Error;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, PropMode,
    SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, SelectionRequestEvent, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{COPY_DEPTH_FROM_PARENT, COPY_FROM_PARENT, CURRENT_TIME, NONE};

use crate::ole::offer::Offer;

/// How long the app waits as it closes for the clipboard manager to take what was copied.
const HAND_OVER: Duration = Duration::from_millis(500);

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        CLIPBOARD,
        CLIPBOARD_MANAGER,
        SAVE_TARGETS,
        TARGETS,
        MULTIPLE,
        ATOM_PAIR,
        OPEN_DRAW_CHEMISTRY,
    }
}

type Targets = Vec<(Atom, &'static str)>;

/// How far the clipboard manager is.
#[derive(Default)]
struct Manager {
    /// It has said that it is done. Some do so at once, and only then ask.
    answered: bool,
    /// It has been given something.
    given: bool,
}

struct Owner {
    connection: RustConnection,
    window: u32,
    atoms: Atoms,
    /// What was copied, with the atoms of its targets; `None` once another program has copied.
    offer: Mutex<Option<(Offer, Targets)>>,
    /// While the clipboard manager is asked.
    manager: Mutex<Option<Manager>>,
    progress: Condvar,
}

static OWNER: Mutex<Option<Arc<Owner>>> = Mutex::new(None);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Offer `offer` until another program copies something.
pub fn set(offer: Offer) -> Result<(), Box<dyn Error>> {
    let mut owner = lock(&OWNER);
    if let Some(running) = &*owner {
        return running.set(offer);
    }
    let started = Arc::new(Owner::new()?);
    started.set(offer)?;
    let serving = started.clone();
    std::thread::Builder::new()
        .name("clipboard".into())
        .spawn(move || {
            if let Err(e) = serving.serve() {
                eprintln!("warn: the clipboard's connection ended: {e}");
            }
            // The next copy starts another.
            *lock(&OWNER) = None;
        })?;
    *owner = Some(started);
    Ok(())
}

/// Ask the clipboard manager to keep what was copied, and wait for it, but not for long.
pub fn hand_over() {
    let owner = lock(&OWNER).clone();
    if let Some(owner) = owner
        && let Err(e) = owner.hand_over()
    {
        eprintln!("warn: the clipboard manager was not asked: {e}");
    }
}

impl Owner {
    fn new() -> Result<Self, Box<dyn Error>> {
        let (connection, screen) = RustConnection::connect(None)?;
        let atoms = Atoms::new(&connection)?.reply()?;
        let window = connection.generate_id()?;
        let screen = &connection.setup().roots[screen];
        connection
            .create_window(
                COPY_DEPTH_FROM_PARENT,
                window,
                screen.root,
                0,
                0,
                1,
                1,
                0,
                WindowClass::COPY_FROM_PARENT,
                COPY_FROM_PARENT,
                &CreateWindowAux::new(),
            )?
            .check()?;
        Ok(Self {
            connection,
            window,
            atoms,
            offer: Mutex::new(None),
            manager: Mutex::new(None),
            progress: Condvar::new(),
        })
    }

    fn set(&self, offer: Offer) -> Result<(), Box<dyn Error>> {
        let mut targets = Targets::new();
        for name in offer.targets() {
            let atom = self.connection.intern_atom(false, name.as_bytes())?;
            targets.push((atom.reply()?.atom, name));
        }
        // Held until the selection is ours: the loss of an earlier one (see `serve`) is not
        // taken for the loss of this.
        let mut held = lock(&self.offer);
        self.connection
            .set_selection_owner(self.window, self.atoms.CLIPBOARD, CURRENT_TIME)?
            .check()?;
        if !self.owns()? {
            return Err("another program keeps the clipboard".into());
        }
        *held = Some((offer, targets));
        Ok(())
    }

    fn owns(&self) -> Result<bool, Box<dyn Error>> {
        let owner = self.connection.get_selection_owner(self.atoms.CLIPBOARD)?;
        Ok(owner.reply()?.owner == self.window)
    }

    /// Answer the other programs, for as long as there is a connection.
    fn serve(&self) -> Result<(), Box<dyn Error>> {
        loop {
            match self.connection.wait_for_event()? {
                Event::SelectionRequest(request) => self.answer(&request)?,
                Event::SelectionClear(_) => {
                    let mut held = lock(&self.offer);
                    if !self.owns()? {
                        *held = None;
                    }
                }
                Event::SelectionNotify(done) if done.selection == self.atoms.CLIPBOARD_MANAGER => {
                    if let Some(manager) = &mut *lock(&self.manager) {
                        manager.answered = true;
                    }
                    self.progress.notify_all();
                }
                _ => {}
            }
        }
    }

    fn answer(&self, request: &SelectionRequestEvent) -> Result<(), Box<dyn Error>> {
        // A program of before ICCCM names no property: it is the target's.
        let property = match request.property {
            NONE => request.target,
            property => property,
        };
        let given = if request.selection != self.atoms.CLIPBOARD {
            false
        } else if request.target == self.atoms.MULTIPLE {
            self.give_many(request.requestor, property)?
        } else {
            self.give(request.requestor, property, request.target)?
        };
        let done = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: request.time,
            requestor: request.requestor,
            selection: request.selection,
            target: request.target,
            property: if given { property } else { NONE },
        };
        self.connection
            .send_event(false, request.requestor, EventMask::NO_EVENT, done)?
            .ignore_error();
        self.connection.flush()?;
        // A list of targets is not yet what was copied.
        if given && request.target != self.atoms.TARGETS {
            if let Some(manager) = &mut *lock(&self.manager) {
                manager.given = true;
            }
            self.progress.notify_all();
        }
        Ok(())
    }

    /// Put what `target` names into `property` of the window that asks. Whether it was there.
    fn give(&self, to: u32, property: Atom, target: Atom) -> Result<bool, Box<dyn Error>> {
        let held = lock(&self.offer);
        let Some((offer, targets)) = &*held else {
            return Ok(false);
        };
        // The window may be gone by now, which is no error of ours.
        if target == self.atoms.TARGETS {
            let own = [
                self.atoms.TARGETS,
                self.atoms.MULTIPLE,
                self.atoms.SAVE_TARGETS,
            ];
            let all: Vec<Atom> = targets.iter().map(|(atom, _)| *atom).chain(own).collect();
            self.connection
                .change_property32(PropMode::REPLACE, to, property, AtomEnum::ATOM, &all)?
                .ignore_error();
            return Ok(true);
        }
        let named = targets.iter().find(|(atom, _)| *atom == target);
        let Some(bytes) = named.and_then(|(_, name)| offer.get(name)) else {
            return Ok(false);
        };
        // In one piece: with the server's big requests that is up to 16 MB.
        if bytes.len() + 64 > self.connection.maximum_request_bytes() {
            return Ok(false);
        }
        self.connection
            .change_property8(PropMode::REPLACE, to, property, target, bytes)?
            .ignore_error();
        Ok(true)
    }

    /// Give several targets at once, as clipboard managers ask: `property` lists pairs of a target
    /// and the property for it, and the property of one that is not there becomes none.
    fn give_many(&self, to: u32, property: Atom) -> Result<bool, Box<dyn Error>> {
        let pairs = self
            .connection
            .get_property(false, to, property, AtomEnum::ANY, 0, 1024)?
            .reply();
        let Some(mut pairs) = pairs
            .ok()
            .and_then(|p| Some(p.value32()?.collect::<Vec<Atom>>()))
        else {
            return Ok(false);
        };
        for pair in pairs.as_chunks_mut::<2>().0 {
            if !self.give(to, pair[1], pair[0])? {
                pair[1] = NONE;
            }
        }
        let kind = self.atoms.ATOM_PAIR;
        self.connection
            .change_property32(PropMode::REPLACE, to, property, kind, &pairs)?
            .ignore_error();
        Ok(true)
    }

    fn hand_over(&self) -> Result<(), Box<dyn Error>> {
        let manager = self.atoms.CLIPBOARD_MANAGER;
        let there = self.connection.get_selection_owner(manager)?.reply()?.owner != NONE;
        if !there || lock(&self.offer).is_none() {
            return Ok(());
        }
        let mut state = lock(&self.manager);
        *state = Some(Manager::default());
        self.connection.convert_selection(
            self.window,
            manager,
            self.atoms.SAVE_TARGETS,
            self.atoms.OPEN_DRAW_CHEMISTRY,
            CURRENT_TIME,
        )?;
        self.connection.flush()?;
        let until = Instant::now() + HAND_OVER;
        while !state.as_ref().is_some_and(|m| m.answered && m.given) {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            state = self
                .progress
                .wait_timeout(state, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        Ok(())
    }
}
