# Keyboard and mouse reference

[日本語](KEYS_ja.md)

Every keyboard operation, and every mouse operation that depends on a modifier key, in every screen of Open DrawChemistry.

- Covers the app at commit `0e8cf38` and the 2D editor (chembuider-rs) at rev `1461273`.
- This reference was written from the input handling in the source code. It was not checked item by item in the running app. What could not be settled is listed in [9. Not verified](#9-not-verified).
- Keys are written as on Windows and Linux. For macOS see [7. Differences on macOS](#7-differences-on-macos).
- "Drag" and "click" mean the left button unless stated otherwise.
- The 2D, 3D and assembly views share the same gestures for moving the view, fitting it, selecting, deleting, undoing, copying and moving what is selected. What still differs between them is listed in [8. Where the controls get complicated](#8-where-the-controls-get-complicated).

## Contents

1. [Quick reference](#1-quick-reference)
2. [2D editor](#2-2d-editor)
3. [3D view](#3-3d-view)
4. [Assembly view](#4-assembly-view)
5. [Windows and panels](#5-windows-and-panels)
6. [Common to the whole app](#6-common-to-the-whole-app)
7. [Differences on macOS](#7-differences-on-macos)
8. [Where the controls get complicated](#8-where-the-controls-get-complicated)
9. [Not verified](#9-not-verified)

---

## 1. Quick reference

Only the most used operations. The conditions are in the sections below.

### In every screen

| Operation | Effect |
| --- | --- |
| `Ctrl`+`N` / `Ctrl`+`O` / `Ctrl`+`S` / `Ctrl`+`Shift`+`S` / `Ctrl`+`W` | New / Open / Save / Save As / Close tab |
| `Ctrl`+`Shift`+`E` | Export what is shown |
| `Ctrl`+`Z` / `Ctrl`+`Y` (or `Ctrl`+`Shift`+`Z`) | Undo / Redo the edits of the view shown (Undo and Redo in the menu and on the toolbar too) |
| `Ctrl`+`+` / `Ctrl`+`-` | Make the whole UI larger / smaller (View ▸ UI at 100% puts it back) |

### In every view (2D, 3D and assembly)

| Operation | Effect |
| --- | --- |
| Wheel, pinch | Zoom |
| Two-finger swipe on a trackpad (Mac, Linux with Wayland) | Move the view |
| 3D and assembly: `Shift`+two-finger swipe (same) | Turn the view |
| Right drag, middle drag | Move the view (pan). In 2D a right *click* still opens the menu |
| `Ctrl`+`0`, double-click empty space | Fit everything in the view (in 2D the double-click works in the Select, Eraser, Curly arrow and 3D rotate tools) |
| `Esc` | Clear the selection |
| `Delete` | Delete what is selected |
| `Ctrl`+`C` | Copy the view shown: in 2D the structure, in 3D the view, in the assembly a picture |
| `Ctrl`+`X` | 2D: cut the selection (copy it, then delete it). 3D and assembly: copy, as `Ctrl`+`C` |
| `Ctrl`+drag | Draw a rectangle and add what it takes in to the selection (in 3D: to the delete selection) |
| `Shift`+drag / `Alt`+drag | Move / rotate what is selected, wherever the drag starts (in 2D `Shift`+drag not in the Arrow and Curly arrow tools) |

### 2D editor

| Operation | Effect |
| --- | --- |
| `Ctrl`+`1` / `2` / `3` / `4` | Select tool / Bond tool / Eraser / 3D rotate tool |
| `Ctrl`+`V` | Paste. A SMILES copied as text is drawn as its structure |
| `Ctrl`+`K` | Start or stop Clean Up |
| A letter key over an atom | `o` OH, `n` NH₂, `a` or `3` benzene ring, `6` six-membered ring, `1` one more carbon, and so on ([table](#atom-keys)) |
| `1` / `2` / `3` over a bond | Single / double / triple bond |
| `t` over an atom | Open the label box. Type a fragment name, then `x` expands it into the structure |
| Right-click a bond | Menu of bond types |
| Drag with the Select tool | From an atom: move. From empty space: lasso |
| Drag the round knob above the selection | Move the selection, as `Shift`+drag does, in every tool |
| Drag the curved arrow beside it | Rotate the selection in 15° steps (`Shift`: any angle) |
| `Ctrl`+`R` | Rotate the selection by a typed angle |
| `Ctrl`+`Shift`+`F` | Flip the selection over the one bond that leaves it |
| `Ctrl`+`B` / `Ctrl`+`I` | Bold / italic for the selected texts and atom labels, or in the text box |
| `Ctrl`+`L` | In the text box: the selected name is the label of that structure, or text again |

### 3D view and assembly view

| Operation | Effect |
| --- | --- |
| Drag | Orbit the view |
| 3D: click an atom | Pick it for measuring and editing (up to four) |
| 3D: `Ctrl`+click, `Ctrl`+drag | Select atoms for deletion. `Delete` removes them |
| 3D: right-click an atom | Fix that atom / release it |
| 3D: `Shift`+drag / `Alt`+drag from a molecule | Move / rotate that molecule (when the model has two or more molecules) |
| 3D: wheel, with the two atoms of a rotatable bond picked | Turn that bond |
| Assembly: click an atom | Select its molecule |
| Assembly: `Ctrl`+click | Add its molecule to the selection, or take it out |
| Assembly: `Shift`+drag / `Alt`+drag | Move / rotate the selected hand-placed molecules |
| Assembly: `M` | Measuring mode on / off |

---

## 2. 2D editor

The drawing canvas. Some mouse operations mean different things depending on the tool chosen in the palette on the left; the keys are the same in every tool. There are eight tools: the Bond tool (the single, double, triple, wedge, hashed wedge, wavy and dative buttons are all the Bond tool, differing only in the bond they draw), the Select tool, the Eraser, the Arrow tool (reaction arrow, equilibrium arrow), the Curly arrow tool (curly arrow, fish-hook arrow), the Shape tool (the Other arrows, Symbols, Shapes and Orbitals buttons), the Text tool and the 3D rotate tool. The Select tool's behaviour is the default: the other tools differ from it only where [2.3](#23-bond-tool) and [2.5](#25-eraser-arrow-tool-curly-arrow-tool-shape-tool-text-tool-3d-rotate-tool) say.

### 2.1 Terms

| Term | Meaning |
| --- | --- |
| Hover | The atom, bond or object (arrow, text, bracket, table, shape) under the mouse pointer. An atom wins over an object, an object over a bond. |
| Hotspot | The atom the keyboard acts on. Placing or extending atoms by click or by key moves it to the new atom. |
| Bond target | The bond the keyboard acts on. Set with `Shift`+arrow while no atom is selected. |
| Selection | The atoms, bonds and objects chosen by clicking with the Select tool, by a lasso or by a `Ctrl`+drag rectangle. |

### 2.2 Operations that work in every tool

#### Mouse

| Operation | Condition | Effect |
| --- | --- | --- |
| Wheel | Pointer over the canvas | Zoom (about the pointer) |
| `Ctrl`+wheel, pinch | Pointer over the canvas | Zoom |
| `Shift`+wheel | Pointer over the canvas | Move the view sideways |
| Two-finger swipe (Mac trackpad, Magic Mouse; Linux with Wayland) | Pointer over the canvas | Move the view, momentum included. With `Cmd` (`Ctrl` on Linux), zoom. On Windows and on Linux with X11 it cannot be told from a wheel and does the same |
| Right drag, middle drag | No input box open, Clean Up not running | Move the view. A right drag starts only once the pointer has moved past the click distance, so a right click that shakes a little is still a click (the menu below); a right drag opens no menu |
| Right-click | On a bond | Menu: bond type, double-bond position, delete; Make 3D; format (colours, shadow) |
| Right-click | Elsewhere | Menu: Make 3D and format. It acts on the selected molecules if any, else the molecule clicked, else the whole drawing |
| Double-click | Empty space, in the Select, Eraser, Curly arrow and 3D rotate tools | Fit the whole drawing (as `Ctrl`+`0`). In the Bond, Arrow, Shape and Text tools it is two clicks, since a click there draws |
| `Ctrl`+drag | Start anywhere (on an atom, a bond or empty space) | Draw a rectangle and add what it encloses to the selection |
| `Ctrl`+`A` | Any tool, no text box open | Select everything on the page |
| `Shift`+drag | Atoms or objects selected; any tool but the Arrow, Curly arrow and Shape tools (start anywhere) | Move the whole selection. One undo step. With nothing selected it is a plain drag |
| `Alt`+drag | One or more atoms selected (start anywhere) | Rotate the selection freely about its centre |
| Drag the round knob | Something selected that can be moved (the knob is above the selection, or below it or further out where it would cover something) | Move the whole selection, as `Shift`+drag does. One undo step. A click on it does nothing |
| Drag the rotation handle | Two or more atoms selected (a curved arrow appears above the selection, the round knob right of it) | Rotate the selection in 15° steps |
| `Shift`+drag the rotation handle | Same | Rotate freely |
| Double-click the rotation handle | Same | Open the angle box |
| Click the flip button | The button is shown left of the handle (one bond joins the selection to the rest) | Flip the selection (same as `Ctrl`+`Shift`+`F`) |

A drag's modifiers are read when it starts, in this order: the rotation handle or `Alt` (with atoms selected) rotates, the round knob moves the selection, `Ctrl` draws the rectangle, `Shift` moves the selection, and only then is the drag the tool's. Where `Shift` has a meaning of its own, it keeps it and does not move the selection: on the rotation handle (any angle), on the end of the selected arrow (any direction), on a curly arrow's handle (the head between two atoms), and in the Arrow, Curly arrow and Shape tools.

#### Keys with `Ctrl`

The "While typing" column says what happens while the cursor is in the label, text, table-cell or angle box, or in a text field of another panel.

| Key | Effect | While typing |
| --- | --- | --- |
| `Ctrl`+`Z` | Undo. While Clean Up runs: cancel it and go back to before it started | In the text, table-cell and angle boxes: undoes the typing in the box. In the label box and in other panels' fields: undoes the canvas |
| `Ctrl`+`Y`, `Ctrl`+`Shift`+`Z` | Redo | Same |
| `Ctrl`+`C` | Copy, as Edit ▸ Copy, saying so in the status bar. The whole drawing when nothing is selected | Off (copies the text in the field) |
| `Ctrl`+`X` | Cut, as Edit ▸ Cut: copy the selection, then delete it (one undo step). Nothing selected: nothing is cut | Off (cuts the text in the field) |
| `Ctrl`+`V` | Paste | Off (pastes into the field) |
| `Ctrl`+`0` | Fit the whole drawing. The UI scale is left as it is | Off |
| `Ctrl`+`1` / `2` / `3` / `4` | Switch to the Select tool / Bond tool / Eraser / 3D rotate tool | On |
| `Ctrl`+`K` | Start or stop Clean Up. With part of a structure selected, only that part is cleaned up. Each structure cleaned up as a whole is then turned about its middle, so that the bond that was nearest to horizontal before is exactly horizontal (a zigzag chain or a ring drawn on its point turns by up to 30°); Structure → Straighten a bond when cleaning up has the most vertical bond and no turning as well. **With one bond selected** (or just its two atoms) the whole structure is cleaned up and that bond made horizontal or vertical, whichever is nearer. Stopped half way, the structure is turned too | On |
| `Ctrl`+`Shift`+`K` | Clean up the reaction scheme: arrows stay; structures are tidied and re-spaced. The first reactant is turned as `Ctrl`+`K` does, the product to lie as the part it has in common with that, and the other reactants as their parts of the product. A first reactant that is not found in the product, such as a base, is passed over for the next. A row by a slanted arrow follows its slant where a level one would leave the reaction. Reaction → Align structures with the product does only this turning, for the arrow selected or for all; what comes to overlap gives way along the arrow. Nothing is mirrored: the status bar says how many structures are drawn mirrored or in another shape | On |
| `Ctrl`+`Enter` | Draw the curly arrows suggested (shown faintly) for the selected reaction arrows, as the Apply button beside the arrow does. Only with reaction arrows selected and no structure | Off |
| `Ctrl`+`R` | Open the angle box ([2.6](#26-input-boxes)). Only with two or more atoms selected | Off |
| `Ctrl`+`Shift`+`F` | Flip the selection. Only with two or more atoms selected and exactly one bond joining the selection to the rest. Solid and hashed wedges are swapped so the configuration is kept | Off |
| `Ctrl`+`B` / `Ctrl`+`I` | Bold / italic, as the toolbar's B and I buttons: for the selected characters of the open text box (or its whole text), else for the selected texts and the whole labels of the selected atoms (OH, NH₂, Ph with their hydrogens and charge), and for new texts unless only atom labels are selected. Off when all of it already is, else on for all of it; off keeps an abbreviation's own partial style (the italic t of tBu). One undo step | In the text box: on. In the label box and other fields: off |
| `Ctrl`+`L` | Label of a structure, as the toolbar's button (a tag with a bond): the selected text, if it is the name of a structure, becomes its label, or text again; behind a label with nothing selected it takes that one off. With anything else selected, or nothing, it lists the names there are and puts the one chosen there. With no box open, for selected texts that are nothing but a name. Text that is only typed is no label | In the text box: on. In the label box and other fields: off |

There is no key for the Arrow, Curly arrow, Shape and Text tools (use the palette, or the Reaction and Structure menus).

#### Canvas keys

These are the same in every tool. They are off while typing. Letter keys do nothing while `Ctrl` or `Alt` is held, and do not auto-repeat. Arrow keys do auto-repeat. Each key that changes the drawing is one undo step.

| Key | Condition | Effect |
| --- | --- | --- |
| `Delete` / `Backspace` | Something is selected | Delete the selected atoms, bonds and objects |
| `Delete` / `Backspace` | Nothing is selected | Delete what is hovered or targeted by the keyboard. In order: hovered atom, object, bond, then the bond target, then the hotspot |
| `Esc` | A drag is in progress | Give it up. What it moved goes back |
| `Esc` | Otherwise | Clear the selection. An `Esc` that closes an input box ([2.6](#26-input-boxes)) or a menu only closes it, and the selection stays |
| `Enter` | Hovering an atom | Make it the hotspot |
| `g`, `G` | Hovering an atom, or a hotspot exists | Make it the hotspot and add it to the selection |
| `Space`, `Tab` | | Clear the hotspot and the bond target |
| Arrow keys | A hotspot exists | Move the hotspot to the neighbour in that direction |
| Arrow keys | No hotspot | Move the place where keys put atoms by one bond length |
| `Shift`+arrow | No atom selected, a hotspot exists | Make the bond to the neighbour in that direction the bond target |
| `Ctrl`+arrow, `Shift`+arrow | Atoms selected | Move the selected atoms by one bond length |
| `Alt`+`→` / `Alt`+`←` | Atoms selected | Rotate the selected atoms 15° clockwise / anticlockwise |
| `t` (or the backtick) | Hovering an atom, a hotspot exists, or two or more atoms selected | Open the label box ([2.6](#26-input-boxes)) |
| `t` (or the backtick) | Over a straight arrow and no atom, or one such arrow and nothing else selected and no atom to act on | Open the box for the conditions above the arrow ([2.6](#26-input-boxes)) |
| `x`, `X` | Hovering an atom, or a hotspot exists | If the label is a fragment name (`Boc`, `Ph`, …; chained names such as `MeOPh` too), expand it into the structure, its charge with it. The status bar says why a label stays |
| Letter and digit keys | See "What a key acts on" below | [Atom keys](#atom-keys) or [bond keys](#bond-keys) |

#### What a key acts on

When a letter or digit key is pressed, what it acts on is decided in this order.

1. The last key drew something that has an atom to go on from (third column of the [atom key](#atom-keys) table) and the pointer has rested since → the atom key is applied to that atom, whatever is hovered. Otherwise an atom is hovered → the atom key is applied to it.
2. No atom is hovered and the key is an "element key" (marked ● in the atom key table) → one atom of that element is placed at the pointer. This step is skipped when the pointer is off the canvas and a hotspot exists. It is also skipped when a bond is hovered and the key is also a bond key.
3. A bond is hovered, or a bond target exists → the [bond key](#bond-keys) is applied to it.
4. A hotspot exists → the atom key is applied to it.

So over a bond, `w`, `h`, `b`, `B`, `d` and `9`, which are also element keys, act as bond keys. Over empty space they place an atom.

**Keys one after the other.** After `1`, `z`, `Z`, `e` or a ring, the keys go on from what was just drawn, so with the pointer still on a ring atom `1` `q` is a methoxy group, `Z` `z` a chain of six, `1` `1` a chain of two (not two branches), and `1` `t` writes a label on the new carbon. The atom the next key acts on is the one marked as hovered; `Enter`, `g`, `x`, `t` and `Delete` take it too. A group with nothing in that column (`2`, `o`, `q`, `A`, …) leaves the target where it was: `2` `2` on a sulfur is still a sulfone. The pointer takes over again once it has moved 6 pixels from where it was at the key, or a mouse button is pressed; `Space`, `Tab`, `Esc` and the arrow keys let go of the atom as well, and undo goes back to where the key undone was aimed. A ring fused onto a hovered bond leaves the target on that bond.

**Labels of structures.** A structure named with Structure > Label structure… can be used by its name: typed into the label box of an atom without bonds, the name ("1", "2a") is a label of that structure, ahead of anything else it could read as. `x` puts the structure in its place. Any other key that would bond such a label or write over it is refused, and the status bar says so.

**Several atoms at once.** With two or more atoms selected, an atom key, `x` or a label used on one of them (hovered, or the hotspot) goes to all of them, as one undo step, and they stay selected: the next key goes to all of them again. It acts on the one atom only when its whole molecule is selected (after a paste, a double-click or `Ctrl`+`A`), or when the new parts would run into something.

#### Atom keys

Capitals are typed with `Shift`. ● marks the keys that are also element keys (step 2 above).

| Key | On an atom | The next key goes on from | ● |
| --- | --- | --- | --- |
| `0`, `1` | Add one carbon | The new carbon | |
| `z` / `Z` | Add a zigzag chain of 2 / 4 carbons | The end of the chain | |
| `v` | Three-membered ring | The atom of the ring where the hotspot goes | |
| `4`, `u` | Four-membered ring | The atom of the ring where the hotspot goes | |
| `5` / `6` / `7` / `8` | Five- / six- / seven- / eight-membered ring | The atom of the ring where the hotspot goes | |
| `a`, `3`, `P` | Benzene ring | The atom of the ring where the hotspot goes | |
| `2` | Oxo (=O) | | |
| `c`, `m` | Me (one carbon) | | ● |
| `e` | Et | The end carbon | |
| `A` | Ac | | |
| `E` | CO₂Me | | |
| `F` | CF₃ | | |
| `Q`, `y` | Boc | | |
| `H` | Cbz | | |
| `o` | OH | | ● |
| `O` | O | | ● |
| `q` | OMe | | ● |
| `n`, `w` | NH₂ | | ● |
| `N` | N | | ● |
| `9` | N₃ | | ● |
| `s` | SH | | ● |
| `S` | SiH₃ | | ● |
| `p` | PH₂ | | ● |
| `f` | F | | ● |
| `C`, `l` | Cl | | ● |
| `b` | Br | | ● |
| `i`, `I` | I | | ● |
| `h` | H | | ● |
| `d` | D | | ● |
| `B` | BH₂ | | ● |
| `L` | Li | | ● |
| `M` | MgBr | | ● |
| `+`, `=` | Charge +1 | | |
| `-` | Charge −1 (an atom alone with a charge has its hydrogens: N with `+` is NH₄⁺, O with `-` is OH⁻) | | |

- A group that begins with a heteroatom (`o`, `n`, …) replaces the element of the atom it is pressed on (`o` on a carbon makes that carbon the O of OH).
- A skeleton that begins with carbon (rings, `e`, `A`, `Q`, …) leaves the atom's element alone (`a` on an N gives pyridine).
- Pressing a ring key again draws the next ring on from the one just drawn.
- `3` on an atom draws the same benzene ring as `a`; on a bond it still makes a triple bond ([bond keys](#bond-keys)). A `chembuilder_config.json` saved while `3` added three carbons is read with `3` as the benzene ring too.

#### Bond keys

| Key | On a bond | Works while the mouse hovers the bond? |
| --- | --- | --- |
| `1` / `2` / `3` | Single / double / triple (a wedge or other kind is removed) | Yes |
| `w` | Wedge (toward the viewer) | Yes |
| `W` | Hashed wedge (away) | Yes |
| `h` | Hashed wedge (away) | Yes |
| `H` | Bold | Yes |
| `b`, `B` | Bold | Yes |
| `d` | Dashed | Yes |
| `D` | Dashed | Yes |
| `y` | Wavy | Yes |
| `a`, `A` | Fuse a benzene ring (the bond is one of its sides) | Yes |
| `v` | Fuse a three-membered ring | Yes |
| `4`–`8` | Fuse a four- to eight-membered ring | Yes |
| `9` | Fuse a nine-membered ring | Yes |
| `0` | Fuse a ten-membered ring | Yes |

Pressing a kind key (wedge, bold, dashed, wavy) again puts the plain bond back. Over a hovered bond, a wedge's narrow end is the atom nearer the pointer.

The key assignments can be changed with a `chembuilder_config.json` in the app's settings folder: `%APPDATA%\OpenDrawChemistry` on Windows, `~/Library/Application Support/OpenDrawChemistry` on macOS and `~/.config/open-draw-chemistry` on Linux. While that folder has none, one in the folder the app is started from is read, as before 1.0. The tables above are the defaults.

### 2.3 Bond tool

Only the mouse differs from the Select tool; the keys are those of [2.2](#22-operations-that-work-in-every-tool).

| Operation | Condition | Effect |
| --- | --- | --- |
| Click | Empty space | Place an atom (the element chosen in the palette) |
| Click | On an atom of another element than the one chosen in the palette, or on a label such as `NO2` | Make it the chosen element, whichever bond button is chosen. Its bonds stay; its charge goes, as with the element keys. Only the atom clicked changes, also when it is one of several selected |
| Click | On an atom of the chosen element (an OH is an O) | Grow one bond from it. If an atom is already where it lands, bond to that one; if they are already bonded, change the order |
| Click | On a bond, with the single, double or triple button chosen | Cycle the order: single → double → triple → single |
| Click | On a single bond, with the wedge, hashed wedge, wavy or dative button chosen | Replace it with that kind. A wedge's narrow end, and a dative bond's tail, is the atom nearer the click |
| Click | On a bond already of the chosen kind | A wedge, hashed wedge or dative bond is turned round. A wavy bond goes back to a plain single bond |
| Click | On a double or triple bond, with the wedge, hashed wedge, wavy or dative button chosen | Cycle the order (the kind is not applied) |
| Double-click | On an atom, a bond or empty space | Two clicks (it does not select the molecule or fit the view). On an atom of another element the first makes it the chosen one and the second grows a bond |
| Drag | From an atom | Draw a bond. It joins the atom where it is released, or places a new one of the chosen element: this is how to hang an O on a carbon. A dative bond (a coordinate bond) points from the atom the drag began on: drag from the ligand's donor atom to the metal |
| Drag | From an atom to a neighbour it is already bonded to | Does to that bond what a click does. A wedge's narrow end, and a dative bond's tail, is the atom the drag began on |
| Drag | From empty space or a bond | Lasso (as in the Select tool) |

### 2.4 Select tool

What the Select tool does is the default for every tool. Its keys are those of [2.2](#22-operations-that-work-in-every-tool).

| Operation | Condition | Effect |
| --- | --- | --- |
| Click | On an atom, bond or object | Add it to the selection, or remove it if selected (it adds without a modifier key) |
| Click | Empty space | Clear the selection |
| Double-click | On an atom or bond | Select the whole connected molecule |
| Double-click | On a text or a bracket's label | Open the text box |
| Double-click | On a cell of a reaction table | Open the cell's box |
| Double-click | On a straight arrow | Open the box for its conditions ([2.6](#26-input-boxes)) |
| Double-click | Empty space | Fit the whole drawing |
| Drag | From an atom | Move that atom, or the whole selection if it is part of it |
| Drag | From an object | Move that object, or the whole selection if it is part of it |
| Drag | From an end of an arrow that is the only thing selected | Move that end. Its direction snaps to 15° |
| `Shift`+drag | Same | Move that end in any direction |
| Drag | From empty space or a bond | Lasso. It replaces the selection |

A layout frame (Structure > Arrange in a frame) works alike in every tool:

| Operation | Condition | Effect |
| --- | --- | --- |
| Click | On the frame's border | Select the frame and show its settings (the Layout tab). What is drawn there wins over the border |
| Drag | From the frame's border | Move the frame with everything in it |
| `Delete` | Frame selected | Release the frame; its structures stay. Cut and Copy take them along |
| Drag a structure or text | Into, within or out of the frame | Put it in at the place the line shows, move it to another place, or take it out |
| Drag a structure or text | Into a grid | Within a row, only that row moves on, and a column is added if it is full. Between two rows, above the first or below the last: a new row. On a blank slot (outlined): fills it. With "Down first", the same by columns |
| `Shift`+arrow or `Ctrl`+arrow | Structures in the frame selected | A structure moved goes back to its place, its caption with it: only a drag takes it out. With every structure of the frame selected, the frame moves |

Structures, texts and symbols can be placed over and under a straight arrow, in a frame and out of one, in every tool. Each is centred on the arrow, its box a set gap clear of the shaft (5 pt, or what Reaction > Gap from the arrow says; counted from the arrowhead for what would touch that), and several stack outward. They stay there when the arrow is moved, turned or made longer, when they change, and through a clean-up. In a frame they are the arrow's, not places in the row, which leaves room for them. What only lies over an arrow, as in drawings made before this, is not moved; what is placed goes past it. Bonded to a structure that is on no arrow, such as the reactant, a placed one is part of that and is on the arrow no more.

Each drawing has one gap. Gap from the arrow shows that of the open drawing, and changing it changes all that is on its arrows; for a drawing with nothing placed, it is the gap last set.

| Operation | Condition | Effect |
| --- | --- | --- |
| Drag a structure, text or symbol | To above or below an arrow, its middle between the two ends and at most a bond away from the arrow or from what is there | Place it there. The box shows where it will be. Among several on one side it goes where it is let go |
| Drag a structure, text or symbol | From an arrow, away | Take it off the arrow |
| `Shift`+arrow or `Ctrl`+arrow | A structure on an arrow selected | It goes back to its place |

Reaction > Place above the arrow, Place below the arrow and Take off the arrow (also in the canvas's right-click menu) do it for the selection. What is taken off an arrow in a frame is a place in the row from then on, next to the arrow's tail, and what was on an arrow that is deleted takes its place there. The arrow is the one selected too, the one just drawn, or the only one on the page.

A drag does not place a lone "+" (the menu does), nor a box drawn round what is placed. A caption dragged without its structure goes back under it. Of a placed structure cut in two, each half can be dragged away or taken off by itself.

### 2.5 Eraser, Arrow tool, Curly arrow tool, Shape tool, Text tool, 3D rotate tool

What is not listed here is as in the Select tool; the keys are those of [2.2](#22-operations-that-work-in-every-tool) in every tool.

| Tool | Operation | Condition | Effect |
| --- | --- | --- | --- |
| Eraser | Click | On an atom, object or bond | Delete it. Quick clicks delete one thing each |
| Eraser | Drag | | Delete everything the pointer passes over, as one undo step; `Esc` during the drag brings it back. A carbon left without a bond goes too |
| Arrow | Drag | | Draw an arrow. Its direction snaps to 15° |
| Arrow | `Shift`+drag | | Draw an arrow in any direction |
| Arrow | Click | | Place an arrow of the default length pointing right. Quick clicks place one arrow each |
| Curly arrow | Drag from an atom | | A curly arrow from that atom's lone pair (drawn as two dots) to the atom or bond where the drag ends (to empty space: a free end). The arrow records what it means — its source and its target — and is drawn automatically from that, clear of the atoms, labels and bonds around it, following them when they move. It is left selected; the status bar shows its roles, e.g. `O: → C` |
| Curly arrow | Drag from a bond | | The same, from the bond's electrons, moving onto the atom of the bond nearer the press. Pressed on C=O near O and released on H, it records C=O, O and H (`C=O → (O) → H`) and is drawn as an S: off the bond, round O on the outside, into H along the O···H bond being made |
| Curly arrow | `Shift` held at the release | Ending on an atom | The target is the gap between that atom and the source's atom (the bond being formed) |
| Curly arrow | Click | On a curly arrow | Select it alone, showing its handles |
| Any tool | Drag a small ring handle (a Bézier control point, on a thin line from its end of the curve) | One curly arrow selected | Shape it by hand: an S, a long U or L round other atoms. The shape is kept relative to the arrow's ends, so it follows the atoms. Reaction > Back to automatic shape gives the automatic shape back |
| Any tool | Double-click the curve of a curly arrow | | Add a knot there (a square handle), splitting the curve into two pieces with handles of their own. Drag the knot to route the arrow |
| Any tool | Double-click a knot / a control point | One curly arrow selected | Take the knot out / back to the automatic shape |
| Any tool | Drag the diamond handle at either end | One curly arrow selected | Re-point that end, which changes what the arrow means: the source onto an atom (its lone pair) or a bond (onto the atom of it nearer the pointer), the target onto an atom, a bond or empty space (a free end). `Shift` at the release on an atom: the target is the gap between that atom and the source's. An automatic arrow is drawn anew |
| Shape | Drag | | Draw the arrow, symbol, shape or orbital chosen: a line from end to end in 15° steps, a box from corner to corner, an orbital from its centre to its tip. It is left selected, with its handles |
| Shape | `Shift`+drag | | A line in any direction; a square box |
| Shape | Click | Empty space | Put one of the usual size there |
| Shape | Click | On an atom, with a symbol for atoms (a lone pair, a radical, a charge) | Put it beside the atom, in the widest gap between its bonds, its hydrogens and the symbols it has |
| Shape | Click | On a shape | Select it alone, showing its handles |
| Any tool | Drag a handle | One shape selected | Reshape it: move an end, a corner, a knot or control point of a curve, a spot of a TLC plate; the middle handle of an arrow or a line bends it into an arc. `Shift`: any direction; a square |
| Any tool | Double-click | On a curve / a TLC plate | Add a knot there / a spot in the nearest lane. On one that is there (the shape selected): take it away |
| Text | Click | On a text | Open that text's box |
| Text | Click | Elsewhere | Open a new text box there, its text aligned as the toolbar's alignment button says (left, centred or right of the place clicked) |
| 3D rotate | Drag | | Turn a structure in space like a trackball, about the centre of its atoms: the selection; with nothing selected, the structure the drag starts on; from empty space, the whole drawing. Sideways turns it about the screen's vertical axis, up and down about the horizontal one. Each atom keeps its depth. `Esc` during the drag puts it back; each drag is one undo step |

### 2.6 Input boxes

While a box is open, the canvas tools' keys and mouse operations are off. The `Enter`, `Esc` or click that closes a box does nothing else: the selection stays.

| Box | Opened by | Commit | Cancel | Also |
| --- | --- | --- | --- | --- |
| Atom label | `t` over an atom or on the hotspot | `Enter`, or a click outside the box | `Esc` | The click outside only commits; it does not also place an atom. Opened on one of several selected atoms it is for all of them, and says how many. One undo step |
| Reaction conditions | `t` over a straight arrow (reaction, equilibrium, retrosynthesis, …, not a curly one or an arc), a double-click on one (not with the Eraser, the Arrow, Shape or Text tool), with one selected, `t`, or Reaction → Reaction conditions text, which takes the arrow selected, the one just drawn, or the only one on the page | `Enter`, or a click outside the box | `Esc` (this box only) | Opens above the arrow. `Tab` commits and goes to the box below, and from there closes; `Shift`+`Tab` goes the other way. `Shift`+`Enter` starts a new line. A text that is there already is opened instead of a second. The texts are placed on the arrow ([2.4](#24-select-tool)); beside a steep arrow they stand left and right of its middle. A new one goes out past a structure drawn there, whatever its size. One undo step for each. The substances they name, parted by commas, semicolons or new lines, are columns of the reaction table |
| Text | A click with the Text tool, a double-click on a text (not with the Eraser or the Arrow tool) | `Enter`, or a click outside the box | `Esc` | `Shift`+`Enter` starts a new line. `Ctrl`+`G` turns the Symbol font (Greek letters) on or off. A click on the toolbar's format section is part of the typing |
| Reaction table cell | A double-click on the cell (not with the Eraser, the Arrow or the Text tool) | `Enter`, or a click outside the box | `Esc` | `Tab` commits and goes to the next cell that can be typed into: along the row to the next structure or substance, then the next row, then from the reactants to the products; `Shift`+`Tab` goes back. Computed cells and `Limiting?` are passed over, a box left as it was writes nothing, and after the last cell (before the first) `Tab` closes. A value that cannot be read is not committed by `Enter` or `Tab`; the box stays. One undo step for each value |
| Rotation angle | `Ctrl`+`R`, a double-click on the rotation handle, Structure → Rotate in the menu | `Enter` (rotates by the angle; positive is clockwise) | `Esc`, or a click outside the box | Something that is not a number keeps the box open on `Enter`. Decimals, negative values and full-width digits are accepted |

Inside a label or a text, `_2` is a subscript, `^+` a superscript, `**…**` bold and `//…//` italic. In a text `{#:…}` is the label of a structure, which only the button and `Ctrl`+`L` make.

### 2.7 When operations are off

| State | Off | Still on |
| --- | --- | --- |
| Clean Up is running | The tools' mouse operations and keys, the right-drag and middle-drag pan | The `Ctrl` keys ([2.2](#22-operations-that-work-in-every-tool)), wheel zoom, the two-finger swipe |
| A box on the canvas is open | Same | As the "While typing" column of [2.2](#22-operations-that-work-in-every-tool) says |
| The cursor is in a text field of another panel | The keys | Same. The mouse still works on the canvas, and a click there takes the keyboard back |
| A menu or a list is open | `Esc` closes it and does nothing else | |
| `Esc` during a drag | The drag is given up: a lasso or rectangle is dropped, a move or rotation is put back | |

---

## 3. 3D view

Shows and edits the 3D model. The keys work only while the cursor is not in a field of the right panel. While the model is being generated or optimised, only the view can be moved.

### 3.1 View

| Operation | Condition | Effect |
| --- | --- | --- |
| Drag | | Orbit |
| Right drag, middle drag | | Pan |
| Wheel | No rotatable bond is picked | Zoom |
| Two-finger swipe (Mac, Wayland) | Same | Pan. With `Cmd` (`Ctrl`), zoom |
| `Shift`+two-finger swipe (Mac, Wayland) | Same | Orbit |
| Pinch | | Zoom |
| Double-click | Empty space | Frame the whole model, from its first direction (same as `Ctrl`+`0`, Fit on the toolbar and View ▸ Fit to window) |
| `Shift`+drag, `Alt`+drag | There is nothing to move ([3.3](#33-moving-a-molecule-turning-a-bond)) | Nothing: they neither pan nor orbit |

### 3.2 Picking, selecting and fixing atoms

The 3D view has two kinds of selection: the one used for measuring and setting values (orange; "pick" below) and the one for deleting (pink; "delete selection" below).

| Operation | Condition | Effect |
| --- | --- | --- |
| Click | On an atom | Add it to the pick, or remove it. Up to four (two: distance, three: angle, four: dihedral) |
| Click | On a bond | Pick its two atoms |
| Click | Empty space | Clear both the pick and the delete selection |
| `Ctrl`+click | On an atom | Add it to the delete selection, or remove it |
| `Ctrl`+click | On a bond | Add its two atoms to the delete selection, or remove them |
| `Ctrl`+click | Empty space | Nothing |
| `Ctrl`+drag | Anywhere | Add the atoms inside the rectangle to the delete selection (the view does not move) |
| Right-click | On an atom | Fix that atom / release it |
| Right-click | On a bond | Open a menu with Split segment here (the smaller side of the bond becomes a new segment; not in a ring) |
| Right-click | Empty space | Release the fixed atom, and open a menu with To 2D (keep conformation), and New segment from the selection when atoms are selected |

### 3.3 Moving a molecule, turning a bond

| Operation | Condition | Effect |
| --- | --- | --- |
| `Shift`+drag | The model has two or more molecules and the drag starts on one (an atom or a bond) | Move that molecule parallel to the screen |
| `Shift`+drag | The drag starts elsewhere (empty space) | Move the molecules holding the atoms in the delete selection; with none, those holding the picked atoms. With neither, or when they make up the whole model: nothing |
| `Alt`+drag | Same as `Shift`+drag | Rotate those molecules |
| `Shift`+`Alt`+drag | Same | Rotate (`Alt` wins) |
| `Shift`+drag, `Alt`+drag | What would move holds the fixed atom | It does not move (a message says so) |
| Wheel | The two atoms of a rotatable bond are picked | Turn that bond 5° per notch (no zoom). A two-finger swipe turns it too, and it stops when the fingers lift |
| `Shift`+wheel | Same | 1° per notch |
| `Ctrl`+wheel | Same | 15° per notch |

While `Ctrl` is held a drag is always the delete-selection rectangle, even with `Shift` or `Alt` held too.

### 3.4 Keys

| Key | Effect |
| --- | --- |
| `Ctrl`+`Z` | Undo the 3D edit |
| `Ctrl`+`Y`, `Ctrl`+`Shift`+`Z` | Redo the 3D edit |
| `Delete` / `Backspace` | Delete the atoms in the delete selection; if there are none, the picked atoms |
| `Esc` | Clear both the pick and the delete selection. An `Esc` that closes a menu only closes it |
| `Ctrl`+`0` | Frame the whole model |
| `Ctrl`+`C` (`Ctrl`+`X`) | Copy the view as shown (Edit ▸ Copy does the same). On Windows it pastes into Word, PowerPoint and Excel as an object with a transparent background holding the model as MOL2; double-click it there to edit it here again. Elsewhere it copies the picture. Nothing is cut |

### 3.5 Right panel

From the top: the title "3D editing"; what stays in sight whichever tab is open (a running generation, optimisation, build or push, the picked atoms, the fixed atom and what they measure); the tabs Display / Model / Edit / Push; the tab's contents. Edit and Push are greyed out until a 3D model exists.

| Operation | Condition | Effect |
| --- | --- | --- |
| `Enter` | In the value box (bond length, angle, dihedral) of the Edit tab | Set the typed value (same as the Set button) |
| Click | A row of the hydrogen-bond list | Pick the donor, the hydrogen and the acceptor |

---

## 4. Assembly view

Builds an assembly out of molecules. The keys work only while the cursor is not in a field of the right panel. Several molecules can be selected at once; the panel shows the one selected last.

### 4.1 Viewer

| Operation | Condition | Effect |
| --- | --- | --- |
| Drag | | Orbit |
| Right drag, middle drag | | Pan |
| Wheel, pinch | | Zoom |
| Two-finger swipe (Mac, Wayland) | | Pan. With `Cmd` (`Ctrl`), zoom |
| `Shift`+two-finger swipe (Mac, Wayland) | | Orbit |
| Double-click | Empty space | Frame the whole assembly, from its first direction (same as `Ctrl`+`0`, Fit on the toolbar and Reset view in the Display tab) |
| Click | On an atom or bond, normally | Select its molecule, and only it (a click on a periodic image of a crystal selects the molecule it repeats) |
| Click | Empty space, normally | Clear the selection |
| `Ctrl`+click | On an atom or bond, normally | Add its molecule to the selection, or take it out |
| `Ctrl`+click | Empty space | Nothing (the selection stays) |
| `Ctrl`+drag | Anywhere, not measuring | Add every molecule with an atom inside the rectangle to the selection (the view does not move) |
| Click | On an atom, measuring mode | Add it to the measured atoms, or remove it. Up to four |
| Click | On a bond, measuring mode | Measure its two atoms |
| Click | Empty space, measuring mode | Clear the measured atoms |
| Click | On an atom, while orienting a monomer | Choose the atoms that set its orientation (three) |
| `Shift`+drag | A hand-placed molecule is selected, not measuring (start anywhere) | Move the selected hand-placed molecules together, parallel to the screen. Selected molecules made by the steps stay |
| `Alt`+drag | Same | Rotate them about their centre (the middle of their centres) |
| `Shift`+`Alt`+drag | Same | Rotate (`Alt` wins) |
| `Shift`+drag, `Alt`+drag | No hand-placed molecule selected, or measuring | Nothing: they neither pan nor orbit |

A right-click does nothing.

### 4.2 Keys

| Key | Effect |
| --- | --- |
| `Ctrl`+`Z` | Undo the assembly edit |
| `Ctrl`+`Y`, `Ctrl`+`Shift`+`Z` | Redo the assembly edit |
| `Delete` / `Backspace` | Remove every selected molecule, as one undo step, as the Placement section's Delete button does: a hand-placed molecule is deleted, one made by the steps is taken out of its step (Return to steps puts it back). Not while measuring or orienting |
| `M` | Measuring mode on / off |
| `Esc` | Stop orienting if that is going on; otherwise stop measuring if that is on; otherwise clear the selection. An `Esc` that closes a menu only closes it |
| `Ctrl`+`0` | Frame the whole assembly |
| `Ctrl`+`C` (`Ctrl`+`X`) | Copy a picture (PNG, transparent background) of the view (Edit ▸ Copy does the same). Nothing is cut |

### 4.3 Right panel

From the top: the title "Assembly"; what is being measured; the tabs Build / Display; the tab's contents.

| Operation | Condition | Effect |
| --- | --- | --- |
| Double-click | A monomer's name | Turn it into a field to rename it. Leaving the field ends it |
| Drag | The grip (⠿) on the left of a step's card | Reorder the steps |

---

## 5. Windows and panels

| Where | Operation | Effect |
| --- | --- | --- |
| Tabs | Click | Switch to that document |
| Tabs | Middle-click, or click × | Close that tab |
| Whole window | Drop a file | Open it |
| Right panel | Click the button beside the title | Collapse the panel into a strip on the right edge |
| Collapsed strip | Click its button or its title | Open the panel again |
| Palette (periodic table) | `Enter` in the symbol field | Make that element the one the Bond tool places |
| Toolbar (text size list) | `Enter` in the field | Use the typed size |
| Manage Fragments | `Enter` in the rename field | Rename |
| Parameter scan plot | Click a point (cell) | Apply that point's values to the structure |
| Parameter scan plot | Drag | Move the range shown |
| Parameter scan plot | Wheel | Scroll the range shown |
| Parameter scan plot | `Ctrl`+wheel, pinch | Zoom |
| Parameter scan plot | Right drag | Zoom into the rectangle |
| Parameter scan plot | Drag on an axis's ticks | Zoom that axis only |
| Parameter scan plot | Double-click | Reset the range shown |
| Conformer search | Click a number | Apply that conformer to the 3D model |
| Unsaved changes, update available | `Esc`, or a click outside the dialog | Cancel |

Apart from the click on a point, the plot's operations are the defaults of the plot component (egui_plot).

Every view's right panel is laid out the same way, from the top: the title, what has to stay in sight whichever tab is open, the tabs, the tab's contents (which scroll), and a footer if the view has one. In 2D the title is "2D structure" and the tabs are Analysis / Design. For 3D see [3.5](#35-right-panel), for the assembly [4.3](#43-right-panel).

---

## 6. Common to the whole app

### 6.1 Files and editing

| Key | Effect | Where it works |
| --- | --- | --- |
| `Ctrl`+`N` | New | Every screen, even with the cursor in a text field |
| `Ctrl`+`O` | Open | Same |
| `Ctrl`+`S` | Save the document, in every view | Same |
| `Ctrl`+`Shift`+`S` | Save As: the document as `.odchem`, `.cdxml` or `.cdx`, in every view | Same |
| `Ctrl`+`Shift`+`E` | Export what is shown (File > Export): the 2D figure, the 3D model or the assembly, in the format chosen in the dialog. The document stays as it is | Same |
| `Ctrl`+`W` | Close tab | Same |
| `Ctrl`+`Z` / `Ctrl`+`Y` / `Ctrl`+`Shift`+`Z` | Undo / Redo | Each view has its own history ([2.2](#22-operations-that-work-in-every-tool), [3.4](#34-keys), [4.2](#42-keys)) |
| `Ctrl`+`C` | Copy | Every view: the view shown ([2.2](#22-operations-that-work-in-every-tool), [3.4](#34-keys), [4.2](#42-keys)). In a text field it acts on its text |
| `Ctrl`+`V` | Paste | The 2D editor's canvas only ([2.2](#22-operations-that-work-in-every-tool)); Edit ▸ Paste is greyed out in the 3D and assembly views. In a text field it acts on its text |
| `Ctrl`+`0` | Fit everything in the view | Every view, but not while typing in a field |

Undo and Redo in the Edit menu and on the toolbar act on the view shown, as the keys do: the drawing in 2D, the 3D edits in 3D, the assembly in the assembly view. Edit ▸ Copy likewise copies the view shown; it is greyed out when the 3D or assembly view shows nothing.

### 6.2 UI scale

| Key or menu item | Effect |
| --- | --- |
| `Ctrl`+`+`, `Ctrl`+`=`, View ▸ Larger UI | Make the whole UI 10% larger |
| `Ctrl`+`-`, View ▸ Smaller UI | Make the whole UI 10% smaller |
| View ▸ UI at 100% | Set the UI scale to 100% (there is no key) |

- The scale is remembered for the next launch. It starts at 110%, and stays between 50% and 400%.
- `Ctrl`+`0` fits the view; it does not change the UI scale.

### 6.3 Text fields and number fields

| Operation | Effect |
| --- | --- |
| `Ctrl`+`C` / `X` / `V` / `A` / `Z` in a text field | Copy / cut / paste / select all / undo, for the text in the field |
| Drag a number field | Change the value |
| `Shift`+drag a number field | Change the value in finer steps |
| Click a number field | Type the value. `Enter` commits, `Esc` cancels |
| `↑` / `↓` with the cursor in a number field | Change the value |
| `Esc` while a menu or list is open | Close it (only it: the view's selection stays) |

---

## 7. Differences on macOS

In the code, which key stands for `Ctrl` depends on the operation. The app's menus, tips and hints name the keys as macOS writes them: `⌘Z`, `⇧⌘S`, `⌘`-drag, and `⇧⌘Z` for Redo (`⌘Y` works too).

| Operation | Key on macOS |
| --- | --- |
| New, Open, Save, Save As, Export what is shown, Close tab | `Cmd` |
| UI scale (`+`, `-`) | `Cmd` |
| Fit (`0`) in the 3D view and the assembly view | `Cmd` |
| Undo / Redo in every view (in the 2D editor `Control` works too) | `Cmd` |
| The delete selection in the 3D view and the selection in the assembly view (click, drag), and the wheel that turns a bond by 15° | `Cmd` |
| Copy in every view, paste in the 2D editor, the Symbol font in the text box (`G`) | `Cmd` |
| The rectangle selection (drag) and Select all (`A`) in the 2D editor | `Cmd` |
| In the 2D editor: fit (`0`), tool switching (`1` / `2` / `3` / `4`), Clean Up (`K`), rotate (`R`), flip (`Shift`+`F`), moving the selection (arrow keys) | `Cmd` (`Control` works too) |

---

## 8. Where the controls get complicated

Facts only. Operations that are now the same in the 2D, 3D and assembly views (the right-drag and middle-drag pan, `Ctrl`+`0`, Undo and Redo from the keys, the menu and the toolbar, `Ctrl`+`C`, `Ctrl`+drag) are not repeated here.

### 8.1 The same operation means different things by screen, tool or state

| Operation | What it means where |
| --- | --- |
| Click | 2D: depends on the tool — Select: add to or remove from the selection; Bond: draw; Eraser: delete; Arrow: place an arrow; Text: open a text box. 3D: pick (for measuring and setting values). Assembly: select one molecule; in measuring mode, pick an atom |
| `Ctrl`+click | 2D: the same as a click. 3D: add an atom to the delete selection (not the pick), or remove it. Assembly: add a molecule to the selection, or take it out |
| Double-click | 2D: on an atom or bond select the whole molecule, on a text or a cell edit it, on the rotation handle open the angle box, on empty space fit the drawing — but in the Bond, Arrow and Text tools it is two clicks. 3D and assembly viewers: on empty space frame the model. Assembly panel: rename. Scan plot: reset the range |
| Right-click | 2D: menu (on a bond its type; elsewhere Make 3D and format). 3D: on an atom fix it or release it; on a bond a menu (Split segment here); on empty space release the fixed atom and open a menu (To 2D, New segment from the selection). Assembly: nothing |
| Right drag | 2D, 3D, assembly: pan. Scan plot: zoom into the rectangle |
| Wheel | 2D, 3D, assembly: zoom. 3D with a rotatable bond picked: turn the bond. Scan plot: scroll (zoom is `Ctrl`+wheel) |
| Two-finger swipe (Mac, Wayland) | 2D, 3D, assembly: move the view; with `Shift`, 3D and assembly turn it and 2D moves sideways. Elsewhere as the wheel |
| `Shift`+drag, `Alt`+drag | 2D: move / rotate the selection (in the plane); `Shift` keeps its own meaning on the rotation handle, the selected arrow's end, a curly arrow's handle, and in the Arrow and Curly arrow tools; `Alt`+drag needs atoms selected. 3D: from a molecule, that molecule, selected or not; from elsewhere the molecules of the delete selection, else of the pick. Assembly: only the hand-placed molecules among the selected |
| `Shift` (changes the step) | 2D rotation handle and arrows: drop the 15° steps for any angle. 3D bond turning by wheel: 5° becomes 1°. Dragging a number field: finer |
| `Ctrl`+wheel | 2D: zoom. 3D with a bond picked: turn it 15° at a time. Scan plot: zoom |
| `Ctrl`+`Z` | 2D: the drawing. 3D: the 3D edits. Assembly: the assembly. Text, table-cell and angle boxes: the typing in the box. The label box and other panels' fields (while 2D is shown): the drawing |
| `Delete` | 2D: the selection; with nothing selected, what is hovered or targeted by the keyboard. 3D: the delete selection; with none, the picked atoms. Assembly: the selected molecules (one made by the steps is taken out of its step); nothing while measuring or orienting |
| `Esc` | 2D: give up a drag in progress first; in an input box, close the box and keep the selection; otherwise clear the selection. 3D: clear the pick and the delete selection. Assembly: stop orienting, else measuring, else clear the selection |
| `Shift`+arrow | 2D with atoms selected: move the selection. 2D without: set the bond target |
| `w`, `h`, `b`, `B`, `d`, `9` | On an atom: NH₂, H, Br, BH₂, D, N₃. On a bond target (keyboard): wedge, hashed wedge, bold, bold, dashed, nine-membered ring. With the mouse over a bond: the same as on a bond target. Over empty space: place one atom |
| `a`, `1`–`8`, `0`, `v`, `y`, `H`, … | One action on an atom, another on a bond ([atom keys](#atom-keys), [bond keys](#bond-keys)) |
| `M` | 2D (on an atom): MgBr. Assembly: measuring mode |
| `Enter` | 2D canvas: make the hovered atom the hotspot. Input boxes: commit |
| `Tab` | 2D canvas: clear the hotspot |
| `Ctrl`+`X` | 2D: cut the selection. 3D, assembly: copy, as `Ctrl`+`C` (nothing is cut). Text fields: cut |

### 8.2 The same function has different operations by screen

Only the functions whose operations still differ.

| Function | 2D editor | 3D view | Assembly view | Scan plot |
| --- | --- | --- | --- | --- |
| Move the view | Right drag, middle drag, two-finger swipe (Mac, Wayland) | Same | Same | Drag, wheel |
| Zoom | Wheel, pinch | Same | Same | `Ctrl`+wheel, pinch |
| Show everything | `Ctrl`+`0`, toolbar, menu, double-click empty space (not in the Bond, Arrow and Text tools) | `Ctrl`+`0`, toolbar, menu, double-click empty space | Same as 3D, and Reset view in the Display tab | Double-click |
| Select | Click with the Select tool, lasso, `Ctrl`+drag rectangle, double-click (the molecule) | Click (pick); `Ctrl`+click and `Ctrl`+drag (delete selection) | Click (one molecule); `Ctrl`+click and `Ctrl`+drag (more molecules) | — |
| Clear the selection | `Esc`; click empty space with the Select, Curly arrow or 3D rotate tool | `Esc`, click empty space | `Esc`, click empty space | — |
| Move a molecule | Drag one of its selected atoms with the Select tool, `Shift`+drag the selection, `Ctrl` / `Shift`+arrow | `Shift`+drag from the molecule, or from anywhere with its atoms selected | Select it, then `Shift`+drag (from anywhere; hand-placed molecules only) | — |
| Rotate a molecule | `Alt`+drag, rotation handle, `Ctrl`+`R`, `Alt`+`←` / `→`; in space: the 3D rotate tool | `Alt`+drag from the molecule, or from anywhere with its atoms selected | Select it, then `Alt`+drag | — |

### 8.3 What works only after switching tools (2D editor)

The keys, `Ctrl`+drag, `Alt`+drag, the round knob, the rotation handle and the flip button work in every tool. What depends on the tool is the mouse:

| Operation | Tools it works in |
| --- | --- |
| Lasso (drag from empty space) | Select, Bond and Text tools (in the Eraser, Arrow, Curly arrow and 3D rotate tools a drag erases, draws or turns instead) |
| Clearing the selection by a click on empty space | Select, Curly arrow and 3D rotate tools |
| Fitting the drawing by a double-click on empty space | Select, Eraser, Curly arrow and 3D rotate tools |
| Moving the selection by `Shift`+drag | Every tool but the Arrow and Curly arrow tools |
| Selecting the whole molecule by a double-click on an atom or bond | Select, Curly arrow and 3D rotate tools |
| Switching tools by key | Select, Bond, Eraser and 3D rotate only (the Arrow, Curly arrow and Text tools have no key) |

### 8.4 What the menu shows, and where the key is read

| Shown in the menu | Read by | Screens it works in |
| --- | --- | --- |
| `Ctrl`+`N`, `Ctrl`+`O`, `Ctrl`+`S`, `Ctrl`+`Shift`+`S`, `Ctrl`+`W` | The app | Every screen |
| `Ctrl`+`Z`, `Ctrl`+`Y` | The 2D editor, the 3D view and the assembly view, each for its own history | The view shown (from the menu and the toolbar too) |
| `Ctrl`+`C` | 2D: the 2D editor and the app. 3D and assembly: the app | The view shown (from the menu too). Greyed out when the 3D or assembly view shows nothing |
| `Ctrl`+`V` | The 2D editor | 2D only (greyed out in the 3D and assembly views) |
| `Ctrl`+`0` (Fit) | 2D: the 2D editor. 3D and assembly: the app | The view shown (from the menu and the toolbar too) |
| `Ctrl`+`+`, `Ctrl`+`-` (Larger UI, Smaller UI) | The app | Every screen. UI at 100% shows no key |
| `Ctrl`+`R`, `Ctrl`+`Shift`+`F`, `Ctrl`+`4` (3D rotate) | The 2D editor | 2D only (greyed out in the 3D and assembly views) |

### 8.5 Operations shown in no menu and no tooltip

- `Ctrl`+`K` (Clean Up; the menu item shows no key), `Ctrl`+`Shift`+`K` (reaction clean-up; there is no menu item either)
- `Ctrl`+`1` / `2` / `3` (tool switching; only `Ctrl`+`4` is shown)
- `Ctrl`+`Shift`+`Z` (redo; only `Ctrl`+`Y` is shown)
- That `Ctrl`+`X` copies in the 3D and assembly views
- The atom keys, the bond keys, `x`, `t`, `Enter`, `g`, `Space`, `Tab` and the arrow keys (only the usage note in Manage Fragments mentions `x`, and the Reaction menu `t` for conditions)
- `Ctrl` / `Shift`+arrow, `Alt`+`←` / `→`, and `Shift`+drag / `Alt`+drag in 2D
- The double-click on the rotation handle, and `Shift` dropping the steps
- The right-drag and middle-drag pan, in every view
- The double-click on empty space that fits the view in 2D and 3D (the assembly's Reset view tooltip mentions it)
- `Ctrl`+click, `Ctrl`+drag and `Delete` in the assembly view
- Closing a tab with a middle click
- The right drag, axis drag and `Ctrl`+wheel in the scan plot

### 8.6 Keys that reach the canvas while typing (while 2D is shown)

`Ctrl`+`1` / `2` / `3` / `4`, `Ctrl`+`K` and `Ctrl`+`Shift`+`K` act on the canvas whichever field the cursor is in. `Ctrl`+`Z` and `Ctrl`+`Y` undo and redo the canvas while the cursor is in the label box or in another panel's field (a fragment name, an element symbol, …). `Ctrl`+`N` / `O` / `S` / `W` work whichever field the cursor is in.

---

## 9. Not verified

- Nothing here was checked in the running app; it is all read from the code.
- The behaviour the 2D, 3D and assembly views now share (the right-drag and middle-drag pan, `Ctrl`+`0` and the double-click fit, `Esc`, `Delete`, Undo and Redo, Copy, `Shift`+drag and `Alt`+drag, `Ctrl`+drag and `Ctrl`+click, and the right panels' layout) was checked by automated tests, not by hand in the running app.
- The macOS section is read from how the UI library (egui) treats modifier keys.
- That each key and each drag that changes the drawing is taken back by one Undo is read from the code (one undo step per key, click and drag); it was not tried for every key.
- `Esc` during a drag was tested for drags from empty space and from an atom. That it also puts back a rotation or a 3D turn in progress is read from the code.
- Whether `Tab` on the 2D canvas also moves the keyboard focus to a field, besides clearing the hotspot.
- What a double-click on an atom does in the 3D view.
- The scan plot's operations (other than the click on a point) and the number fields' operations are read from the UI libraries' defaults.
- What letter keys do while a Japanese input method (IME) is on.
