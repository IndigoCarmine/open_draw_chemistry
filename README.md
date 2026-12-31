<div align="center">

<img src="resources/icon.png" alt="Open DrawChemistry" width="112">

# Open DrawChemistry

**Draw chemical structures. Open your ChemDraw files. Name, analyse and build in 3D. Free and open source.**

[![Website](https://img.shields.io/badge/website-open__draw__chemistry-7c5cff?logo=googlechrome&logoColor=white)](https://indigocarmine.github.io/open_draw_chemistry-site/en/)
[![CI](https://github.com/IndigoCarmine/open_draw_chemistry/actions/workflows/ci.yml/badge.svg)](https://github.com/IndigoCarmine/open_draw_chemistry/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/IndigoCarmine/open_draw_chemistry?color=7c5cff)](https://github.com/IndigoCarmine/open_draw_chemistry/releases/latest)
[![License: AGPL-3.0-or-later](https://img.shields.io/badge/license-AGPL--3.0--or--later-blue)](LICENSE)
![Platforms](https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey)
![Rust](https://img.shields.io/badge/rust-1.95%2B-orange?logo=rust)

**[🌐 Website](https://indigocarmine.github.io/open_draw_chemistry-site/en/)** · [日本語](README_ja.md) · [Download](https://github.com/IndigoCarmine/open_draw_chemistry/releases/latest) · [Keyboard and mouse reference](docs/KEYS.md) · [Development guide](docs/DEVELOPMENT.md)

</div>

---

Open DrawChemistry is a desktop app for drawing chemical structures and reaction schemes,
in the spirit of ChemDraw, ChemSketch and XDrawChem. It **reads and writes ChemDraw files
(`.cdx` / `.cdxml`)**, gives each structure an **IUPAC name**, works out formula and mass on
the fly, and turns a 2D drawing into a **3D model** you can optimise and assemble into larger
structures. It is written in Rust with [egui](https://github.com/emilk/egui) and runs on
Windows, macOS and Linux.

> 🌐 **New here?** The [website](https://indigocarmine.github.io/open_draw_chemistry-site/en/) has a guided tour of the features, downloads and the user docs.

<div align="center">
<img src="docs/images/analysis-panel.png" alt="Analysis panel: formula, mass, isotope pattern, IUPAC name and other names" width="420">
<br><sub>The analysis panel: formula, exact mass, isotope pattern, elemental analysis, the IUPAC name, and other names.</sub>
</div>

## ✨ Highlights

| | |
|---|---|
| ✏️ **Draw** | Bonds of every style (wedge, hash, bold, wavy, dative…), element picker, ChemDraw-style right-click menus, fragments, 2D clean-up, undo/redo. Reaction, resonance and retrosynthesis arrows, lone pairs and radicals, shapes, orbitals and TLC plates. A SMILES string can be pasted (its stereocentres are not drawn). Fonts, colours, ring fills and shadows. Curly arrows are suggested for a reaction you draw, intermediates included (one likely mechanism, for you to check). Reaction → Arrange as reaction scheme puts the structures in a row with “+”, an arrow and a reaction table, and turns the product and the reactants to lie alike. |
| 🎨 **Designs** | Ready-made looks for slides and graphical abstracts from Format → Design: line style, widths, colours and label font at once, or the line and colour styles on their own. The right panel's Design tab sets every part of a design finely. |
| 📂 **ChemDraw-compatible** | Open and save `.cdx` / `.cdxml`. Objects the editor can't show yet are kept when you save. New documents are saved as `.odchem`, the app's own file, which keeps the drawing together with its assembly and view; the drawing inside is a CDXML file ChemDraw opens. |
| 🏷️ **IUPAC names** | Preferred IUPAC names (2013 recommendations), including E/Z and R/S, rings, fused systems (naphthalene, anthracene, indole, quinoline…), spiro and bicyclic systems, and inorganic salts. Alternatives are listed too: functional-class, retained and other systematic names. Copy a name or put it on the page. If you agree to send the structure to the US NCI, its name and CAS number are looked up online and checked with Wikidata. |
| 🔬 **Analysis** | Formula, exact mass and molecular weight, isotope pattern (m/z) and elemental analysis of the structures you select, and estimates of their critical point, boiling point and 25 °C vapour pressure, liquid density and enthalpy of vaporisation (group-contribution PC-SAFT). |
| 🧊 **3D** | Generate a 3D model (ETKDG), which respects wedges and expands Ph / OMe. Optimise it with MMFF94, MMFF94s, UFF, GAFF or GAFF2 (with AM1-BCC charges), or with the semi-empirical quantum method AM1 — under MMFF and GAFF in a vacuum or in a solvent (water, DMSO, chloroform…, its dielectric constant screening the charges, under MMFF optionally distance-dependent) — build structures of several molecules by soft-core optimization (the interactions between molecules turned up gradually from weak and soft), search its conformers (ETKDG, random torsions or Monte Carlo (Metropolis) hops; the list sorted by energy, any one applied with a click, all saved as SDF; a long search shared with the graphics card where that is faster) and its dimers (homo- or hetero-, by basin hopping with the molecules rigid, flexible, or their pose and bonds turned in turn; listed by binding and interaction energy), view and edit it in 3D (the fast standard view, presentation looks, an abstract schematic or a hand-drawn sketch, each on its own background or one you pick, with outlines turned on or off for each look; pictures always with a transparent background), and export MOL, SDF, XYZ, PDB or MOL2. |
| 🧩 **Assemblies and scans** | Build rings, stacks, helices and crystal lattices from monomers. Check clashes, and measure distances and angles. Run multi-dimensional energy scans, rigid or relaxed, and soft-core optimize an assembly into a new 3D model. |
| 📝 **Office integration** (Windows) | Edit ChemDraw objects in Word and PowerPoint on a PC without ChemDraw. Copy puts a ChemDraw-compatible structure and a picture on the clipboard. |
| 🌐 **11 languages** | English, 日本語, 简体中文, 繁體中文, 한국어, Deutsch, Français, Español, Italiano, Português (Brasil), Русский. |

## 🚀 Get started

**Download** the installer or portable package for your platform from the
[website](https://indigocarmine.github.io/open_draw_chemistry-site/en/) or the [latest release](https://github.com/IndigoCarmine/open_draw_chemistry/releases/latest). There is nothing else to install.

> macOS: the app isn't notarised yet, so the first time, right-click it and choose **Open**.
> Windows: the installer isn't signed yet, so SmartScreen may warn you.

**Build from source** (Rust 1.95+):

```bash
cargo run -- path/to/file.cdx     # the file is optional
```

Platform notes, packaging, releases and CI are in the **[development guide](docs/DEVELOPMENT.md)**.

## 📝 ChemDraw objects in Word / PowerPoint (Windows)

On a PC **without ChemDraw**, double-click a ChemDraw structure in a Word or PowerPoint
document and it opens here in its own tab. Save (Ctrl+S) or close the tab, and the structure
and its picture are written back. The object stays a ChemDraw object, so ChemDraw can still
open it on another PC.

The 3D view goes into Office too: **Copy** in the 3D panel (or `Ctrl+C` in the 3D view) and paste
into Word, PowerPoint or Excel. The model is embedded as it is shown (style, camera) on a
transparent background, and double-clicking it opens it here again in the 3D view; save or close
the tab to update it. The object keeps the model as MOL2.

The installer sets this up for the current user, with no admin rights needed. Where ChemDraw is installed,
none of its settings are touched. To set it up by hand:

```sh
open_draw_chemistry.exe --register-ole     # register
open_draw_chemistry.exe --unregister-ole   # remove exactly what was registered
```

## 📎 ChemDraw objects in AcaudaOffice (Windows, macOS, Linux)

AcaudaOffice can use this app as its editor for ChemDraw objects, through
[acauda-embed](https://github.com/IndigoCarmine/acauda-embed), with no COM and no registry. Copy
[`installer/acauda/open-draw-chemistry.toml`](installer/acauda/open-draw-chemistry.toml) into
AcaudaOffice's handler folder (設定 > 外部エディター > フォルダーを開く) and set its `command` to the
installed program. Then Insert > Object makes a new structure, `.cdx` and `.cdxml` files can be
inserted, and double-clicking an object opens it here in its own tab. Edits appear in the document
as you make them, and every object opens in the same window. The object stays a ChemDraw object,
so ChemDraw and Word can still open it.

## ⚠️ Known limitations

- **ChemDraw data the editor does not model** (isotopes, radicals, enhanced stereo, query properties) is kept when you save, but not shown or edited. An edit that makes it wrong drops it.
- **Not code-signed.** Windows SmartScreen may warn about the installer, and on macOS the app is not notarised (right-click → Open the first time).
- **macOS:** double-clicking an `.odchem` file does not open it in the app. Open it with File → Open or drop it on the window.
- **Translations** other than English and Japanese are machine translations that no native speaker has reviewed yet. Corrections are welcome.
- **Word / PowerPoint integration** is Windows only (AcaudaOffice works on every OS).

## 🧱 Built on

- [chembuider-rs](https://github.com/IndigoCarmine/chembuider-rs): the structure editor widget, SMILES, the IUPAC namer and the analysis panel
- [cdx_file_rs](https://github.com/IndigoCarmine/cdx_file_rs): ChemDraw file codecs
- [molecule_optimizer_rs](https://github.com/IndigoCarmine/molecule_optimizer_rs): pure-Rust molecular mechanics (UFF, MMFF94 and ETKDG ported from RDKit; GAFF with AM1-BCC charges) and AM1, used for 3D generation, optimisation and scans, and for reading 3D files
- [moleucle_3dview_rs](https://github.com/IndigoCarmine/moleucle_3dview_rs): the 3D viewer (rendered with wgpu)
- [acauda-embed](https://github.com/IndigoCarmine/acauda-embed): AcaudaOffice's embedded objects, with no COM
- [egui](https://github.com/emilk/egui): the UI
- forks of [winit](https://github.com/IndigoCarmine/winit) and [egui-winit](https://github.com/IndigoCarmine/egui-winit): native drag-and-drop on Wayland
- [feos](https://github.com/feos-org/feos): the PC-SAFT equation of state and the group parameters of Sauer, Stavrou & Gross, *Ind. Eng. Chem. Res.* 2014, 53, 14854 ([doi:10.1021/ie502203w](https://doi.org/10.1021/ie502203w)) behind the physical-property estimates

## 📄 License

AGPL-3.0-or-later. See [LICENSE](LICENSE).
