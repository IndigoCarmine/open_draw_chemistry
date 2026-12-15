//! The menu bar and the toolbar under it.

use std::path::PathBuf;

use egui::vec2;

use super::appearance::{self, Appearance};
use super::format_bar::{self, FormatState};
use super::icons::{self, Frame, Icon};
use super::text_format::TextFormatBar;
use super::{Command, ViewMode};
use crate::i18n::Lang;
use crate::io::Export;
use crate::theme;
use crate::three_d::Export3d;

/// What the menus need to know about the app to grey out or tick their items.
pub struct MenuState<'a> {
    pub has_document: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub cleaning: bool,
    /// The drawing has a selection that can be turned (two atoms or more).
    pub can_rotate: bool,
    /// The drawing's selection can be flipped: exactly one bond leaves it.
    pub can_flip: bool,
    pub show_properties: bool,
    /// The update check at startup is on.
    pub check_updates: bool,
    pub view: ViewMode,
    pub recent: &'a [PathBuf],
    /// A 3D model can be generated now: there is a document and no 3D work is running.
    pub can_generate_3d: bool,
    /// There is a 3D model to optimise or export (optimising also needs no work running).
    pub can_optimize_3d: bool,
    /// The 3D model can be built by soft-core λ-continuation now: two molecules or more, and
    /// nothing running.
    pub can_softcore_3d: bool,
    pub can_export_3d: bool,
    /// The 3D model can be written into the drawing (配座を保ったまま2Dへ): it was generated from
    /// the drawing, which has not changed since.
    pub can_conformation_to_2d: bool,
    /// There is a document whose assembly can be started or shown.
    pub can_create_assembly: bool,
    /// The UI language, ticked in the language menu.
    pub language: Lang,
    /// What the 書式 menu acts on; `None` without a document.
    pub selection: Option<appearance::Selection>,
    /// What the toolbar's format section shows; `None` without a document.
    pub format: Option<FormatState>,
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
            item(ui, t!("menu.file.new"), "Ctrl+N", true, Command::New, out);
            item(ui, t!("menu.file.open"), "Ctrl+O", true, Command::Open, out);
            ui.add_enabled_ui(!state.recent.is_empty(), |ui| {
                ui.menu_button(t!("menu.file.open_recent"), |ui| {
                    for path in state.recent {
                        if ui.button(path.display().to_string()).clicked() {
                            out.push(Command::OpenPath(path.clone()));
                            ui.close();
                        }
                    }
                });
            });
            ui.separator();
            item(
                ui,
                t!("menu.file.save"),
                "Ctrl+S",
                state.has_document,
                Command::Save,
                out,
            );
            item(
                ui,
                t!("menu.file.save_as"),
                "Ctrl+Shift+S",
                state.has_document,
                Command::SaveAs,
                out,
            );
            ui.add_enabled_ui(state.has_document, |ui| {
                ui.menu_button(t!("menu.file.export"), |ui| {
                    for &export in Export::all() {
                        let label = format!("{} (.{})…", export.description(), export.extension());
                        if ui.button(label).clicked() {
                            out.push(Command::Export(export));
                            ui.close();
                        }
                    }
                });
            });
            ui.separator();
            item(
                ui,
                t!("menu.file.close"),
                "Ctrl+W",
                state.has_document,
                Command::CloseActive,
                out,
            );
            // Quitting from a menu is desktop-only; on web there is no window to close.
            if !cfg!(target_arch = "wasm32") {
                item(ui, t!("menu.file.quit"), "", true, Command::Quit, out);
            }
        });

        ui.menu_button(t!("menu.edit.title"), |ui| {
            item(
                ui,
                t!("menu.edit.undo"),
                "Ctrl+Z",
                state.can_undo,
                Command::Undo,
                out,
            );
            item(
                ui,
                t!("menu.edit.redo"),
                "Ctrl+Y",
                state.can_redo,
                Command::Redo,
                out,
            );
            ui.separator();
            item(
                ui,
                t!("menu.edit.copy"),
                "Ctrl+C",
                state.has_document,
                Command::Copy,
                out,
            );
            item(
                ui,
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
                t!("menu.view.fit"),
                "Ctrl+0",
                state.has_document,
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
            item(
                ui,
                label,
                "",
                state.has_document,
                Command::ToggleCleanup,
                out,
            );
            ui.separator();
            item(
                ui,
                t!("menu.structure.copy_iupac"),
                "",
                state.has_document,
                Command::CopyIupacName,
                out,
            );
            item(
                ui,
                t!("menu.structure.insert_iupac"),
                "",
                state.has_document,
                Command::InsertIupacName,
                out,
            );
            ui.separator();
            // The shortcut is the editor's own (chembuider-rs reads it on the canvas).
            item(
                ui,
                t!("menu.structure.rotate"),
                "Ctrl+R",
                state.can_rotate,
                Command::RotateSelection,
                out,
            );
            item(
                ui,
                t!("menu.structure.flip"),
                "Ctrl+Shift+F",
                state.can_flip,
                Command::FlipSelection,
                out,
            );
            // A tool, not a one-off command: Ctrl+4 is the editor's own shortcut for it.
            item(
                ui,
                t!("menu.structure.rotate_3d"),
                "Ctrl+4",
                state.has_document,
                Command::Rotate3dTool,
                out,
            );
            ui.separator();
            item(
                ui,
                t!("menu.structure.bracket_sru"),
                "",
                state.has_document,
                Command::Bracket(chembuider_rs::molecule::BracketUsage::Sru),
                out,
            );
            ui.add_enabled_ui(state.has_document, |ui| {
                ui.menu_button(t!("menu.structure.bracket_kind"), |ui| {
                    if super::palette::bracket_menu(ui, out) {
                        ui.close();
                    }
                });
            });
        });

        ui.menu_button(t!("menu.format.title"), |ui| {
            appearance::items(ui, appearance, state.selection, out);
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
                (t!("menu.reaction.conditions_text"), Command::TextTool),
            ] {
                item(ui, label, "", state.has_document, command, out);
            }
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
                    item(ui, label, "", state.has_document, command, out);
                }
            }
            ui.separator();
            item(
                ui,
                t!("menu.reaction.insert_table"),
                "",
                state.has_document,
                Command::InsertReactionTable,
                out,
            );
        });
        ui.menu_button("3D", |ui| {
            item(
                ui,
                t!("menu.three_d.generate"),
                "",
                state.can_generate_3d,
                Command::Generate3d,
                out,
            );
            item(
                ui,
                t!("menu.three_d.optimize"),
                "",
                state.can_optimize_3d,
                Command::Optimize3d,
                out,
            );
            item(
                ui,
                t!("menu.three_d.softcore"),
                "",
                state.can_softcore_3d,
                Command::SoftCore3d,
                out,
            );
            item(
                ui,
                t!("three_d.to_2d.menu"),
                "",
                state.can_conformation_to_2d,
                Command::ConformationTo2d,
                out,
            );
            ui.add_enabled_ui(state.can_export_3d, |ui| {
                ui.menu_button(t!("menu.three_d.export"), |ui| {
                    for export in Export3d::ALL {
                        let label = format!("{} (.{})…", export.description(), export.extension());
                        if ui.button(label).clicked() {
                            out.push(Command::Export3d(export));
                            ui.close();
                        }
                    }
                    ui.separator();
                    let label = format!("{} (.png)…", t!("io.export.png"));
                    if ui.button(label).clicked() {
                        out.push(Command::Export3dImage);
                        ui.close();
                    }
                });
            });
            item(
                ui,
                t!("menu.three_d.parameter_scan"),
                "",
                state.has_document,
                Command::OpenScan,
                out,
            );
            item(
                ui,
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
            planned(ui, &[t!("menu.tools.periodic_table")]);
            item(
                ui,
                t!("menu.tools.manage_fragments"),
                "",
                true,
                Command::ManageFragments,
                out,
            );
        });

        ui.menu_button(t!("menu.help.title"), |ui| {
            item(ui, t!("menu.help.about"), "", true, Command::About, out);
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

/// The toolbar: files, undo, view and cleanup, then with the drawing the format section
/// ([`format_bar`]), and on the right the view switch and the language. Returns where the
/// format section is, when it is shown.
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

/// The toolbar's buttons from 新規 to クリーンアップ, and the format section after them (where
/// it is returned).
fn left_tools(
    ui: &mut egui::Ui,
    state: &MenuState<'_>,
    text_bar: &mut TextFormatBar,
    appearance: &mut Appearance,
    out: &mut Vec<Command>,
) -> Option<egui::Rect> {
    // The buttons' closures hold on to `out` until the end of this block.
    {
        let size = vec2(32.0, 32.0);
        let mut tool = |ui: &mut egui::Ui, icon, enabled, command, tip: &str| {
            if icons::icon_button(ui, icon, size, Frame::Flat, false, enabled, tip).clicked() {
                out.push(command);
            }
        };
        tool(
            ui,
            Icon::New,
            true,
            Command::New,
            &format!("{} (Ctrl+N)", t!("toolbar.new")),
        );
        tool(
            ui,
            Icon::Open,
            true,
            Command::Open,
            &format!("{} (Ctrl+O)", t!("toolbar.open")),
        );
        tool(
            ui,
            Icon::Save,
            state.has_document,
            Command::Save,
            &format!("{} (Ctrl+S)", t!("toolbar.save")),
        );
        ui.separator();
        tool(
            ui,
            Icon::Undo,
            state.can_undo,
            Command::Undo,
            &format!("{} (Ctrl+Z)", t!("toolbar.undo")),
        );
        tool(
            ui,
            Icon::Redo,
            state.can_redo,
            Command::Redo,
            &format!("{} (Ctrl+Y)", t!("toolbar.redo")),
        );
        ui.separator();
        let text_button = |ui: &mut egui::Ui, text: &str, enabled: bool| {
            ui.add_enabled(enabled, egui::Button::new(text).min_size(vec2(0.0, 32.0)))
                .clicked()
        };
        if text_button(ui, t!("toolbar.fit"), state.has_document) {
            out.push(Command::FitView);
        }
        let cleanup = if state.cleaning {
            t!("toolbar.stop_cleanup")
        } else {
            t!("toolbar.cleanup")
        };
        if text_button(ui, cleanup, state.has_document) {
            out.push(Command::ToggleCleanup);
        }
    }
    state
        .view
        .is_drawing()
        .then(|| format_bar::show(ui, state.format.as_ref(), text_bar, appearance, out))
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

fn item(
    ui: &mut egui::Ui,
    label: &str,
    shortcut: &str,
    enabled: bool,
    command: Command,
    out: &mut Vec<Command>,
) {
    let button = egui::Button::new(label).shortcut_text(shortcut);
    if ui.add_enabled(enabled, button).clicked() {
        out.push(command);
        ui.close();
    }
}

/// Greyed-out items for a feature that is not built yet.
fn planned(ui: &mut egui::Ui, labels: &[&str]) {
    for label in labels {
        ui.add_enabled(
            false,
            egui::Button::new(*label).shortcut_text(t!("common.coming_soon")),
        );
    }
}
