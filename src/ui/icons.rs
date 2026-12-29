//! Vector icons for the toolbar and palette, and the brand mark.
//!
//! An icon is drawn once, by `scripts/icons.py`, on a 20 × 20 grid in two roles, the ink and the
//! accent; [`data`] is its shapes as lines and polygons, so it stays sharp at any size. How it
//! looks hovered, selected or disabled is never drawn: [`button_colors`] works out the colours of
//! every button from the theme's and the button's [`State`].

use egui::{Color32, Mesh, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2, vec2};

use crate::theme;

#[rustfmt::skip]
mod data;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    New,
    Open,
    Save,
    Undo,
    Redo,
    Select,
    Eraser,
    Single,
    Double,
    Triple,
    Wedge,
    Hash,
    Wavy,
    /// A line ending in an arrowhead: the dative (coordinate) bond.
    Dative,
    Chain,
    Benzene,
    Cyclopentane,
    Cyclohexane,
    Text,
    Arrow,
    Equilibrium,
    /// An arc ending in a full arrowhead: the curly (electron-pair) arrow.
    Curly,
    /// An arc ending in half an arrowhead: the fish-hook (single-electron) arrow.
    FishHook,
    /// Boxes side by side: structures in a row.
    LayoutRow,
    /// Boxes under each other: structures in a column.
    LayoutColumn,
    /// Two by two boxes: structures in a grid.
    LayoutGrid,
    Bracket,
    /// A double-headed arrow over a hollow one: the arrows that are no reaction's.
    MoreArrows,
    /// A lone pair and a circled plus: chemical symbols.
    Symbols,
    /// A rectangle and a circle: shapes.
    Shapes,
    /// A p orbital.
    Orbitals,
    /// Lines of text flush on the left, centred, flush on the right.
    AlignLeft,
    AlignCenter,
    AlignRight,
    /// A small grid: the reaction (stoichiometry) table.
    Table,
    /// An orbit arrow round an upright ellipse: turning a structure in 3D.
    Rotate3D,
    /// "»": collapse a panel towards the right edge.
    ChevronsRight,
    /// "«": expand a panel collapsed on the right edge.
    ChevronsLeft,
    /// "⠿": six dots, the handle a card is dragged by.
    DragHandle,
    /// Two overlapping squares: duplicate.
    Duplicate,
    /// "×": delete or close.
    Close,
    /// "…": more actions.
    More,
    /// "▾": expand.
    ChevronDown,
    /// "▴": collapse.
    ChevronUp,
    /// A ring with a dot: switched on.
    ToggleOn,
    /// An empty ring: switched off.
    ToggleOff,
    /// A globe (meridians and parallels): the UI language.
    Globe,
    /// A pipette: pick a colour from the drawing.
    Eyedropper,
    /// An open eye: shown.
    Eye,
    /// An eye struck through: hidden.
    EyeClosed,
    Bold,
    Italic,
    Subscript,
    Superscript,
    /// "Σ": ChemDraw's Symbol font.
    Symbol,
    /// A tag with a bond in it: the label of a structure, in a text.
    TextLabel,
    /// An A over a bar in the texts' colour (see [`paint_with_value`]).
    TextColor,
    /// A line over a bar in the lines' colour (see [`paint_with_value`]).
    LineColor,
    /// Three lines, each wider than the one above.
    LineWidth,
    /// A filled hexagon.
    RingFill,
    /// A hexagon over its shadow.
    Shadow,
    /// A bent chain and an arrow down, in energy: the model relaxed by a force field.
    Optimize,
    /// A broom: the drawing tidied.
    Cleanup,
    /// A ring within a frame's corners: all of it in view.
    Fit,
    /// Two minima of an energy curve: the conformational search.
    Conformers,
    /// "2D": the model's conformation taken to the drawing.
    To2D,
    /// A picture: the view saved as an image.
    SaveImage,
    /// A square: what runs is stopped.
    Stop,
}

/// The colour a part of an icon takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Ink,
    Accent,
    /// The bar showing the selection's colour, in [`Icon::TextColor`] and [`Icon::LineColor`].
    Value,
}

/// How a part's points are drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Paint {
    /// A line this wide, its ends and corners round.
    Line(f32),
    /// The same, closed.
    Loop(f32),
    /// A convex polygon, this opaque.
    Fill(f32),
}

/// One shape of an icon, on the 20 × 20 grid.
#[derive(Debug, Clone, Copy)]
struct Part {
    role: Role,
    paint: Paint,
    points: &'static [(f32, f32)],
}

/// The side of the grid the icons are drawn on.
const GRID: f32 = 20.0;

/// `icon` in the square `rect`, in the colours of its two roles.
pub fn paint(painter: &egui::Painter, rect: Rect, icon: Icon, ink: Color32, accent: Color32) {
    paint_with_value(painter, rect, icon, (ink, accent), &[]);
}

/// [`paint`], with the bar of a colour's icon in the colours `value`, side by side: the
/// selection's, several where it is mixed, the ink with none.
pub fn paint_with_value(
    painter: &egui::Painter,
    rect: Rect,
    icon: Icon,
    (ink, accent): (Color32, Color32),
    value: &[Color32],
) {
    let scale = rect.width() / GRID;
    for part in data::parts(icon) {
        let points: Vec<Pos2> = part
            .points
            .iter()
            .map(|&(x, y)| rect.min + vec2(x, y) * scale)
            .collect();
        let draw = |painter: &egui::Painter, color: Color32| match part.paint {
            Paint::Line(width) | Paint::Loop(width) => {
                let closed = matches!(part.paint, Paint::Loop(_));
                let feather = 1.0 / painter.pixels_per_point();
                painter.add(stroke_mesh(&points, closed, width * scale, feather, color));
            }
            Paint::Fill(opacity) => {
                let fill = color.gamma_multiply(opacity);
                painter.add(Shape::convex_polygon(points.clone(), fill, Stroke::NONE));
            }
        };
        match part.role {
            Role::Ink => draw(painter, ink),
            Role::Accent => draw(painter, accent),
            Role::Value if value.is_empty() => draw(painter, ink),
            Role::Value => {
                let bar = Rect::from_points(&points);
                let width = bar.width() / value.len() as f32;
                for (k, &color) in value.iter().enumerate() {
                    // The outer ones reach past the bar, for its soft edge.
                    let mut clip = bar.expand(1.0);
                    if k > 0 {
                        clip.min.x = bar.left() + k as f32 * width;
                    }
                    if k + 1 < value.len() {
                        clip.max.x = bar.left() + (k + 1) as f32 * width;
                    }
                    draw(&painter.with_clip_rect(clip), color);
                }
            }
        }
    }
}

/// A line through `points`, `width` wide with round ends and corners, its edge fading out over
/// `feather`. egui's own lines end square and have mitred or cut corners, and dots put over
/// those would darken their edges (and a translucent colour); here nothing is covered twice.
///
/// It is a band of cross-sections, each the two directions from a point of the line to the
/// band's sides: at a corner the outer one turns while the inner one stays, at an end both turn
/// to meet ahead of it.
fn stroke_mesh(points: &[Pos2], closed: bool, width: f32, feather: f32, color: Color32) -> Mesh {
    use std::f32::consts::FRAC_PI_2;
    /// The steps of a quarter turn.
    const QUARTER: f32 = 5.0;

    let half = width / 2.0;
    // A line thinner than the feather is a ridge as wide as that, the fainter the thinner.
    let outer = (half + feather / 2.0).max(feather);
    let inner = (half - feather / 2.0).max(0.0);
    let color = color.gamma_multiply((width / feather).min(1.0));

    let turned = |v: Vec2, angle: f32| egui::emath::Rot2::from_angle(angle) * v;
    let n = points.len();
    // The direction of the segment from point `i`, and its length.
    let segment = |i: usize| {
        let along = points[(i + 1) % n] - points[i % n];
        (along.normalized(), along.length())
    };
    let mut sections: Vec<(Pos2, Vec2, Vec2)> = Vec::new();
    for (i, &at) in points.iter().enumerate() {
        if !closed && (i == 0 || i + 1 == n) {
            let start = i == 0;
            let (along, _) = segment(if start { 0 } else { n - 2 });
            let steps = QUARTER as usize;
            for k in 0..=steps {
                let k = if start { steps - k } else { k };
                // From straight across to straight ahead, out of the line.
                let angle = k as f32 / QUARTER * FRAC_PI_2;
                let angle = if start { angle } else { -angle };
                let across = along.rot90();
                sections.push((at, turned(across, -angle), turned(-across, angle)));
            }
            continue;
        }
        let ((before, len_before), (after, len_after)) = (segment(i + n - 1), segment(i));
        let turn = (before.x * after.y - before.y * after.x).atan2(before.dot(after));
        let (across, across_after) = (before.rot90(), after.rot90());
        // Where the sides of the two segments meet, but not past the segments themselves.
        let miter = (across + across_after) / (1.0 + across.dot(across_after)).max(1e-3);
        if turn.abs() < 0.3 {
            sections.push((at, miter, -miter));
            continue;
        }
        let reach = len_before.min(len_after) / (miter.length() * outer);
        let miter = miter * reach.min(1.0);
        let steps = (turn.abs() / FRAC_PI_2 * QUARTER).ceil();
        for k in 0..=steps as usize {
            let angle = turn * k as f32 / steps;
            let around = turned(across, angle);
            // `rot90` is to the left on the screen, so a left turn has its corner on the right.
            sections.push(if turn < 0.0 {
                (at, miter, -around)
            } else {
                (at, around, -miter)
            });
        }
    }

    let mut mesh = Mesh::default();
    for &(at, left, right) in &sections {
        mesh.colored_vertex(at + left * outer, Color32::TRANSPARENT);
        mesh.colored_vertex(at + left * inner, color);
        mesh.colored_vertex(at + right * inner, color);
        mesh.colored_vertex(at + right * outer, Color32::TRANSPARENT);
    }
    let count = sections.len() as u32;
    for i in 0..if closed { count } else { count - 1 } {
        let (a, b) = (4 * i, 4 * ((i + 1) % count));
        for side in 0..3 {
            mesh.add_triangle(a + side, a + side + 1, b + side);
            mesh.add_triangle(a + side + 1, b + side, b + side + 1);
        }
    }
    mesh
}

/// What a button is in, for its colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Normal,
    /// Under the pointer.
    Hover,
    Selected,
    /// A toggle some of the selection has: half-lit.
    Mixed,
    Disabled,
}

impl State {
    /// A button's that is selected or not.
    pub fn of(selected: bool, hovered: bool, enabled: bool) -> Self {
        if selected {
            State::Selected
        } else if !enabled {
            State::Disabled
        } else if hovered {
            State::Hover
        } else {
            State::Normal
        }
    }
}

/// A button's colours: its tile and border, and its icon's two roles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ButtonColors {
    pub ground: Color32,
    pub border: Color32,
    pub ink: Color32,
    pub accent: Color32,
}

/// The colours of a button in `state`, for every icon alike.
pub fn button_colors(dark: bool, state: State) -> ButtonColors {
    use theme::{dark as d, light as l};
    let (tile, hover, border, ink) = if dark {
        (d::RAISED, d::HOVER, d::BORDER, d::TEXT)
    } else {
        (Color32::WHITE, l::HOVER, l::BORDER, l::TEXT)
    };
    let (tint, on_tint) = if dark {
        (d::TINT, theme::ORANGE_ON_DARK)
    } else {
        (theme::TINT, theme::ORANGE_TEXT)
    };
    let normal = ButtonColors {
        ground: tile,
        border,
        ink,
        accent: theme::accent(dark),
    };
    match state {
        State::Normal => normal,
        State::Hover => ButtonColors {
            ground: hover,
            ..normal
        },
        // The tile is tinted and edged with the accent; the icon keeps its two colours, the
        // accent in the orange that reads on the tint.
        State::Selected => ButtonColors {
            ground: tint,
            border: normal.accent,
            ink,
            accent: on_tint,
        },
        // Half way there.
        State::Mixed => ButtonColors {
            ground: theme::mix(tile, tint, 0.5),
            border: theme::mix(border, normal.accent, 0.5),
            ink,
            accent: on_tint,
        },
        State::Disabled => {
            let faded = theme::mix(tile, ink, 0.35);
            ButtonColors {
                ink: faded,
                accent: faded,
                ..normal
            }
        }
    }
}

/// How an [`icon_button`] is framed when it is not selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frame {
    /// A white tile with a border: the palette.
    Tile,
    /// No background until hovered: the toolbar.
    Flat,
}

/// The side of an [`icon_button`]'s icon to its own: 18 in the toolbar's 32.
const GLYPH_SCALE: f32 = 0.56;

/// A square button showing `icon`, with `tooltip` on hover.
pub fn icon_button(
    ui: &mut Ui,
    icon: Icon,
    size: Vec2,
    frame: Frame,
    selected: bool,
    enabled: bool,
    tooltip: &str,
) -> Response {
    icon_button_with_glyph(
        ui,
        icon,
        (size, (size.x.min(size.y) * GLYPH_SCALE).round()),
        frame,
        selected,
        enabled,
        tooltip,
    )
}

/// An icon button with independently specified (cell size, glyph side length).
/// The whole cell remains the interaction target.
pub fn icon_button_with_glyph(
    ui: &mut Ui,
    icon: Icon,
    (size, glyph_side): (Vec2, f32),
    frame: Frame,
    selected: bool,
    enabled: bool,
    tooltip: &str,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let state = State::of(selected, response.hovered(), enabled);
    paint_button(ui, rect, (icon, glyph_side), frame, state, &[]);
    response.on_hover_text(tooltip)
}

/// A button in `rect` in `state`, showing `icon` at `glyph_side` (`value`: see
/// [`paint_with_value`]).
pub fn paint_button(
    ui: &Ui,
    rect: Rect,
    (icon, glyph_side): (Icon, f32),
    frame: Frame,
    state: State,
    value: &[Color32],
) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let colors = button_colors(ui.visuals().dark_mode, state);
    let painter = ui.painter();
    if frame == Frame::Tile || !matches!(state, State::Normal | State::Disabled) {
        painter.rect(
            rect,
            6.0,
            colors.ground,
            Stroke::new(1.0, colors.border),
            egui::StrokeKind::Inside,
        );
    }
    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(glyph_side));
    paint_with_value(painter, icon_rect, icon, (colors.ink, colors.accent), value);
}

/// Room for a button painted by [`paint_button`]. Not `enabled`, it takes no clicks and shows
/// its `on_disabled_hover_text`; unlike `Ui::add_enabled` alone, which fades a widget, its
/// colours are left to [`State::Disabled`].
pub fn button_cell(ui: &mut Ui, size: Vec2, enabled: bool) -> Response {
    ui.add_enabled(enabled, |ui: &mut Ui| {
        ui.allocate_response(size, Sense::click())
    })
}

/// The brand mark (brand sheet 5a, "Hex Nib"): a white hexagonal nib on an orange tile.
pub fn paint_logo(painter: &egui::Painter, rect: Rect) {
    let s = rect.width() / 100.0;
    let p = |x: f32, y: f32| rect.min + vec2(x, y) * s;
    painter.rect_filled(rect, 22.5 * s, theme::ORANGE);
    // The glyph is 66% of the tile, centred, in its own 100-unit space.
    let g = |x: f32, y: f32| p(17.0 + x * 0.66, 17.0 + y * 0.66);
    let nib: Vec<Pos2> = [
        (50.0, 16.0),
        (79.0, 33.0),
        (79.0, 63.0),
        (50.0, 86.0),
        (21.0, 63.0),
        (21.0, 33.0),
    ]
    .iter()
    .map(|&(x, y)| g(x, y))
    .collect();
    painter.add(Shape::convex_polygon(
        nib,
        Color32::WHITE,
        Stroke::new(4.0 * 0.66 * s, Color32::WHITE),
    ));
    painter.line_segment(
        [g(50.0, 56.0), g(50.0, 88.0)],
        Stroke::new(4.5 * 0.66 * s, theme::ORANGE),
    );
    painter.circle_filled(g(50.0, 52.0), 7.0 * 0.66 * s, theme::ORANGE);
}

/// The logo and the "Open DrawChemistry" wordmark, for the menu bar. egui's default font has
/// no bold face, so "Open" is set apart by full ink and "DrawChemistry" is a shade lighter.
///
/// On Windows the logo mark is omitted: the native title bar already shows the app icon
/// directly above the menu bar, so only the wordmark is drawn there.
pub fn brand(ui: &mut Ui) {
    if !cfg!(windows) {
        let (rect, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
        paint_logo(ui.painter(), rect);
        ui.add_space(2.0);
    }
    let ink = ui.visuals().widgets.noninteractive.fg_stroke.color;
    let mut job = egui::text::LayoutJob::default();
    let font = egui::FontId::proportional(14.5);
    job.append(
        "Open",
        0.0,
        egui::TextFormat {
            font_id: font.clone(),
            color: ink,
            ..Default::default()
        },
    );
    job.append(
        "DrawChemistry",
        4.0,
        egui::TextFormat {
            font_id: font,
            color: ink.gamma_multiply(0.8),
            ..Default::default()
        },
    );
    ui.label(job);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The part's half width, which its points keep from the grid's edge.
    fn half_width(part: &Part) -> f32 {
        match part.paint {
            Paint::Line(width) | Paint::Loop(width) => width / 2.0,
            Paint::Fill(_) => 0.0,
        }
    }

    /// The shapes `icon` paints at `side`, tessellated.
    fn painted(icon: Icon, side: f32, value: &[Color32]) -> Vec<egui::ClippedPrimitive> {
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let rect = Rect::from_min_size(Pos2::ZERO, Vec2::splat(side));
            let inks = (Color32::WHITE, Color32::RED);
            paint_with_value(ui.painter(), rect, icon, inks, value);
        });
        output.textures_delta.clear();
        ctx.tessellate(output.shapes, output.pixels_per_point)
    }

    /// Every icon has shapes, within the grid with their lines' width, and paints them.
    #[test]
    fn every_icon_is_drawn_within_its_grid() {
        for (icon, _) in data::ALL {
            let parts = data::parts(icon);
            assert!(!parts.is_empty(), "{icon:?}");
            for part in parts {
                assert!(part.points.len() >= 2, "{icon:?}");
                let half = half_width(part);
                for &(x, y) in part.points {
                    for v in [x, y] {
                        assert!(v - half >= 0.0 && v + half <= GRID, "{icon:?}: ({x}, {y})");
                    }
                }
            }
            for side in [10.0, 16.0, 64.0] {
                let meshes = painted(icon, side, &[]);
                assert!(!meshes.is_empty(), "{icon:?}");
                for primitive in meshes {
                    let egui::epaint::Primitive::Mesh(mesh) = primitive.primitive else {
                        panic!("{icon:?}: not a mesh");
                    };
                    assert!(mesh.is_valid() && !mesh.is_empty(), "{icon:?}");
                    let within = Rect::from_min_size(Pos2::ZERO, Vec2::splat(side)).expand(1.0);
                    // The soft edge of a sharp corner may end, transparent, further out.
                    let mut inked = mesh.vertices.iter().filter(|v| v.color.a() > 0);
                    assert!(inked.all(|v| within.contains(v.pos)), "{icon:?} at {side}");
                }
            }
        }
    }

    /// egui fills convex polygons only.
    #[test]
    fn the_fills_are_convex() {
        for (icon, _) in data::ALL {
            for part in data::parts(icon) {
                if let Paint::Fill(opacity) = part.paint {
                    assert!(opacity > 0.0 && opacity <= 1.0, "{icon:?}");
                    let p: Vec<Vec2> = part.points.iter().map(|&(x, y)| vec2(x, y)).collect();
                    let n = p.len();
                    for k in 0..n {
                        let (a, b) = (p[(k + 1) % n] - p[k], p[(k + 2) % n] - p[(k + 1) % n]);
                        assert!(a.x * b.y - a.y * b.x > -2e-3, "{icon:?} at {:?}", p[k]);
                    }
                }
            }
        }
    }

    /// The table is of the SVGs in the repository: neither was changed without the other.
    #[test]
    fn the_table_is_made_from_the_svgs() {
        use sha2::Digest;
        let mut hash = sha2::Sha256::new();
        for (_, svg) in data::ALL {
            hash.update(svg.replace("\r\n", "\n"));
        }
        let hex: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, data::SVGS_SHA256, "run: python scripts/icons.py");
    }

    /// The icons that show a colour have the one bar for it, and no other icon has.
    #[test]
    fn the_colour_icons_have_a_value_bar() {
        for (icon, _) in data::ALL {
            let bars = data::parts(icon)
                .iter()
                .filter(|part| part.role == Role::Value)
                .count();
            let colour = matches!(icon, Icon::TextColor | Icon::LineColor);
            assert_eq!(bars, usize::from(colour), "{icon:?}");
        }
        // Each colour of a mixed value in its own third of the bar.
        let mixed = [Color32::RED, Color32::GREEN, Color32::BLUE];
        let thirds: Vec<Rect> = painted(Icon::LineColor, 100.0, &mixed)
            .iter()
            .filter(|p| p.clip_rect.width() < 100.0)
            .map(|p| p.clip_rect)
            .collect();
        assert_eq!(thirds.len(), 3);
        assert!(thirds.windows(2).all(|w| w[0].right() == w[1].left()));
    }

    /// Both roles stand out from the tile (3:1, WCAG's for graphics) in every state but the
    /// disabled one, which is one faint colour; the states look different.
    #[test]
    fn the_icons_are_legible_in_every_state() {
        use State::{Disabled, Hover, Mixed, Normal, Selected};
        for dark in [false, true] {
            for state in [Normal, Hover, Mixed, Selected] {
                let c = button_colors(dark, state);
                for color in [c.ink, c.accent] {
                    let contrast = theme::contrast(color, c.ground);
                    assert!(contrast >= 3.0, "dark {dark} {state:?}: {contrast}");
                }
            }
            let c = button_colors(dark, Disabled);
            assert_eq!(c.ink, c.accent);
            assert!(theme::contrast(c.ink, c.ground) < 3.0);
            let all = [Normal, Hover, Mixed, Selected, Disabled].map(|s| button_colors(dark, s));
            for (k, a) in all.iter().enumerate() {
                assert!(!all[..k].contains(a), "dark {dark}: two states alike");
            }
        }
    }

    /// A line covers what it should, once: its area is its length times its width and the
    /// round ends, thinner than a pixel too, and a corner adds no more than its round part.
    #[test]
    fn a_line_has_round_ends_and_no_overlap() {
        // The mesh's coverage: the integral of its (linear) alpha.
        let coverage = |mesh: &Mesh| -> f32 {
            mesh.indices
                .chunks(3)
                .map(|t| {
                    let v = [0, 1, 2].map(|k| mesh.vertices[t[k] as usize]);
                    let (a, b) = (v[1].pos - v[0].pos, v[2].pos - v[0].pos);
                    let alpha: f32 = v.iter().map(|v| f32::from(v.color.a()) / 255.0).sum();
                    (a.x * b.y - a.y * b.x).abs() / 2.0 * alpha / 3.0
                })
                .sum()
        };
        let line = [Pos2::new(0.0, 0.0), Pos2::new(30.0, 0.0)];
        let mesh = stroke_mesh(&line, false, 4.0, 0.01, Color32::WHITE);
        let area = 30.0 * 4.0 + std::f32::consts::PI * 4.0;
        assert!((coverage(&mesh) - area).abs() < 0.5, "{}", coverage(&mesh));
        let bounds = mesh.calc_bounds();
        assert!((bounds.left() + 2.0).abs() < 0.02 && (bounds.right() - 32.0).abs() < 0.02);

        let thin = stroke_mesh(&line, false, 0.5, 1.0, Color32::WHITE);
        assert!((coverage(&thin) - 15.0).abs() < 1.0, "{}", coverage(&thin));

        // A right angle, either way: two legs overlapping in a square, less its outer corner.
        for y in [30.0, -30.0] {
            let corner = [line[0], line[1], Pos2::new(30.0, y)];
            let mesh = stroke_mesh(&corner, false, 4.0, 0.01, Color32::WHITE);
            let area = 2.0 * 30.0 * 4.0 - 4.0 + std::f32::consts::PI * (4.0 + 1.0);
            assert!((coverage(&mesh) - area).abs() < 0.5, "{}", coverage(&mesh));
        }
    }
}
