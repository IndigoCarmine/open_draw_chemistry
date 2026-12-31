//! The menu bar and the toolbar under it.

use std::path::PathBuf;

use egui::vec2;

use super::appearance::{self, Appearance};
use super::format_bar::{self, FormatState};
use super::hover_slider::HoverSlider;
use super::text_format::TextFormatBar;
use super::viewport3d::{Style3d, ViewLook};
use super::{Command, UiZoom, ViewMode};
use crate::export::Subject;
use crate::i18n::{Lang, keys};
use crate::theme;
use crate::three_d::Task;
use crate::three_d::to_2d::Refusal;
use crate::widgets::button::{Button, Press, RunButton};
use crate::widgets::icons::{self, Frame, Icon};

/// What the menus need to know about the app to grey out or tick their items.
pub struct MenuState<'a> {
    pub has_document: bool,
    /// 切り取り has something to cut: the drawing is shown with something selected.
    pub can_cut: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    /// The undo and redo buttons' tips when they should say more than 元に戻す / やり直し: in
    /// the 3D view, the hand edit of the model they would take back or do again.
    pub undo_tip: Option<String>,
    pub redo_tip: Option<String>,
    pub cleaning: bool,
    /// The drawing has a selection that can be turned (two atoms or more).
    pub can_rotate: bool,
    /// The drawing's editor, for what is worked out only once a menu is open.
    pub editor: Option<&'a chembuider_rs::ChemStructEditor>,
    /// The drawing's selection can be flipped: exactly one bond leaves it.
    pub can_flip: bool,
    pub show_properties: bool,
    /// The update check at startup is on.
    pub check_updates: bool,
    /// The structures analysed are looked up online.
    pub online_lookup: bool,
    /// Curly arrows are suggested for the reactions drawn.
    pub suggest_mechanism: bool,
    pub straighten: chembuider_rs::molecule::Straighten,
    /// Something is selected that could be placed on an arrow.
    pub can_place_on_arrow: bool,
    /// Something of the selection is on an arrow, or the arrow selected has something on it.
    pub on_arrow: bool,
    /// How far from an arrow what is placed on it is, in points.
    pub arrow_gap: f32,
    pub view: ViewMode,
    pub recent: &'a [PathBuf],
    /// The 3D work running, whose button and menu item cancel it meanwhile.
    pub running_3d: Option<Task>,
    /// A 3D model can be generated now: there is a document and no 3D work is running.
    pub can_generate_3d: bool,
    /// There is a 3D model to optimise, and no work running.
    pub can_optimize_3d: bool,
    /// The constraints 構造最適化 would keep (its tip says so when there are any).
    pub optimize_constraints: usize,
    /// The 3D model can be built by soft-core λ-continuation now: two molecules or more, and
    /// nothing running.
    pub can_softcore_3d: bool,
    pub has_model_3d: bool,
    /// Why each of [`Subject::ALL`] cannot be exported now and what to do first, or `None` when
    /// it can.
    pub export_refusals: [Option<&'static str>; Subject::ALL.len()],
    /// The assembly has no crystal, so a CIF file is not among its formats.
    pub no_crystal: bool,
    /// Why the 3D model cannot be written into the drawing now (配座を保ったまま2Dへ), or `None`
    /// when it can: it was generated from the drawing, which has not changed since.
    pub to_2d_refusal: Option<Refusal>,
    /// 全体表示 has something to frame: the drawing, or the model or assembly the view shows.
    pub can_fit: bool,
    /// The view shows a model or an assembly that can be saved as a picture.
    pub can_save_image: bool,
    /// How the 3D view (or, in the assembly view, the assembly) is drawn.
    pub style_3d: Style3d,
    /// The look (renderer and preset) the 3D view (or the assembly) is drawn in.
    pub look_3d: ViewLook,
    /// The 輪郭線 checkbox of the look the 3D view (or, in the assembly view, the assembly) is
    /// drawn in.
    pub outline_3d: bool,
    /// There is a document whose assembly can be started or shown.
    pub can_create_assembly: bool,
    /// The UI language, ticked in the language menu.
    pub language: Lang,
    /// What the 書式 menu acts on; `None` without a document.
    pub selection: Option<appearance::Selection>,
    /// What the toolbar's format section shows; `None` without a document.
    pub format: Option<FormatState>,
}

impl MenuState<'_> {
    fn export_refusal(&self, subject: Subject) -> Option<&'static str> {
        let row = Subject::ALL.iter().position(|&s| s == subject);
        row.and_then(|row| self.export_refusals[row])
    }

    /// The 3D model can be written into the drawing now (see [`MenuState::to_2d_refusal`]).
    pub fn can_conformation_to_2d(&self) -> bool {
        self.to_2d_refusal.is_none()
    }

    /// The 3D menu's item that starts `task`: its label, whether it is enabled and its
    /// command, `start` as it is or, while the task runs, the one that cancels it.
    fn job_item<'l>(
        &self,
        task: Task,
        start: (&'l str, bool, Command),
    ) -> (&'l str, bool, Command) {
        if self.running_3d == Some(task) {
            (t!("common.cancel"), true, Command::Cancel3d)
        } else {
            start
        }
    }
}

/// The languages to choose from, each by its own name, the current one ticked: the 表示 menu's
/// submenu and the toolbar's globe button both show this list.
pub fn language_list(ui: &mut egui::Ui, current: Lang, out: &mut Vec<Command>) {
    for lang in Lang::ALL {
        if ui
            .radio(lang == current, lang.native_name())
            .on_hover_text(lang.code())
            .clicked()
        {
            out.push(Command::SetLanguage(lang));
            ui.close();
        }
    }
}

/// The toolbar's globe button, which opens [`language_list`]: an icon rather than a word, so
/// it can be found whatever language the UI is in.
pub fn language_button(ui: &mut egui::Ui, current: Lang, out: &mut Vec<Command>) {
    let tip = format!("{} — {}", t!("language.tooltip"), current.native_name());
    let response = icons::icon_button(
        ui,
        Icon::Globe,
        vec2(32.0, 32.0),
        Frame::Flat,
        false,
        true,
        &tip,
    );
    egui::Popup::menu(&response)
        .id(egui::Id::unique("odc_language_popup"))
        .show(|ui| language_list(ui, current, out));
}

pub fn menu_bar(
    ui: &mut egui::Ui,
    state: &MenuState<'_>,
    appearance: &mut Appearance,
    out: &mut Vec<Command>,
) {
    egui::MenuBar::new().ui(ui, |ui| {
        icons::brand(ui);
        ui.add_space(10.0);

        ui.menu_button(t!("menu.file.title"), |ui| {
            item(
                ui,
                state.view,
                t!("menu.file.new"),
                "Ctrl+N",
                true,
                Command::New,
                out,
            );
            item(
                ui,
                state.view,
                t!("menu.file.open"),
                "Ctrl+O",
                true,
                Command::Open,
                out,
            );
            let recent = ui.add_enabled_ui(!state.recent.is_empty(), |ui| {
                ui.menu_button(t!("menu.file.open_recent"), |ui| {
                    for path in state.recent {
                        if ui.button(path.display().to_string()).clicked() {
                            out.push(Command::OpenPath(path.clone()));
                            ui.close();
                        }
                    }
                });
            });
            recent
                .response
                .on_disabled_hover_text(t!("menu.file.needs.recent"));
            let no_document = (!state.has_document).then_some(t!("menu.file.needs.document"));
            ui.menu_button(t!("menu.file.import"), |ui| {
                for (label, tip, command) in [
                    (
                        t!("menu.file.import_monomer"),
                        t!("assembly.view.add_file_tip"),
                        Command::AssemblyAddFile,
                    ),
                    (
                        t!("menu.file.import_assembly"),
                        t!("menu.file.import_assembly_tip"),
                        Command::AssemblyOpen,
                    ),
                ] {
                    file_row(ui, label, "", no_document, command, out).on_hover_text(tip);
                }
            });
            ui.separator();
            for (label, shortcut, command) in [
                (t!("menu.file.save"), "Ctrl+S", Command::Save),
                (t!("menu.file.save_as"), "Ctrl+Shift+S", Command::SaveAs),
            ] {
                file_row(ui, label, shortcut, no_document, command, out);
            }
            ui.menu_button(t!("menu.file.export"), |ui| {
                file_row(
                    ui,
                    t!("menu.file.export_shown"),
                    "Ctrl+Shift+E",
                    state.export_refusal(Subject::shown_in(state.view)),
                    Command::ExportShown,
                    out,
                );
                ui.separator();
                for subject in Subject::ALL {
                    let refusal = state.export_refusal(subject);
                    let command = Command::Export(subject);
                    let row = file_row(ui, subject.label(), "", refusal, command, out);
                    if subject == Subject::Assembly && state.no_crystal {
                        row.on_hover_text(t!("assembly.export.needs_crystal"));
                    }
                }
            });
            ui.separator();
            file_row(
                ui,
                t!("menu.file.close"),
                "Ctrl+W",
                no_document,
                Command::CloseActive,
                out,
            );
            // Quitting from a menu is desktop-only; on web there is no window to close.
            if !cfg!(target_arch = "wasm32") {
                item(
                    ui,
                    state.view,
                    t!("menu.file.quit"),
                    "",
                    true,
                    Command::Quit,
                    out,
                );
            }
        });

        ui.menu_button(t!("menu.edit.title"), |ui| {
            item(
                ui,
                state.view,
                t!("menu.edit.undo"),
                "Ctrl+Z",
                state.can_undo,
                Command::Undo,
                out,
            );
            item(
                ui,
                state.view,
                t!("menu.edit.redo"),
                "Ctrl+Y",
                state.can_redo,
                Command::Redo,
                out,
            );
            ui.separator();
            // Copy copies the view shown: in the 3D and assembly views, their picture.
            let can_copy = if state.view.is_drawing() {
                state.has_document
            } else {
                state.can_save_image
            };
            item(
                ui,
                state.view,
                t!("menu.edit.cut"),
                "Ctrl+X",
                state.can_cut,
                Command::Cut,
                out,
            );
            item(
                ui,
                state.view,
                t!("menu.edit.copy"),
                "Ctrl+C",
                can_copy,
                Command::Copy,
                out,
            );
            item(
                ui,
                state.view,
                t!("menu.edit.paste"),
                "Ctrl+V",
                state.has_document,
                Command::Paste,
                out,
            );
        });

        ui.menu_button(t!("menu.view.title"), |ui| {
            item(
                ui,
                state.view,
                t!("menu.view.fit"),
                "Ctrl+0",
                state.can_fit,
                Command::FitView,
                out,
            );
            ui.separator();
            for view in ViewMode::ALL {
                if ui.radio(state.view == view, view.label()).clicked() {
                    out.push(Command::SetView(view));
                    ui.close();
                }
            }
            ui.separator();
            let mut show = state.show_properties;
            if ui
                .checkbox(&mut show, t!("menu.view.right_panel"))
                .clicked()
            {
                out.push(Command::ToggleProperties);
                ui.close();
            }
            ui.separator();
            // The whole UI's scale (Ctrl+0 is 全体表示's, above).
            let zoom = ui.ctx().zoom_factor();
            for (label, shortcut, change) in [
                (t!("menu.view.ui_larger"), "Ctrl++", UiZoom::In),
                (t!("menu.view.ui_smaller"), "Ctrl+-", UiZoom::Out),
                (t!("menu.view.ui_reset"), "", UiZoom::Reset),
            ] {
                let enabled = change.changes(zoom);
                item(
                    ui,
                    state.view,
                    label,
                    shortcut,
                    enabled,
                    Command::UiZoom(change),
                    out,
                );
            }
            ui.separator();
            egui::widgets::global_theme_preference_buttons(ui);
            ui.separator();
            ui.menu_button(t!("language.menu"), |ui| {
                language_list(ui, state.language, out);
            });
        });

        ui.menu_button(t!("menu.structure.title"), |ui| {
            let label = if state.cleaning {
                t!("menu.structure.stop_cleanup")
            } else {
                t!("menu.structure.cleanup")
            };
            // This menu's items, the 書式 and 反応 menus' and Paste are the drawing's: `item`
            // greys them out in the 3D and assembly views, where they would act on the hidden
            // drawing (`ViewMode::applies`).
            item(
                ui,
                state.view,
                label,
                "",
                state.has_document,
                Command::ToggleCleanup,
                out,
            );
            ui.add_enabled_ui(state.view.is_drawing(), |ui| {
                let menu = ui.menu_button(t!("menu.structure.straighten"), |ui| {
                    use chembuider_rs::molecule::Straighten;
                    for (way, label) in [
                        (Straighten::Level, t!("menu.structure.straighten_level")),
                        (Straighten::Upright, t!("menu.structure.straighten_upright")),
                        (Straighten::Off, t!("menu.structure.straighten_off")),
                    ] {
                        if ui.radio(way == state.straighten, label).clicked() {
                            out.push(Command::Straighten(way));
                            ui.close();
                        }
                    }
                });
                menu.response
                    .on_hover_text(t!("menu.structure.straighten_tip"));
            });
            ui.separator();
            item(
                ui,
                state.view,
                t!("menu.structure.copy_iupac"),
                "",
                state.has_document,
                Command::CopyIupacName,
                out,
            );
            item(
                ui,
                state.view,
                t!("menu.structure.insert_iupac"),
                "",
                state.has_document,
                Command::InsertIupacName,
                out,
            );
            let mut online = state.online_lookup;
            if ui
                .checkbox(&mut online, t!("menu.structure.online_lookup"))
                .on_hover_text(t!("online.row.ask"))
                .clicked()
            {
                out.push(Command::ToggleOnlineLookup);
                ui.close();
            }
            ui.separator();
            ui.add_enabled_ui(state.view.is_drawing(), |ui| {
                let labels = state
                    .editor
                    .map(|e| crate::ui::compound_items::Items::of(e, None, None));
                labels.unwrap_or_default().show(ui, out);
            });
            ui.separator();
            // The shortcut is the editor's own (chembuider-rs reads it on the canvas).
            item(
                ui,
                state.view,
                t!("menu.structure.rotate"),
                "Ctrl+R",
                state.can_rotate,
                Command::RotateSelection,
                out,
            );
            item(
                ui,
                state.view,
                t!("menu.structure.flip"),
                "Ctrl+Shift+F",
                state.can_flip,
                Command::FlipSelection,
                out,
            );
            // A tool, not a one-off command: Ctrl+4 is the editor's own shortcut for it.
            item(
                ui,
                state.view,
                t!("menu.structure.rotate_3d"),
                "Ctrl+4",
                state.has_document,
                Command::Rotate3dTool,
                out,
            );
            ui.separator();
            item(
                ui,
                state.view,
                t!("menu.structure.bracket_sru"),
                "",
                state.has_document,
                Command::Bracket(chembuider_rs::molecule::BracketUsage::Sru),
                out,
            );
            // Brackets and their shapes, which apply only in the drawing.
            ui.add_enabled_ui(state.has_document && state.view.is_drawing(), |ui| {
                ui.menu_button(t!("menu.structure.bracket_kind"), |ui| {
                    if super::palette::bracket_menu(ui, out) {
                        ui.close();
                    }
                });
                ui.separator();
                ui.menu_button(t!("menu.structure.add_shape"), |ui| {
                    for group in [
                        super::page_objects::Group::Symbols,
                        super::page_objects::Group::Shapes,
                        super::page_objects::Group::Orbitals,
                    ] {
                        ui.menu_button(group.name(), |ui| {
                            if super::page_objects::tool_menu(ui, group, None, out) {
                                ui.close();
                            }
                        });
                    }
                });
                ui.menu_button(t!("menu.structure.layout"), |ui| {
                    if super::layout_panel::menu(ui, out) {
                        ui.close();
                    }
                });
            });
        });

        ui.menu_button(t!("menu.format.title"), |ui| {
            // The drawing's formatting, which applies only in the drawing.
            ui.add_enabled_ui(state.view.is_drawing(), |ui| {
                appearance::items(ui, appearance, state.selection, out);
            });
        });

        ui.menu_button(t!("menu.reaction.title"), |ui| {
            use chembuider_rs::molecule::ArrowKind;
            for (label, command) in [
                (
                    t!("menu.reaction.add_arrow"),
                    Command::ArrowTool(ArrowKind::Reaction),
                ),
                (
                    t!("menu.reaction.add_equilibrium_arrow"),
                    Command::ArrowTool(ArrowKind::Equilibrium),
                ),
            ] {
                item(ui, state.view, label, "", state.has_document, command, out);
            }
            // With an arrow selected, just drawn or alone on the page, the box the key opens over one;
            // else the Text tool.
            item(
                ui,
                state.view,
                t!("menu.reaction.conditions_text"),
                "t",
                state.has_document,
                Command::TextTool,
                out,
            );
            ui.add_enabled_ui(state.has_document && state.view.is_drawing(), |ui| {
                let arrows = super::page_objects::Group::Arrows;
                ui.menu_button(arrows.name(), |ui| {
                    if super::page_objects::tool_menu(ui, arrows, None, out) {
                        ui.close();
                    }
                });
            });
            ui.separator();
            ui.add_enabled_ui(state.has_document && state.view.is_drawing(), |ui| {
                on_arrow_items(ui, state.can_place_on_arrow, state.on_arrow, out);
                appearance::submenu(ui, t!("menu.reaction.arrow_gap"), |ui| {
                    let mut gap = state.arrow_gap;
                    let range = chembuider_rs::molecule::on_arrow::ARROW_GAPS;
                    let label = t!("menu.reaction.arrow_gap");
                    let (_, change) = HoverSlider::new(label, &mut gap, range)
                        .slider_range(0.0..=30.0)
                        .decimals(1)
                        .suffix(" pt")
                        .tip(t!("menu.reaction.arrow_gap_tip"))
                        .show(ui);
                    if let Some(change) = change {
                        out.push(change.command(Command::ArrowGap(gap)));
                    }
                });
            });
            ui.separator();
            {
                use chembuider_rs::molecule::CurlyKind;
                for (label, command) in [
                    (
                        t!("menu.reaction.add_curly_arrow"),
                        Command::CurlyTool(CurlyKind::Pair),
                    ),
                    (
                        t!("menu.reaction.add_fishhook_arrow"),
                        Command::CurlyTool(CurlyKind::Single),
                    ),
                    (
                        t!("menu.reaction.flip_curly_arrow"),
                        Command::FlipCurlyArrows,
                    ),
                    (
                        t!("menu.reaction.reset_curly_arrow"),
                        Command::ResetCurlyArrows,
                    ),
                ] {
                    item(ui, state.view, label, "", state.has_document, command, out);
                }
                ui.add_enabled_ui(state.view.is_drawing(), |ui| {
                    let chosen = state.selection.map(|s| s.objects);
                    super::page_objects::curly_menu(ui, chosen, out);
                });
            }
            ui.separator();
            item(
                ui,
                state.view,
                t!("menu.reaction.apply_mechanism"),
                "Ctrl+Enter",
                state.has_document,
                Command::ApplyMechanism,
                out,
            );
            let mut suggest = state.suggest_mechanism;
            let applies = state.view.applies(&Command::ToggleMechanism);
            if ui
                .add_enabled(
                    applies,
                    egui::Checkbox::new(&mut suggest, t!("menu.reaction.suggest_mechanism")),
                )
                .clicked()
            {
                out.push(Command::ToggleMechanism);
                ui.close();
            }
            ui.separator();
            let of_scheme = [
                (
                    Command::ArrangeScheme,
                    t!("menu.reaction.arrange_scheme"),
                    t!("menu.reaction.arrange_scheme_tip"),
                ),
                (
                    Command::AlignReactions,
                    t!("menu.reaction.align"),
                    t!("menu.reaction.align_tip"),
                ),
            ];
            for (command, label, tip) in of_scheme {
                let applies = state.has_document && state.view.applies(&command);
                let button = ui.add_enabled(applies, egui::Button::new(label));
                if !button.on_hover_text(tip).clicked() {
                    continue;
                }
                out.push(command);
                ui.close();
            }
            item(
                ui,
                state.view,
                t!("menu.reaction.insert_table"),
                "",
                state.has_document,
                Command::InsertReactionTable,
                out,
            );
        });
        ui.menu_button("3D", |ui| {
            let generate = (
                t!("menu.three_d.generate"),
                state.can_generate_3d,
                Command::Generate3d,
            );
            let optimize = (
                t!("menu.three_d.optimize"),
                state.can_optimize_3d,
                Command::Optimize3d,
            );
            for (task, start) in [(Task::Generate, generate), (Task::Optimize, optimize)] {
                let (label, enabled, command) = state.job_item(task, start);
                item(ui, state.view, label, "", enabled, command, out);
            }
            item(
                ui,
                state.view,
                t!("menu.three_d.softcore"),
                "",
                state.can_softcore_3d,
                Command::SoftCore3d,
                out,
            );
            item(
                ui,
                state.view,
                t!("three_d.to_2d.menu"),
                "",
                state.can_conformation_to_2d(),
                Command::ConformationTo2d,
                out,
            );
            item(
                ui,
                state.view,
                t!("menu.three_d.parameter_scan"),
                "",
                state.has_document,
                Command::OpenScan,
                out,
            );
            item(
                ui,
                state.view,
                t!("menu.three_d.conformer_search"),
                "",
                state.has_document,
                Command::OpenConformers,
                out,
            );
            ui.separator();
            let button = egui::Button::new(t!("menu.three_d.create_assembly"));
            if ui
                .add_enabled(state.can_create_assembly, button)
                .on_hover_text(t!("menu.three_d.create_assembly_tip"))
                .clicked()
            {
                out.push(Command::CreateAssembly);
                ui.close();
            }
        });
        ui.menu_button(t!("menu.tools.title"), |ui| {
            item(
                ui,
                state.view,
                t!("menu.tools.periodic_table"),
                "",
                state.has_document,
                Command::PeriodicTable,
                out,
            );
            item(
                ui,
                state.view,
                t!("menu.tools.manage_fragments"),
                "",
                true,
                Command::ManageFragments,
                out,
            );
        });

        ui.menu_button(t!("menu.help.title"), |ui| {
            item(
                ui,
                state.view,
                t!("menu.help.about"),
                "",
                true,
                Command::About,
                out,
            );
            ui.separator();
            let mut check = state.check_updates;
            if ui
                .checkbox(&mut check, t!("menu.help.check_updates"))
                .clicked()
            {
                out.push(Command::ToggleUpdateCheck);
                ui.close();
            }
        });
    });
}

/// The toolbar: files, undo and the view's own controls ([`toolbar_items`]: with the drawing
/// cleanup and the format section, [`format_bar`]), and on the right the view switch and the
/// language. Returns where the format section is, when it is shown.
pub fn toolbar(
    ui: &mut egui::Ui,
    state: &MenuState<'_>,
    text_bar: &mut TextFormatBar,
    appearance: &mut Appearance,
    out: &mut Vec<Command>,
) -> Option<egui::Rect> {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        // The right end first, so the rest knows the width it has.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            view_switch(ui, state.view, out);
            language_button(ui, state.language, out);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                left_tools(ui, state, text_bar, appearance, out)
            })
            .inner
        })
        .inner
    })
    .inner
}

/// One of the toolbar's controls left of the language and view switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolItem {
    New,
    Open,
    Save,
    /// Undo and redo act on what the view shows: the drawing, the 3D model's edits, or the
    /// assembly.
    Undo,
    Redo,
    /// 全体表示: the drawing fitted to the canvas, or the whole model or assembly framed.
    Fit,
    /// The drawing's cleanup.
    Cleanup,
    /// How the 3D model or the assembly is drawn.
    Style,
    /// The look the 3D model or the assembly is drawn in, with the schematic's or the sketch's
    /// options beside it.
    Look,
    /// The atoms of the 3D model or the assembly outlined, or not.
    Outline,
    /// 構造最適化 of the 3D model.
    Optimize,
    /// 配座探索: the conformational search window, for the 3D model.
    Conformers,
    /// 配座を保ったまま2Dへ: the 3D model written into the drawing.
    ToTwoD,
    /// The 3D view or the assembly saved as a PNG.
    SaveImage,
    /// The drawing's format section ([`format_bar`]): last, as it folds into the width left.
    Format,
    Separator,
}

/// The toolbar's controls in `view`, in order. The drawing's own (cleanup, the format section)
/// are only in the drawing: in the other views they would act on the hidden drawing. There the
/// toolbar has the view's counterparts instead.
pub fn toolbar_items(view: ViewMode) -> &'static [ToolItem] {
    use ToolItem::*;
    match view {
        ViewMode::TwoD => &[
            New, Open, Save, Separator, Undo, Redo, Separator, Fit, Cleanup, Format,
        ],
        ViewMode::ThreeD => &[
            New, Open, Save, Separator, Undo, Redo, Separator, Fit, Style, Look, Outline,
            Separator, Optimize, Conformers, ToTwoD, SaveImage,
        ],
        ViewMode::Assembly => &[
            New, Open, Save, Separator, Undo, Redo, Separator, Fit, Style, Look, Outline,
            Separator, SaveImage,
        ],
    }
}

/// The button of a toolbar item that has an icon and a label. Those that start nothing that goes
/// on for a while never run.
fn labelled(item: ToolItem, state: &MenuState<'_>) -> Option<RunButton<'static>> {
    let button = |icon, label, enabled| Button::new(label).icon(icon).tall().enabled(enabled);
    let (icon, label, enabled) = match item {
        ToolItem::Cleanup => {
            return Some(
                button(Icon::Cleanup, t!("toolbar.cleanup"), state.has_document)
                    .stops(t!("toolbar.stop_cleanup"), state.cleaning),
            );
        }
        ToolItem::Optimize => {
            let optimize = t!("three_d.view.optimize");
            return Some(
                button(Icon::Optimize, optimize, state.can_optimize_3d).stops(
                    t!("common.cancel"),
                    state.running_3d == Some(Task::Optimize),
                ),
            );
        }
        ToolItem::Fit => (Icon::Fit, t!("toolbar.fit"), state.can_fit),
        ToolItem::Conformers => (
            Icon::Conformers,
            t!("three_d.view.conformer_search"),
            state.has_model_3d,
        ),
        ToolItem::ToTwoD => (
            Icon::To2D,
            t!("three_d.to_2d.menu"),
            state.can_conformation_to_2d(),
        ),
        ToolItem::SaveImage => (
            Icon::SaveImage,
            t!("toolbar.save_image"),
            state.can_save_image,
        ),
        _ => return None,
    };
    Some(button(icon, label, enabled).stops("", false))
}

/// How many of the buttons whose labels take up `rooms`, in order, keep them where the toolbar is
/// `excess` too wide with them all: the last ones lose theirs first.
fn labels_kept(rooms: &[f32], excess: f32) -> usize {
    let mut left = excess;
    let mut kept = rooms.len();
    while left > 0.0 && kept > 0 {
        kept -= 1;
        left -= rooms[kept];
    }
    kept
}

/// The toolbar's controls of [`toolbar_items`] for the view, and the format section after them
/// (where it is returned) in the drawing. Where they do not fit with the section folded away,
/// the last buttons show their icons alone. As the section does, it goes by the width they had
/// when last drawn.
fn left_tools(
    ui: &mut egui::Ui,
    state: &MenuState<'_>,
    text_bar: &mut TextFormatBar,
    appearance: &mut Appearance,
    out: &mut Vec<Command>,
) -> Option<egui::Rect> {
    let mut format = None;
    let size = vec2(32.0, 32.0);
    let tool = |ui: &mut egui::Ui, icon, enabled, tip: &str| {
        icons::icon_button(ui, icon, size, Frame::Flat, false, enabled, tip).clicked()
    };
    let available = ui.available_width();
    let rooms: Vec<f32> = toolbar_items(state.view)
        .iter()
        .filter_map(|&item| labelled(item, state))
        .map(|button| button.label_room(ui))
        .collect();
    let id = egui::Id::unique(("odc_toolbar_width", state.view));
    let full: Option<f32> = ui.data(|d| d.get_temp(id));
    let kept = labels_kept(&rooms, full.map_or(0.0, |full| full - available));
    let mut drawn = 0;
    let mut action = |ui: &mut egui::Ui, item| {
        let button = labelled(item, state).expect("a button with a label");
        drawn += 1;
        button.icon_only(drawn > kept).show(ui)
    };
    let drawing = state.view.is_drawing();
    for &item in toolbar_items(state.view) {
        let command = match item {
            ToolItem::New => tool(ui, Icon::New, true, &with_keys(t!("toolbar.new"), "Ctrl+N"))
                .then_some(Command::New),
            ToolItem::Open => tool(
                ui,
                Icon::Open,
                true,
                &with_keys(t!("toolbar.open"), "Ctrl+O"),
            )
            .then_some(Command::Open),
            ToolItem::Save => {
                let label = t!("toolbar.save");
                tool(
                    ui,
                    Icon::Save,
                    state.has_document,
                    &with_keys(label, "Ctrl+S"),
                )
                .then_some(Command::Save)
            }
            ToolItem::Undo => {
                let tip = state
                    .undo_tip
                    .clone()
                    .unwrap_or_else(|| with_keys(t!("toolbar.undo"), "Ctrl+Z"));
                tool(ui, Icon::Undo, state.can_undo, &tip).then_some(Command::Undo)
            }
            ToolItem::Redo => {
                let tip = state
                    .redo_tip
                    .clone()
                    .unwrap_or_else(|| with_keys(t!("toolbar.redo"), "Ctrl+Y"));
                tool(ui, Icon::Redo, state.can_redo, &tip).then_some(Command::Redo)
            }
            ToolItem::Fit => {
                // What it fits, with the key that does the same in every view.
                let what = if drawing {
                    t!("toolbar.fit_drawing_tip")
                } else {
                    t!("toolbar.fit_model_tip")
                };
                let tip = with_keys(what, "Ctrl+0");
                action(ui, item)
                    .0
                    .on_hover_text(tip)
                    .clicked()
                    .then_some(Command::FitView)
            }
            ToolItem::Cleanup => action(ui, item).1.map(|_| Command::ToggleCleanup),
            ToolItem::Style => style_picker(ui, state),
            ToolItem::Look => look_picker(ui, state),
            ToolItem::Outline => outline_toggle(ui, state),
            ToolItem::Optimize => {
                // It keeps the model's constraints, and says how many.
                let tip = match state.optimize_constraints {
                    0 => t!("three_d.view.optimize_tip").to_owned(),
                    n => tn!("three_d.view.optimize_constrained_tip", n),
                };
                let (button, run) = action(ui, item);
                button.on_hover_text(match state.running_3d {
                    Some(task @ Task::Optimize) => task.running_label(),
                    _ => tip.as_str(),
                });
                run.map(|run| match run {
                    Press::Start => Command::Optimize3d,
                    Press::Stop => Command::Cancel3d,
                })
            }
            ToolItem::Conformers => action(ui, item)
                .0
                .on_hover_text(t!("three_d.view.conformer_search_tip"))
                .clicked()
                .then_some(Command::OpenConformers),
            ToolItem::ToTwoD => {
                let button = action(ui, item).0;
                super::view3d::conformation_to_2d_tip(button, state.to_2d_refusal)
                    .clicked()
                    .then_some(Command::ConformationTo2d)
            }
            ToolItem::SaveImage => action(ui, item)
                .0
                .on_hover_text(t!("three_d.view.export_image_tip"))
                .clicked()
                .then_some(Command::SaveImage),
            ToolItem::Format => {
                format = Some(format_bar::show(
                    ui,
                    state.format.as_ref(),
                    text_bar,
                    appearance,
                    out,
                ));
                None
            }
            ToolItem::Separator => {
                ui.separator();
                None
            }
        };
        out.extend(command);
    }
    // With every label, and the format section folded into its "…" button.
    let foldable = format.map_or(0.0, |rect| (rect.width() - format_bar::MORE).max(0.0));
    let width = ui.min_rect().width() - foldable + rooms[kept..].iter().sum::<f32>();
    if full.is_none_or(|full| (full - width).abs() > 0.5) {
        ui.data_mut(|d| d.insert_temp(id, width));
        ui.ctx().request_repaint();
    }
    format
}

/// The style the 3D model or the assembly is drawn in, as the toolbar's list.
fn style_picker(ui: &mut egui::Ui, state: &MenuState<'_>) -> Option<Command> {
    let mut chosen = None;
    ui.add_enabled_ui(state.has_document, |ui| {
        // As tall as the toolbar's buttons.
        ui.spacing_mut().interact_size.y = 32.0;
        egui::ComboBox::from_id_salt("toolbar_style3d")
            .selected_text(state.style_3d.label())
            .show_ui(ui, |ui| {
                for style in Style3d::ALL {
                    if ui
                        .selectable_label(style == state.style_3d, style.label())
                        .clicked()
                    {
                        chosen = Some(Command::SetStyle3d(style));
                    }
                }
            })
            .response
            .on_hover_text(t!("toolbar.style_tip"));
    });
    chosen
}

/// The look the 3D model or the assembly is drawn in, as the toolbar's lists.
fn look_picker(ui: &mut egui::Ui, state: &MenuState<'_>) -> Option<Command> {
    ui.add_enabled_ui(state.has_document, |ui| {
        // As tall as the toolbar's buttons.
        ui.spacing_mut().interact_size.y = 32.0;
        super::look_picker::show(ui, "toolbar_look", state.look_3d)
    })
    .inner
    .map(Command::SetLook3d)
}

/// The 3D view's (or the assembly's) outline, as the toolbar's checkbox (on or off, for the
/// look shown), in every look: greyed out only in the standard renderer's wireframe, which
/// draws no atoms to outline (as the assembly panel's is).
fn outline_toggle(ui: &mut egui::Ui, state: &MenuState<'_>) -> Option<Command> {
    let enabled = state.has_document
        && state
            .look_3d
            .takes_outline(state.style_3d == Style3d::Wireframe);
    super::look_picker::outline(ui, state.outline_3d, enabled).map(Command::SetOutline)
}

/// The 2D / 3D / 集合体 segmented control.
fn view_switch(ui: &mut egui::Ui, current: ViewMode, out: &mut Vec<Command>) {
    let border = ui.visuals().widgets.inactive.bg_stroke;
    egui::Frame::new()
        .stroke(border)
        .corner_radius(7.0)
        .fill(ui.visuals().widgets.inactive.weak_bg_fill)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            // Laid out right to left by the caller; reverse so 2D comes first on screen.
            for view in ViewMode::ALL.into_iter().rev() {
                let selected = view == current;
                let (fill, text) = if selected {
                    // White text needs the deep orange in both themes to reach 4.5:1.
                    (theme::ORANGE_DEEP, egui::Color32::WHITE)
                } else {
                    (
                        egui::Color32::TRANSPARENT,
                        ui.visuals().widgets.inactive.fg_stroke.color,
                    )
                };
                let button = egui::Button::new(egui::RichText::new(view.label()).color(text))
                    .fill(fill)
                    .stroke(egui::Stroke::NONE)
                    .corner_radius(0.0)
                    .min_size(vec2(52.0, 30.0));
                if ui.add(button).clicked() {
                    out.push(Command::SetView(view));
                }
            }
        });
}

/// A button's tip with the shortcut that does the same.
fn with_keys(tip: &str, shortcut: &str) -> String {
    format!("{tip} ({})", keys::shortcut(shortcut))
}

/// A menu item giving `command`, greyed out unless `enabled` and the command applies in `view`
/// ([`ViewMode::applies`]: the drawing's own items are greyed out in the other views).
fn item(
    ui: &mut egui::Ui,
    view: ViewMode,
    label: &str,
    shortcut: &str,
    enabled: bool,
    command: Command,
    out: &mut Vec<Command>,
) {
    let button = egui::Button::new(label).shortcut_text(keys::shortcut(shortcut));
    if ui
        .add_enabled(enabled && view.applies(&command), button)
        .clicked()
    {
        out.push(command);
        ui.close();
    }
}

/// A row of the ファイル menu, which acts in every view: greyed out when there is a `refusal`,
/// which its tip then says.
fn file_row(
    ui: &mut egui::Ui,
    label: &str,
    shortcut: &str,
    refusal: Option<&str>,
    command: Command,
    out: &mut Vec<Command>,
) -> egui::Response {
    let mut button = egui::Button::new(label);
    if !shortcut.is_empty() {
        button = button.shortcut_text(keys::shortcut(shortcut));
    }
    let row = ui
        .add_enabled(refusal.is_none(), button)
        .on_disabled_hover_text(refusal.unwrap_or_default());
    if row.clicked() {
        out.push(command);
        ui.close();
    }
    row
}

/// What places the selection over or under an arrow and takes it off, for the 反応 menu and the
/// canvas's right-click menu.
pub fn on_arrow_items(ui: &mut egui::Ui, can_place: bool, on_arrow: bool, out: &mut Vec<Command>) {
    use chembuider_rs::molecule::ArrowSide;
    let place_tip = t!("menu.reaction.place_tip");
    for (label, tip, enabled, command) in [
        (
            t!("menu.reaction.place_above"),
            place_tip,
            can_place,
            Command::PlaceOnArrow(ArrowSide::Above),
        ),
        (
            t!("menu.reaction.place_below"),
            place_tip,
            can_place,
            Command::PlaceOnArrow(ArrowSide::Below),
        ),
        (
            t!("menu.reaction.take_off_arrow"),
            t!("menu.reaction.take_off_tip"),
            on_arrow,
            Command::TakeOffArrow,
        ),
    ] {
        let button = ui.add_enabled(enabled, egui::Button::new(label));
        if button
            .on_hover_text(tip)
            .on_disabled_hover_text(tip)
            .clicked()
        {
            out.push(command);
            ui.close();
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The drawing's own controls are only in its toolbar, the 3D and assembly views' only in
    /// theirs; files, undo and 全体表示 are in every view's.
    #[test]
    fn each_view_s_toolbar_has_its_own_controls() {
        use ToolItem::*;
        for view in ViewMode::ALL {
            let items = toolbar_items(view);
            let has = |item| items.contains(&item);
            for shared in [New, Open, Save, Undo, Redo, Fit] {
                assert!(has(shared), "{shared:?} in {view:?}");
            }
            assert_eq!(has(Cleanup), view.is_drawing(), "{view:?}");
            assert_eq!(has(Format), view.is_drawing(), "{view:?}");
            assert_eq!(has(Style), !view.is_drawing(), "{view:?}");
            assert_eq!(has(SaveImage), !view.is_drawing(), "{view:?}");
            assert_eq!(has(Outline), !view.is_drawing(), "{view:?}");
            assert_eq!(has(Optimize), view.is_3d(), "{view:?}");
            assert_eq!(has(Conformers), view.is_3d(), "{view:?}");
            assert_eq!(has(ToTwoD), view.is_3d(), "{view:?}");
            // The format section folds into the width left, so it comes last.
            if has(Format) {
                assert_eq!(items.last(), Some(&Format));
            }
            assert_ne!(items.first(), Some(&Separator));
            assert_ne!(items.last(), Some(&Separator));
        }
        // The drawing's toolbar is as it was.
        assert_eq!(
            toolbar_items(ViewMode::TwoD),
            [
                New, Open, Save, Separator, Undo, Redo, Separator, Fit, Cleanup, Format
            ]
        );
        // The outline right after the style it goes with; 配座探索 and 2D へ after 構造最適化.
        assert_eq!(
            toolbar_items(ViewMode::ThreeD),
            [
                New, Open, Save, Separator, Undo, Redo, Separator, Fit, Style, Look, Outline,
                Separator, Optimize, Conformers, ToTwoD, SaveImage
            ]
        );
        assert_eq!(
            toolbar_items(ViewMode::Assembly),
            [
                New, Open, Save, Separator, Undo, Redo, Separator, Fit, Style, Look, Outline,
                Separator, SaveImage
            ]
        );
    }

    /// The labels at the end of the toolbar go first, and no more of them than must.
    #[test]
    fn the_toolbar_s_last_labels_go_first() {
        let rooms = [50.0, 80.0, 60.0];
        assert_eq!(labels_kept(&rooms, -10.0), 3);
        assert_eq!(labels_kept(&rooms, 0.0), 3);
        assert_eq!(labels_kept(&rooms, 60.0), 2);
        assert_eq!(labels_kept(&rooms, 61.0), 1);
        assert_eq!(labels_kept(&rooms, 1000.0), 0);
    }

    /// Every command that acts on the drawing: paste, and the 構造, 書式 and 反応 menus'
    /// items, the tools they pick included.
    pub(crate) fn drawing_commands() -> Vec<Command> {
        use chembuider_rs::molecule::{ArrowKind, BracketShape, BracketUsage, CurlyKind};
        use chembuider_rs::widget::text_format::FormatChange;
        vec![
            Command::Paste,
            Command::ToggleCleanup,
            Command::Straighten(chembuider_rs::molecule::Straighten::Upright),
            Command::CopyIupacName,
            Command::InsertIupacName,
            Command::RotateSelection,
            Command::FlipSelection,
            Command::Rotate3dTool,
            Command::Bracket(BracketUsage::Sru),
            Command::AddLayout(chembuider_rs::molecule::LayoutKind::Row),
            Command::Layout(1, crate::ui::layout_panel::LayoutChange::Gap(1.0)),
            Command::ReleaseLayout(1),
            Command::LayoutTab,
            Command::BracketShape(BracketShape::Round),
            Command::ArrowTool(ArrowKind::Reaction),
            Command::ArrowTool(ArrowKind::Equilibrium),
            Command::ShapeTool(chembuider_rs::molecule::ShapeKind::Circle),
            Command::Objects(crate::ui::page_objects::Change::Dashed(true)),
            Command::TextTool,
            Command::PeriodicTable,
            Command::CurlyTool(CurlyKind::Pair),
            Command::CurlyTool(CurlyKind::Single),
            Command::FlipCurlyArrows,
            Command::ResetCurlyArrows,
            Command::ApplyMechanism,
            Command::ToggleMechanism,
            Command::ArrangeScheme,
            Command::AlignReactions,
            Command::InsertReactionTable,
            Command::FillRing([1, 2, 3, 255]),
            Command::ClearRingFill,
            Command::LineColor(Some([1, 2, 3, 255])),
            Command::LineWidth(Some(2.0)),
            Command::TextColor(Some([1, 2, 3, 255])),
            Command::Shadow(None),
            Command::TextFormat(FormatChange::Bold(true)),
            Command::Live(
                crate::ui::live::Gesture::of_field(egui::Id::unique("width"), 0.0),
                Box::new(Command::LineWidth(Some(2.0))),
            ),
        ]
    }

    /// The drawing's commands do not apply outside it; the 3D style, outline and background
    /// only outside it. Copy copies whatever view is shown. Files, undo, 全体表示 and the 3D
    /// menu's work in every view.
    #[test]
    fn drawing_commands_apply_only_in_the_drawing() {
        for view in ViewMode::ALL {
            for command in drawing_commands() {
                assert_eq!(
                    view.applies(&command),
                    view.is_drawing(),
                    "{command:?} in {view:?}"
                );
            }
            for command in [
                Command::SetStyle3d(Style3d::Spheres),
                Command::SetLook3d(ViewLook::default()),
                Command::SetOutline(true),
                Command::SetBackground3d(Some([255, 255, 255])),
                Command::SetBackground3d(None),
            ] {
                assert_eq!(
                    view.applies(&command),
                    !view.is_drawing(),
                    "{command:?} in {view:?}"
                );
            }
            for shared in [
                Command::Copy,
                Command::FitView,
                Command::Undo,
                Command::Save,
                Command::SaveAs,
                Command::Export(Subject::Figure),
                Command::ExportShown,
                Command::Generate3d,
                Command::ConformationTo2d,
                Command::SaveImage,
                Command::OpenScan,
            ] {
                assert!(view.applies(&shared), "{shared:?} in {view:?}");
            }
        }
    }
}
