//! The names of keys: written `Ctrl+Shift+S` in the code and the catalogs, as Windows and Linux
//! have them, and shown on macOS as it writes them, `⇧⌘S`.
//!
//! Ctrl becomes ⌘: every shortcut and gesture the UI names goes by
//! [`command`](egui::Modifiers::command), which is Cmd there. One that needs the real Ctrl on a
//! Mac must not be written `Ctrl+…`.

use std::borrow::Cow;
use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use egui::os::OperatingSystem;

use super::{Catalog, Entry, Lang, catalog, leak};

/// The modifiers in the order macOS writes them, each with its names in the catalogs.
const MODIFIERS: [(char, &[&str]); 3] = [
    ('⌥', &["Alt"]),
    ('⇧', &["Shift", "Umschalt", "Mayús", "Maj", "Maiusc"]),
    ('⌘', &["Ctrl", "Strg"]),
];

static MAC: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// The calling thread's own setting in the unit tests, as with the language.
    static OVERRIDE: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Show keys as `os` writes them from the next lookup on. Called by the app with the system
/// egui reports ([`egui::Context::os`]).
///
/// In this crate's own unit tests, it changes only the calling thread's.
pub fn set_os(os: OperatingSystem) {
    let mac = os == OperatingSystem::Mac;
    if cfg!(test) {
        OVERRIDE.with(|o| o.set(Some(mac)));
    } else {
        MAC.store(mac, Ordering::Relaxed);
    }
}

pub(super) fn is_mac() -> bool {
    OVERRIDE
        .with(Cell::get)
        .unwrap_or_else(|| MAC.load(Ordering::Relaxed))
}

/// `keys`, such as `Ctrl+Shift+S`, as the system writes them. (The texts of
/// [`t!`](crate::t) already have theirs so.)
pub fn shortcut(keys: &str) -> Cow<'_, str> {
    if is_mac() {
        Cow::Owned(mac(keys))
    } else {
        Cow::Borrowed(keys)
    }
}

/// `text` with the keys it names as macOS writes them.
pub(super) fn mac(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        // (Chinese, Japanese and Korean put no space before the name of a key.)
        let in_word = out.chars().next_back().is_some_and(is_cased);
        if !in_word && let Some((keys, tail)) = chord(rest) {
            out.push_str(&keys);
            rest = tail;
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

/// A letter of a script with capitals (Latin, Cyrillic).
fn is_cased(c: char) -> bool {
    c.is_lowercase() || c.is_uppercase()
}

/// The modifier `text` starts with, as its place in [`MODIFIERS`], and what comes after it.
fn modifier(text: &str) -> Option<(usize, &str)> {
    MODIFIERS.iter().enumerate().find_map(|(i, (_, names))| {
        let tail = names.iter().find_map(|name| text.strip_prefix(name))?;
        Some((i, tail))
    })
}

/// The keys `text` starts with, as macOS writes them, and what comes after them.
fn chord(text: &str) -> Option<(String, &str)> {
    let mut held = Vec::new();
    let mut rest = text;
    while let Some((i, tail)) = modifier(rest) {
        let Some(tail) = tail.strip_prefix(['+', '＋']) else {
            break;
        };
        held.push(i);
        rest = tail;
    }
    if held.is_empty() {
        // By itself: "Alt/Shift+drag", and the wheel's "Shift 1°, Ctrl 15°".
        let (i, tail) = modifier(text)?;
        let mut next = tail.chars();
        let alone = match next.next() {
            Some('/' | '／') => true,
            Some(' ') => next.next().is_some_and(|c| c.is_ascii_digit()),
            _ => false,
        };
        return alone.then(|| (MODIFIERS[i].0.to_string(), tail));
    }
    let word = |s: &str| s.chars().take_while(|&c| is_cased(c)).count();
    // Redo, for which macOS has ⇧⌘Z. It is as good as Ctrl+Y in every view.
    if held == [2] && rest.starts_with('Y') && word(rest) == 1 {
        return Some(("⇧⌘Z".to_owned(), &rest[1..]));
    }
    held.sort_unstable();
    let mut keys: String = held.iter().map(|&i| MODIFIERS[i].0).collect();
    // Not a key but what the mouse does: ⌘-click. (↩ for Enter would be drawn as an emoji.)
    if word(rest) > 1 && !rest.starts_with("Enter") {
        keys.push('-');
    }
    Some((keys, rest))
}

/// The catalog of `lang` with its keys as macOS writes them.
pub(super) fn mac_catalog(lang: Lang) -> &'static Catalog {
    static CATALOGS: OnceLock<Vec<Catalog>> = OnceLock::new();
    let shown = |text: &'static str| match mac(text) {
        same if same == text => text,
        changed => leak(&changed),
    };
    let all = CATALOGS.get_or_init(|| {
        let of = |lang: &Lang| {
            let entries = catalog(*lang).iter().map(|(key, entry)| {
                let entry = match entry {
                    Entry::Text(s) => Entry::Text(shown(s)),
                    Entry::Plural(forms) => {
                        Entry::Plural(forms.iter().map(|(c, s)| (*c, shown(s))).collect())
                    }
                };
                (*key, entry)
            });
            entries.collect()
        };
        Lang::ALL.iter().map(of).collect()
    });
    &all[lang.index()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::ScopedLanguage;

    #[test]
    fn shortcuts_are_written_as_macos_does() {
        for (keys, on_mac) in [
            ("Ctrl+Z", "⌘Z"),
            ("Ctrl+Y", "⇧⌘Z"),
            ("Ctrl+Shift+S", "⇧⌘S"),
            ("Ctrl+Alt+Shift+K", "⌥⇧⌘K"),
            ("Ctrl++", "⌘+"),
            ("Ctrl+-", "⌘-"),
            ("Ctrl+0", "⌘0"),
            ("Ctrl+Enter", "⌘Enter"),
            ("", ""),
        ] {
            assert_eq!(mac(keys), on_mac);
            for os in [OperatingSystem::Windows, OperatingSystem::Nix] {
                set_os(os);
                assert_eq!(shortcut(keys), keys);
            }
            set_os(OperatingSystem::Mac);
            assert_eq!(shortcut(keys), on_mac);
        }
        set_os(OperatingSystem::Nix);
    }

    #[test]
    fn keys_within_a_text_are_found_and_words_left_alone() {
        for (text, on_mac) in [
            ("Undo: {label} (Ctrl+Z)", "Undo: {label} (⌘Z)"),
            ("Ctrl+click or Ctrl+drag", "⌘-click or ⌘-drag"),
            ("Alt/Shift+drag", "⌥/⇧-drag"),
            ("(Shift 1°, Ctrl 15°)", "(⇧ 1°, ⌘ 15°)"),
            ("Strg+Klick, Umschalt+Klick", "⌘-Klick, ⇧-Klick"),
            ("Mayús+clic, Maj+clic", "⇧-clic, ⇧-clic"),
            ("с помощью Ctrl+щелчка", "с помощью ⌘-щелчка"),
            ("원자를 Ctrl+클릭(Ctrl+Z로)", "원자를 ⌘클릭(⌘Z로)"),
            ("番号をShift＋クリック", "番号を⇧クリック"),
            (
                "Alternating (alt), Shift the page",
                "Alternating (alt), Shift the page",
            ),
        ] {
            assert_eq!(mac(text), on_mac);
        }
    }

    /// The texts of `entry`, together.
    fn text(entry: &Entry) -> String {
        entry.texts().join("\n")
    }

    /// Every language names keys where English does, by names [`MODIFIERS`] knows: a catalog
    /// with another word for Shift would keep it on macOS.
    #[test]
    fn every_catalog_s_keys_are_shown_as_macos_writes_them() {
        let symbols = |text: &str| {
            let has = |c| text.contains(c);
            (has('⌥'), has('⇧'), has('⌘'))
        };
        let en = mac_catalog(Lang::En);
        assert!(en.values().filter(|e| text(e).contains('⌘')).count() > 10);
        for lang in Lang::ALL {
            for (key, entry) in mac_catalog(lang) {
                let shown = text(entry);
                let code = lang.code();
                assert_eq!(
                    symbols(&shown),
                    symbols(&text(&en[key])),
                    "{code}: {key}: {shown}"
                );
                for word in ["Ctrl", "Strg", "Alt+", "Shift+", "Shift＋"] {
                    assert!(!shown.contains(word), "{code}: {key}: {shown}");
                }
            }
        }
    }

    #[test]
    fn looked_up_texts_have_the_keys_of_the_system() {
        let _en = ScopedLanguage::new(Lang::En);
        let undo = || crate::t!("three_d.view.undo_tip", label = "Move");
        for os in [OperatingSystem::Windows, OperatingSystem::Nix] {
            set_os(os);
            assert_eq!(undo(), "Undo: Move (Ctrl+Z)");
            for lang in Lang::ALL {
                let _lang = ScopedLanguage::new(lang);
                for (key, entry) in catalog(lang) {
                    assert_eq!(crate::i18n::tr(key), entry.form("other"));
                }
            }
        }
        set_os(OperatingSystem::Mac);
        assert_eq!(undo(), "Undo: Move (⌘Z)");
        assert_eq!(
            crate::t!("assembly.view.redo_tip"),
            "Redo the undone edit (⇧⌘Z)"
        );
        set_os(OperatingSystem::Nix);
    }

    /// The symbols come from the system's fonts: egui's own have no ⌘.
    #[test]
    #[cfg(target_os = "macos")]
    fn the_symbols_have_glyphs() {
        let ctx = egui::Context::default();
        crate::i18n::fonts::install(&ctx, Lang::En);
        let mut missing: Vec<char> = Vec::new();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            for style in [egui::TextStyle::Button, egui::TextStyle::Body] {
                let font = style.resolve(ui.style());
                ui.fonts_mut(|f| {
                    missing.extend("⌃⌥⇧⌘".chars().filter(|&c| !f.has_glyph(&font, c)));
                });
            }
        });
        output.textures_delta.clear();
        assert!(missing.is_empty(), "{missing:?}");
    }
}
