<div align="center">

<img src="resources/icon.png" alt="Open DrawChemistry" width="112">

# Open DrawChemistry

**Molecular modelling for molecular assemblies, with quick calculations built in.<br>Draw a molecule, stack it, and see what holds it together.**

[![Website](https://img.shields.io/badge/website-open__draw__chemistry-7c5cff?logo=googlechrome&logoColor=white)](https://indigocarmine.github.io/open_draw_chemistry-site/en/)
[![CI](https://github.com/IndigoCarmine/open_draw_chemistry/actions/workflows/ci.yml/badge.svg)](https://github.com/IndigoCarmine/open_draw_chemistry/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/IndigoCarmine/open_draw_chemistry?color=7c5cff)](https://github.com/IndigoCarmine/open_draw_chemistry/releases/latest)
[![License: AGPL-3.0-or-later](https://img.shields.io/badge/license-AGPL--3.0--or--later-blue)](LICENSE)
![Platforms](https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey)

**[🌐 Website](https://indigocarmine.github.io/open_draw_chemistry-site/en/)** · [日本語](README_ja.md) · [Download](https://github.com/IndigoCarmine/open_draw_chemistry/releases/latest) · [Keyboard and mouse reference](docs/KEYS.md) · [Development guide](docs/DEVELOPMENT.md)

</div>

---

Open DrawChemistry is a desktop app for people who work with **molecules that come together**:
supramolecular polymers, hydrogen-bonded rings, π-stacks, helices and crystals. Draw the monomer as
you would in ChemDraw, turn it into a 3D model, arrange copies of it into an assembly, and estimate how
the energy changes with the packing. It all happens in one window and one file, and the calculations run
on your own computer.

It is meant for the stage **before** heavy computation: to try an idea, check whether a packing is
plausible, make a starting structure for molecular dynamics or quantum chemistry, and draw the figure.

<div align="center">
<img src="docs/images/assembly.png" alt="A helical stack of ten benzene-1,3,5-tricarboxamide molecules, with its hydrogen bonds and π-stacking marked, beside the panel that builds it" width="860">
<br><sub>Ten benzene-1,3,5-tricarboxamides (BTA) in a helix, built from one monomer and one step. Hydrogen bonds (blue) and π-stacking (yellow) are found as you build. Open it yourself: <a href="docs/samples/bta-helix.odasm">bta-helix.odasm</a>.</sub>
</div>

## From a drawing to an assembly

### 1. Draw the monomer

<img src="docs/images/drawing.png" alt="The BTA monomer drawn in 2D, with the Design tab open" width="640">

A full structure editor: bonds of every style, rings, abbreviations, reaction schemes, curly arrows and
a reaction table. It **opens and saves ChemDraw files** (`.cdx`, `.cdxml`), and you can paste a SMILES
string. You can also skip the drawing and open a MOL, SDF, MOL2, PDB or XYZ file.

### 2. Make it 3D

One click generates a 3D model that follows your wedges. Optimise it, set a distance, an angle or a
dihedral, hold it there, and search the conformers. Each one found can be put into the model with a click.

### 3. Assemble it

Build by steps that stay editable. Change the twist, and the whole assembly follows.

| Step | What it makes |
|---|---|
| **Ring** | Macrocycles and rosettes: count, radius, tilt |
| **Stack / helix** | Columns and helices: rise, twist, slip |
| **Array** | Rows and sheets: any shift and turn |
| **Crystal** | A lattice from cell parameters and a space group |
| **Move / Rotate**, **Arc** | The whole set moved, or bent along an arc |

Steps add up: a ring, then a stack, makes a nanotube. The steps copy one monomer; molecules of it or of
others can be added by hand. Hydrogen bonds, π-stacking and atoms that are too close are marked as you go.

### 4. Ask what the energy says

<img src="docs/images/scan.png" alt="Energy map of two stacked BTA molecules against twist and rise, with the minimum marked" width="860">

**Scan** any parameter of the assembly. Here two BTA molecules are turned and pulled apart: the lowest of
1189 points (MMFF94, in a vacuum) is at a twist of 57° and a rise of 3.7 Å. Click a point to put it into the assembly.

<img src="docs/images/dimer.png" alt="Dimer search of BTA: the best pair found is stacked with three hydrogen bonds" width="860">

**Search for dimers** when you do not know how two molecules meet. Starting from random placements,
the search found the stacked pair with three hydrogen bonds by itself.

### 5. Show it, or take it further

<img src="docs/images/looks.png" alt="The same hydrogen-bonded nanotube in the Standard, Paper and Schematic looks" width="860">

The same [isophthalic acid nanotube](docs/samples/isophthalic-nanotube.odasm) in three of the nine looks.
Save a picture with a transparent background, or export the coordinates as PDB, MOL2, XYZ or, for a
crystal, CIF to go on in another program.

## What it calculates

| | |
|---|---|
| **Force fields** | MMFF94, MMFF94s, UFF, GAFF and GAFF2 (with AM1-BCC charges), in a vacuum or with the charges screened by a solvent's dielectric constant (not under UFF) |
| **Semi-empirical** | AM1, in the gas phase |
| **Conformers** | ETKDG, random torsions or Monte Carlo; long searches can use the graphics card |
| **Dimers** | Basin hopping of a pair, the same or different molecules, rigid or flexible; binding and interaction energies |
| **Scans** | Any number of distances, angles, dihedrals or assembly parameters, rigid or relaxed; saved as CSV |
| **Soft-core optimisation** | Relaxes several molecules together by turning their interactions up gradually |
| **Properties** | Formula, exact mass, isotope pattern, elemental analysis, IUPAC name, SMILES, and estimates of boiling point, density and vapour pressure |

> **What these numbers are.** They are quick estimates to compare arrangements and choose what to study
> further. There is no molecular dynamics, no DFT and no free energy. A crystal is calculated as a finite
> cluster, not a periodic one. Check conclusions with a method suited to your system.

## Also in the box

- **One file for everything.** `.odchem` keeps the drawing, the 3D model, the assembly and the results together.
- **ChemDraw and Office.** Objects the editor cannot show are kept when a ChemDraw file is saved. On Windows, ChemDraw objects in Word and PowerPoint can be edited [without ChemDraw](#-chemdraw-objects-in-word--powerpoint-windows).
- **Designs** for slides and graphical abstracts, from plain journal style to pencil and chalk.
- **11 languages**: English, 日本語, 简体中文, 繁體中文, 한국어, Deutsch, Français, Español, Italiano, Português (Brasil), Русский.
- **Free and open source**, the same on Windows, macOS and Linux.

## 🚀 Get started

**Download** the installer or portable package from the [website](https://indigocarmine.github.io/open_draw_chemistry-site/en/) or the
[latest release](https://github.com/IndigoCarmine/open_draw_chemistry/releases/latest). There is nothing else to install.

> macOS: the app isn't notarised yet, so the first time, right-click it and choose **Open**.
> Windows: the installer isn't signed yet, so SmartScreen may warn you.

**Your first assembly**

1. Draw a molecule, or open a 3D file.
2. Choose **3D > Generate 3D from 2D**, unless you opened a 3D file.
3. Choose **3D > Create molecular assembly**, then add a **Stack / helix** or **Ring** step.
4. Change the numbers, or open **Parameter scan…** to let the energy suggest them.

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

The 3D view goes into Office too: **Edit > Copy** (or `Ctrl+C` in the 3D view) and paste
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

## ™️ Trademarks

- ChemDraw is a registered trademark of Revvity Signals Software, Inc. in the United States.
- Microsoft, Excel, PowerPoint, Windows, and Word are trademarks of the Microsoft group of companies.
- macOS is a trademark of Apple Inc., registered in the U.S. and other countries and regions.
- Linux is the registered trademark of Linus Torvalds in the U.S. and other countries.
- Other product and company names may be trademarks of their respective owners.

Open DrawChemistry is an independent open-source project. It is not affiliated with, endorsed by or sponsored by
any of these owners. Product names are used only to describe file compatibility, integrations and supported systems.
