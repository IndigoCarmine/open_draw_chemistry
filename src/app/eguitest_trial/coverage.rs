//! What the scripts cover, and what they do not and why: every [`Command`], and every row of the
//! tables in sections 2 to 6 of `docs/KEYS.md`.
//!
//! A new command does not compile until it has an entry here, and a new row of the documentation
//! fails [`every_row_of_the_documentation_has_an_entry`]. The counts:
//! `cargo test --lib eguitest_trial::coverage -- --nocapture`.
//!
//! That a script did run its command is not taken on trust. [`ran`] notes each that the app
//! carries out (in tests alone), and then
//! - a suite that has them in its record (`ran = …`, see [`take_ran`]) is looked up there, script
//!   by script: [`the_scripts_named_are_there`];
//! - of any other, each test that plays it checks at its end that all the commands which this
//!   ledger says it covers have been run: [`Claims`].
//!
//! Of the rows of the documentation, only the script's own assertions can tell.

use std::cell::RefCell;

use super::*;

/// How something is covered.
#[derive(Clone, Copy)]
enum Entry {
    /// By these scripts: the suite, which is the name of its record, and the name in there.
    By(&'static [(&'static str, &'static str)]),
    /// By none, and why there can be none.
    Excluded(&'static str),
    /// Not yet: the stage of the work that is to do it.
    Todo(u8),
}

use Entry::{By, Excluded, Todo};

/// Whether a [`Todo`] fails the tests. For the last stage to turn on.
const ALL_MUST_BE_COVERED: bool = false;

const DIALOG: &str = "it opens a file dialog, which stops the test";
const CLIPBOARD: &str = "it writes to the clipboard of whoever runs the tests";

/// The name of each command and its entry: the one list serves both, so that neither can lack
/// what the other has.
macro_rules! commands {
    ($($command:ident => $entry:expr,)*) => {
        const COMMANDS: &[(&str, Entry)] = &[$((stringify!($command), $entry)),*];

        /// The name of `command`, without what is in it. A command that is missing here has no
        /// entry above: decide which script covers it, or why none does.
        fn name(command: &Command) -> &'static str {
            match command {
                $(Command::$command { .. } => stringify!($command),)*
            }
        }
    };
}

commands! {
    ArrangeScheme => Todo(2),
    AlignReactions => By(&[("keys_clean_up", "structures laid alike, from the menu")]),
    PlaceOnArrow => By(&[
        ("over_arrow", "above, from the menu"),
        ("over_arrow", "below, from the menu"),
    ]),
    TakeOffArrow => By(&[("over_arrow", "taken off, from the menu")]),
    NameStructure => By(&[("labels", "named, from the menu")]),
    PlaceLabel => By(&[("labels", "placed, from the menu")]),
    InsertLabel => By(&[("labels_text", "text: 1 put in from the list")]),
    LabelToStructure => By(&[("labels", "back to the structure, from the menu")]),
    // Played in `over_arrow`, but noted as the `Live` that a control's change comes in.
    ArrowGap => Todo(2),
    ShapeTool => Todo(2),
    Objects => Todo(2),
    New => By(&[("documents", "a second one")]),
    Open => Excluded(DIALOG),
    OpenPath => Todo(4),
    Save => Todo(4),
    SaveAs => Excluded(DIALOG),
    Export => Excluded(DIALOG),
    CloseTab => By(&[("documents", "close: tab, discarded")]),
    CloseActive => By(&[("documents", "close: keys, discarded")]),
    SelectTab => By(&[("documents", "a second one")]),
    Quit => By(&[("every_menu_item", "File > click Button \"File\" / Button \"Quit \"")]),
    Undo => By(&[("undo", "undo: button"), ("undo", "undo: menu")]),
    Redo => By(&[("undo", "redo: button"), ("undo", "redo: menu")]),
    Copy => Excluded(CLIPBOARD),
    Cut => Excluded(CLIPBOARD),
    // The menu item reads the real one. Ctrl+V gives the editor what is to be pasted: that is a row
    // of the documentation, below.
    Paste => Excluded("it pastes whatever is on the clipboard of whoever runs the tests"),
    FitView => By(&[("fit", "fit: button"), ("fit", "fit: menu")]),
    ToggleCleanup => By(&[("fit", "clean up: button"), ("fit", "clean up: menu")]),
    Straighten => By(&[("keys_clean_up", "the most vertical bond, from the menu")]),
    SetStyle3d => Todo(3),
    SetLook3d => Todo(3),
    SetOutline => Todo(3),
    SetBackground3d => Todo(3),
    CopyIupacName => Excluded(CLIPBOARD),
    InsertIupacName => Todo(2),
    ToggleProperties => By(&[("views", "the right panel")]),
    ToggleUpdateCheck => Todo(4),
    ToggleOnlineLookup => Todo(4),
    UiZoom => Todo(4),
    SetView => By(&[("views", "2D, assembly and back"), ("views", "empty: 3D and back")]),
    SetLanguage => Todo(4),
    ConformationTo2d => Todo(3),
    Generate3d => By(&[("quinazolinedione", "drawn, then made 3D")]),
    Segments => Todo(3),
    Make3d => Todo(2),
    Optimize3d => Todo(3),
    Cancel3d => Todo(3),
    Export3d => Excluded(DIALOG),
    Export3dImage => Excluded(DIALOG),
    Copy3d => Excluded(CLIPBOARD),
    SetForceField => Todo(3),
    SetSolvation => Todo(3),
    About => Todo(4),
    ManageFragments => Todo(2),
    RotateSelection => By(&[("keys_angle_box", "from the menu")]),
    FlipSelection => By(&[("keys_ctrl", "Flip, from the menu")]),
    Rotate3dTool => Todo(2),
    ArrowTool => Todo(2),
    TextTool => Todo(2),
    PeriodicTable => Todo(2),
    CurlyTool => Todo(2),
    FlipCurlyArrows => Todo(2),
    ResetCurlyArrows => Todo(2),
    ApplyMechanism => By(&[("keys_mechanism", "Ctrl+Enter")]),
    ToggleMechanism => Todo(2),
    CreateAssembly => Todo(4),
    AssemblyAddFile => Excluded(DIALOG),
    AssemblyExport => Excluded(DIALOG),
    AssemblyImage => Excluded(DIALOG),
    AssemblySave => Excluded(DIALOG),
    AssemblyOpen => Excluded(DIALOG),
    InsertReactionTable => By(&[("quinazolinedione_synthesis", "palette: the equation and its table")]),
    AddLayout => Todo(2),
    Layout => Todo(2),
    ReleaseLayout => Todo(2),
    LayoutTab => Todo(2),
    Bracket => Todo(2),
    BracketShape => Todo(2),
    OpenScan => Todo(3),
    OpenConformers => Todo(3),
    SoftCore3d => Todo(3),
    SoftCoreAssembly => Todo(4),
    CancelSoftCore => Todo(3),
    StartPush => Todo(3),
    StopPush => Todo(3),
    FillRing => Todo(2),
    ClearRingFill => Todo(2),
    LineColor => Todo(2),
    LineWidth => Todo(2),
    TextColor => Todo(2),
    Shadow => Todo(2),
    ApplyDesign => Todo(2),
    ApplyLineStyle => Todo(2),
    ApplyColorStyle => Todo(2),
    Design => Todo(2),
    TextFormat => By(&[("keys_bold", "Ctrl+B: a label")]),
    Live => Todo(2),
}

/// The rows of the documentation: how the heading over the table begins, and the row, as its
/// first cell or that and how the next ones begin; without backticks.
const KEYS: [(&str, &str, Entry); 257] = [
    ("Mouse", "Wheel", By(&[("mouse", "Wheel one notch up")])),
    (
        "Mouse",
        "Ctrl+wheel, pinch",
        By(&[("mouse", "ctrl Wheel one notch up"), ("trackpad", "pinch")]),
    ),
    (
        "Mouse",
        "Shift+wheel",
        By(&[("mouse", "shift Wheel one notch up")]),
    ),
    (
        "Mouse",
        "Two-finger swipe",
        By(&[
            ("trackpad", "swipe"),
            ("trackpad", "swipe with momentum"),
            ("trackpad", "ctrl swipe"),
        ]),
    ),
    (
        "Mouse",
        "Right drag, middle drag",
        By(&[
            ("mouse", "Secondary drag"),
            ("mouse", "Middle drag"),
            ("mouse", "Secondary shaky click"),
        ]),
    ),
    ("Mouse", "Right-click | On a bond", Todo(2)),
    ("Mouse", "Right-click | Elsewhere", Todo(2)),
    ("Mouse", "Double-click | Empty space", Todo(2)),
    (
        "Mouse",
        "Ctrl+drag",
        By(&[
            ("keys_mouse", "Ctrl+drag, Eraser"),
            ("keys_mouse", "Ctrl+drag from an atom"),
            ("keys_mouse", "Ctrl+drag from a bond"),
        ]),
    ),
    (
        "Mouse",
        "Ctrl+A",
        By(&[("keys_ctrl", "Ctrl+A, tool: Text")]),
    ),
    (
        "Mouse",
        "Shift+drag",
        By(&[
            ("keys_mouse", "Shift+drag, Eraser"),
            ("keys_mouse", "Shift+drag of an atom, nothing selected"),
        ]),
    ),
    (
        "Mouse",
        "Alt+drag",
        By(&[("keys_mouse", "Alt+drag, Eraser")]),
    ),
    (
        "Mouse",
        "Drag the round knob",
        By(&[
            ("keys_mouse", "Dragging the round knob, Select"),
            ("keys_mouse", "Clicking the round knob"),
        ]),
    ),
    (
        "Mouse",
        "Drag the rotation handle",
        By(&[("keys_mouse", "Dragging the handle")]),
    ),
    (
        "Mouse",
        "Shift+drag the rotation handle",
        By(&[("keys_mouse", "Shift+dragging the handle")]),
    ),
    (
        "Mouse",
        "Double-click the rotation handle",
        By(&[("keys_mouse", "Double-clicking the handle")]),
    ),
    (
        "Mouse",
        "Click the flip button",
        By(&[("keys_mouse", "Clicking the flip button")]),
    ),
    (
        "Keys with Ctrl",
        "Ctrl+Z",
        By(&[
            ("undo", "undo: keys"),
            ("keys_clean_up", "Ctrl+Z gives it up"),
            ("keys_typing", "text: Ctrl+Z undoes the typing"),
            ("keys_typing", "label: Ctrl+Z undoes the drawing"),
            ("keys_cell_box", "Ctrl+Z undoes the typing"),
        ]),
    ),
    (
        "Keys with Ctrl",
        "Ctrl+Y, Ctrl+Shift+Z",
        By(&[("undo", "redo: Ctrl+Y"), ("undo", "redo: Ctrl+Shift+Z")]),
    ),
    ("Keys with Ctrl", "Ctrl+C", Excluded(CLIPBOARD)),
    ("Keys with Ctrl", "Ctrl+X", Excluded(CLIPBOARD)),
    (
        "Keys with Ctrl",
        "Ctrl+V",
        By(&[("copy_and_paste", "pasted")]),
    ),
    (
        "Keys with Ctrl",
        "Ctrl+0",
        By(&[
            ("fit", "fit: keys"),
            ("keys_ctrl", "Ctrl+0"),
            ("keys_typing", "text: what is off"),
        ]),
    ),
    (
        "Keys with Ctrl",
        "Ctrl+1 / 2",
        By(&[
            ("keys_ctrl", "Ctrl+Num1"),
            ("keys_ctrl", "Ctrl+Num2"),
            ("keys_ctrl", "Ctrl+Num3"),
            ("keys_ctrl", "Ctrl+Num4"),
            ("keys_typing", "text: Ctrl+3 is on"),
        ]),
    ),
    (
        "Keys with Ctrl",
        "Ctrl+K",
        By(&[
            ("keys_clean_up", "Ctrl+K: all of it"),
            ("keys_clean_up", "Ctrl+K: an atom selected"),
            ("keys_clean_up", "Ctrl+K again stops it"),
            ("keys_typing", "text: Ctrl+K is on"),
        ]),
    ),
    (
        "Keys with Ctrl",
        "Ctrl+Shift+K",
        By(&[("keys_clean_up", "Ctrl+Shift+K")]),
    ),
    (
        "Keys with Ctrl",
        "Ctrl+Enter",
        By(&[
            ("keys_mechanism", "Ctrl+Enter"),
            ("keys_mechanism", "Ctrl+Enter in a field"),
        ]),
    ),
    (
        "Keys with Ctrl",
        "Ctrl+R",
        By(&[
            ("keys_angle_box", "30°"),
            ("keys_angle_box", "one atom is not turned"),
            ("keys_typing", "text: what is off"),
        ]),
    ),
    (
        "Keys with Ctrl",
        "Ctrl+Shift+F",
        By(&[
            ("keys_ctrl", "Ctrl+Shift+F"),
            ("keys_ctrl", "Ctrl+Shift+F, two bonds leave"),
            ("keys_typing", "text: what is off"),
        ]),
    ),
    (
        "Keys with Ctrl",
        "Ctrl+B / Ctrl+I",
        By(&[
            ("keys_bold", "Ctrl+B: a label"),
            ("keys_bold", "Ctrl+I: a text"),
            ("keys_bold", "Ctrl+B: the text box"),
            ("keys_typing", "label: what is off"),
        ]),
    ),
    (
        "Keys with Ctrl",
        "Ctrl+L",
        By(&[
            ("labels_text", "text: Ctrl+L behind the label takes it off"),
            (
                "labels_text",
                "text: Ctrl+L with no name selected lists them",
            ),
        ]),
    ),
    (
        "Canvas keys",
        "Delete / Backspace | Something",
        By(&[
            ("keys_deleting", "Delete: the selection"),
            ("keys_deleting", "Backspace: the selection"),
        ]),
    ),
    (
        "Canvas keys",
        "Delete / Backspace | Nothing",
        By(&[
            ("keys_deleting", "Delete: the text over a bond"),
            ("keys_deleting", "Delete: the bond"),
            ("keys_deleting", "Delete: the atom"),
            ("keys_deleting", "Delete: the bond target"),
            ("keys_deleting", "Delete: the hotspot"),
        ]),
    ),
    (
        "Canvas keys",
        "Esc | A drag",
        By(&[("keys_escape", "moving an atom: given up")]),
    ),
    (
        "Canvas keys",
        "Esc | Otherwise",
        By(&[
            ("keys_escape", "the selection"),
            ("keys_escape", "a menu, not the selection"),
        ]),
    ),
    (
        "Canvas keys",
        "Enter",
        By(&[("keys_aiming", "Enter: the atom under the pointer")]),
    ),
    (
        "Canvas keys",
        "g, G",
        By(&[
            (
                "keys_aiming",
                "g: the atom under the pointer, then the hotspot",
            ),
            (
                "keys_aiming",
                "G: the atom under the pointer, then the hotspot",
            ),
        ]),
    ),
    (
        "Canvas keys",
        "Space, Tab",
        By(&[
            ("keys_aiming", "Space aims at nothing"),
            ("keys_aiming", "Tab aims at nothing"),
        ]),
    ),
    (
        "Canvas keys",
        "Arrow keys | A hotspot",
        By(&[
            ("keys_aiming", "the hotspot moved 1: →"),
            ("keys_aiming", "the hotspot moved 4: ←"),
        ]),
    ),
    (
        "Canvas keys",
        "Arrow keys | No hotspot",
        By(&[
            ("keys_aiming", "the place for the next atom moved: ↑"),
            ("keys_aiming", "an atom put there"),
        ]),
    ),
    (
        "Canvas keys",
        "Shift+arrow",
        By(&[("keys_aiming", "a bond aimed at: Shift+ArrowLeft")]),
    ),
    (
        "Canvas keys",
        "Ctrl+arrow, Shift+arrow",
        By(&[
            ("keys_moving", "Ctrl+ArrowUp"),
            ("keys_moving", "Shift+ArrowLeft"),
        ]),
    ),
    (
        "Canvas keys",
        "Alt+→ / Alt+←",
        By(&[
            ("keys_moving", "Alt+ArrowRight"),
            ("keys_moving", "Alt+ArrowLeft"),
        ]),
    ),
    (
        "Canvas keys",
        "(backtick) | Over a straight arrow",
        By(&[("keys_text_box", "conditions over and under an arrow")]),
    ),
    (
        "Canvas keys",
        "(backtick)",
        By(&[
            ("keys_label_box", "on the hotspot"),
            ("keys_label_box", "on the atom under the pointer"),
        ]),
    ),
    (
        "Canvas keys",
        "x, X",
        By(&[
            ("keys_label_box", "x writes it out"),
            ("keys_label_box", "X writes out a chain of names"),
        ]),
    ),
    (
        "Canvas keys",
        "Letter and digit keys",
        By(&[
            (
                "keys_acts_on",
                "the atom under the pointer, not the hotspot",
            ),
            (
                "keys_acts_on",
                "the page under the pointer, not the hotspot",
            ),
            (
                "keys_acts_on",
                "the bond under the pointer, not the hotspot",
            ),
            ("keys_acts_on", "the bond target, not the hotspot"),
            ("keys_acts_on", "the hotspot, with the pointer off the page"),
        ]),
    ),
    (
        "Atom keys",
        "0, 1",
        By(&[
            ("keys_atoms", "0 on an atom"),
            ("keys_atoms", "1 on an atom"),
        ]),
    ),
    (
        "Atom keys",
        "z / Z",
        By(&[
            ("keys_atoms", "z on an atom"),
            ("keys_atoms", "Z on an atom"),
        ]),
    ),
    ("Atom keys", "v", By(&[("keys_atoms", "v on an atom")])),
    (
        "Atom keys",
        "4, u",
        By(&[
            ("keys_atoms", "4 on an atom"),
            ("keys_atoms", "u on an atom"),
        ]),
    ),
    (
        "Atom keys",
        "5 / 6 / 7 / 8",
        By(&[
            ("keys_atoms", "5 on an atom"),
            ("keys_atoms", "6 on an atom"),
            ("keys_atoms", "7 on an atom"),
            ("keys_atoms", "8 on an atom"),
        ]),
    ),
    (
        "Atom keys",
        "a, 3, P",
        By(&[
            ("keys_atoms", "a on an atom"),
            ("keys_atoms", "3 on an atom"),
            ("keys_atoms", "P on an atom"),
        ]),
    ),
    ("Atom keys", "2", By(&[("keys_atoms", "2 on an atom")])),
    (
        "Atom keys",
        "c, m",
        By(&[
            ("keys_atoms", "c on an O"),
            ("keys_elements", "c on the empty page"),
            ("keys_atoms", "m on an O"),
            ("keys_elements", "m on the empty page"),
        ]),
    ),
    ("Atom keys", "e", By(&[("keys_atoms", "e on an atom")])),
    ("Atom keys", "A", By(&[("keys_atoms", "A on an atom")])),
    ("Atom keys", "E", By(&[("keys_atoms", "E on an atom")])),
    ("Atom keys", "F", By(&[("keys_atoms", "F on an atom")])),
    (
        "Atom keys",
        "Q, y",
        By(&[
            ("keys_atoms", "Q on an atom"),
            ("keys_atoms", "y on an atom"),
        ]),
    ),
    ("Atom keys", "H", By(&[("keys_atoms", "H on an atom")])),
    (
        "Atom keys",
        "o",
        By(&[
            ("keys_atoms", "o on an atom"),
            ("keys_elements", "o on the empty page"),
        ]),
    ),
    (
        "Atom keys",
        "O",
        By(&[
            ("keys_atoms", "O on an atom"),
            ("keys_elements", "O on the empty page"),
        ]),
    ),
    (
        "Atom keys",
        "q",
        By(&[
            ("keys_atoms", "q on an atom"),
            ("keys_elements", "q on the empty page"),
        ]),
    ),
    (
        "Atom keys",
        "n, w",
        By(&[
            ("keys_atoms", "n on an atom"),
            ("keys_elements", "n on the empty page"),
            ("keys_atoms", "w on an atom"),
            ("keys_elements", "w on the empty page"),
        ]),
    ),
    (
        "Atom keys",
        "N",
        By(&[
            ("keys_atoms", "N on an atom"),
            ("keys_elements", "N on the empty page"),
        ]),
    ),
    (
        "Atom keys",
        "9",
        By(&[
            ("keys_atoms", "9 on an atom"),
            ("keys_elements", "9 on the empty page"),
        ]),
    ),
    (
        "Atom keys",
        "s",
        By(&[
            ("keys_atoms", "s on an atom"),
            ("keys_elements", "s on the empty page"),
        ]),
    ),
    (
        "Atom keys",
        "S",
        By(&[
            ("keys_atoms", "S on an atom"),
            ("keys_elements", "S on the empty page"),
        ]),
    ),
    (
        "Atom keys",
        "p",
        By(&[
            ("keys_atoms", "p on an atom"),
            ("keys_elements", "p on the empty page"),
        ]),
    ),
    (
        "Atom keys",
        "f",
        By(&[
            ("keys_atoms", "f on an atom"),
            ("keys_elements", "f on the empty page"),
        ]),
    ),
    (
        "Atom keys",
        "C, l",
        By(&[
            ("keys_atoms", "C on an atom"),
            ("keys_elements", "C on the empty page"),
            ("keys_atoms", "l on an atom"),
            ("keys_elements", "l on the empty page"),
        ]),
    ),
    (
        "Atom keys",
        "b",
        By(&[
            ("keys_atoms", "b on an atom"),
            ("keys_elements", "b on the empty page"),
        ]),
    ),
    (
        "Atom keys",
        "i, I",
        By(&[
            ("keys_atoms", "i on an atom"),
            ("keys_elements", "i on the empty page"),
            ("keys_atoms", "I on an atom"),
            ("keys_elements", "I on the empty page"),
        ]),
    ),
    (
        "Atom keys",
        "h",
        By(&[
            ("keys_atoms", "h on an atom"),
            ("keys_elements", "h on the empty page"),
        ]),
    ),
    (
        "Atom keys",
        "d",
        By(&[
            ("keys_atoms", "d on an atom"),
            ("keys_elements", "d on the empty page"),
        ]),
    ),
    (
        "Atom keys",
        "B",
        By(&[
            ("keys_atoms", "B on an atom"),
            ("keys_elements", "B on the empty page"),
        ]),
    ),
    (
        "Atom keys",
        "L",
        By(&[
            ("keys_atoms", "L on an atom"),
            ("keys_elements", "L on the empty page"),
        ]),
    ),
    (
        "Atom keys",
        "M",
        By(&[
            ("keys_atoms", "M on an atom"),
            ("keys_elements", "M on the empty page"),
        ]),
    ),
    (
        "Atom keys",
        "+, =",
        By(&[
            ("keys_atoms", "+ on an atom"),
            ("keys_atoms", "= on an atom"),
        ]),
    ),
    ("Atom keys", "-", By(&[("keys_atoms", "- on an atom")])),
    (
        "Bond keys",
        "1 / 2 / 3",
        By(&[
            ("keys_bonds", "1 on the bond target"),
            ("keys_bonds", "1 with the pointer on a bond"),
            ("keys_bonds", "2 on the bond target"),
            ("keys_bonds", "2 with the pointer on a bond"),
            ("keys_bonds", "3 on the bond target"),
            ("keys_bonds", "3 with the pointer on a bond"),
        ]),
    ),
    (
        "Bond keys",
        "w",
        By(&[
            ("keys_bonds", "w on the bond target"),
            ("keys_bonds", "w with the pointer on a bond"),
        ]),
    ),
    (
        "Bond keys",
        "W",
        By(&[
            ("keys_bonds", "W on the bond target"),
            ("keys_bonds", "W with the pointer on a bond"),
        ]),
    ),
    (
        "Bond keys",
        "h",
        By(&[
            ("keys_bonds", "h on the bond target"),
            ("keys_bonds", "h with the pointer on a bond"),
        ]),
    ),
    (
        "Bond keys",
        "H",
        By(&[
            ("keys_bonds", "H on the bond target"),
            ("keys_bonds", "H with the pointer on a bond"),
        ]),
    ),
    (
        "Bond keys",
        "b, B",
        By(&[
            ("keys_bonds", "b on the bond target"),
            ("keys_bonds", "b with the pointer on a bond"),
            ("keys_bonds", "B on the bond target"),
            ("keys_bonds", "B with the pointer on a bond"),
        ]),
    ),
    (
        "Bond keys",
        "d",
        By(&[
            ("keys_bonds", "d on the bond target"),
            ("keys_bonds", "d with the pointer on a bond"),
        ]),
    ),
    (
        "Bond keys",
        "D",
        By(&[
            ("keys_bonds", "D on the bond target"),
            ("keys_bonds", "D with the pointer on a bond"),
        ]),
    ),
    (
        "Bond keys",
        "y",
        By(&[
            ("keys_bonds", "y on the bond target"),
            ("keys_bonds", "y with the pointer on a bond"),
        ]),
    ),
    (
        "Bond keys",
        "a, A",
        By(&[
            ("keys_bonds", "a on the bond target"),
            ("keys_bonds", "a with the pointer on a bond"),
            ("keys_bonds", "A on the bond target"),
            ("keys_bonds", "A with the pointer on a bond"),
        ]),
    ),
    (
        "Bond keys",
        "v",
        By(&[
            ("keys_bonds", "v on the bond target"),
            ("keys_bonds", "v with the pointer on a bond"),
        ]),
    ),
    (
        "Bond keys",
        "4–8",
        By(&[
            ("keys_bonds", "4 on the bond target"),
            ("keys_bonds", "4 with the pointer on a bond"),
            ("keys_bonds", "5 on the bond target"),
            ("keys_bonds", "5 with the pointer on a bond"),
            ("keys_bonds", "6 on the bond target"),
            ("keys_bonds", "6 with the pointer on a bond"),
            ("keys_bonds", "7 on the bond target"),
            ("keys_bonds", "7 with the pointer on a bond"),
            ("keys_bonds", "8 on the bond target"),
            ("keys_bonds", "8 with the pointer on a bond"),
        ]),
    ),
    (
        "Bond keys",
        "9",
        By(&[
            ("keys_bonds", "9 on the bond target"),
            ("keys_bonds", "9 with the pointer on a bond"),
        ]),
    ),
    (
        "Bond keys",
        "0",
        By(&[
            ("keys_bonds", "0 on the bond target"),
            ("keys_bonds", "0 with the pointer on a bond"),
        ]),
    ),
    ("2.3", "Click | Empty space", By(&[("drawing", "a bond")])),
    (
        "2.3",
        "Click | On an atom of another",
        By(&[("drawing", "a bond, then its end made O")]),
    ),
    (
        "2.3",
        "Click | On an atom of the chosen",
        By(&[("quinazolinedione_synthesis", "palette: the structures")]),
    ),
    (
        "2.3",
        "Click | On a bond, with",
        By(&[("drawing", "a bond made double by the palette")]),
    ),
    ("2.3", "Click | On a single bond", Todo(2)),
    ("2.3", "Click | On a bond already", Todo(2)),
    ("2.3", "Click | On a double or", Todo(2)),
    ("2.3", "Double-click", Todo(2)),
    (
        "2.3",
        "Drag | From an atom | Draw",
        By(&[("drawing", "a bond")]),
    ),
    ("2.3", "Drag | From an atom to", Todo(2)),
    ("2.3", "Drag | From empty", Todo(2)),
    (
        "2.4",
        "Click | On an atom, bond",
        By(&[("selecting", "one, and another with Shift")]),
    ),
    (
        "2.4",
        "Click | Empty",
        By(&[("selecting", "a click on nothing")]),
    ),
    ("2.4", "Double-click | On an atom", Todo(2)),
    (
        "2.4",
        "Double-click | On a text",
        By(&[("keys_text_box", "a double-click on it, Select")]),
    ),
    (
        "2.4",
        "Double-click | On a cell",
        By(&[("keys_cell_box", "typed, and Enter")]),
    ),
    (
        "2.4",
        "Double-click | On a straight",
        By(&[("keys_text_box", "conditions by a double-click")]),
    ),
    ("2.4", "Double-click | Empty", Todo(2)),
    (
        "2.4",
        "Drag | From an atom",
        By(&[("selecting", "around, then moved")]),
    ),
    ("2.4", "Drag | From an object", Todo(2)),
    ("2.4", "Drag | From an end", Todo(2)),
    ("2.4", "Shift+drag", Todo(2)),
    (
        "2.4",
        "Drag | From empty",
        By(&[
            ("selecting", "a straight drag across both"),
            ("selecting", "around, then Delete"),
        ]),
    ),
    ("2.4", "Click | On the frame", Todo(2)),
    ("2.4", "Drag | From the frame", Todo(2)),
    ("2.4", "Delete", Todo(2)),
    ("2.4", "Drag a structure or text | Into, within", Todo(2)),
    ("2.4", "Drag a structure or text | Into a grid", Todo(2)),
    ("2.4", "Shift+arrow or Ctrl+arrow | Structures", Todo(2)),
    (
        "2.4",
        "Drag a structure, text or symbol | To above",
        By(&[("over_arrow", "dropped over the arrow")]),
    ),
    (
        "2.4",
        "Drag a structure, text or symbol | From an",
        By(&[("over_arrow", "dragged away from it")]),
    ),
    (
        "2.4",
        "Shift+arrow or Ctrl+arrow | A structure on",
        By(&[("over_arrow", "Shift+arrow, on the arrow")]),
    ),
    (
        "2.5",
        "Eraser | Click",
        By(&[("drawing", "an atom erased")]),
    ),
    ("2.5", "Eraser | Drag", Todo(2)),
    ("2.5", "Shape | Drag", Todo(2)),
    ("2.5", "Shape | Shift+drag", Todo(2)),
    ("2.5", "Shape | Click | Empty space", Todo(2)),
    ("2.5", "Shape | Click | On an atom", Todo(2)),
    ("2.5", "Shape | Click | On a shape", Todo(2)),
    ("2.5", "Any tool | Drag a handle", Todo(2)),
    ("2.5", "Any tool | Double-click | On a curve", Todo(2)),
    (
        "2.5",
        "Arrow | Drag",
        By(&[("gallate_alkylation", "the arrow, and all in sight")]),
    ),
    (
        "2.5",
        "Arrow | Shift+drag",
        By(&[("keys_mouse", "Shift+drag, Reaction arrow")]),
    ),
    ("2.5", "Arrow | Click", Todo(2)),
    ("2.5", "Curly arrow | Drag from an atom", Todo(2)),
    ("2.5", "Curly arrow | Drag from a bond", Todo(2)),
    ("2.5", "Curly arrow | Shift", Todo(2)),
    ("2.5", "Curly arrow | Click", Todo(2)),
    ("2.5", "Any tool | Drag a small", Todo(2)),
    ("2.5", "Any tool | Double-click the", Todo(2)),
    ("2.5", "Any tool | Double-click a", Todo(2)),
    ("2.5", "Any tool | Drag the diamond", Todo(2)),
    (
        "2.5",
        "Text | Click | On a text",
        By(&[("keys_text_box", "one there is, with the Text tool")]),
    ),
    (
        "2.5",
        "Text | Click | Elsewhere",
        By(&[("keys_text_box", "typed, and Enter")]),
    ),
    ("2.5", "3D rotate", Todo(2)),
    (
        "2.6",
        "Atom label",
        By(&[
            ("keys_label_box", "written over, and Enter"),
            ("keys_label_box", "Escape leaves it as it was"),
            (
                "keys_label_box",
                "a click elsewhere takes it and draws nothing",
            ),
            ("keys_label_box", "a subscript"),
            ("keys_label_box", "a superscript"),
            ("keys_label_box", "bold"),
            ("keys_label_box", "italic"),
        ]),
    ),
    (
        "2.6",
        "Reaction conditions",
        By(&[
            ("keys_text_box", "conditions over and under an arrow"),
            ("keys_text_box", "conditions from the menu"),
        ]),
    ),
    (
        "2.6",
        "Text",
        By(&[
            ("keys_text_box", "typed, and Enter"),
            ("keys_text_box", "typed, and a click elsewhere"),
            ("keys_text_box", "typed, and Escape"),
            ("keys_text_box", "Shift+Enter begins a line"),
            ("keys_text_box", "Ctrl+G, Greek and back"),
            ("keys_text_box", "the format section is part of the typing"),
        ]),
    ),
    (
        "2.6",
        "Reaction table cell",
        By(&[
            ("keys_cell_box", "Tab from cell to cell"),
            ("keys_cell_box", "typed, and Enter"),
            ("keys_cell_box", "typed, and Escape"),
            ("keys_cell_box", "typed, and a click elsewhere"),
            ("keys_cell_box", "no value, and Enter"),
        ]),
    ),
    (
        "2.6",
        "Rotation angle",
        By(&[
            ("keys_angle_box", "-45°"),
            ("keys_angle_box", "90° in full-width digits"),
            ("keys_angle_box", "no number, and Enter"),
            ("keys_angle_box", "Escape"),
            ("keys_angle_box", "a click elsewhere"),
            ("keys_angle_box", "from the menu"),
        ]),
    ),
    (
        "2.7",
        "Clean Up is running",
        By(&[
            ("keys_clean_up", "running: off are the mouse and the keys"),
            ("keys_clean_up", "running: Ctrl+1 and Ctrl+A"),
            ("keys_clean_up", "running: the wheel"),
            ("keys_clean_up", "running: a swipe"),
        ]),
    ),
    (
        "2.7",
        "A box on the canvas",
        By(&[
            ("keys_label_box", "the keys are the box's"),
            ("keys_text_box", "the keys are the box's"),
            ("keys_typing", "label: what is off"),
        ]),
    ),
    (
        "2.7",
        "The cursor is in",
        By(&[
            ("keys_field", "the keys are the field's"),
            ("keys_field", "a click on the page draws"),
            ("keys_field", "and the keys are the page's again"),
        ]),
    ),
    (
        "2.7",
        "A menu or a list",
        By(&[("keys_escape", "a menu, not the selection")]),
    ),
    (
        "2.7",
        "Esc during",
        By(&[
            ("keys_escape", "a lasso: given up"),
            ("keys_escape", "a rectangle: given up"),
            ("keys_escape", "moving the selection: given up"),
            ("keys_escape", "turning the selection: given up"),
        ]),
    ),
    ("3.1", "Drag", Todo(3)),
    ("3.1", "Right drag, middle drag", Todo(3)),
    ("3.1", "Wheel", Todo(3)),
    ("3.1", "Two-finger swipe (Mac, Wayland)", Todo(3)),
    ("3.1", "Shift+two-finger swipe (Mac, Wayland)", Todo(3)),
    ("3.1", "Pinch", Todo(3)),
    ("3.1", "Double-click", Todo(3)),
    ("3.1", "Shift+drag, Alt+drag", Todo(3)),
    ("3.2", "Click | On an atom", Todo(3)),
    ("3.2", "Click | On a bond", Todo(3)),
    ("3.2", "Click | Empty space", Todo(3)),
    ("3.2", "Ctrl+click | On an atom", Todo(3)),
    ("3.2", "Ctrl+click | On a bond", Todo(3)),
    ("3.2", "Ctrl+click | Empty space", Todo(3)),
    ("3.2", "Ctrl+drag", Todo(3)),
    ("3.2", "Right-click | On an atom", Todo(3)),
    ("3.2", "Right-click | On a bond", Todo(3)),
    ("3.2", "Right-click | Empty space", Todo(3)),
    (
        "3.3",
        "Shift+drag | The model has two or more molecules and the drag starts on one (an atom or a bond)",
        Todo(3),
    ),
    (
        "3.3",
        "Shift+drag | The drag starts elsewhere (empty space)",
        Todo(3),
    ),
    ("3.3", "Alt+drag", Todo(3)),
    ("3.3", "Shift+Alt+drag", Todo(3)),
    ("3.3", "Shift+drag, Alt+drag", Todo(3)),
    ("3.3", "Wheel", Todo(3)),
    ("3.3", "Shift+wheel", Todo(3)),
    ("3.3", "Ctrl+wheel", Todo(3)),
    ("3.4", "Ctrl+Z", Todo(3)),
    ("3.4", "Ctrl+Y, Ctrl+Shift+Z", Todo(3)),
    ("3.4", "Delete / Backspace", Todo(3)),
    ("3.4", "Esc", Todo(3)),
    ("3.4", "Ctrl+0", Todo(3)),
    ("3.4", "Ctrl+C (Ctrl+X)", Excluded(CLIPBOARD)),
    ("3.5", "Enter", Todo(3)),
    ("3.5", "Click", Todo(3)),
    ("4.1", "Drag", Todo(4)),
    ("4.1", "Right drag, middle drag", Todo(4)),
    ("4.1", "Wheel, pinch", Todo(4)),
    ("4.1", "Two-finger swipe (Mac, Wayland)", Todo(4)),
    ("4.1", "Shift+two-finger swipe (Mac, Wayland)", Todo(4)),
    ("4.1", "Double-click", Todo(4)),
    ("4.1", "Click | On an atom or bond, normally", Todo(4)),
    ("4.1", "Click | Empty space, normally", Todo(4)),
    ("4.1", "Ctrl+click | On an atom or bond, normally", Todo(4)),
    ("4.1", "Ctrl+click | Empty space", Todo(4)),
    ("4.1", "Ctrl+drag", Todo(4)),
    ("4.1", "Click | On an atom, measuring mode", Todo(4)),
    ("4.1", "Click | On a bond, measuring mode", Todo(4)),
    ("4.1", "Click | Empty space, measuring mode", Todo(4)),
    (
        "4.1",
        "Click | On an atom, while orienting a monomer",
        Todo(4),
    ),
    ("4.1", "Shift+drag", Todo(4)),
    ("4.1", "Alt+drag", Todo(4)),
    ("4.1", "Shift+Alt+drag", Todo(4)),
    ("4.1", "Shift+drag, Alt+drag", Todo(4)),
    ("4.2", "Ctrl+Z", Todo(4)),
    ("4.2", "Ctrl+Y, Ctrl+Shift+Z", Todo(4)),
    ("4.2", "Delete / Backspace", Todo(4)),
    ("4.2", "M", Todo(4)),
    ("4.2", "Esc", Todo(4)),
    ("4.2", "Ctrl+0", Todo(4)),
    ("4.2", "Ctrl+C (Ctrl+X)", Excluded(CLIPBOARD)),
    ("4.3", "Double-click", Todo(4)),
    ("4.3", "Drag", Todo(4)),
    ("5.", "Tabs | Click", By(&[("documents", "a second one")])),
    (
        "5.",
        "Tabs | Middle",
        By(&[("documents", "close: tab, discarded")]),
    ),
    ("5.", "Right panel", By(&[("views", "the right panel")])),
    ("5.", "Collapsed strip", By(&[("views", "the right panel")])),
    ("5.", "Palette (periodic", Todo(2)),
    ("5.", "Toolbar (text", Todo(2)),
    (
        "5.",
        "Manage Fragments",
        Excluded("it writes to the user's own fragments"),
    ),
    ("5.", "Parameter scan plot | Click", Todo(3)),
    ("5.", "Parameter scan plot | Drag | ", Todo(3)),
    ("5.", "Parameter scan plot | Wheel", Todo(3)),
    ("5.", "Parameter scan plot | Ctrl", Todo(3)),
    ("5.", "Parameter scan plot | Right", Todo(3)),
    ("5.", "Parameter scan plot | Drag on", Todo(3)),
    ("5.", "Parameter scan plot | Double", Todo(3)),
    ("5.", "Conformer search", Todo(3)),
    ("5.", "Unsaved changes", Todo(4)),
    ("5.", "Whole window", Todo(4)),
    ("6.1", "Ctrl+N", Todo(4)),
    ("6.1", "Ctrl+O", Excluded(DIALOG)),
    ("6.1", "Ctrl+S", Todo(4)),
    ("6.1", "Ctrl+Shift+S", Excluded(DIALOG)),
    (
        "6.1",
        "Ctrl+W",
        By(&[("documents", "close: keys, discarded")]),
    ),
    ("6.1", "Ctrl+Z", Todo(4)),
    ("6.1", "Ctrl+C", Excluded(CLIPBOARD)),
    ("6.1", "Ctrl+V", By(&[("copy_and_paste", "pasted")])),
    ("6.1", "Ctrl+0", Todo(4)),
    ("6.2", "Ctrl++", Todo(4)),
    ("6.2", "Ctrl+-", Todo(4)),
    ("6.2", "View", Todo(4)),
    ("6.3", "Ctrl+C / X", Todo(4)),
    ("6.3", "Drag a number", Todo(4)),
    ("6.3", "Shift+drag a", Todo(4)),
    ("6.3", "Click a number", Todo(4)),
    ("6.3", "↑", Todo(4)),
    (
        "6.3",
        "Esc",
        By(&[("keys_escape", "a menu, not the selection")]),
    ),
];

#[derive(Default)]
struct Log {
    /// All that this thread, which is one test, has run.
    all: Vec<&'static str>,
    /// Those since the last [`take_ran`].
    new: Vec<&'static str>,
}

thread_local! {
    static LOG: RefCell<Log> = RefCell::default();
}

/// Called by [`OpenDrawApp::run`] with each command that it carries out.
pub(in crate::app) fn ran(command: &Command) {
    LOG.with_borrow_mut(|log| {
        log.all.push(name(command));
        log.new.push(name(command));
        if let Command::Live(_, inner) = command {
            log.all.push(name(inner));
            log.new.push(name(inner));
        }
    });
}

/// The commands carried out since this was last asked, for an observer to note as `ran`.
pub(super) fn take_ran() -> Vec<&'static str> {
    LOG.with_borrow_mut(|log| std::mem::take(&mut log.new))
}

/// Checks when it is dropped, with its suite, that the commands the ledger has the suite cover
/// have been run by this test.
pub(super) struct Claims(String);

impl Claims {
    pub(super) fn of(file: &str) -> Self {
        Self(file.to_owned())
    }
}

impl Drop for Claims {
    fn drop(&mut self) {
        // Not over another failure.
        if std::thread::panicking() {
            return;
        }
        for (command, entry) in COMMANDS {
            let By(scripts) = entry else { continue };
            if scripts.iter().any(|(suite, _)| *suite == self.0) {
                let has_run = LOG.with_borrow(|log| log.all.contains(command));
                assert!(
                    has_run,
                    "{} is to cover {command}, but did not run it",
                    self.0
                );
            }
        }
    }
}

fn record(suite: &str) -> String {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let path = root.join(format!("tests/data/eguitest/{suite}.txt"));
    let text = std::fs::read_to_string(&path);
    text.unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// What a record has of a script, line by line, without its name; `None` if it has no such.
fn script<'r>(record: &'r str, name: &str) -> Option<Vec<&'r str>> {
    let mut lines = record.lines();
    lines.find(|line| line.strip_prefix("## ") == Some(name))?;
    Some(lines.take_while(|line| !line.starts_with("## ")).collect())
}

/// Whether the script ran `command`, by its record: not in the first frame, which has what was
/// done to get there.
fn has_run(script: &[&str], command: &str) -> bool {
    let frames = script.iter().skip_while(|line| !line.starts_with('@'));
    let played = frames.skip(1).skip_while(|line| !line.starts_with('@'));
    let mut ran = played.filter_map(|line| line.get(1..)?.strip_prefix(" ran = "));
    ran.any(|commands| commands.split(' ').any(|c| c == command))
}

/// A script that has been renamed or taken out no longer covers anything.
#[test]
fn the_scripts_named_are_there() {
    let mut wrong = Vec::new();
    let commands = COMMANDS.iter().map(|(name, entry)| (*name, true, entry));
    let keys = KEYS.iter().map(|(_, row, entry)| (*row, false, entry));
    for (what, is_command, entry) in commands.chain(keys) {
        let By(scripts) = entry else { continue };
        assert!(!scripts.is_empty(), "{what}: by no script");
        for (suite, name) in *scripts {
            let record = record(suite);
            match script(&record, name) {
                None => wrong.push(format!("{what}: {suite} has no script {name:?}")),
                Some(played) => {
                    let noted = is_command && record.contains(" ran = ");
                    if noted && !has_run(&played, what) {
                        wrong.push(format!("{what}: not run by {name:?} of {suite}"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The rows of the tables in sections 2 to 6, each with the heading over it. Section 2.1 is of
/// terms.
fn documented() -> Vec<(&'static str, String)> {
    let (mut section, mut heading, mut lines_in_table) = ("", "", 0);
    let mut rows = Vec::new();
    for line in include_str!("../../../docs/KEYS.md").lines() {
        if let Some(title) = line.strip_prefix("## ") {
            section = title;
        }
        if line.starts_with("##") {
            heading = line.trim_start_matches('#').trim();
        }
        lines_in_table = if line.starts_with('|') {
            lines_in_table + 1
        } else {
            0
        };
        let wanted = section.starts_with(['2', '3', '4', '5', '6']) && !heading.starts_with("2.1");
        // After the names of the columns and the rule under them.
        if lines_in_table > 2 && wanted {
            let cells = line.trim_matches('|').split('|');
            let cells: Vec<_> = cells
                .map(|cell| cell.replace('`', "").trim().to_owned())
                .collect();
            rows.push((heading, cells.join(" | ")));
        }
    }
    rows
}

#[test]
fn every_row_of_the_documentation_has_an_entry() {
    let is = |(heading, row): &(&str, String), (over, key, _): &(&str, &str, Entry)| {
        heading.replace('`', "").starts_with(over) && row.starts_with(key)
    };
    // The entry that says most: "Ctrl+drag" is not "Ctrl+drag on something".
    let rows = documented();
    let mut taken = vec![0; KEYS.len()];
    let mut wrong = Vec::new();
    for row in &rows {
        let found = KEYS.iter().enumerate().filter(|(_, key)| is(row, key));
        match found.max_by_key(|(_, key)| key.1.len()) {
            Some((n, _)) => taken[n] += 1,
            None => wrong.push(format!("{}: no entry for {}", row.0, row.1)),
        }
    }
    for (n, (over, key, _)) in taken.iter().zip(KEYS) {
        if *n != 1 {
            wrong.push(format!("{over}: {n} rows are {key:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// How much there is of each, and what is left.
#[test]
fn how_much_is_covered() {
    let mut counts: Vec<(&str, [usize; 3])> = Vec::new();
    let mut left = Vec::new();
    let commands = COMMANDS
        .iter()
        .map(|(name, entry)| ("Commands", *name, entry));
    let keys = KEYS
        .iter()
        .map(|(section, row, entry)| (*section, *row, entry));
    for (section, what, entry) in commands.chain(keys) {
        if counts.last().is_none_or(|(last, _)| *last != section) {
            counts.push((section, [0; 3]));
        }
        let [covered, excluded, todo] = &mut counts.last_mut().unwrap().1;
        match entry {
            By(_) => *covered += 1,
            Excluded(why) => {
                *excluded += 1;
                println!("excluded: {section}, {what}: {why}");
            }
            Todo(stage) => {
                *todo += 1;
                left.push(format!("stage {stage}: {section}, {what}"));
            }
        }
    }
    println!("\n| | covered | excluded | to do |\n|---|---|---|---|");
    let mut all = [0; 3];
    for (section, count) in &counts {
        println!("| {section} | {} | {} | {} |", count[0], count[1], count[2]);
        all.iter_mut().zip(count).for_each(|(sum, n)| *sum += n);
    }
    println!("| all | {} | {} | {} |\n", all[0], all[1], all[2]);
    left.sort();
    println!("{}", left.join("\n"));
    assert!(
        !ALL_MUST_BE_COVERED || left.is_empty(),
        "not all is covered"
    );
}
