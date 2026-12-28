# Scripts covering every feature of ODC (eguitest)

Worktree: branch test/eguitest-coverage (committed and pushed).
Scripts: src/app/eguitest_trial.rs, src/app/eguitest_trial/*.rs. Records: tests/data/eguitest/<suite>.txt.
List of features: docs/KEYS.md, `enum Command` (src/ui/mod.rs), the menus (src/ui/menu.rs), the palette, the right panels, the windows.

## Stages, one agent each, in this order
| stage | file | contents |
|---|---|---|
| 1 | keys_2d.rs, coverage.rs | the ledger; KEYS.md 2.2, 2.6, 2.7: canvas keys, every atom key, every bond key, Ctrl keys, hotspot, bond target, selection moves/rotation/flip, label box, angle box, undo/redo |
| 2 | page_2d.rs | every palette tool and 2D menu item USED, not only pressed: chain, wedge/wavy/dative turned round, eraser, text, reaction/equilibrium/curly/fish-hook arrows and their handles, mechanism suggestions, brackets and shapes, ring fill, line colour/width, text colour, shadow, font/size/bold/..., designs, layout frames, reaction table cells, context menus, periodic table, fragments window, 3D rotate |
| 3 | view_3d.rs | KEYS.md 3: generate, view, pick, delete selection, fix, move/rotate, turn a bond, value box, optimise and stop, force field, solvation, push, segments, To 2D, conformer search, parameter scan, styles, background, outline |
| 4 | assembly_app.rs | KEYS.md 4, 5, 6: assembly build/steps/measure/select/move/undo, display; tabs, panel, languages, theme, UI scale, number fields, about, properties |

## Rules
- Aim by name (`At::from("...")`, role), canvas points computed from the drawing; no raw UI coordinates.
- Each script ends in an assertion on the app's state (molecule, view, setting), not only the record: a press that did nothing must fail.
- One feature or a few related ones per script, clear names; data-driven where it is a table (keys). Start each from a fresh app; keep it quick.
- NEVER touch: file dialogs, the real clipboard, a browser, network/update, external apps, quitting for real. Such a feature goes in the ledger as excluded, with the reason. Do not shorten `UNSAFE`.
- Never weaken a check to get a pass. A script that shows an app bug: leave the app alone, record it in BUGS.md here with steps, and assert the present behaviour only if that is honest, with a comment; otherwise leave the script out and list it.
- Never change the 10 original records (every_menu_item every_widget documents drawing fit mouse selecting trackpad undo views) nor their scripts. Make a new record ONLY with the exact test path: `EGUITEST_UPDATE=1 cargo test --locked --lib -- --exact app::eguitest_trial::<module>::<test>`. A bare or OR'ed filter with that variable overwrites other records.
- Records must hold on Windows and Linux as far as possible: no font lists, no machine-dependent values; results of threads: wait on a condition, and drop from comparison only what really varies, saying why. Records are made on a Mac, so say what is likely to differ.
- Run each new test 5 times in a row; all must pass.
- (User's rule) Scripts work the way a person does: palette, menus, mouse, keys. Never paste or type SMILES to get a structure. Comparing the result with a known structure in an assertion is fine.
