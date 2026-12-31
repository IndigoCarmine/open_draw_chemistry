//! Arrows of every kind, symbols and shapes on the page: the menus that pick what to draw
//! ([`tool_menu`], one per [`Group`]), and the items that change what is selected ([`items`]), in
//! the menu bar's 書式 menu and the canvas's right-click menu. Texts are aligned from there and
//! from the toolbar ([`align_items`]).
//!
//! What can be drawn, and what a change does, is the editor's (`chembuider_rs::molecule`'s
//! `PageShape`, and the `ChemStructEditor` methods [`run`] calls). Every change is one undo step.

use chembuider_rs::molecule::{
    ArrowKind, ArrowShape, BracketShape, CurlyEnd, CurlyKind, OrbitalKind, PageObject, ShapeFill,
    ShapeKind, SymbolKind, TextAlign,
};
use chembuider_rs::{AnyArrow, ChemStructEditor, Tool};

use super::Command;
use super::format_bar::Value;
use crate::widgets::icons::Icon;

/// The menus of what can be drawn on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    /// The arrows that are neither a reaction's nor curly.
    Arrows,
    Symbols,
    Shapes,
    Orbitals,
}

impl Group {
    pub const ALL: [Group; 4] = [
        Group::Arrows,
        Group::Symbols,
        Group::Shapes,
        Group::Orbitals,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Group::Arrows => t!("palette.tool.more_arrows"),
            Group::Symbols => t!("palette.tool.symbols"),
            Group::Shapes => t!("palette.tool.shapes"),
            Group::Orbitals => t!("palette.tool.orbitals"),
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Group::Arrows => Icon::MoreArrows,
            Group::Symbols => Icon::Symbols,
            Group::Shapes => Icon::Shapes,
            Group::Orbitals => Icon::Orbitals,
        }
    }

    /// What it offers, in order.
    pub fn kinds(self) -> Vec<ShapeKind> {
        match self {
            Group::Arrows => ArrowShape::ALL.map(ShapeKind::Arrow).into(),
            Group::Symbols => SymbolKind::ALL.map(ShapeKind::Symbol).into(),
            Group::Orbitals => OrbitalKind::ALL.map(ShapeKind::Orbital).into(),
            Group::Shapes => vec![
                ShapeKind::Line,
                ShapeKind::Arc,
                ShapeKind::Curve,
                ShapeKind::Rectangle,
                ShapeKind::RoundedRectangle,
                ShapeKind::Ellipse,
                ShapeKind::Circle,
                ShapeKind::Brackets(BracketShape::Square),
                ShapeKind::Brackets(BracketShape::Round),
                ShapeKind::Brackets(BracketShape::Curly),
                ShapeKind::TlcPlate,
            ],
        }
    }

    /// Whether the editor's tool draws one of these.
    pub fn is_on(self, tool: &Tool) -> bool {
        matches!(tool, Tool::Shape(kind) if self.kinds().contains(kind))
    }
}

/// The name of `kind`: its menu item, and the tool in the status bar.
pub fn kind_name(kind: ShapeKind) -> &'static str {
    match kind {
        ShapeKind::Arrow(shape) => arrow_name(AnyArrow::Shape(shape)),
        ShapeKind::Symbol(symbol) => match symbol {
            SymbolKind::LonePair => t!("shape.symbol.lone_pair"),
            SymbolKind::LonePairBar => t!("shape.symbol.lone_pair_bar"),
            SymbolKind::Electron => t!("shape.symbol.electron"),
            SymbolKind::RadicalCation => t!("shape.symbol.radical_cation"),
            SymbolKind::RadicalAnion => t!("shape.symbol.radical_anion"),
            SymbolKind::CirclePlus => t!("shape.symbol.circle_plus"),
            SymbolKind::CircleMinus => t!("shape.symbol.circle_minus"),
            SymbolKind::Plus => t!("shape.symbol.plus"),
            SymbolKind::Minus => t!("shape.symbol.minus"),
            SymbolKind::Dagger => t!("shape.symbol.dagger"),
            SymbolKind::DoubleDagger => t!("shape.symbol.double_dagger"),
            SymbolKind::Racemic => t!("shape.symbol.racemic"),
            SymbolKind::Absolute => t!("shape.symbol.absolute"),
            SymbolKind::Relative => t!("shape.symbol.relative"),
        },
        ShapeKind::Orbital(orbital) => match orbital {
            OrbitalKind::S => t!("shape.orbital.s"),
            OrbitalKind::Oval => t!("shape.orbital.oval"),
            OrbitalKind::Lobe => t!("shape.orbital.lobe"),
            OrbitalKind::P => t!("shape.orbital.p"),
            OrbitalKind::HybridPlus => t!("shape.orbital.hybrid_plus"),
            OrbitalKind::HybridMinus => t!("shape.orbital.hybrid_minus"),
            OrbitalKind::Dz2Plus => t!("shape.orbital.dz2_plus"),
            OrbitalKind::Dz2Minus => t!("shape.orbital.dz2_minus"),
            OrbitalKind::Dxy => t!("shape.orbital.dxy"),
        },
        ShapeKind::Line => t!("shape.kind.line"),
        ShapeKind::Arc => t!("shape.kind.arc"),
        ShapeKind::Curve => t!("shape.kind.curve"),
        ShapeKind::Rectangle => t!("shape.kind.rectangle"),
        ShapeKind::RoundedRectangle => t!("shape.kind.rounded_rectangle"),
        ShapeKind::Ellipse => t!("shape.kind.ellipse"),
        ShapeKind::Circle => t!("shape.kind.circle"),
        ShapeKind::TlcPlate => t!("shape.kind.tlc_plate"),
        ShapeKind::Brackets(BracketShape::Square) => t!("shape.kind.brackets_square"),
        ShapeKind::Brackets(BracketShape::Round) => t!("shape.kind.brackets_round"),
        ShapeKind::Brackets(BracketShape::Curly) => t!("shape.kind.brackets_curly"),
    }
}

/// The arrows a selected one can be made, in the order the menu lists them.
const ARROWS: [AnyArrow; 8] = [
    AnyArrow::Page(ArrowKind::Reaction),
    AnyArrow::Page(ArrowKind::Equilibrium),
    AnyArrow::Shape(ArrowShape::Resonance),
    AnyArrow::Shape(ArrowShape::Retrosynthetic),
    AnyArrow::Shape(ArrowShape::Hollow),
    AnyArrow::Shape(ArrowShape::Crossed),
    AnyArrow::Shape(ArrowShape::Struck),
    AnyArrow::Shape(ArrowShape::Arc),
];

fn arrow_name(arrow: AnyArrow) -> &'static str {
    match arrow {
        AnyArrow::Page(ArrowKind::Reaction) => t!("palette.tool.reaction_arrow"),
        AnyArrow::Page(ArrowKind::Equilibrium) => t!("palette.tool.equilibrium_arrow"),
        AnyArrow::Shape(ArrowShape::Resonance) => t!("shape.arrow.resonance"),
        AnyArrow::Shape(ArrowShape::Retrosynthetic) => t!("shape.arrow.retrosynthetic"),
        AnyArrow::Shape(ArrowShape::Hollow) => t!("shape.arrow.hollow"),
        AnyArrow::Shape(ArrowShape::Crossed) => t!("shape.arrow.crossed"),
        AnyArrow::Shape(ArrowShape::Struck) => t!("shape.arrow.struck"),
        AnyArrow::Shape(ArrowShape::Arc) => t!("shape.arrow.arc"),
    }
}

/// The items of `group`, `current` (the editor's tool) marked. Returns whether one was chosen.
pub fn tool_menu(
    ui: &mut egui::Ui,
    group: Group,
    current: Option<&Tool>,
    out: &mut Vec<Command>,
) -> bool {
    let mut chosen = false;
    for kind in group.kinds() {
        let on = current == Some(&Tool::Shape(kind));
        if ui
            .add(egui::Button::selectable(on, kind_name(kind)))
            .clicked()
        {
            out.push(Command::ShapeTool(kind));
            chosen = true;
        }
    }
    chosen
}

/// How the tool that draws `kind` is used, for the status bar.
pub fn drawing_hint(kind: ShapeKind) -> &'static str {
    match kind {
        ShapeKind::Symbol(symbol) if symbol.is_for_an_atom() => t!("objects.drawing_hint_symbol"),
        ShapeKind::Curve | ShapeKind::TlcPlate => t!("objects.drawing_hint_points"),
        _ => t!("objects.drawing_hint"),
    }
}

/// A change of the selected page objects ([`Command::Objects`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Change {
    /// 矢印の種類: make the selected arrows this kind.
    Arrow(AnyArrow),
    /// The lines of the selected arrows, curly arrows and shapes.
    Dashed(bool),
    Bold(bool),
    Fill(ShapeFill),
    /// The selected shapes in front of the structures, or behind them.
    Stack(bool),
    /// The selected curves closed, or open.
    Closed(bool),
    /// One lane more on the selected TLC plates, or one less.
    Lanes(bool),
    /// The selected curly arrows move a pair, or one electron.
    Curly(CurlyKind),
    /// The dots of the lone pair the selected curly arrows start from.
    CurlyDots(bool),
    /// The text being typed, or the selected ones, and new ones from then on.
    Align(TextAlign),
}

/// Do `change` in `editor`. The status bar message.
pub fn run(editor: &mut ChemStructEditor, change: Change) -> &'static str {
    let changed = match change {
        Change::Arrow(kind) => editor.set_selected_arrows(kind),
        Change::Dashed(on) => editor.set_selected_lines(Some(on), None),
        Change::Bold(on) => editor.set_selected_lines(None, Some(on)),
        Change::Fill(fill) => editor.set_selected_shape_fill(fill),
        Change::Stack(over) => editor.stack_selected_shapes(over),
        Change::Closed(closed) => editor.set_selected_curves_closed(closed),
        Change::Lanes(more) => editor.change_selected_lanes(more),
        Change::Curly(kind) => editor.set_selected_curly_kind(kind),
        Change::CurlyDots(on) => editor.set_selected_curly_dots(on),
        Change::Align(align) => {
            if !editor.set_text_align(align) {
                return t!("objects.align_new");
            }
            true
        }
    };
    if changed {
        t!("objects.changed")
    } else {
        t!("objects.unchanged")
    }
}

/// What the selection has of these objects, each value over all of them (`None` where nothing
/// selected has it), for the menus and the toolbar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Chosen {
    pub arrow: Option<Value<AnyArrow>>,
    pub dashed: Option<Value<bool>>,
    pub bold: Option<Value<bool>>,
    pub fill: Option<Value<ShapeFill>>,
    /// Whether shapes are selected.
    pub shapes: bool,
    pub closed: Option<Value<bool>>,
    /// Whether TLC plates are.
    pub plates: bool,
    pub curly: Option<Value<CurlyKind>>,
    /// Of the curly arrows that start from a lone pair.
    pub dots: Option<Value<bool>>,
    /// Of the text being typed, the selected texts, or new ones.
    pub align: Value<TextAlign>,
    /// Whether texts are selected or one is being typed.
    pub texts: bool,
}

impl Default for Chosen {
    /// Of an empty page.
    fn default() -> Self {
        Self {
            arrow: None,
            dashed: None,
            bold: None,
            fill: None,
            shapes: false,
            closed: None,
            plates: false,
            curly: None,
            dots: None,
            align: Value::Same(TextAlign::Left),
            texts: false,
        }
    }
}

impl Chosen {
    pub fn of(editor: &ChemStructEditor) -> Self {
        let chosen = || {
            let objects = editor.molecule.objects.iter();
            objects.filter(|o| editor.selected_objects.contains(&o.id()))
        };
        let shapes = || editor.selected_shapes();
        let curly = || chosen().filter_map(PageObject::as_curly);
        let typing = editor.text_edit.is_some();
        let aligned = Value::of(
            chosen()
                .filter_map(PageObject::as_text)
                .map(|text| text.align),
        );
        Self {
            arrow: Value::of(editor.selected_arrows()),
            dashed: Value::of(editor.selected_lines().map(|l| l.dashed)),
            bold: Value::of(editor.selected_lines().map(|l| l.bold)),
            fill: Value::of(shapes().filter_map(|s| s.fill())),
            shapes: shapes().next().is_some(),
            closed: Value::of(shapes().filter_map(|s| s.closed())),
            plates: shapes().any(|s| s.lanes().is_some()),
            curly: Value::of(curly().map(|c| c.kind)),
            dots: Value::of(
                curly()
                    .filter(|c| matches!(c.from, CurlyEnd::Atom(_)))
                    .map(|c| c.dots),
            ),
            align: aligned
                .filter(|_| !typing)
                .unwrap_or(Value::Same(editor.text_align())),
            texts: typing || aligned.is_some(),
        }
    }
}

/// The items that change the selected objects, each greyed out where nothing selected takes it.
pub fn items(ui: &mut egui::Ui, chosen: Option<Chosen>, out: &mut Vec<Command>) {
    let mut push = |change: Change| out.push(Command::Objects(change));
    let c = chosen.as_ref();
    ui.add_enabled_ui(c.is_some_and(|c| c.arrow.is_some()), |ui| {
        ui.menu_button(t!("objects.arrow_kind"), |ui| {
            let now = c.and_then(|c| c.arrow);
            for arrow in ARROWS {
                choice(ui, now, arrow, arrow_name(arrow), &mut || {
                    push(Change::Arrow(arrow))
                });
            }
        });
    });
    ui.add_enabled_ui(c.is_some_and(|c| c.dashed.is_some()), |ui| {
        ui.menu_button(t!("objects.line"), |ui| {
            if let Some(on) = check(ui, c.and_then(|c| c.dashed), t!("objects.dashed")) {
                push(Change::Dashed(on));
            }
            if let Some(on) = check(ui, c.and_then(|c| c.bold), t!("objects.bold")) {
                push(Change::Bold(on));
            }
        });
    });
    ui.add_enabled_ui(c.is_some_and(|c| c.fill.is_some()), |ui| {
        ui.menu_button(t!("objects.fill"), |ui| {
            for (fill, name) in [
                (ShapeFill::None, t!("objects.fill_none")),
                (ShapeFill::Shaded, t!("objects.fill_shaded")),
                (ShapeFill::Solid, t!("objects.fill_solid")),
            ] {
                choice(ui, c.and_then(|c| c.fill), fill, name, &mut || {
                    push(Change::Fill(fill))
                });
            }
        });
    });
    ui.add_enabled_ui(c.is_some_and(|c| c.shapes), |ui| {
        for (over, name) in [(true, t!("objects.front")), (false, t!("objects.back"))] {
            if ui.button(name).clicked() {
                push(Change::Stack(over));
                ui.close();
            }
        }
    });
    // What only one kind of shape has is shown with one selected.
    if let Some(on) = c
        .and_then(|c| c.closed)
        .and_then(|now| check(ui, Some(now), t!("objects.closed")))
    {
        push(Change::Closed(on));
        ui.close();
    }
    if c.is_some_and(|c| c.plates) {
        for (more, name) in [
            (true, t!("objects.add_lane")),
            (false, t!("objects.remove_lane")),
        ] {
            if ui.button(name).clicked() {
                push(Change::Lanes(more));
                ui.close();
            }
        }
    }
    curly_menu(ui, chosen, out);
    ui.add_enabled_ui(c.is_some_and(|c| c.texts), |ui| {
        ui.menu_button(t!("objects.align"), |ui| {
            if let Some(c) = c {
                align_items(ui, c.align, out);
            }
        });
    });
}

/// 巻き矢印の設定: two electrons or one, and the lone pair's dots, of the selected curly arrows.
pub fn curly_menu(ui: &mut egui::Ui, chosen: Option<Chosen>, out: &mut Vec<Command>) {
    let c = chosen.as_ref();
    ui.add_enabled_ui(c.is_some_and(|c| c.curly.is_some()), |ui| {
        ui.menu_button(t!("objects.curly"), |ui| {
            for (kind, name) in [
                (CurlyKind::Pair, t!("objects.curly_pair")),
                (CurlyKind::Single, t!("objects.curly_single")),
            ] {
                choice(ui, c.and_then(|c| c.curly), kind, name, &mut || {
                    out.push(Command::Objects(Change::Curly(kind)))
                });
            }
            ui.separator();
            // Only one that starts from an atom has them.
            let dots = c.and_then(|c| c.dots);
            ui.add_enabled_ui(dots.is_some(), |ui| {
                if let Some(on) = check(ui, dots, t!("objects.curly_dots")) {
                    out.push(Command::Objects(Change::CurlyDots(on)));
                }
            });
        });
    });
}

/// A menu item for `value`, marked when all of the selection has it.
fn choice<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    now: Option<Value<T>>,
    value: T,
    name: &str,
    chosen: &mut dyn FnMut(),
) {
    if ui
        .add(egui::Button::selectable(
            now == Some(Value::Same(value)),
            name,
        ))
        .clicked()
    {
        chosen();
        ui.close();
    }
}

/// A checkbox for `now`, half-checked where it is mixed: what it was clicked to be.
fn check(ui: &mut egui::Ui, now: Option<Value<bool>>, name: &str) -> Option<bool> {
    let mut on = now == Some(Value::Same(true));
    let mixed = now == Some(Value::Mixed);
    ui.add(egui::Checkbox::new(&mut on, name).indeterminate(mixed))
        .clicked()
        // Of a mixed selection all are switched on.
        .then_some(on || mixed)
}

fn alignments() -> [(TextAlign, Icon, &'static str); 3] {
    [
        (TextAlign::Left, Icon::AlignLeft, t!("objects.align_left")),
        (
            TextAlign::Center,
            Icon::AlignCenter,
            t!("objects.align_center"),
        ),
        (
            TextAlign::Right,
            Icon::AlignRight,
            t!("objects.align_right"),
        ),
    ]
}

/// The icon of `align`: of the left one where the texts differ.
pub fn align_icon(align: Value<TextAlign>) -> Icon {
    alignments()
        .into_iter()
        .find(|(to, ..)| align == Value::Same(*to))
        .map_or(Icon::AlignLeft, |(_, icon, _)| icon)
}

/// The three alignments, `now` marked: in the menus and behind the toolbar's button.
pub fn align_items(ui: &mut egui::Ui, now: Value<TextAlign>, out: &mut Vec<Command>) {
    for (align, _, name) in alignments() {
        choice(ui, Some(now), align, name, &mut || {
            out.push(Command::Objects(Change::Align(align)))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chembuider_rs::BondOrder;
    use chembuider_rs::molecule::{BracketUsage, CurlyArrow, PageShape};

    /// Everything the issue asked to be drawable is offered, once, with a name of its own.
    #[test]
    fn every_kind_is_offered_once_and_named() {
        let all: Vec<ShapeKind> = Group::ALL.into_iter().flat_map(Group::kinds).collect();
        assert_eq!(all.len(), 6 + 14 + 11 + 9);
        let names: std::collections::HashSet<&str> = all.iter().map(|k| kind_name(*k)).collect();
        assert_eq!(names.len(), all.len());
        for kind in all {
            let on = Group::ALL
                .into_iter()
                .filter(|g| g.is_on(&Tool::Shape(kind)))
                .count();
            assert_eq!(on, 1, "{kind:?}");
        }
        assert_eq!(super::super::palette::BRACKET_USAGES, BracketUsage::ALL);
    }

    fn select(editor: &mut ChemStructEditor, ids: &[u32]) {
        editor.selected_objects = ids.iter().copied().collect();
    }

    #[test]
    fn the_selected_arrows_are_changed() {
        let mut editor = ChemStructEditor::default();
        assert_eq!(
            run(&mut editor, Change::Dashed(true)),
            t!("objects.unchanged")
        );
        let id = editor
            .molecule
            .add_arrow([0.0, 0.0], [4.0, 0.0], ArrowKind::Reaction);
        select(&mut editor, &[id]);
        for change in [
            Change::Dashed(true),
            Change::Bold(true),
            Change::Arrow(AnyArrow::Shape(ArrowShape::Resonance)),
        ] {
            assert_eq!(
                run(&mut editor, change),
                t!("objects.changed"),
                "{change:?}"
            );
        }
        let chosen = Chosen::of(&editor);
        assert_eq!(
            chosen.arrow,
            Some(Value::Same(AnyArrow::Shape(ArrowShape::Resonance)))
        );
        assert_eq!(
            (chosen.dashed, chosen.bold),
            (Some(Value::Same(true)), Some(Value::Same(true)))
        );
        assert!(chosen.shapes && chosen.fill.is_none() && chosen.curly.is_none());
        assert_eq!(
            run(&mut editor, Change::Lanes(true)),
            t!("objects.unchanged")
        );
    }

    #[test]
    fn a_curly_arrow_is_switched_and_its_dots_are_hidden() {
        let mut editor = ChemStructEditor::default();
        let m = &mut editor.molecule;
        let o = m.add_atom("O".into(), [0.0, 0.0], -1);
        let c = m.add_atom("C".into(), [3.0, 0.0], 0);
        let h = m.add_atom("C".into(), [4.5, 0.0], 0);
        let bond = m.add_bond(c, h, BondOrder::Single);
        let pair = m.add_curly_arrow(CurlyArrow::new(
            CurlyEnd::Atom(o),
            CurlyEnd::Atom(c),
            CurlyKind::Pair,
        ));
        let of_bond = m.add_curly_arrow(CurlyArrow::new(
            CurlyEnd::Bond { bond, onto: h },
            CurlyEnd::Atom(o),
            CurlyKind::Pair,
        ));
        // One from a bond has no lone pair to show.
        select(&mut editor, &[of_bond]);
        assert_eq!(Chosen::of(&editor).dots, None);
        select(&mut editor, &[pair, of_bond]);
        assert_eq!(Chosen::of(&editor).dots, Some(Value::Same(true)));
        assert_eq!(
            run(&mut editor, Change::CurlyDots(false)),
            t!("objects.changed")
        );
        assert_eq!(
            run(&mut editor, Change::Curly(CurlyKind::Single)),
            t!("objects.changed")
        );
        let chosen = Chosen::of(&editor);
        assert_eq!(chosen.dots, Some(Value::Same(false)));
        assert_eq!(chosen.curly, Some(Value::Same(CurlyKind::Single)));
    }

    #[test]
    fn shapes_are_filled_stacked_closed_and_given_lanes() {
        let mut editor = ChemStructEditor::default();
        let mut add = |kind| {
            let shape = PageShape::new(kind, [0.0, 0.0], [4.0, 4.0], &editor.molecule);
            editor.molecule.push_object(PageObject::Shape(shape))
        };
        let (rectangle, curve, plate) = (
            add(ShapeKind::Rectangle),
            add(ShapeKind::Curve),
            add(ShapeKind::TlcPlate),
        );
        select(&mut editor, &[rectangle, curve, plate]);
        for change in [
            Change::Fill(ShapeFill::Solid),
            Change::Stack(true),
            Change::Closed(true),
            Change::Lanes(true),
        ] {
            assert_eq!(
                run(&mut editor, change),
                t!("objects.changed"),
                "{change:?}"
            );
        }
        let chosen = Chosen::of(&editor);
        assert_eq!(chosen.fill, Some(Value::Same(ShapeFill::Solid)));
        assert_eq!(chosen.closed, Some(Value::Same(true)));
        assert!(chosen.plates && editor.selected_shapes().all(|s| s.is_over()));
    }

    #[test]
    fn texts_are_aligned_and_so_are_new_ones() {
        let mut editor = ChemStructEditor::default();
        let id = editor.molecule.add_text([0.0, 0.0], "THF");
        select(&mut editor, &[id]);
        let right = Change::Align(TextAlign::Right);
        assert_eq!(run(&mut editor, right), t!("objects.changed"));
        assert_eq!(Chosen::of(&editor).align, Value::Same(TextAlign::Right));
        select(&mut editor, &[]);
        let center = Change::Align(TextAlign::Center);
        assert_eq!(run(&mut editor, center), t!("objects.align_new"));
        assert_eq!(editor.new_text_align, TextAlign::Center);
        let text = editor.molecule.object_by_id(id).unwrap();
        assert_eq!(text.as_text().unwrap().align, TextAlign::Right);
    }
}
