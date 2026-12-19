# Changelog

What changed in each release of Open DrawChemistry. Versions before 0.15.0 are described in
their [GitHub releases](https://github.com/IndigoCarmine/open_draw_chemistry/releases).

## Unreleased

### Dimer search

A new window (3D menu → Dimer search…, or the button in the 3D panel) searches how two molecules
sit against each other: the 3D model's one molecule against a copy of itself (a homodimer), or
its two molecules (a heterodimer, e.g. an ion pair or a host and guest).

- **Basin hopping**: molecule B is put against A at random many times, and from each placement
  hops from minimum to minimum, each hop kept or not by the Metropolis criterion. Three modes:
  **Rigid** (the molecules keep the model's shape; only B's position and orientation are
  optimised: fast), **Flexible** (every atom minimised after each hop) and **Alternating**
  (hops of B's pose alternate with turns of the molecules' own rotatable bonds, so the pose and
  the conformations are searched together).
- **The list** gives each dimer's binding energy (against A and B alone at their lowest), its
  interaction energy (against A and B alone in the shapes they have in the dimer), the distance
  between their centres, and B's height over A's plane, tilt and twist. Dimers that are the same
  whichever way their atoms are numbered count as one. All can be saved as SDF, and the search
  is saved in `.odchem` packages.
- **Two molecules: you choose which one moves** (by default: never one with fixed atoms, else
  the one selected in the 3D view, else the one without the anchor); the other stays where the model has it. The first placement is the model as it is, so a
  molecule put in place by hand (Shift+drag in the 3D view, Alt+drag to turn) is searched from
  there.
- **The 3D view's constraints hold** through the search: distances, angles and dihedrals within
  a molecule or between the two (a hydrogen bond, say), and fixed atoms in the molecule that
  stays. For two copies, the molecule's constraints hold in both. The energies listed are the
  molecules' own, the constraints' penalty in a column beside them.
- **A click puts a dimer into the 3D model** (one undo step). A model of one molecule becomes the
  two copies, and stops following the drawing until that step is undone.
- **Scan around a dimer**: the parameter scan has B's pose in A's frame (distance between the
  planes, slip along A's two axes, twist) as parameters, for any 3D model of two molecules. A
  relaxed scan holds B's whole pose while both molecules relax under the 3D view's
  constraints. "Scan…" on a dimer opens a heatmap of the two slips around it.

### Dimer MC simulation

The dimer window's **MC simulation** section runs a replica-exchange Monte Carlo simulation of
the dimer: B moves around A at finite temperature (rigid moves of B and turns of rotatable
bonds, accepted by the Metropolis criterion), at several temperatures at once (spaced
geometrically, 298–600 K by default) that swap configurations, under the 3D view's constraints,
inside a cage that keeps the dimer from falling apart.

- **Energy distribution**: a histogram of the interaction energy or E(AB) at a temperature, with
  its mean and spread, or every temperature's curve laid over each other.
- **Pose distribution**: a histogram of the centre distance, height over A's plane, slips along
  A's axes, tilt or twist, or two of them as a 2D map. Tilt and twist are left out where a
  molecule has no plane or long axis to measure them by.
- **Populations**: samples are minimised now and then and matched to the dimer search's minima,
  giving the share of time in each (and in none of them) at each temperature, also shown as a
  column in the search's list.
- The acceptance and swap rates are shown, all samples can be exported as CSV, and the
  simulation is saved in `.odchem` packages (`dimers/mc.json`, `dimers/mc.csv`).

### Fixes and changes

- **A distance between two molecules can be Set** in the 3D panel: the molecule without the
  anchor or fixed atoms slides along the line between the two atoms (it used to be refused as
  "not in the same molecule"). The farthest and closest buttons are not offered there.
- **Parameter scan heatmaps** keep their colours for the low-energy region: with an automatic
  range, colours stop 50 kcal/mol above the lowest point, and points above (atoms overlapping in
  a rigid scan) take the top colour.

## 0.16.0

### Segments of a 3D model

A 3D model can be divided into segments, like the residues of a PDB file, each drawn its own
way. Nothing changes until a segment is made, and a new segment follows the view in
everything, so it looks the same until one of its settings is changed.

- **Make segments** from the selected atoms (Display tab → Segments, or right-click empty space),
  by splitting at a bond (right-click it → Split segment here; not in a ring), one per molecule,
  or one per label of the drawing that was written out into atoms (Ph, OMe, OC₁₂H₂₅…).
- **Each segment has** its own colour (follow the view, by element, one colour, or its carbons
  coloured), style (ball and stick, spheres or wireframe), size (not in the presentation looks,
  which size their atoms themselves), opacity and visibility, in every look, on screen, in
  pictures and in copies to Word and PowerPoint.
- **PDB and MOL2** carry the segments as residues (name, number, chain) and substructures, when
  they are saved or exported and when they are opened.
- Making, splitting, releasing and changing segments are undone like any edit. Regenerating the
  model from the drawing keeps them, atom by atom of the drawing (as it keeps the fixed atom,
  restraints and dihedral terms); what no longer matches is dropped, and the panel says so.

### The 3D model follows the drawing

- Showing the 3D view regenerates the model when the drawing has changed since it was made, as
  the regenerate button does (one undo step; undone, it is not redone until the drawing changes
  again). There is no first model until you make one, and a model read from a 3D file is left
  alone.

### The assembly takes after the 3D view

- The 3D and assembly views share their style, look, outlines and background.
- An assembly's monomers keep their 3D model's segments: every molecule is drawn with them, and
  PDB and MOL2 exports write them as residues of each molecule.
- The monomer made from the document's 3D model ("Follows 3D" on its card) takes in the model's
  later changes (edits, optimisation, regeneration, segments) as one undoable step, keeping the
  assembly's steps; orientation atoms that cannot be found again are reset, and the status bar
  says so.

## 0.15.0

The candidate for 1.0.0: what follows is what 1.0.0 is to be, to be tried before it is
promised.

### What 1.0.0 will promise

From 1.0.0 on, the files the app saves and where it keeps its settings are a promise kept
through 1.x. 0.15.0 already works this way.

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

### The 2D, 3D and assembly views work alike

The same gesture now means the same thing in every view (see the [keyboard and mouse
reference](docs/KEYS.md)):

- **Right or middle drag** moves the view; 2D gains the right drag (a right click still opens
  the menu). **Shift+drag no longer pans** the 3D and assembly views.
- **Ctrl+0 or a double-click on empty space** fits everything in the view. Ctrl+0 no longer puts
  the UI scale back to 100%: View → Larger UI / Smaller UI / UI at 100% do that, and Ctrl+= and
  Ctrl+- still change it.
- **Esc** clears the selection in every view; an Esc that closes a menu or a text box closes only
  that.
- **Delete** removes what is selected, now in the assembly view too.
- **Undo, Redo and Copy**, from the keys, the menu or the toolbar, act on the view shown: Copy in
  the assembly view copies a picture of it.
- **Shift+drag moves and Alt+drag turns what is selected**: in 2D the selection, from anywhere;
  in 3D the molecule dragged or the one holding the selected atoms; in the assembly the selected
  molecules.
- **Ctrl+drag a rectangle** (⌘+drag on macOS) adds to the selection, in 2D (in every tool, from
  anywhere) and in the assembly view (molecules; Ctrl+click adds or removes one), as in 3D.
- **The right panel** reads the same in every view: its title, then what is going on, then tabs.
  The 3D panel's sections are now tabs (Display, Model, Edit, Push).

### New

- **Updates install themselves.** Release assets are signed, and the app checks the signature
  before it installs an update (on 0.x the app only pointed to the Release page).
- **Double-click an `.odchem` file** to open it, on Windows (the installer's "associate" option,
  on by default) and on Linux (.deb). Not yet on macOS.
- **Save in the 3D and assembly views** offers MOL2, XYZ and PDB besides `.odchem`, writing the 3D
  model or the built assembly (a document already saved as `.odchem` is simply saved). The
  assembly alone is saved as `.odasm` from the assembly panel.
- **Format → Design stays open** after a pick, to try one design after another on the drawing.
- **The 3D view's clashes can be hidden**: Display tab → Clashes turns off the red atoms and
  dashed lines (the panel still counts them).
- **Tools → Periodic table** opens the periodic table, as the palette's button does.
- **Every language is complete**: the texts that showed in English in German, French, Italian,
  Spanish, Brazilian Portuguese, Russian, Korean and Chinese are translated. These are machine
  translations that no native speaker has reviewed yet; corrections are welcome.
- `--register-ole` and `--unregister-ole` report in the system's language.

### Fixed

- A ring double bond whose ends both carry something outside the ring (a substituent, a fused
  ring) is drawn with its inner line inside the ring, as a Kekulé structure, rather than
  centred; a bond shared by two rings goes into the one with more double bonds.
- **Ctrl+V in the drawing** pastes every time on Windows. It missed the key when what was
  copied had a large picture and no text (as this app's own copies do).
- **Ctrl+C and Ctrl+X in the drawing**: Ctrl+C now says in the status bar that it copied, as Edit →
  Copy does, and Ctrl+X cuts (copies the selection, then deletes it; Edit → Cut is new) instead
  of only copying.
- Expanding TDP draws its arms OC₁₂H₂₅, the counts as subscripts as in a typed label; they were
  drawn OC12H25 on the baseline.
- Opening a CDX or CDXML file (or an `.odchem` file, or an embedded object) whose drawing was
  changed outside the app, in ChemDraw say, no longer drops the app's extra data without a word:
  the status bar says that the extra data (atom ids, fonts, transparency) was not used.
- Uninstalling on Windows also removes the Word/PowerPoint registration of the user who
  installed the app when the installer was run with another administrator's rights, and the app
  removes a registration left pointing at an executable that is gone.

### Known limitations

See [Known limitations](README.md#️-known-limitations) in the README.
