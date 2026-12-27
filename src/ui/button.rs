//! The app's push button: what every toolbar, panel, window and dialog uses for a button with a
//! label. (Icons alone are [`icons::icon_button`]s; menu items and the cells of lists are egui's.)
//!
//! A button does not move or resize when what it says changes: told of its other labels
//! ([`Button::or`]), it is as wide as the widest from the start. One that starts something and
//! stops it while it runs is a [`RunButton`].

use std::borrow::Cow;

use egui::{Color32, Response, Ui, Vec2, Widget, vec2};

use super::icons::{self, Frame, Icon, State};

/// The side of the icon, and its gap to the label.
const ICON: (f32, f32) = (18.0, 6.0);
/// The height of a [`Button::tall`] button, and its width where it shows its icon alone.
const TALL: f32 = 32.0;

/// A button showing a label, with an icon before it if it has one.
#[derive(Debug, Clone)]
#[must_use = "add it to a Ui"]
pub struct Button<'a> {
    label: Cow<'a, str>,
    /// What it says at other times.
    others: Vec<Cow<'a, str>>,
    icon: Option<Icon>,
    enabled: bool,
    small: bool,
    tall: bool,
    icon_only: bool,
}

impl<'a> Button<'a> {
    pub fn new(label: impl Into<Cow<'a, str>>) -> Self {
        Self {
            label: label.into(),
            others: Vec::new(),
            icon: None,
            enabled: true,
            small: false,
            tall: false,
            icon_only: false,
        }
    }

    /// It says `label` at other times: there is room for that too.
    pub fn or(mut self, label: impl Into<Cow<'a, str>>) -> Self {
        self.others.push(label.into());
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Greyed out when not. (Unlike `Ui::add_enabled`, it knows the icon's colours for that.)
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// As low as a line of text.
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    /// As high as the toolbar's icons.
    pub fn tall(mut self) -> Self {
        self.tall = true;
        self
    }

    /// Show the icon alone (where there is no room), the label as a tooltip.
    pub fn icon_only(mut self, icon_only: bool) -> Self {
        self.icon_only = icon_only;
        self
    }

    /// It starts something, and while that is `running` stops it instead, saying `stop`.
    pub fn stops(self, stop: impl Into<Cow<'a, str>>, running: bool) -> RunButton<'a> {
        RunButton {
            start: self,
            stop: stop.into(),
            running,
        }
    }

    /// Its width with the widest of its labels.
    fn width(&self, ui: &Ui) -> f32 {
        let font = egui::TextStyle::Button.resolve(ui.style());
        let text = std::iter::once(&self.label)
            .chain(&self.others)
            .map(|label| {
                let text = label.clone().into_owned();
                let galley = ui
                    .painter()
                    .layout_no_wrap(text, font.clone(), Color32::PLACEHOLDER);
                galley.size().x
            })
            .fold(0.0, f32::max);
        let icon = self.icon.map_or(0.0, |_| ICON.0 + ICON.1);
        (icon + text + 2.0 * ui.spacing().button_padding.x).ceil()
    }

    /// How much narrower it is as its icon alone.
    pub fn label_room(&self, ui: &Ui) -> f32 {
        (self.width(ui) - TALL).max(0.0)
    }
}

impl Widget for Button<'_> {
    /// Either way it is named by its label, and its icon goes with its state as an
    /// [`icons::icon_button`]'s does.
    fn ui(self, ui: &mut Ui) -> Response {
        let enabled = self.enabled;
        let label = self.label.as_ref();
        let state = |response: &Response| {
            let pressed = response.is_pointer_button_down_on();
            State::of(pressed, response.hovered(), enabled)
        };
        if let (true, Some(icon)) = (self.icon_only, self.icon) {
            let response = icons::button_cell(ui, Vec2::splat(TALL), enabled);
            let glyph = (icon, ICON.0);
            icons::paint_button(ui, response.rect, glyph, Frame::Tile, state(&response), &[]);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
            return response.on_hover_text(label).on_disabled_hover_text(label);
        }
        // One that always says the same is as wide as egui makes it.
        let width = if self.others.is_empty() {
            0.0
        } else {
            self.width(ui).min(ui.max_rect().width())
        };
        let height = if self.tall { TALL } else { 0.0 };
        let place = egui::IdSalt::new("icon");
        let mut icon_rect = None;
        let response = ui.add_enabled(enabled, |ui: &mut Ui| {
            let button = if self.icon.is_some() {
                let icon = egui::Atom::custom(place, Vec2::splat(ICON.0));
                egui::Button::new((icon, label)).gap(ICON.1)
            } else {
                egui::Button::new(label)
            };
            let button = if self.small { button.small() } else { button };
            let button = button.min_size(vec2(width, height)).atom_ui(ui);
            icon_rect = button.rect(place);
            button.response
        });
        // Out here, where egui has not faded a disabled widget: its colours are already.
        if let (Some(icon), Some(rect)) = (self.icon, icon_rect) {
            let colors = icons::button_colors(ui.visuals().dark_mode, state(&response));
            icons::paint(ui.painter(), rect, icon, colors.ink, colors.accent);
        }
        response
    }
}

/// What a click on a [`RunButton`] asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Start,
    Stop,
}

/// A button that starts something and, while it runs, stops it in the same place, as wide and
/// with the stop icon if it has one (see [`Button::stops`]). It can be stopped even where it
/// could not be started.
#[derive(Debug, Clone)]
#[must_use = "show it in a Ui"]
pub struct RunButton<'a> {
    start: Button<'a>,
    stop: Cow<'a, str>,
    running: bool,
}

impl RunButton<'_> {
    /// Show it; what it was clicked for, if it was. The second click of a double click on it does
    /// not stop what the first started, and a press begun before it changed does nothing after
    /// (the two have ids of their own).
    pub fn show(self, ui: &mut Ui) -> (Response, Option<Press>) {
        let button = self.face();
        let id = if self.running { "stop" } else { "start" };
        let response = ui.push_id(id, |ui| ui.add(button)).inner;
        let run = if !response.clicked() {
            None
        } else if !self.running {
            Some(Press::Start)
        } else {
            (!response.double_clicked()).then_some(Press::Stop)
        };
        (response, run)
    }

    /// See [`Button::label_room`].
    pub fn label_room(&self, ui: &Ui) -> f32 {
        self.face().label_room(ui)
    }

    /// See [`Button::icon_only`].
    pub fn icon_only(mut self, icon_only: bool) -> Self {
        self.start.icon_only = icon_only;
        self
    }

    /// The button it is now.
    fn face(&self) -> Button<'_> {
        let mut button = self.start.clone();
        if self.running {
            button.others.push(button.label);
            button.label = self.stop.clone();
            button.icon = button.icon.map(|_| Icon::Stop);
            button.enabled = true;
        } else {
            button.others.push(self.stop.clone());
        }
        button
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The size of what `add` shows.
    fn size(add: impl Fn(&mut Ui) -> Response) -> Vec2 {
        let ctx = egui::Context::default();
        let mut size = Vec2::ZERO;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.horizontal(|ui| size = add(ui).rect.size());
        });
        output.textures_delta.clear();
        size
    }

    /// A button is as large running as not, whichever label is the longer, with an icon or
    /// without, and large or small.
    #[test]
    fn a_run_button_keeps_its_size() {
        for (start, stop) in [
            ("Clean up", "Stop cleanup"),
            ("Optimize structure", "Cancel"),
        ] {
            for button in [
                Button::new(start),
                Button::new(start).small(),
                Button::new(start).icon(Icon::Optimize).tall(),
                Button::new(start).icon(Icon::Optimize).icon_only(true),
            ] {
                let of = |running| size(|ui| button.clone().stops(stop, running).show(ui).0);
                assert_eq!(of(false), of(true), "{button:?}");
            }
        }
    }

    /// Room is made for the other labels, and only for those.
    #[test]
    fn a_button_has_room_for_its_other_labels() {
        let wide = size(|ui| ui.add(Button::new("OK").or("A much longer label")));
        let long = size(|ui| ui.add(Button::new("A much longer label").or("OK")));
        assert_eq!(wide, long);
        let plain = size(|ui| ui.add(Button::new("OK")));
        assert_eq!(plain, size(|ui| ui.button("OK")));
        assert!(plain.x < wide.x);
    }
}
