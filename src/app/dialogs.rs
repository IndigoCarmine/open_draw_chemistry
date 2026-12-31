//! The file dialogs of the app, but for the one that picks a MACE model: each is opened from here,
//! by a command (see [`super::files`]). The tests open none: they give the answers (see [`answers`]).

use std::path::{Path, PathBuf};

use crate::export::choice;

/// What a dialog asks: the name and the folder it starts with, and its list of formats, each its
/// name and its extensions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Dialog {
    pub name: String,
    pub dir: Option<PathBuf>,
    pub formats: Vec<(String, Vec<&'static str>)>,
}

impl Dialog {
    /// One more format in the list.
    pub fn format(mut self, name: &str, extensions: &[&'static str]) -> Self {
        self.formats.push((name.to_owned(), extensions.to_vec()));
        self
    }

    #[cfg(not(test))]
    fn native(self) -> rfd::FileDialog {
        let mut dialog = rfd::FileDialog::new().set_format_label(t!("dialog.save_format"));
        if !self.name.is_empty() {
            dialog = dialog.set_file_name(self.name);
        }
        if let Some(dir) = self.dir {
            dialog = dialog.set_directory(dir);
        }
        for (name, extensions) in self.formats {
            dialog = dialog.add_filter(name, &extensions);
        }
        dialog
    }

    /// Ask for a file to write.
    #[cfg(not(test))]
    pub fn save(self) -> Option<PathBuf> {
        self.native().save_file()
    }

    /// Ask for a file to read.
    #[cfg(not(test))]
    pub fn open(self) -> Option<PathBuf> {
        self.native().pick_file()
    }

    /// Ask for files to read.
    #[cfg(not(test))]
    pub fn open_several(self) -> Vec<PathBuf> {
        self.native().pick_files().unwrap_or_default()
    }

    #[cfg(test)]
    pub fn save(self) -> Option<PathBuf> {
        answers::next(self)
    }

    #[cfg(test)]
    pub fn open(self) -> Option<PathBuf> {
        answers::next(self)
    }

    #[cfg(test)]
    pub fn open_several(self) -> Vec<PathBuf> {
        answers::next(self).into_iter().collect()
    }
}

/// Ask where to write a file named `stem`, in one of the formats `offered` (the first by
/// default, and given to a file named with none of them): the file and its format.
pub(super) fn save_as<F: Copy>(
    stem: &str,
    dir: Option<&Path>,
    offered: &[F],
    is_of: impl Fn(F, &Path) -> bool,
    extension: impl Fn(F) -> &'static str,
    description: impl Fn(F) -> &'static str,
) -> Option<(PathBuf, F)> {
    let mut dialog = Dialog {
        name: format!("{stem}.{}", extension(offered[0])),
        dir: dir.map(Path::to_owned),
        formats: Vec::new(),
    };
    for &format in offered {
        dialog = dialog.format(description(format), &[extension(format)]);
    }
    loop {
        let named = dialog.clone().save()?;
        let (path, format) = choice(named.clone(), offered, &is_of, &extension);
        // The dialog asked before replacing the file it was given the name of. Where the
        // extension has made that another one, which is there, it is to ask of that.
        if path == named || !path.exists() {
            return Some((path, format));
        }
        dialog.name = path.file_name()?.to_string_lossy().into_owned();
        dialog.dir = path.parent().map(Path::to_owned);
    }
}

/// What the dialogs of a test are answered with, and what they asked.
#[cfg(test)]
pub(super) mod answers {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        static ANSWERS: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
        static ASKED: RefCell<Vec<Dialog>> = const { RefCell::new(Vec::new()) };
    }

    /// The next dialog of this thread is answered with `path`; one without an answer is
    /// cancelled.
    pub fn give(path: impl Into<PathBuf>) {
        ANSWERS.with_borrow_mut(|a| a.push(path.into()));
    }

    /// The dialogs that would have opened in this thread since this was last called.
    pub fn asked() -> Vec<Dialog> {
        ASKED.take()
    }

    pub(super) fn next(dialog: Dialog) -> Option<PathBuf> {
        ASKED.with_borrow_mut(|a| a.push(dialog));
        ANSWERS.with_borrow_mut(|a| (!a.is_empty()).then(|| a.remove(0)))
    }
}
