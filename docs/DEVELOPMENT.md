# Development guide

[日本語](DEVELOPMENT_ja.md) · [Back to README](../README.md)

> **Rust 1.95+** is required (raised by the `egui-winit` fork used for Wayland drag-and-drop).

## Office (OLE) registration details

Registration writes only under `HKCU\Software\Classes`: this app's own OLE class
(`OpenDrawChemistry.Document.1`, also offered by Insert ▸ Object) and — **only when ChemDraw
is not installed** — a `TreatAs` that sends ChemDraw's class to this app. Where ChemDraw is
installed nothing of ChemDraw's is changed. If ChemDraw is installed later, run
`--register-ole` again (or uninstall) to hand its objects back to it.

It also registers the 3D model class (`OpenDrawChemistry.Model3D.1`,
`{35DB705A-FE80-473D-AE65-0D392D4E2B72}`), served by the same command: a copy of the 3D view is
an object of that class. Its storage holds the model as Tripos MOL2 in `CONTENTS`, the look
(style, outline, look, camera, size) as JSON in `ODC3DView` (the outline checkbox as
`outline_mode`, `On` or `Off`, and as the `outline` boolean of earlier versions, both still written
for them; read from `outline_mode`, whose `LookDefault` is the look's designed lines, or else from
`outline`) and the picture as a PNG in `ODC3DPicture`; Office
shows it from an EMF holding the picture as an alpha-blended bitmap, which keeps the
transparent background (`src/ole_server/model3d.rs`, `src/ole_server/picture.rs`).

Objects are edited in this app's window (in-place editing inside Word is not supported).
For diagnosis, the server logs what the container asks for when its `LocalServer32` command has
`--ole-log <file>` added.

## Building from source

No chemistry toolkit needs installing: 3D generation, molecular mechanics and reading 3D files come
from [molecule_optimizer_rs](https://github.com/IndigoCarmine/molecule_optimizer_rs), and SMILES
from [chembuider-rs](https://github.com/IndigoCarmine/chembuider-rs), so a Rust toolchain (plus
the platform's linker: MSVC Build Tools on Windows, Xcode command-line tools on macOS, and the
headers under [Linux build dependencies](#linux-build-dependencies)) is all a build needs:

```bash
cargo run -- path/to/file.cdx     # the file is optional
```

The Windows packages carry the Visual C++ runtime (`msvcp140.dll`, `vcruntime140.dll`,
`vcruntime140_1.dll`) app-local, so they run on a clean Windows without `vc_redist.x64.exe`.

### With MACE

The machine-learned potential MACE is among the force fields only in a build with the cargo
feature `mace`. The released app does without it: it needs libtorch, several hundred megabytes.

```bash
cargo run --release --features mace-download   # downloads libtorch 2.15.0 (CPU) into target/
cargo run --release --features mace            # uses the libtorch LIBTORCH points at
```

- On Windows, first set `RUSTFLAGS` to `-C target-feature=-crt-static`: the app otherwise links
  the C runtime in (`.cargo/config.toml`), and libtorch's DLLs use the shared one.
- Run outside cargo, the app needs libtorch's `lib` folder on `PATH` (`LD_LIBRARY_PATH` on Linux),
  or its libraries beside the executable.
- No model comes with the app. Convert one once with molecule_optimizer_rs's
  `tools/mace/export_torchscript.py` (see its `docs/mace-notes.md`), choose MACE and pick the
  `.pt` file with the button beside the list; or name it in `OPEN_DRAW_MACE_MODEL`. MACE-OFF's
  weights are under the Academic Software License: no commercial use, no redistribution.

## Label abbreviations (fragments)

A label such as `Ph` or `THF` expands into a structure (`x`) when a fragment of that name
exists. Fragments come from three places, a later one replacing an earlier one of the same name:
those built into chembuider-rs, the app's own database in [`assets/fragments/`](../assets/fragments),
and the user's files (Manage Fragments).

To add an abbreviation to the app, add `assets/fragments/<name>.json` — nothing else; `build.rs`
compiles every file there into the binary. The format is chembuider-rs's `FragmentDef` (what
Manage Fragments saves): `atoms` (element, position with bonds 1.5 long, charge), `bonds`
(indices into `atoms`, `Single`/`Double`/`Triple`) and `attach_idx`, the atom the label's own
bonds go to. `next_attach_idx` is optional: the atom where the next key goes on once a key has drawn
the fragment (the end of an alkyl chain); without it the keys stay where they were. In Manage
Fragments it is the atom clicked in the user fragment's small drawing. Hydrogens are implicit. `cargo test` checks that every file parses, is named like
its fragment and expands.

A label can also be a formula that is never drawn — a salt (`K2CO3`) or a complex written with
ligand abbreviations (`PdCl2(amphos)2`, `[(TMEDA)Zn(OH)(OTf)]3`, `Pd(dppf)Cl2·CH2Cl2`). Expand
keeps it as a label, but it has a formula and a molecular weight, which the status bar, the
analysis window and the reaction table (equivalents, moles, masses) use. The groups such a
formula may name are the fragments above (each, on one bond, as the substituent it expands into, with what the
labels in it stand for: the `OC12H25` arms of `TDP`) and the
formula-only entries of [`assets/formula_groups.toml`](../assets/formula_groups.toml): name,
other spellings, formula. A fragment with something unknown in it (`R`) has no weight.
A label that Expand reads is counted from the structure Expand gives, with the bonds the label has, and
one with no room for them (`Ph` between two carbons) is `[Ph]` with no weight. A ligand of that file is
weighed on one single bond, and on metals with any. 3D models, SMILES, estimates and names read labels
the same way (`expanded_drawing` in chembuider-rs), and refuse one that Expand leaves. Where the
bond comes from the right, a label is written the other way round but a name stays whole: `OTBS` is
`TBSO`, and `TDP` stays `TDP`. To add a ligand, add a `[[group]]` there and its expected weight to
`tests/formula_labels.rs`.

Names are matched exactly as written, case included: `tmeda` and `COD` are read because
`TMEDA` and `cod` list them under `aliases`; a spelling that is not listed (`Cod`) is not a
group. Element symbols and group names are read the longest first (`Co` is cobalt, `CO` carbon
and oxygen), and a spelling whose letters all read as elements (`COD`, `DBU`) is taken for the
group only where it stands alone, as a whole label or inside its own brackets. Round, square
and curly brackets nest to any depth; full-width brackets and digits read as ASCII. A formula
with a group that is not known, or with brackets that do not match, has no weight, and the
status bar says which.

### Reagents written at an arrow

The reaction table also reads the texts over and under its arrow, in chembuider-rs:
`src/reaction/conditions.rs` parts them into substances, amounts and conditions, and
`src/reaction/reagents.rs` lists the common reagents and solvents by name (`DMF` as the solvent, not as
the group a label means). What is not in that list is read as a formula by `src/reaction/written_formula.rs`,
which is stricter than a label's reader: it has groups and ligands of its own (and the `[[group]]`s above,
but no fragments), and gives no formula where two readings differ. To add a name, add it to that list, and its
molar mass to `reagents_masses.txt` beside it, which the tests check the formula against; a ligand goes into
the table of `written_formula.rs`. `reagents_sweep.txt` holds the masses of 698 substances, computed from their
structures, for the test that none is shown with a wrong formula: a name with none is well, a guess is not. The amounts
are made in `src/reaction/written_amounts.rs`, which leaves blank what is not understood or can be of
another; `conditions_amounts.txt` has the reading of 565 strings, and three generators in the tests put
substances and amounts together in every order. In
CDX and CDXML an `objecttag` `ChemBuilder/WrittenReagent` marks the columns of the text. A table saved by an earlier version has no `written` entries and does not read the
texts; inserting the table anew does.

### The arrow of a reaction table

ChemDraw's grid does not say which arrow it is of, and a reader takes the nearest. Where that is another's, the
standard part of a file has an `objecttag` `ChemBuilder/TableArrow` with the same key on the arrow and in the grid
(`src/molecule/cdx_table_arrow.rs` in chembuider-rs, with the order in which it is read), so that the table keeps its
rows when the `ODC/Molecule` tag is lost or out of date. An arrow that is gone gives
`ReactionTable::ARROW_GONE`: the table then has the columns of its entries, and goes to no other arrow. A file whose
tables are all nearest to their own arrow has no such tag.

### Labels of structures

A structure can have a name ("1", "2a"), and an atom can be its label: `Molecule::compounds` and
`Atom::compound` in chembuider-rs (`src/molecule/compound.rs`; in the editor `src/widget/compound.rs`).
Nothing worked out from the structure is stored. **Whatever reads the chemistry of a drawing must go
through `Molecule::resolve_compounds`**, which puts the structures in the places of their labels;
`MolecularFormula::of`, the namer, `to_smiles`, `analysis_target`, `three_d::part::scoped` and
`mechanism::propose` do. A label that stands for nothing keeps `Atom::compound` set and must be taken
as unknown, never by its text (`C1` is no carbon). Clean-up works on the labels as they are drawn.
In a text a label is a style of its characters like bold (`SpanStyle::label`, `{#:1}` in the markup), never
guessed from what is typed. `PageText::lines` leaves it out, so nothing that draws or exports a text knows of
it; `PageText::labels` tells it, and `Molecule::compound_in` whose it is. The text at an arrow is read with a
letter in the place of each (`src/reaction/written_labels.rs`).
`src/ui/compound_items.rs` has the menu items, `src/compound.rs` what the status bar says.

In CDX and CDXML (`cdx_compound.rs` in chembuider-rs) a label is a node of type `Fragment` with the
whole structure inside, tagged `ChemBuilder/Compound`; the named structure has the same key and is
bound to its text by a `chemicalproperty`. A text has the tag for each of its labels, with where they are
and what the whole text said, to find them again if another program changed it. The `ODC/Molecule` tag's `inside` holds a hash of each label
whose structure is not on the page, since the outline does not tell of an edit in there.

## Icons

Every icon is drawn once, in [`scripts/icons.py`](../scripts/icons.py), on a 20 × 20 grid in two
roles, the ink and the accent. To change or add one, edit that file and run
`python scripts/icons.py` (Python 3, nothing to install): it writes the SVGs in
[`assets/icons/`](../assets/icons) and the table the app paints from, `src/widgets/icons/data.rs`. A new
one also needs its variant in `Icon` (`src/widgets/icons.rs`). `cargo test` fails when the SVGs and the
table do not belong together. Hovered, selected and disabled icons are never drawn: their colours,
for every icon and both themes, are `button_colors` in `src/widgets/icons.rs`. The page
`python scripts/icons.py --preview icons.html` writes shows them all.

## Buttons

A push button with a label is a `Button` of `src/widgets/button.rs`, not egui's: `.icon(…)` puts an icon
before the label, `.or(…)` makes room for what it says at other times, and `.stops(…)` turns it into
the button that stops what it started, in the same place and as wide. Icons alone are
`icons::icon_button`; menu items and the cells of lists stay egui's.

## Structures, and what may use what

A structure is held in one of four types, by what is done with it. They are not meant to become one:

| Type | For | Holds |
|---|---|---|
| `chembuider_rs::Molecule` | The drawing | Labels, looks, page objects; 2D positions, y down |
| `three_d::Model3d`, and an assembly's `Component` and `Built` (`Atom3d`, `Bond3d`) | The 3D model, its files | Elements, positions in Å, charges, isotopes, radicals, bond orders and kinds |
| `molecule_optimizer_rs::Molecule` | Computing; reading 3D files | The same, and the chemistry perceived of it |
| `moleucle_3dview_rs::Molecule` | Drawing in 3D only | Positions in nm |

```text
drawing ── three_d/molfile.rs ─→ 2D molfile ─→ molecule_optimizer_rs ─→ Model3d ─→ Component ─→ Built
                                                      ↑ three_d/convert.rs ↓          │
                                                      └────────── computing, files ───┴────────┘
```

- `Atom3d` and `Bond3d` are the only copy of a 3D structure. What an atom or a bond is to carry is
  added there and in `src/three_d/convert.rs`, whose test takes everything through a file and back.
- `src/three_d/ctab.rs` is the only writer of molfiles, `three_d::StructureFormat` the only list of 3D
  formats.
- Files are written with `fs_util::write_atomically`, and 3D files read with `io::load_3d`.

The modules of `src/` are in layers, and none uses one above it: `tests/layering.rs` has the order and
fails when one does. Roughly: `geometry` and other helpers, `three_d`, `assembly`, the calculations,
`view_state` and `io`, `canvas` and Office, `document`, `ui`, `app`.

## File formats

A document is saved in three layers, each holding the one before it:
standard CDXML ⊂ extended CDXML ⊂ `.odchem`.

| Layer | Holds | Code |
|---|---|---|
| Standard CDX/CDXML (`.cdx`, `.cdxml`) | The drawing as ChemDraw reads it; the ChemDraw objects the editor cannot show are kept from the opened file. | `src/io.rs` (`encode`, `decode`) |
| Extended CDX/CDXML (same extensions) | The standard file plus an `ODC/Molecule` `objecttag` on the document: the editor's structure as JSON with an outline of the file's standard reading (atoms, bonds, arrows, texts, tables, brackets, positions to 1/1000; its definition is frozen for 1.x) and, for 0.14–0.16, a hash of it, so the drawing comes back exactly. The tag's structure is used while the standard reading still gives the same structures, arrows, texts, tables and brackets; once those are edited in ChemDraw, the standard reading is used. Changes only to objects the editor does not show keep the tag's structure. The page's shapes (symbols, rectangles, orbitals, other arrows, …) are checked by themselves, by a hash: changed in ChemDraw, or in a file written before they could be edited, they alone are taken from the standard reading. | `src/io.rs`, `src/io/cdx_ext.rs` |
| `.odchem` (ZIP; new documents default to it) | `manifest.json` (format, version, parts), `drawing.cdxml` (the extended CDXML: taken out, ChemDraw opens it), `assembly.odasm`, `model3d/model.mol` and `model3d/meta.json` (the 3D model as a molfile; its energy, force field, the drawing atoms it was made from, its restraints and fixed atom), `conformers/conformers.sdf` and `conformers/meta.json` (the last conformer search: its conformers as an SD file for other programs; its settings, the structure searched, the restraints held and the conformers at full precision, which the app reads back), `scan/scan.json` (the last parameter scan: its axes, each point's energy, a relaxed scan's minimised structures, and the design or model scanned, so a point can still be applied), `view.json` (zoom, pan, the view shown, the 3D view's camera). | `src/io/package.rs`; the assembly part `src/assembly/file.rs`, the 3D model `src/three_d/saved.rs`, the conformer search `src/conformer/saved.rs`, the scan `src/scan/saved.rs` |

A CDX/CDXML file has no room for the 3D model, the assembly (saved beside it to an `.odasm` file
of its own with File > Export > Assembly…) or the calculation results; saving to one says in the status bar
which of them were left out. Saving a package while a 3D model is being generated or optimised
saves the model shown (none while generating) and says so in the status bar; a conformer search
or scan is saved once it has ended (a cancelled one with what it found by then), and saving while
one runs leaves it out and says so. A package whose conformer or scan part cannot be read opens
without that result (it can be computed again) and says so; a damaged drawing, assembly or 3D
model fails the whole file instead.

The 3D and assembly formats are exchange formats, not documents: written one way from the model
or the assembly, and read as a new document (its 2D drawing made from the coordinates) or a
monomer, first record only.

| Formats | Read | Written |
|---|---|---|
| MOL, SDF, XYZ, PDB, MOL2 | `src/three_d/read.rs` | from the 3D model: `src/three_d/mod.rs` (`export_with`) |
| PDB, XYZ, MOL2, CIF (crystals) | — | from the assembly: `src/assembly/export.rs` (`export`) |

The 2D drawing is also exported as SMILES and PNG by `io::export` (the PNG by `src/picture.rs`).
The PNG is the same on every OS: text without a font of its own is in Arimo, which chembuider-rs
brings (Arial's metrics), and what that lacks is in the app's Noto Sans. Pictures for Office
(`src/ole/clipboard.rs`) are drawn by chembuider-rs in Arial.

What can be exported and in which formats is one table, `src/export.rs`: a row of File > Export for
each thing, its formats in the save dialog. The dialog does not say which format was picked in its
list, so the file's extension decides. The file dialogs (but the MACE model's) are opened from commands in
`src/app/files.rs`, through `src/app/dialogs.rs`, where tests give the answers instead.

## Per-user files, autosave and crash reports

The app keeps its own files in a per-user folder (`crate::user_dir`): `%APPDATA%\OpenDrawChemistry`
on Windows, `~/Library/Application Support/OpenDrawChemistry` on macOS and
`~/.config/open-draw-chemistry` elsewhere. Settings are eframe's own storage, not this folder.

| Folder | Holds | Code |
|---|---|---|
| `fragments/` | The user's fragments (Manage Fragments). | `src/fragments.rs` |
| `recovery/` | Autosaved copies of documents with unsaved changes: one `session-<pid>-<time>/` folder per running app, holding `<n>.odchem` (the package Save would write) and `<n>.json` (the file it belongs to, its title, when it was written). `unreadable/` keeps copies that could not be restored. | `src/recovery/`, `src/app/recovery.rs` |
| `crash-reports/` | One `crash-<time>-<pid>.log` per panic that ended the app (message, place, version, stack), the newest 20 kept. | `src/recovery/crash.rs`, `src/fatal.rs` |
| `compute-speeds.json` | How fast the processor and the graphics card were, by kind and size of calculation and number of atoms, with the names of both. Several running apps add to it. Safe to delete. | `src/compute/speeds.rs` |
| `gpu-compute-<pid>.txt` | There while that app computes on the graphics card; one left over keeps the card unused until the user chooses it again. | `src/compute/gpu.rs` |

Documents with unsaved changes are copied every 60 seconds (encoded and written on a thread of
their own); a copy goes when its document is saved, closed or quit with "Don't save". Each
running app holds a lock on its session's `session.lock` (the OS releases it when the process
ends, however it ends), so several apps can run at once: a start takes over only the sessions
whose lock it can take, and offers their copies in a dialog (Restore / Discard / Decide later).
A restored document opens as the unsaved changes of its original file and keeps its copy until
it is saved. A CDX/CDXML document's 3D model, assembly and results, which its file cannot hold,
count as unsaved until it is saved as a package (`Document::unheld_work`): the copy keeps them,
and restores them, through a save to the ChemDraw file. The OLE server (embedded objects) does
not autosave.

Reading a file (opening or dropping it) and pasting go through `io::guarded`, so a panic in a
parser is a "could not read" error instead of the end of the app. A panic on the main thread
otherwise writes a crash report, on every OS; the next start says the app ended unexpectedly and
where the report is. Only when the window had not been shown yet does a release build also say so
at once, in a message box (`src/fatal.rs`): the next start might get no further. With a window
there, a box from within the panic could run into the app's code again, or hang.

## Files opened from the desktop

Windows and Linux start the app with the file on its command line. macOS sends an Apple event
instead, also to an app that is running, which `src/opened.rs` takes beside winit's application
delegate; the window opens the file in a new tab. The `.odchem` type is declared by
`installer/windows.iss`, `installer/linux/` and `installer/macos/document-types.plist` (put into
`Info.plist` by cargo-bundle).

## The clipboard on Linux

A copy of the drawing offers the app's own text and a PNG at once (`src/ole/linux.rs`), which
arboard, egui's clipboard, cannot: through wl-clipboard-rs on Wayland, and from a window of its
own on X11. If both fail the text alone is copied. What was copied is served by the app while it
runs; after that it is up to the desktop's clipboard manager.

## Cutting a release

A release is a pushed `v*` tag (`.github/workflows/release.yml`). Before tagging, on the commit
to be released:

1. **Set the version in `Cargo.toml` and `Cargo.lock` together.** Change `version` in
   `Cargo.toml`, run `cargo check` (it rewrites this package's entry in `Cargo.lock`) and commit
   both: every build in CI and in the release is `--locked`, so a `Cargo.lock` that does not
   match stops it. The tag decides the released version (below); `Cargo.toml`'s is what every
   other build calls itself, with `-dev` after it.
2. **Write the release's section of [`CHANGELOG.md`](../CHANGELOG.md).** The release's own text
   is generated from the merged pull requests (`generate_release_notes`), so once the release is
   published, edit it and paste the CHANGELOG section in.
3. **Pin every git dependency by `rev`** to a commit reachable from that repository's default
   branch: never a `branch` or a `tag`, nor a commit only on an unmerged branch, since a branch
   can be force-pushed or deleted, a tag moved, and a released tag must still build from source
   (`molecule_optimizer_rs` is pinned to the commit of its tag `v0.5.0`). That includes the forks in
   `[patch.crates-io]` and the git dependencies of the dependencies (`cdx_file_rs`, through
   chembuider-rs): `Cargo.lock` lists every `git+` source with its commit.
4. **Make sure the `UPDATE_SIGNING_KEY` secret is set.** `resources/update-signing.pub` holds a
   real key, so `scripts/sign-update-assets.sh` stops the release, after everything is built, if
   the secret is missing or does not match it (see [Signing updates](#signing-updates)).
5. **For a release that freezes file formats** (1.0.0, or a 1.x whose files hold something new),
   write its compatibility fixtures from this commit, the version already set, as the last thing
   before tagging. `APP_VERSION` as the release build has it makes the package record the
   released version rather than a `-dev` one:

   ```bash
   APP_VERSION=1.0.0 cargo test --lib -- --ignored write_v1_compat_fixtures
   ```

   The files in `tests/data/compat/v1.0/` are then a record of what 1.0 wrote, which
   `tests/compat_v1.rs` opens in every later version. **Never write an older version's fixtures
   again**, even when the writer (`src/compat_fixtures.rs`) changes: a later version that fails
   on them is breaking the promise, so fix the code, not the files. A 1.x release whose files
   hold something new (a new format version or part) gets a directory of its own,
   `tests/data/compat/v1.<minor>/`, written by that release the same way, and tests that open it,
   beside `v1.0/`.

Then tag and push:

```bash
git tag v1.1.0
git push origin v1.1.0
```

The workflow checks the tag is `vX.Y.Z`, with an optional suffix (anything else stops it), and
takes the version from it (`v1.1.0` → `1.1.0`). It goes into the build as `APP_VERSION`, which
`build.rs` compiles in (the About window, the version a saved `.odchem` records, crash reports,
the update check, and on Windows the executable's version resource), and into the installer,
the `.deb` and the `.dmg`. So the tag, not `Cargo.toml`, is the source of truth for releases.

Running the workflow manually (**Actions → Release → Run workflow**) builds the packages as `0.0.0-dev` (the app in them calls itself `Cargo.toml`'s version with `-dev`) and uploads the artifacts *without* publishing a release — useful for testing changes to the workflow.

The release is published only if the CI checks (`ci.yml`: format, clippy, the license notices and the tests on all three platforms) pass on the tagged commit; they run beside the builds. A tag with a suffix (`v1.1.0-rc.1`) is published as a pre-release, which neither becomes "Latest" nor is offered by the app's update check.

## Third-party licenses

`THIRD-PARTY-LICENSES.txt` holds the licenses and copyright notices of every crate built into the app, which most of those licenses (MIT, BSD, Apache-2.0...) require to go with the binary. Every package ships it beside `LICENSE` (the Windows app folder, `Contents/Resources` in the macOS app, `/usr/share/doc/open-draw-chemistry` on Linux), and the About window shows it, compiled in.

It is generated by [cargo-about](https://github.com/EmbarkStudios/cargo-about) from `Cargo.lock` and laid out by `scripts/third-party-licenses.py` (Python 3), the same on every OS. After changing dependencies, regenerate it:

```bash
cargo install cargo-about --locked --features cli --version 0.9.3
bash scripts/third-party-licenses.sh
```

The fonts of the app's own texts, `assets/fonts`, are Google's Noto Sans, cut down and given one line height by `scripts/ui-fonts.py` (Python 3 with fonttools). A test fails when `locales/` uses a character they lack; run the script then. Their license, `assets/fonts/OFL.txt`, goes into the file above too.

CI fails if the file is out of date (`--check`) or if a dependency is under a license not listed in `about.toml`'s `accepted`; check that a new license is compatible with the AGPL before adding it there.

## Signing updates

At startup the app looks at the latest GitHub Release (`src/update/`). It installs an update by
itself only if the asset's signature verifies against the public key built into it,
`resources/update-signing.pub`. Until that file holds a real key it holds a placeholder, and
the app sends users to the Release page instead of installing anything.

| Installed as | Yes in the update dialog |
| --- | --- |
| Windows installer | Downloads `…-setup.exe`, quits, runs it with `/SILENT` in the install's own mode (`/CURRENTUSER`, or `/ALLUSERS` with a UAC prompt), restarts |
| Linux AppImage | Downloads the new AppImage, renames it over the old file, restarts, and goes back to the old file if the new one does not start |
| macOS `.app` | Downloads the `.dmg`, copies the app out with `hdiutil` and `ditto`, swaps the bundle (`renamex_np` with `RENAME_SWAP`, two renames where the filesystem cannot), restarts, and goes back to the old bundle if the new one does not start |
| Windows portable zip, Linux `.deb`, anything else | Opens the Release page |

A failed download, verification or install also ends at the Release page. The Windows setup is
verified a second time just before it runs, since it waits in a directory the user can write to.

An AppImage or `.app` update stages the new version beside the app and keeps the previous one
there, as `.open-draw-chemistry-update-*` (`.open-draw-chemistry-update-old-*` for the previous
version). A later start of the app deletes what is over a day old. A previous version is only
deleted by the app it belongs to, once that is back at its path. If an install can neither finish
nor be undone, both versions stay on disk and a message box says where.

A download that finishes while a parameter scan or 3D job is running does not quit the app, since
that would end the job. The app waits with the "Restart now" window instead.

To set up signing, once, with OpenSSL 3:

```bash
bash scripts/gen-update-key.sh ~/open-draw-chemistry-update-signing.pem
gh secret set UPDATE_SIGNING_KEY --repo IndigoCarmine/open_draw_chemistry \
  < ~/open-draw-chemistry-update-signing.pem
git add resources/update-signing.pub   # and commit it
```

Keep the private key out of the repository and back it up: a copy of the app only trusts the key
it was built with, so **replacing the key leaves every installed copy going to the Release page**
for that one update to a build with the new key. Generating a key refuses to overwrite a private
key file, or a `resources/update-signing.pub` that already holds a real key.

When a tag is released, `scripts/sign-update-assets.sh` writes `<asset>.sig` beside each asset.
While `resources/update-signing.pub` holds the placeholder and the `UPDATE_SIGNING_KEY` secret is
missing, it warns and signs nothing. With a real key committed a missing secret stops the release,
as does a secret that does not match the key. A signature is the 64-byte ed25519
signature of this text, so it binds the file's name, and with it the version, as well as its
content, and can be checked with OpenSSL:

```text
open-draw-chemistry-update-v1
<asset name>
<sha256 of the asset, in lower-case hex>
```

A build made before the key is committed cannot update itself automatically, and neither can any
copy update to a release without `.sig` files: those users see the Release page.

`cargo test real_ -- --ignored` checks the real API and download path over the network.

### Online lookup

`src/online.rs` asks the NCI/CADD Chemical Identifier Resolver (`cactus.nci.nih.gov`) for the IUPAC
name of a structure; `src/ui/online_row.rs` shows them. It uses the same `Transport` as the
update check, restricted to that one host. In tests the network is a fake one.
`cargo test real_nci -- --ignored` asks the real one.

- **Consent**: NCI [logs the structures](https://cactus.nci.nih.gov/ncicadd/privacy.html) it is sent. Nothing is
  sent until the user agrees, and only structures left alone for 1.5 s, each once per run.
- **Terms** (read in December 2026): the site states no terms of use, licence or rate limit for the URL API. Its
  [disclaimer](https://cactus.nci.nih.gov/ncicadd/disclaimer.html) gives no warranty, nor that using the data does
  not infringe on the rights of others.

### HTTPS

The app is **AGPL-3.0-or-later**, which takes code under Apache-2.0, MIT, BSD and the like. HTTPS
comes from the OS, so no TLS library is linked or bundled:

| Platform | HTTPS |
| --- | --- |
| Windows, macOS | `ureq` over `native-tls`: SChannel, Security.framework |
| Linux | The system's `curl`, run as a separate program (`src/update/curl.rs`) |

Without `curl` on Linux the update check fails silently, as it does offline, and the app never
offers an update. The `.deb` recommends the `curl` package.

`openssl` stays in `Cargo.lock`, and in `cargo tree --target all`, which ignores `cfg`:
`native-tls` declares it for Linux, where this app does not use `native-tls`. Nothing builds it.

## Signing and notarisation

The macOS bundle is **ad-hoc signed** (`codesign --sign -`). That is enough for the app to launch at all on Apple Silicon, but it is not notarised, so on first launch users must right-click the app and choose **Open**. Proper distribution needs a paid Apple Developer account, `codesign` with a Developer ID, and `xcrun notarytool submit`.

The Windows installer is unsigned, so SmartScreen will warn on download. Signing needs a code-signing certificate and `signtool`.

## Building installers locally

```bash
cargo build --release

# Windows (needs Inno Setup 6): the app folder (also the portable zip), then the installer
bash scripts/stage-windows.sh           # -> target\stage\windows\
iscc installer\windows.iss              # -> dist\

# Linux .deb (needs cargo-deb)
bash scripts/stage-linux.sh target/deb-root
cargo install cargo-deb && cargo deb --no-build

# macOS universal .app (needs cargo-bundle and both Rust targets)
# see the `macos` job in .github/workflows/release.yml (scripts/bundle-macos.sh),
# and for a .dmg on top of it `brew install create-dmg`
```

## How the controls feel

The views do not read the mouse, the trackpad or the keys themselves. They ask chembuider-rs's input interface what the user wants of them (`chembuider_rs::input::InputMap`: move, zoom, turn, select, a command); its `Recommended` map answers from egui's input. [`src/input.rs`](../src/input.rs) picks the map for every view of the app; the app's own shortcuts are in [`src/ui/app_keys.rs`](../src/ui/app_keys.rs).

| To change | Change |
| --- | --- |
| Swipes and pinches | `src/input/trackpad.rs` in chembuider-rs |
| Telling a trackpad from a wheel (only macOS says which it is) | `src/input/device.rs` in chembuider-rs |
| The wheel and the buttons | `src/input/mouse.rs` in chembuider-rs |
| Something in this app only | A map of its own in `src/input.rs` |

Tests play recorded scripts of input and compare every frame with traces in the repository:

```bash
cargo test --lib as_recorded               # here: 3D, assembly and the app's keys
cargo test --lib -- input:: feel_tests     # in chembuider-rs: the layer by itself, and the 2D editor
```

The traces are `tests/data/feel/` here and `src/widget/feel/` in chembuider-rs, those of the mouse and of the trackpad in separate files. **A change for the trackpad may change the trackpad's traces only.** To record a trace anew, delete its file, run the test twice (the first run writes it and fails), and look at the diff.

## Scripts of input

The tests in `src/app/eguitest_trial.rs` play scripts of input (clicks, drags, keys) on the whole window, without showing it, by [eguitest](https://github.com/IndigoCarmine/eguitest). Each frame's state is compared with a record in `tests/data/eguitest`.

- **When the UI is meant to behave differently**, record anew and read the diff before committing it: `EGUITEST_UPDATE=1 cargo test --lib eguitest_trial`. Records are the same on every OS.
- **To see what a script does**, play it as a page of pictures: `EGUITEST_REPLAY="undo: menu" cargo test --lib --features eguitest/replay eguitest_trial::undo_three_ways`. The page is in `target/eguitest-replay`; the test is reported as failed, as it is meant to be.
- **For pictures of the window** in several sizes and languages: `cargo test --lib --features ui-pictures ux_windows` (or `ux_langs`), into `target/ux-review`.
- **For the pictures of the README**, from `docs/samples`: `cargo test --lib --features ui-pictures readme_pictures`, into `target/readme`. It needs a graphics card. Those in `docs/images` are reduced to 256 colours, and `looks.png` is three of them side by side.
- `eguitest_trial/coverage.rs` lists every command and every row of `docs/KEYS.md`, with the script that covers it. A new command or row needs an entry there; `Todo` will do.

Scripts work as a person does, by the palette, menus, mouse and keys, and aim at widgets by name. They never open a file dialog, a browser or the real clipboard.

## Testing workflows with act

[`act`](https://github.com/nektos/act) runs the workflows in Docker locally:

```bash
act -W .github/workflows/ci.yml -j lint
act -W .github/workflows/release.yml -j linux
```

`act` only runs the Linux jobs — `windows` and `macos` need real runners. The runner image is pinned in [`.actrc`](../.actrc).

## Linux build dependencies

Building on Linux needs the usual windowing/GL headers:

```bash
sudo apt-get install -y \
  libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev \
  libxkbcommon-dev libwayland-dev libegl1-mesa-dev \
  libgtk-3-dev libssl-dev
```

