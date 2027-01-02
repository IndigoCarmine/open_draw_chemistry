# Changelog

What changed in each release of Open DrawChemistry. Versions before 0.15.0 are described in
their [GitHub releases](https://github.com/IndigoCarmine/open_draw_chemistry/releases).

## Unreleased

### Added

- **IUPAC names of barbiturates and other saturated rings**: 1,3-diazinane (barbituric acid and its
  benzylidene compounds, such as `5-[(4-hydroxyphenyl)methylidene]-1,3-diazinane-2,4,6-trione`),
  1,2-diazinane, imidazolidine (hydantoin), pyrazolidine, oxazolidine, thiazolidine and 1,3,5-triazinane.
  Where it applies, the name with added hydrogen, `pyrimidine-2,4,6(1H,3H,5H)-trione`, is among the other
  names.

## 0.21.0

### Added

- **`t` opens the label box** of the atom under the pointer, and over an arrow the box of its conditions. The key was
  the backtick, which is `Shift`+`@` on a Japanese keyboard; it still does the same.
- **IUPAC names of fused rings**: naphthalene, anthracene, phenanthrene, pyrene, fluorene, indole,
  quinoline, carbazole, purine, 1-benzofuran and about 90 more, with their substituents, partly or
  wholly hydrogenated (`1,2,3,4-tetrahydronaphthalene`) and as ketones (`anthracene-9,10-dione`,
  `3,4-dihydronaphthalen-1(2H)-one`). A fused ring whose name has to be built from parts, such as
  benzo[a]pyrene, is still not named, and the status bar says so.
- **IUPAC names from the internet**: the analysis panel can look a structure up in the NCI/CADD Chemical
  Identifier Resolver of the US National Cancer Institute (NCI), also one the app cannot name itself. It
  asks once before anything is sent, since NCI logs the structures it is sent; Structure > Look up IUPAC
  names online turns it on or off later. The names are not verified, and stereochemistry is not sent.
  Nothing is kept in your files.
- **Arrange as reaction scheme** (Reaction menu): puts the selected structures, or all on the page,
  in a row with "+" and an arrow, and the reaction table below. The last structure in reading order
  is the product. Structures are not redrawn, and one Undo takes it all back.
- **Reaction conditions without the Text tool**: with the pointer over an arrow, `t` opens a box
  above it and `Tab` the one below; both texts are centred on the arrow. A double-click on the arrow
  does the same, and so does Reaction > Reaction conditions text for the arrow selected, just drawn,
  or alone on the page. The texts an arrow has already are opened for editing, and a new one keeps
  clear of a structure over the arrow.
- **Structures, texts and symbols can be placed over and under an arrow**: drag one there (its place
  is shown), or choose Reaction > Place above the arrow or Place below the arrow. It is centred on
  the arrow and a set gap clear of it (5 pt; Reaction > Gap from the arrow), several stack outward,
  and it stays so when the arrow is moved, turned or made longer, when it changes itself and through
  a clean-up. In a frame it is the arrow's and not a place in the row, which leaves room for it, and
  it is copied and cut with the frame. Drag it away, or choose Take off the arrow, to undo it;
  bonded to the reactant or product it is part of that. Taken off an arrow in a frame, or left there
  by an arrow that is deleted, it is a place in the row. Each drawing keeps its gap: Gap from the
  arrow shows that of the open one, and changing it changes all that is on its arrows. Reaction
  conditions typed at an arrow are placed the same way. ChemDraw and earlier versions open such a
  drawing with everything where it is, but do not keep it there.
- **The reaction table reads the text at the arrow**: `K2CO3 (2 eq), Pd(PPh3)4 (5 mol%), dioxane/H2O (4:1),
  80 °C` gives four columns after the reactants, with their formulas, weights and equivalents.
  Commas, semicolons and line breaks part the substances, but not the numbers in a name
  (`1,2-dichloroethane`). Temperatures, times, reflux, rt, yields and inert gases get no column, and a
  name that is not known gets one without a mass. So does a name that can be read in two ways
  (`PtBu2Me`), and an amount is entered only where it is clear what it is of: not the yield in
  `NaOH, rt, 95%`, a range, or `CuI/phen (10 mol%)`. `4 M HCl/dioxane` gives the acid its concentration,
  and `2 (1.2 eq)` the compound's number a column. Where a content is stated that cannot be used
  (`mCPBA (≤77%, 1.2 eq)`, `conc. HCl`), the mass to weigh out stays blank until you type %Weight. What you
  type goes before all that the text says against it. The columns follow the text; what you type in the table
  goes before what the text says and stays with its substance. Nothing over or under the arrow, drawn
  or written, is the limiting reagent of a new table unless you choose it. A table already in a file is
  left as it was: insert it anew to have the text in it.
- **Labels that stand for a structure**: Structure > Label structure… (also on right-click) writes the
  next free number under the selected structure, to be kept or typed over ("2a"). A label of that name,
  put on the page by Structure > Place label, then is that structure everywhere: in the reaction table,
  the analysis, the IUPAC name, SMILES, 3D and mechanisms. In a text, such as the one at an arrow
  (`1 (1.2 eq), K2CO3`), select the name and press the label button beside Symbol, or `Ctrl`+`L`: it is a
  label then, put on and off like bold. With no name selected the button lists the names to put in. What is
  only typed is never one: `3h` is a time and `S` sulfur. Typing beside a label is not part of it, and once
  its own letters are changed it is text again. Edit the structure and all its labels follow at once; change
  the name under it and they are called so. Values typed in the reaction table stay with the structure.
  Pointing at a label, or at a text with some, shows the structures. Delete the structure and its labels go on
  standing for what it was last, with a small mark. `x` on a label, or Structure > Back to structure, puts
  the structure in its place. A label cannot be bonded to anything. Files keep it all: in CDX and CDXML a
  label has the whole structure inside it, as ChemDraw's contracted labels do. If another program changed a
  text with labels, those that cannot be told for certain are text, and the status bar says how many.
- **SMILES export writes out abbreviations**: `Ph` was exported as `[*]`. A label with no known
  structure (`R`) still is.
- **`Tab` goes from cell to cell in the reaction table**, along the rows and on to the products, and
  `Shift`+`Tab` back. Computed values are passed over and stay computed.
- **Clean up puts a structure straight**: the bond that was nearest to horizontal ends exactly
  horizontal, the whole structure turned with it. Select one bond to have that one horizontal or
  vertical, or choose the most vertical bond, or no turning, under Structure > Straighten a bond
  when cleaning up. It used to clean up only the two atoms of a selected bond.
- **The structures of a reaction can be laid alike**: Reaction > Align structures with the product
  turns the product until its part in common with the first reactant lies as in that, and then the
  other reactants as their parts of the product. `Ctrl`+`Shift`+`K` and Arrange as reaction scheme do
  it too. What is not in the product, or shares too little with it, is left as it is, and a first
  reactant that is not in it, such as a base, is passed over for the next. Nothing is mirrored: a
  structure drawn as the mirror image is left, and the status bar says so.
- **Several atoms at once**: with two or more atoms selected, a key or a label used on one of them
  goes to all of them, as one undo step. A molecule selected whole is left as it is but for the one
  atom.
- **A SMILES on the clipboard can be pasted as a structure**, double bonds drawn cis or trans as it
  says. Stereocenters are not drawn, and the status bar says so.
- **More arrows**: resonance (double-headed), retrosynthesis, hollow, crossed out, struck through
  and arc arrows, from the palette's Other arrows button or the Reaction menu. A selected arrow is
  made another kind from Format > Kind of arrow, reaction and equilibrium arrows included. Only a
  reaction or equilibrium arrow makes a reaction for the reaction table.
- **Dashed and bold lines** for arrows of every kind, curly arrows and shapes (Format > Line of
  arrows and shapes).
- **Chemical symbols**: lone pairs (dots or a bar), radicals, radical cations and anions, plain and
  circled plus and minus, † and ‡, Rac, Abs and Rel. A click on an atom puts a lone pair, radical or
  charge beside it, clear of its bonds. They are drawn, not computed with: a formula or a 3D model
  does not see them, and one does not follow its atom unless both are selected.
- **Shapes**: lines, arcs, curves, rectangles, ellipses, circles, brackets that enclose nothing, TLC
  plates (drag the spots; double-click for another) and orbitals (s, σ, p, hybrid, dz², dxy), with
  handles to reshape them, a fill, a colour, and a place in front of the structures or behind them.
- **Shapes, symbols and arrows of a ChemDraw file can be edited**: moved, reshaped, copied and
  deleted. What is not touched is saved as it was.
- **Centred and right-aligned texts**, from the toolbar's alignment button or Format > Text
  alignment. A text stays where it is when its alignment changes.
- **Every meaning ChemDraw gives brackets** is in the bracket menu: monomer, mer, crosslink, graft,
  modification, component, ordered mixture and none given were missing.
- **Curly arrows can be switched** between two electrons and one after they are drawn, and the dots
  of the lone pair they start from hidden (Format > Curly arrow settings).
- **`Shift` with a two-finger swipe turns the 3D and assembly views**, on a Mac and on Linux with
  Wayland.
- **Long conformer searches can use the graphics card too** (UFF, MMFF94, MMFF94s, GAFF and GAFF2).
  A search begins on the CPU; if it will take a while, the GPU is tried beside it and given as much
  as its measured speed is worth, or let go where it is slower. A Monte Carlo search of a model of
  300 atoms or more gains most, even with graphics built into the processor; smaller molecules need
  a fast graphics card and 128 starts or chains. Larger molecules than the GPU can take in short
  steps, which keep the display responsive, stay on the CPU, as do searches with restraints, fixed
  atoms or dihedral interactions and minimizations under AM1; the MMFF94 hops of a Monte Carlo
  search under AM1 can be shared. The GPU is not used on battery power. The progress says what is
  in use; Compute on > CPU only turns the GPU off. With the GPU, the same seed can give a slightly
  different list.
- **The balance between CPU and GPU fits your computer**: how fast each was is remembered, by kind
  and size of search, force field and number of atoms, so a GPU that helped before starts at once
  with its share, and one that was too slow is left out for a week before it is tried again. The
  speeds stay on your computer and are forgotten with a new GPU, driver, processor or version of the
  app.

Files with these shapes open in earlier versions, which show the shapes but cannot edit them; one with an
arc arrow opens there as a file changed outside the app does.

- **2D figure as PNG on macOS and Linux** (File > Export > 2D figure…), which only Windows had: on a
  transparent background, at 300 dpi.
- **Import, and opening assemblies**: File > Import adds a 3D file to the assembly as a monomer, or
  loads an assembly (`.odasm`) into the open document. Open, a drop and the recent files now open an
  `.odasm` file too, as a new document; saving asks for a file of its own.

### Changed

- **Windows, macOS and Linux behave alike** but for the keys and what concerns ChemDraw and Microsoft Office:
  - The PNG of a drawing, exported or copied, is the same on every OS: 300 dpi, in a font that comes
    with the app and has Arial's metrics. A font you choose is used where it is installed. The object
    and pictures that a copy gives to Office on Windows are drawn as before.
  - On Linux, Copy gives other programs a picture of the drawing beside the structure, on X11 and on Wayland,
    and Edit > Paste pastes.
  - On macOS, `.odchem` files open with a double-click, "Open With" or a drop on the Dock icon, in a new tab
    when the app is running.
  - An error that ends the app is told at the next start on Windows too, no longer in a message box at once,
    unless the window had not been shown yet: then a message box says so on every OS.
  - The logo is in the menu bar on Windows too.
  - Tables on the canvas are in the drawing's font (Arial or one like it) instead of Segoe UI or Helvetica Neue.
  - AcaudaOffice gets the picture of an object as an SVG on Windows too.
- **Documents, structures, pictures and results are read and written from the File menu.** Export has
  one row for each thing: the 2D figure, the 3D model, the assembly, and the results of a conformer
  search, a dimer search and a scan. You choose the format in the save dialog, and the one last used is
  offered first. `Ctrl`+`Shift`+`E` exports what is shown. A row that cannot be used now says why and
  what to do first. 3D > Export 3D and the Export section of the assembly panel are gone; the buttons
  beside the results stay.
- **Save always saves the document.** In the 3D and assembly views, Save and Save as… no longer offer
  MOL2, XYZ and PDB: use Export.
- **The knob that turns the selection is a curved arrow now, and a round one beside it moves the
  selection**, as `Shift`+drag does, in every tool. One atom, a text or an arrow, which cannot be turned
  so, has the round one alone. They keep off atoms, texts and other handles, and stay in the window.
- **Shortcuts are written the Mac way on macOS** (⌘Z, ⇧⌘S) in menus, tooltips and hints.
- `w`, `h`, `b`, `B`, `d` and `9` over a bond act on the bond, as the other bond keys do, instead
  of placing an atom on it. A wedge's narrow end is the atom nearer the pointer.
- **A click with the Bond tool on an atom of another element makes it the chosen element**, whichever
  bond button is chosen: pick N, click a ring atom. With C chosen, a click on an N or O makes it C. It
  used to hang the chosen element on the atom, which is now done by a drag from the atom; a click
  on an atom of the chosen element grows a bond as before.
- **Keys typed one after the other build on what was just drawn**, with the pointer still: over a ring
  atom, `1` `q` is a methoxy group and `Z` `z` a chain of six, where the second key used to act on the
  ring atom again. `1` `1` is now a chain of two, not two branches. Chains, Et and rings have an atom
  to go on from, which is marked; other groups leave the target where it was, so `2` `2` on a sulfur
  is a sulfone as before. A fragment of your own can have one: click the atom in Manage Fragments.
- **Dragging the Eraser erases everything it passes over**, as one undo step. It used to move the
  atom it began on, or lasso.
- **The app's own texts are in Noto Sans**, built in, in every language and on every OS. A
  drawing's fonts are as before.
- **On Linux with Wayland, a two-finger swipe on a trackpad moves the view**, as on a Mac; it used
  to zoom. A mouse wheel still zooms.
- **Monte Carlo searches of several molecules, or of 300 atoms or more, are about 3 to 15 times as
  fast on the CPU alone**, and hops no longer fail for running out of steps (most did with 50
  molecules of benzene). The minimizer goes another way down, so their lists differ from 0.20.0's
  for the same seed.
- Large searches with restraints or fixed atoms (300 atoms or more) are faster too, and their lists
  can differ in the same way.
- A Monte Carlo search of 128 chains or more draws its random moves in another way, so its list can
  differ from 0.20.0's for the same seed.
- On Windows the window stays smooth while a calculation keeps every processor thread busy.

### Fixed

- **Japanese can be typed into the boxes on the page**: a text, a cell of a reaction table. The input method was
  interrupted every moment, so nothing could be converted. Chinese and Korean go the same way.
- Japanese, Chinese and Korean text was set too tightly in the PNG of a drawing, its characters on top of each other.
- The PNG of a drawing left out the bonds of the textured designs (Chalk, Crayon, Graphite pencil and
  others) on macOS and Linux.
- **An ion of one atom has its hydrogens in the drawing too**: N with a plus is NH₄⁺ and O with a minus OH⁻, in the
  label, the formula, the mass and the CDX and CDXML files, as they already were in 3D and SMILES. They were drawn
  N⁺ and O⁻ and counted without hydrogens. An atom alone with no charge is still its bare symbol, and Na⁺ or Cl⁻
  gain none. Such ions in earlier drawings show their hydrogens now. `x` expands the labels `NH4` and `Me`, too,
  where they stand alone with their charge, so that they have a SMILES and a 3D model.
- Opening a file no longer replaces an untitled document that holds only an assembly or a 3D model.
- Save as… on a drawing opened from Word or PowerPoint writes a copy, and the changes still go back
  into the document. They were taken as saved, and closing the tab then dropped them.
- A file name with an extension that is not offered gets the right one, as before, but a file that is
  already there under that name is no longer replaced without asking.
- **Ions and complexes lost their charges in an assembly**: a carboxylate, an ammonium or a metal ion was taken for
  the neutral atom, and a dative bond for a single one, when an assembly was scanned or soft-core optimized (GAFF and
  AM1 refused it, MMFF94 computed another species), and in the new model that made. Its PDB file had no charges.
  The assembly now has those of the 3D model. In a document of an earlier version they come back for the 3D model and
  the monomer that follows it; a monomer added otherwise has to be added again.
- **Deuterium, tritium and radicals stay what they are in 3D**: a 3D model lost them, and its MOL, SDF and `.odchem`
  files with it. A model is computed at its exact coordinates now, no longer rounded to 4 decimals first, so an
  energy can differ in the last digits shown.
- **A SMILES file has a numbered bracket written out** (`[CH2CH2O]3`), as the analysis panel does; it was refused.
- **A failed export leaves the file that was there**, as a failed save does.
- **A damaged or too large file added as a monomer is refused** as one opened is; it could end the app.
- **Starting the app with a 3D structure file no longer crashes on a first start**: while no settings had been
  saved yet, the first frame was laid out for a window of about 10000 points, and the 3D view asked the graphics
  card for a picture larger than it can hold. The first frame is laid out for the window now, and the 3D and
  assembly views are never drawn larger than the graphics card allows.
- **A reaction table stays with its own arrow in a file**, also when another arrow is nearer and ChemDraw or another
  program saved the file again: it could show the substances of the other reaction there, without a word. The file
  says now which arrow it is. Deleted there, the arrow is not replaced by another: the table keeps the columns it
  has, and to have them follow the drawing, insert it anew. Files that are already saved do not say it, and are read
  as before; save them here once. In versions 0.14 to 0.16 such a file opens as one changed outside the app.
- **3D models, the SMILES in the panel and the IUPAC name read a label as `x` expands it**, its charge with it:
  `NH2` with a plus between two carbons was a neutral amine there. A label that `x` leaves is not read there
  either, and they say so: `Ph` between two carbons gave a structure short of a carbon, and `CO` at the end of a
  chain an aldehyde. The estimated properties and the SMILES export go by it too.
- **A large group beside a ring keeps its own atoms in 3D and SMILES**: `TBDPS`, `Tr`, `TES` or `CPh3` on a phenyl
  ring was fused to it.
- **`x` leaves `SH` and `PH2` between two atoms**, and a label that would lose a hydrogen to a metal (`OH` between
  two palladiums), and says that there is no room.
- **`x` keeps the charge of a label**: `NH2` with a plus between two carbons became a neutral NH, and `NMe3`
  with a plus was not expanded at all. The atom that takes the bonds has the charge now, with the hydrogens the
  label says. Where it cannot have it (`Ph` with a plus) the label stays, and a label with a charge and more
  bonds than there is room for has no weight.
- **`x` says why it leaves a known label**: that it has no room for its bonds, as `Ph` between two carbons, or
  cannot carry its charge. It did nothing and said nothing. For a selection one line names the labels left.
- **The formula and weight of a label are those of the structure it expands into**, with the bonds it is drawn
  with. `Bn` between two atoms is PhCH, and `EtPh` on one is CH₂CH₂Ph; both were counted with a hydrogen too
  many. A label that has no room for its bonds, such as `Ph` between two carbons,
  is in the formula as `[Ph]` and has no weight, where a wrong one was shown.
- **A fragment with labels in it has a formula and a weight**: `TDP` and `TTP`, and your own fragments of that
  kind, left the MW of the reaction table and the analysis blank. A table that is already in a file shows them
  when it is opened. Your own fragments count as what they are whatever they are called, also when the name could
  be read as elements (`BOC`), which gave a wrong weight. `Ar` on a bond is no longer weighed as argon.
- **A name is no longer written backwards** where its bond is on the right: `TDP` was drawn as `PDT`, and `TMS`,
  `TBS`, `TIPS`, `TEG` or `PMB` likewise. `OTBS` is `TBSO` there. `OMe` is still `MeO`.
- **The reaction table counts groups in brackets**: a structure with `[CH3]2` in brackets had the formula and
  mass of one in its column. Masses computed from it change; what was typed stays.
- **An amount that begins a step is not that of the step before**: in `1) NaH; 2) 5 g` the 5 g were taken for
  NaH's, in a drawing without labels as well. It is left blank now.
- The reaction clean-up (`Ctrl`+`Shift`+`K`) no longer draws a text or structure that is outside a frame
  over what is in it.
- A click that closes a menu, a list or a text's box no longer draws an atom on the page too.
- The label box grows with its text, which used to be cut off after a few letters.
- Undo takes back a label typed on an atom; it used to pass over it.
- A label typed over an OH or NH₂ takes the hidden hydrogen with it, which used to stay in the
  structure.
- Structures with deuterium (key `d`) or tritium get a SMILES, property estimates and a 3D model,
  which used to fail with "Fragments nest in one another too deeply". The 3D model shows them as
  plain hydrogens.
- Japanese, Chinese and Korean texts stand on one line with the letters, digits and icons beside
  them, in buttons, menus, tabs and tables. They used to sit too high on some systems.

## 0.20.0

### Added

- **Structures in rows, columns and grids**: select structures and choose Structure > Arrange in a
  frame (also in the tool palette and the canvas's right-click menu). The frame lines them up,
  captions following their structures, and spaces them evenly: by the gaps between them, their
  centroids, their centroids as seen (darker and heavier parts count more) or the centers of their
  boxes, chosen for a grid's two axes each. A grid is spaced evenly across, down, or straight both
  ways. The frame stays: structures in it are arranged again when they change, and are dragged in,
  out and to another place in it. In a grid only the row dropped into moves (or the column, in a
  grid spaced down), its columns are added as needed, a drop between two rows makes a new one, and
  slots can stay blank. Its settings are the Layout tab of the right panel. Pictures and ChemDraw
  show no frame; versions before this one open the drawing without it, the structures in place.
- **AM1 structure optimization**, chosen where the force fields are: the 3D panel, the parameter
  scan, and the conformer and dimer searches. AM1 is a semi-empirical quantum method, so it is far
  slower than a force field, and more so the larger the structure (about a second for 30 atoms,
  five for 50, minutes for 100). It takes closed-shell molecules of H, C, N, O, F, Si, P, S, Cl,
  Br and I in the gas phase, without a solvent; anything else is relaxed under UFF, as with
  MMFF94. Its energy is the heat of formation, and the 3D panel says so. It has no dispersion and
  describes hydrogen bonds and stacking poorly, which matters for dimers. As with GAFF, a
  soft-core optimization brings the molecules together under MMFF94 first.
- **Monte Carlo (Metropolis) conformer search**, a third method beside ETKDG and random torsions.
  Chains start at the model and hop from minimum to minimum, each hop kept or not by the
  Metropolis criterion; you choose the chains, the hops and the temperature. It finds lower
  conformers of long, flexible molecules than ETKDG's 50 starts, and moves the molecules of a
  model of several against each other. For small molecules ETKDG is as good and faster. Under AM1
  the hops are made with MMFF94 and the lowest minima found minimized with AM1.
- **Generating and optimizing the 3D model can be cancelled**, under every force field: while one
  runs, the button that started it (or its item in the 3D menu) is Cancel. The model stays as it
  was, with nothing to undo.
- **What a force field's energies leave out is said** in the 3D panel, the scan, and the conformer
  and dimer searches, and in the status bar: an element UFF has no type for, water under GAFF
  (its parameters were made for other charges), and conjugated systems GAFF's atom types can't
  tell the bonds of.

### Changed

- **The reaction table has a plainer look**: three horizontal rules to each half instead of a
  frame and column lines, values at the right of their column, row labels and units in grey, what
  you entered in bold, set in Segoe UI (or a font like it). It is as wide as before, and is saved
  to CDX and CDXML as before. A document made in ChemDraw keeps ChemDraw's table.
- **Fit to window glides there** instead of jumping, in the drawing, the 3D and assembly views and
  the comparison: speeding up, holding and slowing down over 0.4 s. In 3D it also turns the view
  back to its first direction, which it left as it was before. A press or a scroll on the way takes
  hold of the view where it is.
- **New icons, in two colours**: the lines in the text colour, the part that matters in orange.
  The palette, the toolbars, the panels and the format section (bold, italic, sub- and
  superscript, Symbol, colours, line width, ring fill and shadow, until now letters and shapes
  of their own) are one set, slightly larger on the toolbars and panels. A selected tool is
  tinted and edged in orange, its icon keeping its two colours.
- **The toolbar's buttons with words have an icon too**: Fit to window, Clean up, Optimize
  structure, Conformer search, To 2D and Save image. Where the window is too narrow for them all,
  the last ones show the icon alone, with the words as a tooltip.
- The text and line colour buttons show the selection's colour as part of the icon.
- **The first 3D view no longer freezes the window**: its shaders are compiled in the background
  from the start of the app (and of a look, when it is first chosen), and the view says so if it is
  opened before they are ready.
- **Buttons stay put while something runs**: one that turns into Stop or Cancel (Clean up, Optimize
  structure, Regenerate from 2D, the searches, the scan and the assembly's soft-core optimization)
  has room for both from the start, and the 3D panel keeps a row for what is running.
- **3D generation and AM1 follow the newest version of the calculation engine**
  (molecule_optimizer_rs 0.5.0): a structure generated or searched again can come out in a
  slightly different shape. GAFF and GAFF2 are faster on large structures.

### Fixed

- **GAFF no longer pulls an OH hydrogen onto another atom**, which gave energies millions of
  kcal/mol too low. Other GAFF energies of molecules with OH change slightly, typically by
  0.03 kcal/mol, so ones from before are not to be compared with new ones.
- **GAFF's and GAFF2's charges** could be computed for an excited state of the molecule, or fail.
- **A greyed-out button of the format section says why** when the pointer is on it: the colours,
  line width and ring fill did not.
- The colour, line width, ring fill and shadow buttons line up with the rest of the toolbar.

## 0.18.3

### Fixed

- **Deleting the selection and then pressing a key no longer crashes the 2D editor.** `1` (one
  more carbon) did, with nothing under the pointer, when the atom last drawn was among what was
  deleted.
- **Mac: a pinch the trackpad reports without a size no longer zooms the 3D and assembly views
  all the way in.**

## 0.18.2

### Added

- **Curly arrows suggested for a drawn reaction.** Select the reaction arrow between reactants
  and products, and the electron flow between them is worked out and shown faintly; the Apply
  button beside the arrow (or `Ctrl`+`Enter`, or Reaction > Apply suggested curly arrows) draws
  it, as one undo step. A reaction of one step
  gets its arrows on the reactants; one of several gets a row under it with the intermediates.
  It is the likeliest mechanism by simple rules, to be checked, not a prediction. Radicals and
  reactions at metals are not covered. Reaction > Suggest curly arrows automatically turns the
  suggestions off.
- **GAFF and GAFF2 among the force fields**, wherever one is chosen: the 3D panel, the parameter
  scan, and the conformer and dimer searches. Their charges are AM1-BCC, computed in the
  background the first time a molecule is met and kept while the app runs: about a second for 30
  atoms, a minute for 90. A solvent screens them as it does MMFF's, by a constant ε only. A
  structure they have no parameters for (a metal, or water under GAFF2, whose table has none for
  it) is relaxed under UFF, as with MMFF94. A
  soft-core optimization brings the molecules together under MMFF94 and ends under the force
  field chosen. A file or setting saved with GAFF by an early version, read as MMFF94 since, is
  GAFF again.
- **MACE**, in builds made with the cargo feature `mace` (not in the installers: it needs
  libtorch and a model file; see docs/DEVELOPMENT.md).
- **Ctrl+A (Cmd+A on Mac) selects everything** in the 2D editor.

### Changed

- **On a Mac trackpad, a two-finger swipe moves the view** in the 2D editor, the 3D view and the
  assembly view, in any direction; it used to zoom. A pinch zooms, now in 3D too, as does a swipe
  with `Cmd`. A mouse wheel still zooms, and with `Shift` moves the 2D view sideways. A bond being
  turned with a swipe stops when the fingers lift.
- **Drawings from ChemDraw (CDX, CDXML) look as they do in ChemDraw**: how bonds join, where
  they stop at a label, the gaps where they cross, wedges and hashes, ring fills, rounded boxes
  with shadows, brackets and arrows. Edits show in the same look.
- **The standard font of a drawing is Arial** (Liberation Sans, Arimo or Helvetica where it is
  missing), not Ubuntu Light. Older drawings that name no font are shown in it too; their files
  are not changed.
- **Bold text uses the font's own bold face** where it has one, instead of being drawn twice.
- Saving a ChemDraw file keeps which bonds are on top, the side of double bonds and where the
  labels stand.
- **The shapes on a ChemDraw page are shown**: rectangles, ovals, lines, arcs, orbitals, loose
  brackets, symbols, curves, TLC plates and more kinds of arrow. They cannot be edited, and are
  saved as they were.
- "Hidden objects" counts only what ChemDraw shows and this app does not, no longer reaction
  schemes, annotations and other records without an appearance.
- Dashed and bold reaction, equilibrium and curly arrows from ChemDraw are shown dashed and bold.

### Fixed

- **A ring's fill shows behind the labels on it** (the NH of a filled pyrrolidine, say), on the
  canvas and in the pictures copied to Word or PowerPoint or exported, on Mac and on Windows. A
  label used to sit in a white box over the fill; it now stops only the bonds.
- **Mac: the shortcuts of the 2D editor take Cmd**, as in the 3D and assembly views: undo and redo
  (Cmd+Z, Cmd+Shift+Z), fit, tools, Clean Up, rotate, flip and moving the selection. Only
  Control worked there, and it still does.
- **Mac: a letter or digit pressed with Cmd no longer draws.** Cmd+A fused a benzene ring onto
  the marked atom.
- **Edit > Paste pastes on Mac.** It always said there was no structure on the clipboard;
  only Cmd+V pasted.
- **macOS: a copied drawing pastes into Word, PowerPoint, Pages and Keynote as a picture**, at the
  size it is drawn at. They got a line of our own text.
- **A drawing pasted into Word or PowerPoint looks as it does on the canvas** where ChemDraw is
  installed. Office showed ChemDraw's own drawing of it, with ring fills over the bonds, and
  stretched the picture a little.
- **With something selected, only that is copied**, in every format. ChemDraw, Word and
  PowerPoint got the whole drawing.
- **Ctrl+V works from the start.** Until another window had been switched to and back, it did
  nothing.
- **Pasting keeps everything**: line styles, brackets, arrows, tables and the ChemDraw look, in
  a new drawing too. What is pasted out of view is brought into view.
- The text set beside a bracket in ChemDraw (`n`) is saved, not replaced by the repeat count.
- **ChemDraw reads a CDX file with a dipole arrow, a closed curve or a TLC plate to its end.**
  When such a drawing came from CDXML, ChemDraw left out everything after that object, without
  a word.
- **Clean-up works on large pages.** On a page of some 4,800 atoms even a small selection did
  not move for minutes; it now takes milliseconds, and the whole page a few seconds. It keeps
  the document's own bond length.
- **Windows: the app no longer fails to appear on machines with a broken Vulkan or OpenGL
  driver.** The window was drawn after wgpu had set up Vulkan, Direct3D 12 and OpenGL together,
  so a Vulkan layer (from a screen recorder or an overlay, say) or OpenGL driver that crashed
  or hung ended the start before the window was shown, without a word. The window is now drawn
  with Direct3D 12 on a hardware adapter first, then Vulkan, then OpenGL, then any of them
  (Direct3D 12's software adapter included): an API that fails is followed by the next one in
  the same start, and one that crashes or hangs by the next one at the next start (kept in
  `graphics.txt` in the settings folder, with the adapter that drew the window). A start that
  has shown nothing after 20 seconds offers to start again with the next API. `WGPU_BACKEND`
  (`dx12`, `vulkan`, `gl`) still chooses the API for a start.
- **Windows: a crash in native code (a graphics driver, say) leaves a crash report**, with the
  exception, the module it happened in and the graphics adapter, and says so in a message box,
  as a panic already did.

## 0.18.1

A dimer search, as a method of the conformer search, and the parameter scan and the conformer
search as tabs of the right panel.

0.18.0 was not released: what it was to bring is here, with the fixes found before release.

### Dimer search

A new method of the conformer search, **Dimer**, searches how two molecules sit against each
other: the 3D model's one molecule against a copy of itself (a homodimer), or its two molecules
(a heterodimer, e.g. an ion pair or a host and guest). It is the method chosen at first for a
model of two molecules; on such a model the other methods say that they keep the molecules
where they are against each other.

- **Basin hopping**: molecule B is put against A at random many times, and from each placement
  hops from minimum to minimum, each hop kept or not by the Metropolis criterion. Three modes:
  **Rigid** (the molecules keep the model's shape; only B's position and orientation are
  optimised: fast), **Flexible** (every atom minimised after each hop) and **Alternating**
  (hops of B's pose alternate with turns of the molecules' own rotatable bonds, so the pose and
  the conformations are searched together).
- **The list** gives each dimer's binding energy (against A and B alone at their lowest), its
  interaction energy (against A and B alone in the shapes they have in the dimer). Dimers that
  are the same whichever way their atoms are numbered count as one. All can be saved as SDF,
  and the search is saved in `.odchem` packages (beside a CDX/CDXML file, which cannot hold
  it, closing asks and the autosave keeps it, as for a conformer search).
- **Clusters**: the list groups the dimers by structure, by k-means over the sorted distances
  between A's and B's heavy atoms. The number of clusters is yours, or chosen automatically
  (2–10, by the mean silhouette, which is shown), once the search has ended. Each row is
  coloured by its cluster, and the list can show only each cluster's lowest dimer.
- **Compare side by side**: once the search has ended, Shift+click a number in the dimer or
  conformer list to show that
  structure beside the 3D model in a split 3D view; Shift+click more to add them (dimers and
  conformers together), again to take one out. The panes are laid out by their number: two side
  by side, then 2 × 2, then 3 × 2, up to six with the model; one more takes the place of the
  oldest. The cameras turn together (or each alone); "Use" puts a pane's structure into the
  model, × takes it out, Esc or Close goes back to the model. "Compare clusters" shows each
  cluster's lowest dimer the same way.
- **Two molecules: you choose which one moves** (by default: never one with fixed atoms, else
  the one selected in the 3D view, else the one without the anchor); the other stays where the model has it. The first placement is the model as it is, so a
  molecule put in place by hand (Shift+drag in the 3D view, Alt+drag to turn) is searched from
  there.
- **The 3D view's constraints hold** through the search: distances, angles and dihedrals within
  a molecule or between the two (a hydrogen bond, say), and fixed atoms in the molecule that
  stays. For two copies, the molecule's constraints hold in both. The energies listed are the
  molecules' own, the constraints' penalty in a column beside them.
- **A click puts a dimer into the 3D model** (one undo step). A model of one molecule becomes the
  two copies, with the molecule's constraints (but fixed atoms) and dihedral terms on both, as
  the search held them, and stops following the drawing until that step is undone.

### Fixes and changes

- **The parameter scan and the conformer search are tabs of the right panel** (Scan and
  Conformers in the 3D view; the scan also in the assembly view) rather than floating windows. The menu and toolbar items show their tab, and the panel widens
  while one is shown.
- **A distance between two molecules can be Set** in the 3D panel: the molecule without the
  anchor or fixed atoms slides along the line between the two atoms (it used to be refused as
  "not in the same molecule"); with both held it is refused. The farthest and closest buttons
  are not offered there.
- **Parameter scan heatmaps** keep their colours for the low-energy region: with an automatic
  range, colours stop 50 kcal/mol above the lowest point, and points above (atoms overlapping in
  a rigid scan) take the top colour.

## 0.17.0

The last 0.x before 1.0.0: fixes to how files and settings are read and kept, released to be
tried before 1.0.0 promises them.

### Fixed

- **Work beside a CDX/CDXML file is no longer lost on closing.** A ChemDraw file holds only the
  drawing, so its 3D model, assembly (unless saved to its `.odasm` file) and conformer search
  and scan results did not count as unsaved: closing the tab or the app did not ask, and
  autosave did not keep them. Now they do: the tab and the window title mark them, closing
  offers to save the document as a package (.odchem) — or only the drawing, when that has
  changes too — and autosave keeps them for crash recovery, restored with the document.
- **The data the app keeps in a CDX/CDXML file is checked against a frozen outline.** It was
  used only while a hash of how the structure editor reads the file still matched, so a later
  version of the editor could have made every file saved before it open as changed in ChemDraw,
  losing the app's own data (ids, fonts, transparency). Files now also hold an outline of the
  drawing (atoms, bonds, arrows, texts, tables and brackets, positions to 1/1000) defined for
  all of 1.x, which is checked first; 0.15 and 0.16 still read the files as before. A file
  changed in ChemDraw only in its look (a colour, a line width, a font) keeps the app's data.
- **Settings survive a later version's new kind of push.** The push's strength of each kind was
  read as exactly three numbers, so a later version with a fourth kind would have reset every
  setting when this version ran again. A kind this version does not know is now left out.
- **A later 1.x file's 3D model opens short of what this version cannot use.** A restraint,
  dihedral term or fixed atom this version cannot use (an atom past the model's, a periodicity
  above 6) is left out with a note in the status bar, as one of an unknown kind already was,
  instead of the file failing to open. A segment that cannot be read is left out alone, its
  atoms in no segment, in a package, an `.odasm` monomer or an embedded 3D object; what the
  model was generated from that cannot be read leaves the model as it is, not regenerated.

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
