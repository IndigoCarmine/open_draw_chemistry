# Handover from stage 1 to the next stages

Worktree branch test/eguitest-coverage. All of it is committed.

## What there is
- `src/app/eguitest_trial/coverage.rs`: the ledger. `COMMANDS` (macro `commands!`, also makes the exhaustive match) and `KEYS` (one entry per row of docs/KEYS.md 2 to 6, without 2.1).
- `src/app/eguitest_trial/keys_2d.rs`: 20 tests, records `tests/data/eguitest/keys_*.txt`.
- `src/app.rs`, `OpenDrawApp::run`: one `#[cfg(test)]` line that notes each command carried out.
- `src/app/eguitest_trial.rs`: the two `mod` lines; `suite()` holds a `coverage::Claims`; `drawing_only` is now there on Windows as well.

## Your part of the ledger
1. Replace each `Todo(your stage)` with `By(&[("suite", "script name"), …])` or `Excluded("why")`. The list: `cargo test --locked --lib -- app::eguitest_trial::coverage --nocapture`.
2. A command must really be run by the script named. If the suite's record has `ran = …` lines, that is looked up in the script's section, after its first frame (what set-up ran does not count). To get those lines, observe with `coverage::take_ran()` as `see_keys` does. For a suite without them, its test fails at the end unless every command that the ledger gives the suite has been run (`Claims`, dropped with the suite). If several tests share one record file, each of them is held to that, so use one file per test.
3. A row of KEYS.md has only the script's assertions behind it. The ledger cannot check those.
4. A `KEYS` entry is found by heading prefix and row prefix; the longest that fits wins, and each must fit exactly one row. If KEYS.md changes, the test says which row has no entry.
5. Last stage: `ALL_MUST_BE_COVERED = true`.
6. `every_menu_item` only presses items. By PLAN.md they are to be used, so those are still `Todo`, except Quit.

## Running
- One suite: `cargo test --locked --lib -- --exact app::eguitest_trial::<module>::<test>`
- All: `cargo test --locked --lib -- app::eguitest_trial --test-threads=2`. `every_widget` fails on this Mac (font list); that is expected.
- Record anew, one test only, exact path: `EGUITEST_UPDATE=1 cargo test --locked --lib -- --exact …`. A script without a record writes it and fails once; that needs no variable.
- `every_*` and the mouse suite take minutes: run them in the background.
- Records as they were before stage 1: `git diff 12971ee -- tests/data/eguitest`.

## Helpers in keys_2d.rs worth moving up when another module needs them
- `start()`: a new app with the right panel folded. `after("c1o")`: that, with keys typed.
- `atom(&app, n)`, `bond_at(&app, n)`, `on_screen(&app, place)`: points computed from the drawing. `over(at)`, `away()`: put the pointer there, or off the canvas.
- `assert_moved`, `turned`, `assert_in_sight`, `history`, `selected`, `hotspot`, `target`, `texts`.
- `handle(&app)` and `round(from, pivot, degrees, modifiers)`: the rotation handle, and a drag along an arc.
- `paced(typed, frames)`: a Clean up that is done after a number of frames, not when its thread is. `FOR_EVER` keeps it running. The same idea is wanted for 3D optimisation and searches.
- `keys_suite(file)`: observes the drawing, not the widgets, with 0 settling frames. Records stay at 1 to 24 KB.

## Traps
- Selecting a structure widens the right panel, and the canvas moves (BUGS.md B5). Fold the panel, or compute points after the selection.
- Ctrl+0 glides for about 40 frames: wait `GLIDE` (60).
- A drag needs a first step over egui's 6-point threshold. Alt+drag is counted from where the drag was recognised, so its angle falls short by that step.
- Keys go to what is under the pointer first. After a click on the canvas use `away()` before keys meant for the hotspot.
- Most 2D Ctrl keys go to the editor and are no `Command`; the menu items are. So a menu item needs its own script even when its key has one.
- Menu names include the shortcut: `menu("Structure", "Flip over the connecting bond Ctrl+Shift+F")`.
- `N` on an atom replaces it; digits in labels become subscripts; an arrow key on a zigzag goes to the neighbour nearest that direction.
- Run each new test alone in its own process as well as with its module. The log of commands is one per thread, so anything shared between tests (a `OnceLock` that starts an app) gives the first test extra `ran` entries. `canvas_center()` had this and now starts its app in a thread of its own. The module as a whole passed all the same.
- No Japanese or full-width characters in string literals: `i18n::tests::no_japanese_literals_outside_catalogs` reads the test files too. Write `"\u{ff19}"`.
- No SMILES as input, in no script. Comparing with one inside an assertion is fine.
- Real clipboard: Ctrl+V is safe only as `paste_copied` in eguitest_trial.rs does it. `Command::Paste` from the menu reads the real clipboard, so it is excluded.

## Not done in stage 1
- Cmd instead of Ctrl on a Mac: the scripts hold Ctrl and `command` together, as egui does on Windows and Linux.
- Pressing Ctrl+C and Ctrl+X.
