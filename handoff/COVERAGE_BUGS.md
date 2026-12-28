# What the scripts showed: bugs, and where docs/KEYS.md and the app disagree

App and documentation are untouched. "Asserted" says whether a script pins the present behaviour.

## Stage 1 (keys, 2D)

### B1. An azide drawn with `9` has the wrong charges
Steps: empty page, `c` `1` `9`. Analysis gives the SMILES `C[NH+]=[N-]=N`; an azide is `CN=[N+]=[N-]`.
Cause: chembuider-rs `assets/fragments/N3.json` has charges +1, −1, 0; they should be 0, +1, −1.
Asserted: only the atoms (C N N N) and bond orders. The record does not hold charges.

### B2. A drawing with a D (key `d`) has no SMILES and no 3D model
Steps: `c` `1` `d`, select all: Analysis says "not supported: Fragments nest in one another too deeply, or one holds itself: D". 3D > Generate 3D from 2D fails with the same message.
Likely cause: D is not taken as an element, so the built-in fragment "D", which holds an atom labelled "D", is expanded into itself (`three_d::molfile::expand_labels`). Seen by its message, not traced further.
Asserted: only that the atom is a D.

### B3. Writing an atom's label is no undo step
Steps: `c` `1`, backtick, type `Ph`, Enter, Ctrl+Z. Expected: the label goes back to C. Actual: one atom is left, since the step before (the carbon added by `1`) is undone along with the label. Ctrl+Y brings both back.
Cause: chembuider-rs `ChemStructEditor::show_with` changes `a.element` on Enter or on a click outside without `push_undo`. A text and a table cell do make a step.
Asserted: no. `keys_label_box.txt` holds the unchanged step count (`history`) and changes when this is mended.

### B4. The click that closes a text box also does what the tool does
docs/KEYS.md 2.6: "The Enter, Esc or click that closes a box does nothing else: the selection stays."
Steps: open the box of a text, click on the empty page. Actual, by tool: Single bond places an atom; Select clears the selection; Text opens another box. (Eraser: nothing.)
Cause: the box closes on the press; the canvas sits out that frame alone, and the release a frame later is a click for the tool. The label box closes on the release and does as documented.
Bond, Select and Eraser were tried by hand in a throwaway test. Asserted: no; "typed, and a click elsewhere" of `keys_text_box.txt` holds the second box. The table's cell box closes the same way in the code; not tried with other tools.

### B5. The drawing jumps aside when a structure is selected
Steps: draw a ring in a window of 1280 × 900, Ctrl+A. The right panel gets 48 points wider for what it then says, so the canvas's middle, and all that is drawn, moves 24 points to the left. A click aimed at an atom before can miss it after. (The new scripts fold the panel up for this reason.)

### Documentation gaps, smaller
- D1. Curly arrow tool: a drag that starts on the empty page draws a curly arrow with two free ends. KEYS.md 2.5 lists drags from an atom and from a bond only, and says the rest is as in the Select tool (a lasso). Asserted: yes, as present behaviour, in "Shift+drag, Curly arrow".
- D2. `Alt`+drag turns from where the pointer is once the drag is recognised, not from the press, so the drawing lags by the first movement. The code says this is meant. Shift+drag and the handle count from the press.
- D3. The name field of Manage fragments has no accessible name, only a label beside it.
