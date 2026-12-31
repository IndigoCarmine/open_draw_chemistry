//! The window's panels. Each draws itself and reports what the user asked for as
//! [`Command`]s, which [`crate::app::OpenDrawApp`] carries out after the frame's UI is built —
//! so a panel never needs the whole app mutably while it is being drawn.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::assembly::AssemblyExport;
use crate::io::Export;
use crate::three_d::{Export3d, ForceField, Solvation};

pub mod appearance;
pub mod assembly;
pub mod background;
pub mod button;
pub mod canvas_tools;
pub mod color_edit;
pub mod compare;
pub mod conformer;
pub mod design_panel;
pub mod designs;
pub mod dimer;
pub mod eyedropper;
pub mod format_bar;
pub mod fragments;
pub mod glide;
pub mod hover_slider;
pub mod icons;
pub mod interactions;
pub mod layout_panel;
pub mod live;
pub mod look_picker;
pub mod mechanism_preview;
pub mod menu;
pub mod online_row;
pub mod page_objects;
pub mod palette;
pub mod panel;
pub mod periodic_table;
pub mod properties;
pub mod scan;
pub mod smiles_row;
pub mod status;
pub mod tabs;
pub mod text_format;
pub mod thermo_row;
pub mod update;
pub mod view3d;
pub mod viewport3d;

/// The state of the panels of the searches run on the 3D model, kept while the app runs (not
/// saved): the パラメータスキャン tab of the 3D panel (also the assembly panel's), and its
/// 配座探索 tab, which also runs the ２量体 search.
#[derive(Debug, Default)]
pub struct Searches {
    pub scan: scan::ScanPanel,
    pub conformers: conformer::ConformerPanel,
    pub dimers: dimer::DimerPanel,
}

/// What the window's central area shows: the 2D drawing, the 3D model or the molecular
/// assembly, one at a time. The right panel follows it (2D 構造 for the drawing, 3D 編集 for the
/// model, 集合体 for the assembly; see [`panel`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Hash)]
#[serde(from = "SavedViewMode")]
pub enum ViewMode {
    #[default]
    TwoD,
    ThreeD,
    Assembly,
}

/// A view mode as saved by any version: the 2D＋3D split view that once existed (`Split`), and
/// anything else unknown, opens the drawing.
#[derive(Deserialize)]
enum SavedViewMode {
    ThreeD,
    Assembly,
    #[serde(other)]
    Other,
}

impl From<SavedViewMode> for ViewMode {
    fn from(saved: SavedViewMode) -> Self {
        match saved {
            SavedViewMode::ThreeD => ViewMode::ThreeD,
            SavedViewMode::Assembly => ViewMode::Assembly,
            SavedViewMode::Other => ViewMode::TwoD,
        }
    }
}

impl ViewMode {
    pub const ALL: [ViewMode; 3] = [ViewMode::TwoD, ViewMode::ThreeD, ViewMode::Assembly];

    pub fn label(self) -> &'static str {
        match self {
            ViewMode::TwoD => "2D",
            ViewMode::ThreeD => "3D",
            ViewMode::Assembly => t!("view.assembly"),
        }
    }

    pub fn is_3d(self) -> bool {
        self == ViewMode::ThreeD
    }

    pub fn is_assembly(self) -> bool {
        self == ViewMode::Assembly
    }

    /// Whether the drawing (and its tool palette) is shown.
    pub fn is_drawing(self) -> bool {
        self == ViewMode::TwoD
    }

    /// Whether `command` acts on what this view shows. The drawing's own commands (paste, and
    /// the 構造, 書式 and 反応 menus' items, tools included) would change the hidden drawing
    /// from the 3D or assembly view, so they do not apply there: the menus grey them out and
    /// [`crate::app`] ignores them. Copy copies what the view shows: the drawing, the 3D view
    /// or the assembly view.
    pub fn applies(self, command: &Command) -> bool {
        match command {
            Command::SetStyle3d(_)
            | Command::SetLook3d(_)
            | Command::SetOutline(_)
            | Command::SetBackground3d(_) => !self.is_drawing(),
            // A 書式 command made in the middle of a gesture applies where the command does.
            Command::Live(_, command) => self.applies(command),
            Command::Paste
            | Command::Cut
            | Command::ToggleCleanup
            | Command::Straighten(_)
            | Command::CopyIupacName
            | Command::InsertIupacName
            | Command::NameStructure(_)
            | Command::PlaceLabel(..)
            | Command::InsertLabel(_)
            | Command::LabelToStructure(_)
            | Command::RotateSelection
            | Command::FlipSelection
            | Command::Rotate3dTool
            | Command::AddLayout(_)
            | Command::Layout(..)
            | Command::ReleaseLayout(_)
            | Command::LayoutTab
            | Command::Bracket(_)
            | Command::BracketShape(_)
            | Command::ArrowTool(_)
            | Command::ShapeTool(_)
            | Command::Objects(_)
            | Command::TextTool
            | Command::PeriodicTable
            | Command::CurlyTool(_)
            | Command::FlipCurlyArrows
            | Command::ResetCurlyArrows
            | Command::ApplyMechanism
            | Command::ToggleMechanism
            | Command::ArrangeScheme
            | Command::AlignReactions
            | Command::PlaceOnArrow(_)
            | Command::TakeOffArrow
            | Command::ArrowGap(_)
            | Command::InsertReactionTable
            | Command::FillRing(_)
            | Command::ClearRingFill
            | Command::LineColor(_)
            | Command::LineWidth(_)
            | Command::TextColor(_)
            | Command::Shadow(_)
            | Command::ApplyDesign(_)
            | Command::ApplyLineStyle(_)
            | Command::ApplyColorStyle(_)
            | Command::Design(_)
            | Command::TextFormat(_) => self.is_drawing(),
            _ => true,
        }
    }
}

/// A change of the UI scale ([`Command::UiZoom`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiZoom {
    /// Ctrl++ (or Ctrl+=): a tenth larger.
    In,
    /// Ctrl+-: a tenth smaller.
    Out,
    /// 100%: no zoom on top of the system's scale.
    Reset,
}

impl UiZoom {
    /// The range the UI scale is kept to (a remembered one too), so that it stays usable.
    pub const RANGE: std::ops::RangeInclusive<f32> = 0.5..=4.0;

    /// The UI scale after this change from `zoom`: a tenth up or down, rounded to tenths as
    /// egui's own keyboard zoom stepped and kept to [`UiZoom::RANGE`], or 100%.
    pub fn after(self, zoom: f32) -> f32 {
        let step = match self {
            UiZoom::Reset => return 1.0,
            UiZoom::In => 0.1,
            UiZoom::Out => -0.1,
        };
        (((zoom + step) * 10.0).round() / 10.0).clamp(*Self::RANGE.start(), *Self::RANGE.end())
    }

    /// Whether this change would change the UI scale `zoom` (the menu greys it out if not).
    pub fn changes(self, zoom: f32) -> bool {
        self.after(zoom) != zoom
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    New,
    Open,
    OpenPath(PathBuf),
    /// Save the active document; in the assembly view, its assembly, as
    /// [`Command::AssemblySave`] does.
    Save,
    SaveAs,
    Export(Export),
    /// Close the tab at this index (asks first when it has unsaved changes).
    CloseTab(usize),
    CloseActive,
    SelectTab(usize),
    Quit,
    Undo,
    Redo,
    Copy,
    /// 切り取り: copy the drawing's selection, then delete it (one undo step).
    Cut,
    Paste,
    /// 全体表示: fit the drawing to the canvas, or in the 3D and assembly views frame the whole
    /// model (the camera's reset).
    FitView,
    /// Start or stop the drawing's cleanup; only in the drawing (ignored in the other views).
    ToggleCleanup,
    /// Which bond of each structure a clean-up makes level or upright.
    Straighten(chembuider_rs::molecule::Straighten),
    /// Show the 3D model (in the 3D view) or the assembly (in the assembly view) in this style.
    SetStyle3d(viewport3d::Style3d),
    /// Draw the 3D model (in the 3D view) or the assembly (in the assembly view) in this look:
    /// the standard renderer, a presentation look, the schematic or the sketch.
    SetLook3d(viewport3d::ViewLook),
    /// Check or clear the 輪郭線 checkbox of the look the 3D model (in the 3D view) or the
    /// assembly (in the assembly view) is drawn in: lines on or off.
    SetOutline(bool),
    /// Give the 3D viewer (in the 3D view) or the assembly viewer (in the assembly view) this
    /// background colour, straight RGB, in any look (`None`: the look's own). Only the screen:
    /// pictures saved or copied keep a transparent background.
    SetBackground3d(Option<[u8; 3]>),
    /// IUPAC 名をコピー: copy the name of the selected structures (or the whole drawing).
    CopyIupacName,
    /// IUPAC 名をテキストとして挿入: put that name on the page under the structures.
    InsertIupacName,
    ToggleProperties,
    /// Turn the update check at startup on or off.
    ToggleUpdateCheck,
    /// オンラインで調べる: let the 解析 panel send structures to NCI for their names, or no more.
    ToggleOnlineLookup,
    /// Make the whole UI larger or smaller by a step, or put it back to 100% (egui's zoom
    /// factor, on top of the system's scale).
    UiZoom(UiZoom),
    SetView(ViewMode),
    /// Show the UI in this language (and remember the choice).
    SetLanguage(crate::i18n::Lang),
    /// 配座を保ったまま2Dへ: write the active document's 3D model, as the 3D view shows it, into
    /// its drawing as a structure turned in 3D, and show the drawing.
    ConformationTo2d,
    /// Generate the active document's 3D model from its drawing (again: the same molecule
    /// as the current model when that is part of the drawing).
    Generate3d,
    /// Make or let go of segments of the active document's 3D model (one undoable step).
    Segments(crate::three_d::segments::Action),
    /// 3D化: generate the 3D model of the molecules holding these atoms (the whole drawing
    /// for `None`) and show it in the 3D view.
    Make3d(Option<Vec<u32>>),
    /// Minimise the active document's 3D model further.
    Optimize3d,
    /// Give up the generation or optimisation running, leaving the model as it was.
    Cancel3d,
    Export3d(Export3d),
    /// Save the 3D view as a picture with a transparent background (PNG).
    Export3dImage,
    /// Copy the 3D view: on Windows an OLE object (its picture with a transparent background,
    /// the model as MOL2) that Office embeds and that opens here again for editing; elsewhere
    /// the picture.
    Copy3d,
    /// The force field the active document's next generation or optimisation uses.
    SetForceField(ForceField),
    /// The solvent the active document's next generation or optimisation screens MMFF's
    /// charges by.
    SetSolvation(Solvation),
    About,
    /// Open the 断片の管理 window.
    ManageFragments,
    /// 回転…: open the editor's angle box, which turns the selection by the angle typed.
    RotateSelection,
    /// 結合を軸に反転: mirror the selection in the one bond that joins it to the rest.
    FlipSelection,
    /// 3D 回転: switch the active document's editor to the 3D rotation tool, with which a
    /// drag turns the selection (or the structure dragged) in space, as in ChemDraw.
    Rotate3dTool,
    /// Switch the active document's editor to the arrow tool of this kind.
    ArrowTool(chembuider_rs::molecule::ArrowKind),
    /// Switch the active document's editor to the tool that draws this arrow, symbol, shape or
    /// orbital ([`page_objects`]).
    ShapeTool(chembuider_rs::molecule::ShapeKind),
    /// Change the arrows, curly arrows, shapes or texts selected on the page.
    Objects(page_objects::Change),
    /// Open the box for the conditions of the arrow selected, just drawn, or alone on the page; where
    /// none is meant, switch the active document's editor to the text tool.
    TextTool,
    /// 周期表: open the palette's periodic table, from which the element picked becomes the one
    /// the bond tool places, as when it is opened from the palette (see
    /// [`palette::periodic_table_popup`]).
    PeriodicTable,
    /// Switch the active document's editor to the curly arrow tool of this kind.
    CurlyTool(chembuider_rs::molecule::CurlyKind),
    /// 巻き矢印を反転: make the selected curly arrows bend the other way.
    FlipCurlyArrows,
    /// 自動の形に戻す: give the selected curly arrows back their automatic shape.
    ResetCurlyArrows,
    /// 巻き矢印の提案を適用: put the suggested mechanism of the selected reaction arrows in the
    /// drawing.
    ApplyMechanism,
    /// 巻き矢印を自動で提案: show such suggestions while a reaction arrow is selected, or stop.
    ToggleMechanism,
    /// 分子集合体を作成: start the active document's assembly from its 3D model (when it has
    /// no monomer yet) and show the assembly view.
    CreateAssembly,
    /// Add a monomer to the active assembly from a 3D file the user picks.
    AssemblyAddFile,
    /// Write the active assembly to a file the user picks.
    AssemblyExport(AssemblyExport),
    /// Save the assembly view as a picture with a transparent background (PNG).
    AssemblyImage,
    /// Save the active assembly as `.odasm`, or open one into it.
    AssemblySave,
    AssemblyOpen,
    /// 反応式に組み立てる: put the selected structures (or all) in a row with "+" and an arrow, and
    /// a reaction table under them ([`crate::scheme`]).
    ArrangeScheme,
    /// Turn the structures of the reactions drawn to lie alike.
    AlignReactions,
    /// ラベルを付ける: open the text box for the name of the selected structure, else of that of
    /// this atom (the one right-clicked on).
    NameStructure(Option<u32>),
    /// ラベルを置く: put a label of this named structure on the page, there or in view.
    PlaceLabel(u32, Option<[f32; 2]>),
    /// Put a label of this named structure into the open text, over what is selected.
    InsertLabel(u32),
    /// 構造に戻す: put the structures that the selected labels, else this one, stand for in their
    /// places.
    LabelToStructure(Option<u32>),
    /// Place the selection over or under an arrow, where it stays.
    PlaceOnArrow(chembuider_rs::molecule::ArrowSide),
    /// Have the selection, or all that is on the selected arrow, be on it no more.
    TakeOffArrow,
    /// How far from an arrow what is placed on it is, in points: what is there, and what comes.
    ArrowGap(f32),
    /// Put a reaction (stoichiometry) table under the active document's reaction.
    InsertReactionTable,
    /// 枠に並べる: put the selected structures in a row, a column or a grid.
    AddLayout(chembuider_rs::molecule::LayoutKind),
    /// Change this layout frame in the 配置 tab ([`layout_panel`]).
    Layout(u32, layout_panel::LayoutChange),
    /// 枠を解除: remove this layout frame and leave what is in it where it is.
    ReleaseLayout(u32),
    /// Show the 配置 tab in the right panel, if that is open: a layout frame was clicked.
    LayoutTab,
    /// 括弧で囲む: put polymer / repeating-unit brackets of this usage around the selected
    /// atoms (or give the selected brackets this usage).
    Bracket(chembuider_rs::molecule::BracketUsage),
    /// Give the selected brackets this shape.
    BracketShape(chembuider_rs::molecule::BracketShape),
    /// Open the パラメータスキャン window.
    OpenScan,
    /// Open the 配座探索 (conformational search) window.
    OpenConformers,
    /// ソフトコア最適化: build the active document's 3D model up by soft-core λ-continuation.
    SoftCore3d,
    /// The same of the active assembly; the result opens as a new document.
    SoftCoreAssembly,
    /// Stop the active document's soft-core build.
    CancelSoftCore,
    /// Start pushing the active document's 3D model as the panel is set (外力最適化: see
    /// [`crate::push`]).
    StartPush,
    /// Stop the push: the model stays as it has got.
    StopPush,
    /// 環を塗りつぶす: fill the rings of the selection with this colour (straight RGBA).
    FillRing([u8; 4]),
    /// 塗りつぶしを解除: remove the ring fills of the selection.
    ClearRingFill,
    /// Give the selected bonds this line colour (`None`: the style's).
    LineColor(Option<[u8; 4]>),
    /// Give the selected bonds lines this wide, in points (`None`: the style's width).
    LineWidth(Option<f32>),
    /// Give the selected atom labels and texts this colour (`None`: the style's).
    TextColor(Option<[u8; 4]>),
    /// Give the structures the selection touches (or every structure) this drop shadow, or
    /// none.
    Shadow(Option<chembuider_rs::molecule::Shadow>),
    /// デザイン: give the structures the selection touches (or every structure) the preset
    /// design of this id ([`chembuider_rs::molecule::design::PresetDesign::id`]).
    ApplyDesign(&'static str),
    /// 線のスタイル: give the structures the selection touches (or every structure) this line
    /// style; their colours and widths stay.
    ApplyLineStyle(chembuider_rs::molecule::LineStyle),
    /// 配色: give the structures the selection touches (or every structure) the colour style of
    /// this id ([`chembuider_rs::molecule::design::ColorStyle::id`]); their line styles stay.
    ApplyColorStyle(&'static str),
    /// A change made in the right panel's デザイン tab to the structures the selection touches
    /// (or every structure).
    Design(design_panel::DesignChange),
    /// Format what the text controls apply to (see [`text_format`]).
    TextFormat(chembuider_rs::widget::text_format::FormatChange),
    /// A 書式 command made in the middle of a gesture (a drag, typing in a field): the
    /// commands of one gesture make one undo step together (see [`live`]).
    Live(live::Gesture, Box<Command>),
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Every key the app's views and windows take, with every modifier, and a name for each:
    /// `Cmd` is macOS's, and `Ctrl` alone what Ctrl is there.
    pub(crate) fn chords() -> Vec<(String, egui::Modifiers, egui::Key)> {
        use egui::{Key, Modifiers};
        let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
        let cmd = Modifiers::MAC_CMD | Modifiers::COMMAND;
        let shift = Modifiers::SHIFT;
        let held = [
            ("", Modifiers::NONE),
            ("shift ", shift),
            ("alt ", Modifiers::ALT),
            ("ctrl ", ctrl),
            ("ctrl shift ", ctrl | shift),
            ("ctrl alt ", ctrl | Modifiers::ALT),
            ("cmd ", cmd),
            ("cmd shift ", cmd | shift),
            ("mac ctrl ", Modifiers::CTRL),
        ];
        let keys = [
            Key::Z,
            Key::Y,
            Key::Escape,
            Key::Delete,
            Key::Backspace,
            Key::M,
            Key::S,
            Key::N,
            Key::O,
            Key::W,
            Key::Num0,
            Key::Plus,
            Key::Equals,
            Key::Minus,
        ];
        let mut chords = Vec::new();
        for (name, modifiers) in held {
            for key in keys {
                chords.push((format!("{name}{key:?}"), modifiers, key));
            }
        }
        chords
    }

    /// `key` pressed with `modifiers` and let go, in frames that run `ui`: what it returns for
    /// each of them.
    pub(crate) fn key_script(
        modifiers: egui::Modifiers,
        key: egui::Key,
        mut ui: impl FnMut(&mut egui::Ui) -> String,
    ) -> Vec<String> {
        let ctx = egui::Context::default();
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let script = chembuider_rs::feel::Script::at(screen.center())
            .hold(modifiers)
            .key(key)
            .wait(2);
        let mut states = Vec::new();
        for raw in script.play(screen) {
            let mut state = String::new();
            ctx.run_ui(raw, |root| state = ui(root))
                .textures_delta
                .clear();
            states.push(state);
        }
        states
    }

    /// The 2D＋3D split view is gone: a saved `Split` (or any mode this version does not know)
    /// loads as the drawing, and the modes that remain round-trip.
    #[test]
    fn a_saved_split_view_or_unknown_mode_loads_as_2d() {
        for (saved, expected) in [
            ("Split", ViewMode::TwoD),
            ("SomethingNewer", ViewMode::TwoD),
            ("TwoD", ViewMode::TwoD),
            ("ThreeD", ViewMode::ThreeD),
            ("Assembly", ViewMode::Assembly),
        ] {
            let mode: ViewMode = serde_json::from_str(&format!("\"{saved}\""))
                .unwrap_or_else(|e| panic!("{saved} did not load: {e}"));
            assert_eq!(mode, expected, "{saved}");
        }
        for mode in ViewMode::ALL {
            let text = serde_json::to_string(&mode).unwrap();
            assert_eq!(serde_json::from_str::<ViewMode>(&text).unwrap(), mode);
        }
    }
}
