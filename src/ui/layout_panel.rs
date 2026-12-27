//! The 配置 tab of the right panel, and the other ways to the layout frames: rows, columns and
//! grids that line structures up and space them evenly, and stay
//! ([`chembuider_rs::molecule::layout`]).
//!
//! - A frame selected (made, or its border clicked): its kind, a grid's direction and columns,
//!   the alignment, what is evenly spaced (in a grid, across the page and down it each) and how
//!   far apart, and 枠を解除.
//! - Structures selected: a button for each kind of frame to put them in.
//! - Nothing: a hint.
//!
//! The controls show the frame's own values, and each change lays the frame out anew: a click is
//! one undo step, and a drag one ([`super::live`]). The changes are [`Command::Layout`]s, carried
//! out by [`run`].

use chembuider_rs::ChemStructEditor;
use chembuider_rs::molecule::image::PT_PER_PX;
use chembuider_rs::molecule::{Align, GridMode, LayoutFrame, LayoutKind, Spacing};
use chembuider_rs::widget::SCALE_FACTOR;

use super::Command;
use super::hover_slider::HoverSlider;
use super::live::Change;
use super::panel::caption;
use crate::ui::button::Button;
use crate::ui::icons::Icon;

/// Points in print per molecule unit, as in the exported pictures.
const PT_PER_UNIT: f32 = PT_PER_PX * SCALE_FACTOR;

/// The width of a number field.
const FIELD: f32 = 110.0;

/// The most columns a grid can be given; it can grow past that by itself.
const MAX_COLUMNS: u32 = 50;

/// One change the 配置 tab makes to a frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LayoutChange {
    Kind(LayoutKind),
    GridMode(GridMode),
    Columns(u32),
    AlignX(Align),
    AlignY(Align),
    SpacingX(Spacing),
    SpacingY(Spacing),
    /// In molecule units.
    Gap(f32),
}

impl LayoutChange {
    fn apply(self, frame: &mut LayoutFrame) {
        match self {
            LayoutChange::Kind(kind) => frame.kind = kind,
            LayoutChange::GridMode(mode) => frame.grid_mode = mode,
            LayoutChange::Columns(n) => frame.columns = n.clamp(1, MAX_COLUMNS),
            LayoutChange::AlignX(align) => frame.align_x = align,
            LayoutChange::AlignY(align) => frame.align_y = align,
            LayoutChange::SpacingX(spacing) => frame.spacing_x = spacing,
            LayoutChange::SpacingY(spacing) => frame.spacing_y = spacing,
            LayoutChange::Gap(gap) => frame.gap = gap,
        }
    }
}

/// Carry out `change` on frame `id` as one undo step. The status bar message.
pub fn run(editor: &mut ChemStructEditor, id: u32, change: LayoutChange) -> &'static str {
    if editor.edit_layout(id, |frame| change.apply(frame)) {
        t!("layout_panel.status.changed")
    } else {
        t!("layout_panel.status.unchanged")
    }
}

/// The status bar message of [`Command::AddLayout`], which `added` a frame or found nothing to
/// put in one.
pub fn added_message(kind: LayoutKind, added: bool) -> String {
    if added {
        t!("layout_panel.status.added", kind = kind_name(kind))
    } else {
        t!("layout_panel.status.nothing").to_owned()
    }
}

fn kind_name(kind: LayoutKind) -> &'static str {
    match kind {
        LayoutKind::Row => t!("layout_panel.kind.row"),
        LayoutKind::Column => t!("layout_panel.kind.column"),
        LayoutKind::Grid => t!("layout_panel.kind.grid"),
    }
}

fn kind_icon(kind: LayoutKind) -> Icon {
    match kind {
        LayoutKind::Row => Icon::LayoutRow,
        LayoutKind::Column => Icon::LayoutColumn,
        LayoutKind::Grid => Icon::LayoutGrid,
    }
}

/// The kinds of frame to put the selection in (the palette's button, the 構造 menu, the canvas's
/// right-click menu). Returns whether one was chosen.
pub fn menu(ui: &mut egui::Ui, out: &mut Vec<Command>) -> bool {
    let mut chosen = false;
    for kind in LayoutKind::ALL {
        if ui.button(kind_name(kind)).clicked() {
            out.push(Command::AddLayout(kind));
            chosen = true;
        }
    }
    chosen
}

/// The canvas's right-click menu: 枠に並べる for the selection, and 枠を解除 for the selected
/// frame.
pub fn context_items(ui: &mut egui::Ui, editor: &ChemStructEditor, out: &mut Vec<Command>) {
    ui.add_enabled_ui(editor.can_add_layout(), |ui| {
        ui.menu_button(t!("menu.structure.layout"), |ui| {
            if menu(ui, out) {
                ui.close();
            }
        });
    });
    if let Some(frame) = editor.selected_layout()
        && ui.button(t!("layout_panel.release")).clicked()
    {
        out.push(Command::ReleaseLayout(frame.id));
        ui.close();
    }
}

/// The 配置 tab (see the [module docs](self)).
pub fn panel(ui: &mut egui::Ui, editor: &ChemStructEditor, out: &mut Vec<Command>) {
    if let Some(frame) = editor.selected_layout() {
        frame_settings(ui, frame, out);
    } else if editor.can_add_layout() {
        caption(ui, t!("layout_panel.create"));
        ui.horizontal_wrapped(|ui| {
            for kind in LayoutKind::ALL {
                if ui
                    .add(Button::new(kind_name(kind)).icon(kind_icon(kind)))
                    .clicked()
                {
                    out.push(Command::AddLayout(kind));
                }
            }
        });
    } else {
        ui.weak(t!("layout_panel.hint"));
    }
}

/// One of `all` to choose, each with its label and what it does (on hover), wrapping where the
/// panel is too narrow. The one clicked, unless it is `current`.
fn choice<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    current: T,
    all: impl IntoIterator<Item = (T, &'static str, &'static str)>,
) -> Option<T> {
    let mut clicked = None;
    ui.horizontal_wrapped(|ui| {
        for (value, label, tip) in all {
            let mut response = ui.selectable_label(current == value, label);
            if !tip.is_empty() {
                response = response.on_hover_text(tip);
            }
            if response.clicked() && current != value {
                clicked = Some(value);
            }
        }
    });
    clicked
}

fn frame_settings(ui: &mut egui::Ui, frame: &LayoutFrame, out: &mut Vec<Command>) {
    let mut change = |change: LayoutChange, by: Change| {
        out.push(by.command(Command::Layout(frame.id, change)));
    };

    caption(ui, t!("layout_panel.frame"));
    let kinds = LayoutKind::ALL.map(|kind| (kind, kind_name(kind), ""));
    if let Some(kind) = choice(ui, frame.kind, kinds) {
        change(LayoutChange::Kind(kind), Change::STEP);
    }

    if frame.kind == LayoutKind::Grid {
        caption(ui, t!("layout_panel.grid_mode"));
        let modes = GridMode::ALL.map(|mode| match mode {
            GridMode::Rows => (
                mode,
                t!("layout_panel.mode.rows"),
                t!("layout_panel.mode.rows_tip"),
            ),
            GridMode::Columns => (
                mode,
                t!("layout_panel.mode.columns"),
                t!("layout_panel.mode.columns_tip"),
            ),
            GridMode::Both => (
                mode,
                t!("layout_panel.mode.both"),
                t!("layout_panel.mode.both_tip"),
            ),
        });
        if let Some(mode) = choice(ui, frame.grid_mode, modes) {
            change(LayoutChange::GridMode(mode), Change::STEP);
        }
        ui.horizontal(|ui| {
            ui.label(t!("layout_panel.columns"));
            let mut columns = frame.columns;
            let field = egui::DragValue::new(&mut columns)
                .range(1..=MAX_COLUMNS.max(frame.columns))
                .speed(0.05);
            if ui.add(field).changed() {
                change(LayoutChange::Columns(columns), Change::by_press(ui));
            }
        });
    }

    let across = frame.uses_align(0);
    let down = frame.uses_align(1);
    if across || down {
        caption(ui, t!("layout_panel.align"));
    }
    if across {
        let all = Align::ALL.map(|align| match align {
            Align::Start => (align, t!("layout_panel.align_to.left"), ""),
            Align::Center => (align, t!("layout_panel.align_to.center"), ""),
            Align::End => (align, t!("layout_panel.align_to.right"), ""),
        });
        if let Some(align) = ui.push_id("x", |ui| choice(ui, frame.align_x, all)).inner {
            change(LayoutChange::AlignX(align), Change::STEP);
        }
    }
    if down {
        let all = Align::ALL.map(|align| match align {
            Align::Start => (align, t!("layout_panel.align_to.top"), ""),
            Align::Center => (align, t!("layout_panel.align_to.middle"), ""),
            Align::End => (align, t!("layout_panel.align_to.bottom"), ""),
        });
        if let Some(align) = ui.push_id("y", |ui| choice(ui, frame.align_y, all)).inner {
            change(LayoutChange::AlignY(align), Change::STEP);
        }
    }

    caption(ui, t!("layout_panel.spacing"));
    let spacings = Spacing::ALL.map(|spacing| match spacing {
        Spacing::Gap => (
            spacing,
            t!("layout_panel.even.gap"),
            t!("layout_panel.even.gap_tip"),
        ),
        Spacing::Centroid => (
            spacing,
            t!("layout_panel.even.centroid"),
            t!("layout_panel.even.centroid_tip"),
        ),
        Spacing::Visual => (
            spacing,
            t!("layout_panel.even.visual"),
            t!("layout_panel.even.visual_tip"),
        ),
        Spacing::BoxCenter => (
            spacing,
            t!("layout_panel.even.box_center"),
            t!("layout_panel.even.box_center_tip"),
        ),
    });
    let axes = [(0, t!("layout_panel.across")), (1, t!("layout_panel.down"))];
    for (axis, name) in axes.into_iter().filter(|a| frame.uses_spacing(a.0)) {
        if frame.kind == LayoutKind::Grid {
            ui.label(name);
        }
        let clicked = ui.push_id(("spacing", axis), |ui| {
            choice(ui, frame.spacing(axis), spacings)
        });
        if let Some(spacing) = clicked.inner {
            let to = if axis == 0 {
                LayoutChange::SpacingX(spacing)
            } else {
                LayoutChange::SpacingY(spacing)
            };
            change(to, Change::STEP);
        }
    }
    // Between points evenly spaced, it is between the nearest two alone.
    let by_gap = |axis| !frame.uses_spacing(axis) || frame.spacing(axis) == Spacing::Gap;
    let label = if by_gap(0) && by_gap(1) {
        t!("layout_panel.gap")
    } else {
        t!("layout_panel.least_gap")
    };
    let mut gap = super::hover_slider::round(frame.gap * PT_PER_UNIT, 1);
    let range = LayoutFrame::GAP_RANGE;
    ui.horizontal_wrapped(|ui| {
        ui.label(label);
        let (_, changed) = HoverSlider::new(
            label,
            &mut gap,
            *range.start() * PT_PER_UNIT..=*range.end() * PT_PER_UNIT,
        )
        .slider_range(0.0..=60.0)
        .decimals(1)
        .suffix(" pt")
        .width(FIELD)
        .show(ui);
        if let Some(by) = changed {
            change(LayoutChange::Gap(gap / PT_PER_UNIT), by);
        }
    });

    ui.add_space(10.0);
    if ui
        .add(Button::new(t!("layout_panel.release")))
        .on_hover_text(t!("layout_panel.release_tip"))
        .clicked()
    {
        out.push(Command::ReleaseLayout(frame.id));
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use chembuider_rs::BondOrder;

    use super::*;
    use crate::ui::appearance::tests::Harness;
    use crate::ui::live;
    use crate::ui::panel::SIZES;

    /// `n` chains of unlike lengths, side by side; one atom of each.
    pub fn chains(editor: &mut ChemStructEditor, n: usize) -> Vec<u32> {
        let mol = &mut editor.molecule;
        let mut x = -5.0;
        (0..n)
            .map(|k| {
                let mut last = mol.add_atom("C".to_owned(), [x, 0.3 * k as f32], 0);
                let first = last;
                for i in 0..=k % 3 {
                    x += 1.3;
                    let y = 0.3 * k as f32 + if i % 2 == 0 { 0.75 } else { 0.0 };
                    let next = mol.add_atom("C".to_owned(), [x, y], 0);
                    mol.add_bond(last, next, BondOrder::Single);
                    last = next;
                }
                x += 2.0 + 0.5 * k as f32;
                first
            })
            .collect()
    }

    /// `n` chains in a frame of `kind`, selected.
    pub fn framed(n: usize, kind: LayoutKind) -> (ChemStructEditor, u32) {
        let mut editor = ChemStructEditor::default();
        editor.selected_atoms = chains(&mut editor, n).into_iter().collect();
        let id = editor.add_layout(kind).unwrap();
        (editor, id)
    }

    /// One frame of the panel at its least width, which it has to fit in.
    fn show(h: &mut Harness, editor: &ChemStructEditor) -> Vec<Command> {
        let mut out = Vec::new();
        h.frame(Vec::new(), |ui| in_panel(ui, editor, &mut out));
        out
    }

    fn in_panel(ui: &mut egui::Ui, editor: &ChemStructEditor, out: &mut Vec<Command>) {
        // The least width inside the frame's margins.
        let width = SIZES.start() - 24.0;
        ui.set_max_width(width);
        panel(ui, editor, out);
        assert!(ui.min_rect().width() <= width + 0.5, "{}", ui.min_rect());
    }

    fn click(h: &mut Harness, editor: &ChemStructEditor, label: &str) -> Vec<Command> {
        let mut out = Vec::new();
        show(h, editor);
        h.click(label, |ui| in_panel(ui, editor, &mut out));
        out
    }

    /// Click the `n`th of the widgets labelled `label`.
    fn click_nth(
        h: &mut Harness,
        editor: &ChemStructEditor,
        label: &str,
        n: usize,
    ) -> Vec<Command> {
        let mut out = Vec::new();
        show(h, editor);
        let at = h.all_pos(label)[n];
        h.click_at(at, egui::PointerButton::Primary, |ui| {
            in_panel(ui, editor, &mut out)
        });
        out
    }

    fn has(h: &Harness, label: &str) -> bool {
        h.labels().iter().any(|l| l == label)
    }

    /// The columns field has the grid's own count, which follows what is in the grid: one past
    /// what the field can give is left alone, and one the grid has no use for comes down.
    #[test]
    fn the_columns_follow_the_grid() {
        let (mut editor, id) = framed(MAX_COLUMNS as usize + 2, LayoutKind::Grid);
        editor.edit_layout(id, |f| f.columns = MAX_COLUMNS + 2);
        assert_eq!(editor.selected_layout().unwrap().columns, MAX_COLUMNS + 2);
        let mut h = Harness::new();
        for _ in 0..3 {
            assert_eq!(show(&mut h, &editor), []);
        }

        let (mut editor, id) = framed(5, LayoutKind::Grid);
        for (asked, columns) in [(4, 4), (9, 5), (1, 1), (2, 2)] {
            editor.edit_layout(id, |f| LayoutChange::Columns(asked).apply(f));
            assert_eq!(editor.selected_layout().unwrap().columns, columns);
        }
    }

    /// Nothing selected: the hint. Structures: the kinds of frame. A frame: its settings.
    #[test]
    fn the_tab_shows_what_the_selection_can_do() {
        let mut h = Harness::new();
        let mut editor = ChemStructEditor::default();
        let ids = chains(&mut editor, 3);
        show(&mut h, &editor);
        assert!(has(&h, t!("layout_panel.hint")));

        editor.selected_atoms.insert(ids[0]);
        show(&mut h, &editor);
        assert!(!has(&h, t!("layout_panel.hint")));
        for kind in LayoutKind::ALL {
            assert_eq!(
                click(&mut h, &editor, kind_name(kind)),
                [Command::AddLayout(kind)]
            );
        }

        let (editor, id) = framed(3, LayoutKind::Row);
        show(&mut h, &editor);
        assert!(!has(&h, t!("layout_panel.columns")), "a row has no columns");
        assert!(has(&h, t!("layout_panel.align_to.top")));
        assert!(!has(&h, t!("layout_panel.align_to.left")));
        assert_eq!(
            click(&mut h, &editor, t!("layout_panel.release")),
            [Command::ReleaseLayout(id)]
        );
    }

    /// Every setting reaches the frame, in one undo step, and the tab fits in the panel at its
    /// narrowest, whatever the frame.
    #[test]
    fn each_setting_is_one_step_of_the_frame() {
        let mut h = Harness::new();
        let (mut editor, id) = framed(5, LayoutKind::Row);
        type Holds = fn(&LayoutFrame) -> bool;
        let steps: [(&str, Holds); 11] = [
            (t!("layout_panel.even.visual"), |f| {
                f.spacing_x == Spacing::Visual
            }),
            (t!("layout_panel.even.gap"), |f| f.spacing_x == Spacing::Gap),
            (t!("layout_panel.kind.grid"), |f| f.kind == LayoutKind::Grid),
            (t!("layout_panel.mode.columns"), |f| {
                f.grid_mode == GridMode::Columns
            }),
            (t!("layout_panel.mode.both"), |f| {
                f.grid_mode == GridMode::Both
            }),
            (t!("layout_panel.align_to.left"), |f| {
                f.align_x == Align::Start
            }),
            (t!("layout_panel.align_to.bottom"), |f| {
                f.align_y == Align::End
            }),
            (t!("layout_panel.even.centroid"), |f| {
                f.spacing_x == Spacing::Centroid
            }),
            (t!("layout_panel.even.box_center"), |f| {
                f.spacing_x == Spacing::BoxCenter && f.spacing_y == Spacing::Gap
            }),
            (t!("layout_panel.kind.column"), |f| {
                f.kind == LayoutKind::Column && f.spacing_x == Spacing::BoxCenter
            }),
            (t!("layout_panel.even.centroid"), |f| {
                f.spacing_y == Spacing::Centroid && f.spacing_x == Spacing::BoxCenter
            }),
        ];
        for (label, holds) in steps {
            let out = click(&mut h, &editor, label);
            let [Command::Layout(of, change)] = out[..] else {
                panic!("{label}: {out:?}")
            };
            assert_eq!(of, id);
            let before = (editor.molecule.clone(), editor.undo_stack.len());
            assert_eq!(
                run(&mut editor, id, change),
                t!("layout_panel.status.changed")
            );
            assert!(holds(editor.molecule.layout_by_id(id).unwrap()), "{label}");
            assert_eq!(editor.undo_stack.len(), before.1 + 1, "{label}");
            assert!(editor.undo_stack.back() == Some(&before.0));
            assert_eq!(
                run(&mut editor, id, change),
                t!("layout_panel.status.unchanged")
            );
            assert!(editor.selected_layout().is_some(), "still selected");
            show(&mut h, &editor);
        }
    }

    /// A row and a column have one choice of what is evenly spaced, for their axis; a grid one for
    /// each, a step each. In a full grid, an axis spaced by its points has nothing to align, and
    /// the other still has.
    #[test]
    fn a_grid_is_spaced_by_each_axis_alone() {
        let mut h = Harness::new();
        for kind in [LayoutKind::Row, LayoutKind::Column] {
            let (editor, _) = framed(4, kind);
            show(&mut h, &editor);
            assert_eq!(h.all_pos(t!("layout_panel.even.gap")).len(), 1);
            assert!(!has(&h, t!("layout_panel.across")) && !has(&h, t!("layout_panel.down")));
        }
        let (mut editor, id) = framed(5, LayoutKind::Grid);
        let names = |s: Spacing| match s {
            Spacing::Gap => t!("layout_panel.even.gap"),
            Spacing::Centroid => t!("layout_panel.even.centroid"),
            Spacing::Visual => t!("layout_panel.even.visual"),
            Spacing::BoxCenter => t!("layout_panel.even.box_center"),
        };
        for mode in GridMode::ALL {
            editor.edit_layout(id, |f| {
                (f.grid_mode, f.spacing_x, f.spacing_y) = (mode, Spacing::Gap, Spacing::Gap);
            });
            for (axis, to) in [
                (0, Spacing::Visual),
                (1, Spacing::Centroid),
                (0, Spacing::Gap),
                (1, Spacing::BoxCenter),
            ] {
                show(&mut h, &editor);
                assert!(has(&h, t!("layout_panel.across")) && has(&h, t!("layout_panel.down")));
                let was = editor.molecule.layout_by_id(id).unwrap().spacing(1 - axis);
                let out = click_nth(&mut h, &editor, names(to), axis);
                let [Command::Layout(_, change)] = out[..] else {
                    panic!("{out:?}")
                };
                let before = (editor.molecule.clone(), editor.undo_stack.len());
                run(&mut editor, id, change);
                assert_eq!(editor.undo_stack.len(), before.1 + 1);
                assert!(editor.undo_stack.back() == Some(&before.0));
                let frame = editor.molecule.layout_by_id(id).unwrap();
                assert_eq!((frame.spacing(axis), frame.spacing(1 - axis)), (to, was));

                let aligned = |axis| mode != GridMode::Both || frame.spacing(axis) == Spacing::Gap;
                let (across, down) = (aligned(0), aligned(1));
                show(&mut h, &editor);
                assert_eq!(
                    has(&h, t!("layout_panel.align_to.left")),
                    across,
                    "{mode:?}"
                );
                assert_eq!(has(&h, t!("layout_panel.align_to.top")), down, "{mode:?}");
                assert_eq!(has(&h, t!("layout_panel.align")), across || down);
            }
        }
    }

    /// The gap dragged is one undo step, though the frame is laid out at each value; and so is a
    /// line width dragged, which moves the structures in a frame.
    #[test]
    fn a_drag_is_one_step_in_a_frame() {
        let (mut editor, id) = framed(3, LayoutKind::Row);
        let ctx = egui::Context::default();
        let frame = |editor: &mut ChemStructEditor| {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                editor.show(ui);
            });
            output.textures_delta.clear();
        };
        frame(&mut editor);
        let mut step = None;
        let drag = |n: u64| live::Gesture::of_field(egui::Id::unique(n), 0.0);

        let before = editor.molecule.clone();
        for k in 1..8 {
            let command = Command::Layout(id, LayoutChange::Gap(1.0 + 0.5 * k as f32));
            live::run(&mut editor, &mut step, drag(1), &command);
            frame(&mut editor);
        }
        assert_eq!(editor.undo_stack.len(), 2);
        assert_eq!(editor.molecule.layout_by_id(id).unwrap().gap, 4.5);
        assert!(editor.undo());
        assert!(editor.molecule == before);

        // An element's label is as wide as its text: here bold, then not, then bold again.
        let atom = editor.molecule.atoms[0].id;
        editor.molecule.atom_by_id_mut(atom).unwrap().element = "Br".to_owned();
        editor.selected_atoms.insert(atom);
        frame(&mut editor);
        let steps = editor.undo_stack.len();
        for k in 0..5 {
            let bold = super::super::design_panel::DesignChange::Bold(k % 2 == 0);
            live::run(&mut editor, &mut step, drag(2), &Command::Design(bold));
            frame(&mut editor);
        }
        assert_eq!(editor.undo_stack.len(), steps + 1);
    }
}
