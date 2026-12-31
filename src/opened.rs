//! Files another program hands to the app while it runs, or as it starts, other than on its
//! command line: they wait here for the window, which opens each in a tab.
//!
//! Only macOS has such files. A double-click in Finder, "Open With", `open` and a drop on the
//! Dock icon all send the "open documents" Apple event, to the app that runs if there is one,
//! and never name a file on the command line. winit neither handles the event nor lets its
//! application delegate be added to, so [`listen`] takes the event itself, beside the delegate.
//! Windows and Linux start the app with the files as its arguments.

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

static WAITING: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static WINDOW: OnceLock<egui::Context> = OnceLock::new();

/// The window to wake for a file.
pub fn wake(ctx: &egui::Context) {
    let _ = WINDOW.set(ctx.clone());
}

/// The files that have come since the last call, in their order.
pub fn take() -> Vec<PathBuf> {
    std::mem::take(&mut WAITING.lock().unwrap_or_else(|e| e.into_inner()))
}

#[cfg(target_os = "macos")]
fn hand_over(files: Vec<PathBuf>) {
    WAITING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .extend(files);
    if let Some(window) = WINDOW.get() {
        window.request_repaint();
    }
}

#[cfg(target_os = "macos")]
pub use mac::listen;

#[cfg(target_os = "macos")]
mod mac {
    use std::path::PathBuf;

    use objc2::rc::Retained;
    use objc2::runtime::NSObject;
    use objc2::{AnyThread, define_class, msg_send, sel};
    use objc2_app_kit::NSApplicationWillFinishLaunchingNotification;
    use objc2_foundation::{
        NSAppleEventDescriptor, NSAppleEventManager, NSNotification, NSNotificationCenter,
    };

    /// `kCoreEventClass`, `kAEOpenDocuments` and `keyDirectObject`.
    const CORE_EVENTS: u32 = u32::from_be_bytes(*b"aevt");
    const OPEN_DOCUMENTS: u32 = u32::from_be_bytes(*b"odoc");
    const DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");

    define_class!(
        // SAFETY: NSObject has no rules for its subclasses, and this one has no `Drop`.
        #[unsafe(super(NSObject))]
        #[name = "OpenDrawChemistryFileListener"]
        struct Listener;

        impl Listener {
            /// AppKit has put its own handler in by now, which refuses every file, and has not
            /// yet sent the event of the file the app is started for.
            #[unsafe(method(willFinishLaunching:))]
            fn will_finish_launching(&self, _: &NSNotification) {
                let manager = NSAppleEventManager::sharedAppleEventManager();
                // SAFETY: the method of the selector takes the event and the reply, as the manager
                // calls it, and `self` lives as long as the process (see `listen`).
                unsafe {
                    let () = msg_send![
                        &*manager,
                        setEventHandler: self,
                        andSelector: sel!(openDocuments:reply:),
                        forEventClass: CORE_EVENTS,
                        andEventID: OPEN_DOCUMENTS,
                    ];
                }
            }

            #[unsafe(method(openDocuments:reply:))]
            fn open_documents(&self, event: &NSAppleEventDescriptor, _: &NSAppleEventDescriptor) {
                super::hand_over(files_of(event));
            }
        }
    );

    /// Take the "open documents" event from now on. Call it before the event loop runs, which
    /// is when the event of a file the app is started for comes.
    pub fn listen() {
        // SAFETY: `init` of NSObject.
        let listener: Retained<Listener> = unsafe { msg_send![Listener::alloc(), init] };
        // SAFETY: the method takes the notification, the name is AppKit's constant, and the
        // observer is never freed.
        unsafe {
            NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                &listener,
                sel!(willFinishLaunching:),
                Some(NSApplicationWillFinishLaunchingNotification),
                None,
            );
        }
        // Neither the notification centre nor the event manager keeps it.
        std::mem::forget(listener);
    }

    /// The files of an "open documents" event: a list, or one alone.
    fn files_of(event: &NSAppleEventDescriptor) -> Vec<PathBuf> {
        // SAFETY: the method takes a four-letter code and gives a descriptor or nil.
        let direct: Option<Retained<NSAppleEventDescriptor>> =
            unsafe { msg_send![event, paramDescriptorForKeyword: DIRECT_OBJECT] };
        let Some(direct) = direct else {
            return Vec::new();
        };
        let path = |d: &NSAppleEventDescriptor| d.fileURLValue()?.to_file_path();
        match direct.numberOfItems() {
            0 => path(&direct).into_iter().collect(),
            // Counted from 1.
            items => (1..=items)
                .filter_map(|i| path(&*direct.descriptorAtIndex(i)?))
                .collect(),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use objc2_foundation::NSURL;

        #[test]
        fn the_files_of_an_event_are_read_one_or_many() {
            let event = |direct: &NSAppleEventDescriptor| -> Retained<NSAppleEventDescriptor> {
                let event = NSAppleEventDescriptor::recordDescriptor();
                // SAFETY: as in `files_of`.
                unsafe {
                    let () = msg_send![
                        &*event,
                        setParamDescriptor: direct,
                        forKeyword: DIRECT_OBJECT,
                    ];
                }
                event
            };
            let file = |path: &str| {
                let url = NSURL::from_file_path(path).unwrap();
                NSAppleEventDescriptor::descriptorWithFileURL(&url)
            };
            let one = file("/a folder/酢酸.odchem");
            assert_eq!(
                files_of(&event(&one)),
                [PathBuf::from("/a folder/酢酸.odchem")]
            );
            let list = NSAppleEventDescriptor::listDescriptor();
            list.insertDescriptor_atIndex(&one, 0);
            list.insertDescriptor_atIndex(&file("/b.odchem"), 0);
            assert_eq!(
                files_of(&event(&list)),
                [
                    PathBuf::from("/a folder/酢酸.odchem"),
                    PathBuf::from("/b.odchem")
                ]
            );
            assert!(files_of(&NSAppleEventDescriptor::recordDescriptor()).is_empty());
        }
    }
}
