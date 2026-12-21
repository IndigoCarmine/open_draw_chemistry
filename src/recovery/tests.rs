use std::path::{Path, PathBuf};

use super::*;
use crate::io::Format;

/// A recovery folder of the test's own, empty.
fn root(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("odc-recovery-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn meta(title: &str) -> Meta {
    Meta {
        title: title.to_owned(),
        path: None,
        format: Format::Package,
        imported_3d: false,
        saved_at: unix_now(),
        app_version: crate::APP_VERSION.to_owned(),
    }
}

/// A document with something drawn in it and not saved.
fn drawn(number: usize) -> Document {
    let mut doc = Document::new(&Config::default(), number);
    doc.editor.molecule.add_atom("C".to_owned(), [0.0, 0.0], 0);
    doc
}

/// The sessions in the recovery folder `root`.
fn sessions(root: &Path) -> usize {
    std::fs::read_dir(root)
        .map(|d| {
            d.flatten()
                .filter(|e| e.file_name().to_string_lossy().starts_with("session-"))
                .count()
        })
        .unwrap_or(0)
}

#[test]
fn a_session_writes_lists_and_removes_its_copies() {
    let root = root("store");
    let session = Session::start(&root).unwrap();
    let (a, b) = (session.next_id(), session.next_id());
    assert_ne!(a, b);
    let mut older = meta("older");
    older.saved_at -= 10;
    session.write(a, &older, b"first").unwrap();
    session.write(b, &meta("newer"), b"second").unwrap();
    // Rewriting replaces.
    session.write(a, &older, b"first, again").unwrap();

    let entries = session.entries();
    let titles: Vec<&str> = entries.iter().map(|e| e.meta.title.as_str()).collect();
    assert_eq!(titles, ["newer", "older"]);
    assert_eq!(std::fs::read(&entries[1].package).unwrap(), b"first, again");

    session.remove(a);
    session.remove(a);
    assert_eq!(session.entries().len(), 1);
    session.remove(b);
    session.close();
    assert_eq!(sessions(&root), 0, "an empty session's folder goes");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_running_apps_copies_are_never_offered_and_a_dead_ones_are_once() {
    let root = root("ownership");
    let running = Session::start(&root).unwrap();
    let id = running.next_id();
    running.write(id, &meta("live work"), b"package").unwrap();

    // Another app starting meanwhile leaves them alone.
    let other = Autosave::start(&root).unwrap();
    assert!(other.offered.is_empty());
    assert_eq!(running.entries().len(), 1);

    // The first app ends without quitting: its lock goes with it.
    drop(running);
    let next = Autosave::start(&root).unwrap();
    assert_eq!(next.offered.len(), 1);
    assert_eq!(next.offered[0].meta.title, "live work");
    assert!(next.offered[0].package.starts_with(next.dir()));
    assert_eq!(std::fs::read(&next.offered[0].package).unwrap(), b"package");
    // Taken over by `next` (alive), so neither it nor a later app offers it again.
    let later = Autosave::start(&root).unwrap();
    assert!(later.offered.is_empty());
    drop((other, next, later));
    let _ = std::fs::remove_dir_all(&root);
}

/// A document opened from a package with a part a later version wrote: its autosaved copy
/// has the part too (and so does the document restored from it, read as any package is).
#[test]
fn the_copy_keeps_the_parts_a_later_version_wrote() {
    let root = root("unknown-parts");
    std::fs::create_dir_all(&root).unwrap();
    let mut writer = package::Writer::new();
    writer.add(
        package::part::DRAWING,
        crate::io::encode(Format::Cdxml, &drawn(1).editor.molecule, None).unwrap(),
    );
    writer.add("later/extra.bin", &b"\x00\x01\x02"[..]);
    let file = root.join("later.odchem");
    std::fs::write(&file, writer.finish().unwrap()).unwrap();
    let mut doc = Document::from_package(&Config::default(), &file, package::load(&file).unwrap());
    doc.editor.molecule.add_atom("O".to_owned(), [1.0, 0.0], 0);

    let mut autosave = Autosave::start(&root).unwrap();
    let mut docs = vec![doc];
    autosave.sync(&mut docs);
    autosave.flush();
    let copy = &store::entries_in(autosave.dir())[0];
    let package = package::load(&copy.package).unwrap();
    assert_eq!(package.unknown_parts.len(), 1);
    assert_eq!(package.unknown_parts[0].name, "later/extra.bin");
    assert_eq!(package.unknown_parts[0].bytes, b"\x00\x01\x02");
    autosave.finish(&mut docs, true);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn only_unsaved_documents_are_copied_and_a_save_removes_the_copy() {
    let root = root("autosave");
    let file = root.join("drawing.cdxml");
    let mut autosave = Autosave::start(&root).unwrap();
    let mut docs = vec![drawn(1), Document::new(&Config::default(), 2)];
    autosave.sync(&mut docs);
    autosave.flush();
    let copies = |a: &Autosave| store::entries_in(a.dir());
    assert_eq!(
        copies(&autosave).len(),
        1,
        "the untouched document has no copy"
    );
    assert_eq!(copies(&autosave)[0].meta.title, docs[0].title());

    // The copy is the document, as a package.
    let package = package::load(&copies(&autosave)[0].package).unwrap();
    assert_eq!(package.drawing.molecule.atoms.len(), 1);

    std::fs::create_dir_all(&root).unwrap();
    docs[0].save_as(&file, Format::Cdxml).unwrap();
    autosave.sync(&mut docs);
    autosave.flush();
    assert!(copies(&autosave).is_empty(), "a saved document has no copy");
    assert_eq!(docs[0].recovery.id, None);

    // An edit makes one again, closing the tab takes it away.
    docs[0]
        .editor
        .molecule
        .add_atom("O".to_owned(), [1.0, 0.0], 0);
    autosave.sync(&mut docs);
    autosave.flush();
    assert_eq!(
        copies(&autosave)[0].meta.path.as_deref(),
        Some(file.as_path())
    );
    assert_eq!(copies(&autosave)[0].meta.format, Format::Cdxml);
    let mut closed = docs.remove(0);
    autosave.forget(&mut closed);
    autosave.flush();
    assert!(copies(&autosave).is_empty());

    autosave.finish(&mut docs, true);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_restored_document_is_unsaved_and_saves_to_its_original_file() {
    let root = root("restore");
    std::fs::create_dir_all(&root).unwrap();
    let file = root.join("reaction.cdx");
    let mut doc = drawn(1);
    doc.save_as(&file, Format::Cdx).unwrap();
    doc.editor.molecule.add_atom("N".to_owned(), [1.5, 0.0], 0);
    let mut docs = vec![doc, drawn(2)];

    // The app crashes with both documents copied.
    let mut crashed = Autosave::start(&root).unwrap();
    crashed.sync(&mut docs);
    crashed.flush();
    drop(crashed);

    let mut autosave = Autosave::start(&root).unwrap();
    assert_eq!(autosave.offered.len(), 2);
    let offered = autosave.offered.clone();
    let named = offered.iter().find(|e| e.meta.path.is_some()).unwrap();
    let restored = autosave.restore(named, &Config::default(), 0).unwrap();
    assert_eq!(restored.path.as_deref(), Some(file.as_path()));
    assert_eq!(restored.format, Format::Cdx);
    assert_eq!(restored.title(), "reaction.cdx");
    assert_eq!(restored.editor.molecule.atoms.len(), 2);
    assert!(restored.is_dirty());

    let untitled = offered.iter().find(|e| e.meta.path.is_none()).unwrap();
    let fresh = autosave.restore(untitled, &Config::default(), 7).unwrap();
    assert_eq!(fresh.path, None);
    assert_eq!(fresh.title(), "Untitled 7");
    assert!(fresh.is_dirty());
    assert!(autosave.offered.is_empty());

    // Until saved, the copies stay: a second crash loses nothing.
    let mut docs = vec![restored, fresh];
    autosave.sync(&mut docs);
    autosave.flush();
    assert_eq!(store::entries_in(autosave.dir()).len(), 2);

    // Saving writes the file it came from and removes its copy.
    assert!(docs[0].save().unwrap().is_some());
    assert!(!docs[0].is_dirty());
    assert_eq!(
        crate::io::load(&file).unwrap().molecule.atoms.len(),
        2,
        "the restored work is in its file"
    );
    autosave.sync(&mut docs);
    autosave.flush();
    assert_eq!(store::entries_in(autosave.dir()).len(), 1);
    drop(autosave);
    let _ = std::fs::remove_dir_all(&root);
}

/// A ChemDraw document whose file is up to date but whose 3D model is not in it is copied, the
/// model with it: restored, it is the CDX document with its model.
#[test]
fn a_chemdraw_document_s_3d_model_is_copied_and_restored() {
    let root = root("chemdraw-3d");
    std::fs::create_dir_all(&root).unwrap();
    let file = root.join("butane.cdx");
    let mut doc = drawn(1);
    doc.save_as(&file, Format::Cdx).unwrap();
    let model = crate::conformer::tests::butane(crate::three_d::ForceField::Uff);
    doc.three_d = crate::three_d::Job::with_model(model.clone(), &doc.editor.molecule);
    assert!(!doc.is_dirty() && doc.has_unsaved_work());
    let mut docs = vec![doc];

    let mut crashed = Autosave::start(&root).unwrap();
    crashed.sync(&mut docs);
    crashed.flush();
    assert_eq!(
        store::entries_in(crashed.dir()).len(),
        1,
        "the model is copied"
    );
    drop(crashed);

    let mut autosave = Autosave::start(&root).unwrap();
    let entry = autosave.offered[0].clone();
    let mut restored = autosave.restore(&entry, &Config::default(), 0).unwrap();
    assert_eq!(restored.format, Format::Cdx);
    assert_eq!(restored.path.as_deref(), Some(file.as_path()));
    assert_eq!(restored.three_d.model(), Some(&model));

    // Saved to its CDX file, the copy stays for the model; saved as a package, it goes.
    restored.save().unwrap();
    let mut docs = vec![restored];
    autosave.sync(&mut docs);
    autosave.flush();
    assert_eq!(store::entries_in(autosave.dir()).len(), 1);
    docs[0]
        .save_as(&root.join("butane.odchem"), Format::Package)
        .unwrap();
    autosave.sync(&mut docs);
    autosave.flush();
    assert!(store::entries_in(autosave.dir()).is_empty());
    autosave.finish(&mut docs, true);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn quitting_keeps_copies_only_when_the_user_did_not_say_so() {
    let root = root("quit");
    // Closed without being asked (the OS shutting down): the work is kept.
    let mut docs = vec![drawn(1)];
    let autosave = Autosave::start(&root).unwrap();
    autosave.finish(&mut docs, false);
    let next = Autosave::start(&root).unwrap();
    assert_eq!(next.offered.len(), 1);

    // Answered: "Don't save" discards it, but what is still on offer stays for later.
    let mut docs = vec![drawn(2)];
    let mut current = next;
    current.sync(&mut docs);
    current.finish(&mut docs, true);
    let last = Autosave::start(&root).unwrap();
    assert_eq!(
        last.offered.len(),
        1,
        "the unanswered copy is offered again"
    );
    assert_eq!(last.offered[0].meta.title, "Untitled 1");
    let mut last = last;
    let entry = last.offered[0].clone();
    last.discard(&entry);
    last.finish(&mut [], true);
    assert_eq!(
        sessions(&root),
        0,
        "nothing is left once everything is answered"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_copy_that_cannot_be_read_is_set_aside() {
    let root = root("unreadable");
    let crashed = Session::start(&root).unwrap();
    let id = crashed.next_id();
    crashed
        .write(id, &meta("broken"), b"not a package")
        .unwrap();
    drop(crashed);

    let mut autosave = Autosave::start(&root).unwrap();
    let entry = autosave.offered[0].clone();
    assert!(autosave.restore(&entry, &Config::default(), 1).is_err());
    let aside = autosave.set_aside(&entry).unwrap();
    assert_eq!(std::fs::read(&aside).unwrap(), b"not a package");
    assert!(autosave.offered.is_empty());
    autosave.finish(&mut [], true);
    assert!(Autosave::start(&root).unwrap().offered.is_empty());
    let _ = std::fs::remove_dir_all(&root);
}
