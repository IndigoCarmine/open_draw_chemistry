# Changelog

What changed in each release of Open DrawChemistry. Versions before 1.0.0 are described in
their [GitHub releases](https://github.com/IndigoCarmine/open_draw_chemistry/releases).

## 1.0.0

The first stable release. From here on, the files the app saves and where it keeps its settings
are a promise kept through 1.x.

### What 1.0 promises

- **Files saved by 1.0 open in every later 1.x**: `.odchem`, `.odasm`, and the CDX and CDXML
  files the app writes, with the data the app keeps beside ChemDraw's. Files saved by 1.0 are
  kept in the test suite, so a later version that could not open them fails its tests.
- **Files saved by a later 1.x open in 1.0**, short of what 1.0 does not know:
  - a part of an `.odchem` file that 1.0 does not know is kept as it is and written back when
    the file is saved again;
  - a setting, force field, solvent or other choice that 1.0 does not know reads as its default,
    and a restraint or dihedral term of a kind 1.0 does not know is left out, instead of the
    whole file failing to open;
  - a shortcut a later version added is left out instead of every shortcut going back to the
    default;
  - a line style or other drawing choice that 1.0 does not know is drawn plainly.
  A new kind of bond, arrow or assembly step that 1.0 cannot represent still stops the file from
  opening rather than being read wrongly, and a file whose format has changed in a way 1.0 would
  misread says it is from a newer version.
- **Settings** are kept in the user's configuration folder. The keyboard shortcut file,
  `chembuilder_config.json`, is read from there too; one in the folder the app is started from
  is still read when the configuration folder has none.

### New

- **Updates install themselves.** Release assets are signed, and the app checks the signature
  before it installs an update (on 0.x the app only pointed to the Release page).
- **Double-click an `.odchem` file** to open it, on Windows (the installer's "associate" option,
  on by default) and on Linux (.deb). Not yet on macOS.
- **Ctrl+drag a rectangle in 2D** (⌘+drag on macOS) to add what it encloses to the selection, in
  every tool and from anywhere, as Ctrl+drag does in the 3D view.
- **Tools → Periodic table** opens the periodic table, as the palette's button does.
- **Every language is complete**: the texts that showed in English in German, French, Italian,
  Spanish, Brazilian Portuguese, Russian, Korean and Chinese are translated. These are machine
  translations that no native speaker has reviewed yet; corrections are welcome.
- `--register-ole` and `--unregister-ole` report in the system's language.

### Fixed

- Opening a CDX or CDXML file (or an `.odchem` file, or an embedded object) whose drawing was
  changed outside the app, in ChemDraw say, no longer drops the app's extra data without a word:
  the status bar says that the extra data (atom ids, fonts, transparency) was not used.
- Uninstalling on Windows also removes the Word/PowerPoint registration of the user who
  installed the app when the installer was run with another administrator's rights, and the app
  removes a registration left pointing at an executable that is gone.

### Known limitations

See [Known limitations](README.md#️-known-limitations) in the README.
