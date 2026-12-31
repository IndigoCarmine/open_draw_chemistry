"""Draw the app's two-colour icons: assets/icons/*.svg and the table the app paints them from.

Each icon is drawn once, here, on a 20 x 20 grid in two roles: the ink, and the part in the
accent (`<g class="accent">`). No state is drawn: hover, selected and disabled, on the light and
the dark theme, are the same drawing in the two colours `button_colors` (src/widgets/icons.rs) gives.

The SVGs are the icons as a drawing program or a web page takes them. The app reads neither
them nor any SVG: src/widgets/icons/data.rs, written here too, holds the same shapes flattened to
points (curves within TOLERANCE, solids split into convex pieces). `cargo test` fails when the
SVGs are not the ones the table was made with.

To change an icon, edit it below, then (Python 3, nothing to install):

    python scripts/icons.py            write the SVGs and the table
    python scripts/icons.py --check    fail if they are not what this file draws
    python scripts/icons.py --preview icons.html
                                       a page of every icon in every state, to look at
"""

import hashlib
import re
import sys
import xml.etree.ElementTree as ET
from math import acos, atan2, ceil, cos, hypot, pi, radians, sin, sqrt
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SVGS = ROOT / "assets" / "icons"
THEME = ROOT / "src" / "theme.rs"
TABLE = ROOT / "src" / "widgets" / "icons" / "data.rs"

# ---- the drawing kit -------------------------------------------------------------------

# Width of a line, of the bold B's, and opacity of a tinted surface.
WIDTH, BOLD, TINT = 1.5, 2.5, 0.3
# Width of the outline that rounds a solid's corners.
ROUNDING = 0.8


def num(v):
    return f"{v:.2f}".rstrip("0").rstrip(".")


def poly(points, closed=False):
    """The path through `points`."""
    return "M" + "L".join(f"{num(x)} {num(y)}" for x, y in points) + ("Z" if closed else "")


def accent(body):
    """`body` in the accent role."""
    return f'<g class="accent">{body}</g>'


def line(d, width=None):
    return f'<path d="{d}"' + (f' stroke-width="{width}"' if width else "") + "/>"


def solid(d):
    return f'<path d="{d}" fill="currentColor" stroke-width=".8"/>'


def tint(d):
    return accent(f'<path d="{d}" fill="currentColor" fill-opacity="{TINT}" stroke="none"/>')


def dots(points, r):
    return "".join(
        f'<circle cx="{x}" cy="{y}" r="{r}" fill="currentColor" stroke="none"/>' for x, y in points
    )


def ring(r):
    return f'<circle cx="10" cy="10" r="{r}"/>'


def diag(along, across=0, center=(10, 10)):
    """The point `along` the bonds' diagonal (to the top right) from `center`, and `across` it."""
    r = 2**-0.5
    return center[0] + r * (along + across), center[1] + r * (across - along)


def ngon(n, r, center):
    """A regular polygon standing on its lowest side, its first corner at the top."""
    return [
        (center[0] + r * sin(2 * pi * k / n), center[1] - r * cos(2 * pi * k / n)) for k in range(n)
    ]


def head(tip, base, half_width=2.5):
    """An arrowhead with its tip at `tip`, the middle of its back at `base`."""
    dx, dy = tip[0] - base[0], tip[1] - base[1]
    length = hypot(dx, dy)
    nx, ny = -dy / length * half_width, dx / length * half_width
    back = (base[0] - nx, base[1] - ny), (base[0] + nx, base[1] + ny)
    return accent(solid(poly([tip, *back], True)))


# ---- the icons -------------------------------------------------------------------------

# The Rust `Icon` of each, in the order of the table.
ICONS = {}
# The bar of the text and line colour icons, which the app paints in the selection's colour.
VALUE_BAR = (
    '<rect id="value" x="3.5" y="16" width="13" height="2.4" rx="1.2"'
    ' fill="var(--value,currentColor)" stroke="none"/>'
)


def icon(name, variant, *parts):
    ICONS[name] = variant, "".join(parts)


def draw_tools():
    icon("select", "Select", line(poly([(3.5, 3.5), (16.5, 8.4), (10.8, 10.8), (8.4, 16.5)], True)))

    c = (9.6, 9.9)
    block = [diag(a, b, c) for a, b in ((-6.2, -3.6), (6.2, -3.6), (6.2, 3.6), (-6.2, 3.6))]
    sleeve = [diag(-1, -3.6, c), diag(-1, 3.6, c)]
    icon(
        "eraser",
        "Eraser",
        tint(poly([block[0], *sleeve, block[3]], True)),
        line(poly(block, True)),
        line(poly(sleeve)),
        line(poly([block[3], (17, block[3][1])])),
    )


def draw_bonds():
    def bond(half_length, across=0):
        return line(poly([diag(-half_length, across), diag(half_length, across)]))

    icon("bond-single", "Single", bond(9))
    icon("bond-double", "Double", bond(8.2, -2), accent(bond(8.2, 2)))
    icon("bond-triple", "Triple", accent(bond(7.6, -3.3)), bond(7.6), accent(bond(7.6, 3.3)))
    icon("bond-wedge", "Wedge", solid(poly([diag(-9), diag(8.4, -2.8), diag(8.4, 2.8)], True)))

    rungs = [(-8.4 + 3.36 * k, 0.35 + 0.57 * k) for k in range(6)]
    icon("bond-hash", "Hash", *(line(poly([diag(t, -w), diag(t, w)])) for t, w in rungs))

    # Half waves from end to end, each a cubic.
    length, height = 17 / 6, 3.0
    d = "M" + " ".join(map(num, diag(-8.5)))
    for k in range(6):
        start, side = -8.5 + k * length, height if k % 2 else -height
        curve = (
            diag(start + 0.36 * length, side),
            diag(start + 0.64 * length, side),
            diag(start + length),
        )
        d += "C" + " ".join(num(v) for p in curve for v in p)
    icon("bond-wavy", "Wavy", line(d))

    icon("bond-dative", "Dative", line(poly([diag(-9), diag(4.5)])), head(diag(9.2), diag(4.2)))
    icon("chain", "Chain", line(poly([(2.5, 12), (6.25, 8), (10, 12), (13.75, 8), (17.5, 12)])))


def draw_rings():
    outer, inner = ngon(6, 7.7, (10, 10)), ngon(6, 4.95, (10, 10))

    def inner_bond(k):
        (ax, ay), (bx, by) = inner[k], inner[k + 1]
        dx, dy = (bx - ax) * 0.04, (by - ay) * 0.04
        return line(poly([(ax + dx, ay + dy), (bx - dx, by - dy)]))

    icon(
        "benzene",
        "Benzene",
        line(poly(outer, True)),
        accent("".join(inner_bond(k) for k in (0, 2, 4))),
    )
    icon("cyclopentane", "Cyclopentane", line(poly(ngon(5, 7.8, (10, 10.7)), True)))
    icon("cyclohexane", "Cyclohexane", line(poly(outer, True)))


def draw_marks():
    icon("text", "Text", line("M4 6V4H16V6M10 4V16M7.8 16H12.2"))
    icon("reaction-arrow", "Arrow", line("M2.5 10H13"), head((17.8, 10), (12.8, 10)))
    icon(
        "equilibrium",
        "Equilibrium",
        line("M2.5 8H17.5L13.6 4.4"),
        accent(line("M17.5 12H2.5L6.4 15.6")),
    )

    # The electron arrows' arc, over the top from the left.
    (cx, cy), r = (9.6, 13), 6.9

    def at(degrees, radius=r):
        a = radians(degrees)
        return cx + radius * cos(a), cy + radius * sin(a)

    def arc(end):
        start, end = " ".join(map(num, at(175))), " ".join(map(num, at(end)))
        return line(f"M{start}A{r} {r} 0 0 1 {end}")

    icon("curly-arrow", "Curly", arc(-30), head(at(12), at(-30)))
    icon("fishhook-arrow", "FishHook", arc(12), accent(line(poly([at(12), at(-28, 3.6)]))))

    # Boxes side by side, under each other and both ways, on the line they are lined up on.
    def box(x, y, w, h):
        return f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="1"/>'

    icon("layout-row", "LayoutRow", accent(line("M1.8 10H18.2")), box(3, 5, 5, 10), box(12, 7, 5, 6))
    icon(
        "layout-column", "LayoutColumn", accent(line("M10 1.8V18.2")), box(5, 3, 10, 5), box(7, 12, 6, 5)
    )
    icon(
        "layout-grid",
        "LayoutGrid",
        box(3, 3, 5.5, 5.5),
        accent(box(11.5, 3, 5.5, 5.5)),
        accent(box(3, 11.5, 5.5, 5.5)),
        box(11.5, 11.5, 5.5, 5.5),
    )

    icon("bracket", "Bracket", line("M6.8 3H3.5V17H6.8M13.2 3H16.5V17H13.2"))
    icon(
        "more-arrows",
        "MoreArrows",
        line("M6 5.5H14"),
        head((18, 5.5), (13.6, 5.5), 2.2),
        head((2, 5.5), (6.4, 5.5), 2.2),
        line("M2.5 12.4H11.5V10.2L17.5 14.2L11.5 18.2V16H2.5Z"),
    )
    icon(
        "symbols",
        "Symbols",
        '<circle cx="7.6" cy="12.4" r="5"/>',
        line("M5 12.4H10.2M7.6 9.8V15"),
        accent(dots([(13, 3.8), (17, 3.8)], 1.5)),
    )
    icon(
        "shapes",
        "Shapes",
        line("M2.5 2.5H12V11H2.5Z"),
        accent('<circle cx="12.6" cy="12.6" r="4.9"/>'),
    )
    lobe = "M10 10C5.2 6 5.6 1.8 10 1.8C14.4 1.8 14.8 6 10 10Z"
    icon(
        "orbitals",
        "Orbitals",
        tint(lobe),
        accent(line(lobe)),
        line("M10 10C5.2 14 5.6 18.2 10 18.2C14.4 18.2 14.8 14 10 10Z"),
    )
    icon(
        "table",
        "Table",
        tint("M2.5 8V5.5A1.5 1.5 0 0 1 4 4H16A1.5 1.5 0 0 1 17.5 5.5V8Z"),
        '<rect x="2.5" y="4" width="15" height="12" rx="1.5"/>',
        line("M2.5 8H17.5M2.5 12H17.5M7.5 8V16"),
    )

    def orbit(degrees):
        a = radians(degrees)
        return " ".join(map(num, (10 + 7.5 * cos(a), 10 + 3.3 * sin(a))))

    icon(
        "rotate-3d",
        "Rotate3D",
        '<ellipse cx="10" cy="10" rx="3.1" ry="7.5"/>',
        line(f"M{orbit(-24)}A7.5 3.3 0 1 0 {orbit(66)}"),
        head((17.9, 11.7), (13.4, 13), 2.4),
    )


def draw_format():
    icon(
        "bold", "Bold", line("M6 4H10.4A3 3 0 0 1 10.4 10H6M6 4V16H11.2A3 3 0 0 0 11.2 10H6", BOLD)
    )
    icon("italic", "Italic", line("M8.6 4H14.2M5.8 16H11.4M11.5 4L8.5 16"))

    def two(y):
        """A small 2 with its top at `y`."""
        return line(
            f"M12.9 {num(y + 1.5)}A1.9 1.9 0 0 1 16.6 {num(y + 2)}"
            f"C16.6 {num(y + 3.4)} 12.9 {num(y + 4.2)} 12.9 {num(y + 5.6)}H16.9",
            WIDTH * 0.87,
        )

    icon("subscript", "Subscript", line("M3 4.5L10.2 13.5M10.2 4.5L3 13.5"), accent(two(11.6)))
    icon("superscript", "Superscript", line("M3 7.5L10.2 16.5M10.2 7.5L3 16.5"), accent(two(2.6)))
    icon("symbol", "Symbol", line("M15 6V4H5L10.8 10L5 16H15V14"))
    icon(
        "text-label",
        "TextLabel",
        line("M3 5H12.5L17 10L12.5 15H3Z"),
        line("M5.8 11.4L8.4 8.6L11 11.4"),
    )
    icon("align-left", "AlignLeft", line("M3 4.5H17M3 11.5H17"), accent(line("M3 8H11M3 15H11")))
    icon(
        "align-center",
        "AlignCenter",
        line("M3 4.5H17M3 11.5H17"),
        accent(line("M6 8H14M6 15H14")),
    )
    icon("align-right", "AlignRight", line("M3 4.5H17M3 11.5H17"), accent(line("M9 8H17M9 15H17")))
    icon("text-color", "TextColor", line("M5 13L10 2.5L15 13M6.7 9.5H13.3"), VALUE_BAR)
    icon("line-color", "LineColor", line("M4.5 12.7L15.5 2.7"), VALUE_BAR)
    icon(
        "line-width",
        "LineWidth",
        line("M3 4.2H17", 1),
        line("M3 9H17", 2),
        accent(line("M3.6 15H16.4", 3.6)),
    )
    hexagon = poly(ngon(6, 7.7, (10, 10)), True)
    icon("ring-fill", "RingFill", tint(hexagon), line(hexagon))
    v = ngon(6, 6.5, (8.7, 8.6))
    s = [(x + 2.7, y + 2.7) for x, y in v]
    shade = [v[1], s[1], s[2], s[3], s[4], v[4], v[3], v[2]]
    icon("shadow", "Shadow", tint(poly(shade, True)), line(poly(v, True)))


def draw_files():
    icon("new", "New", line("M5 2.5H12L15.5 6V17.5H5Z"), accent(line("M12 2.5V6H15.5")))
    icon(
        "open",
        "Open",
        tint("M2.5 9.3H17.5V16H2.5Z"),
        line("M2.5 16V4.5H7.5L9.5 6.8H17.5V16Z"),
        accent(line("M2.5 9.6H17.5")),
    )
    icon(
        "save",
        "Save",
        line("M3 3H14L17 6V17H3Z"),
        tint("M6 11.5H14V17H6Z"),
        line("M6 17V11.5H14V17"),
        accent(line("M6.5 3V7H12.5V3")),
    )
    icon(
        "undo",
        "Undo",
        line("M3 7.5H12.4A4.6 4.6 0 0 1 12.4 16.7H8"),
        accent(line("M7 3.5L3 7.5L7 11.5")),
    )
    icon(
        "redo",
        "Redo",
        line("M17 7.5H7.6A4.6 4.6 0 0 0 7.6 16.7H12"),
        accent(line("M13 3.5L17 7.5L13 11.5")),
    )


def draw_panels():
    icon(
        "chevrons-right",
        "ChevronsRight",
        line("M4.5 5L9.5 10L4.5 15"),
        accent(line("M10.5 5L15.5 10L10.5 15")),
    )
    icon(
        "chevrons-left",
        "ChevronsLeft",
        line("M15.5 5L10.5 10L15.5 15"),
        accent(line("M9.5 5L4.5 10L9.5 15")),
    )
    icon("drag-handle", "DragHandle", dots([(x, y) for x in (7.5, 12.5) for y in (4.5, 10, 15.5)], 1.5))
    icon(
        "duplicate",
        "Duplicate",
        line("M7 7V3H17V13H13"),
        tint("M3 7H13V17H3Z"),
        accent(line("M3 7H13V17H3Z")),
    )
    icon("close", "Close", line("M5 5L15 15M15 5L5 15"))
    icon("more", "More", dots([(4, 10), (10, 10), (16, 10)], 1.7))
    icon("chevron-down", "ChevronDown", line("M5 7.5L10 12.5L15 7.5"))
    icon("chevron-up", "ChevronUp", line("M5 12.5L10 7.5L15 12.5"))
    icon("toggle-on", "ToggleOn", ring(7), accent(dots([(10, 10)], 3.6)))
    icon("toggle-off", "ToggleOff", ring(7))
    icon(
        "globe",
        "Globe",
        ring(7.5),
        line("M2.5 10H17.5"),
        accent('<ellipse cx="10" cy="10" rx="3.4" ry="7.5"/>'),
    )
    tube = [diag(-9), diag(-6.3, -1.9), diag(1.6, -1.9), diag(1.6, 1.9), diag(-6.3, 1.9)]
    bulb = [diag(3.8, -1.7), diag(8, -1.7), diag(8, 1.7), diag(3.8, 1.7)]
    icon(
        "eyedropper",
        "Eyedropper",
        line(poly(tube, True)),
        accent(solid(poly(bulb, True))),
        line(poly([diag(2.4, -4), diag(2.4, 4)])),
    )
    lids = line(
        "M2 10C4.4 6.2 7.2 4.6 10 4.6C12.8 4.6 15.6 6.2 18 10"
        "C15.6 13.8 12.8 15.4 10 15.4C7.2 15.4 4.4 13.8 2 10Z"
    )
    icon("eye", "Eye", lids, accent(dots([(10, 10)], 2.7)))
    icon("eye-closed", "EyeClosed", lids, ring(2.5), accent(line("M3.5 16.5L16.5 3.5")))


def draw_actions():
    """The toolbar's buttons that carry a label too."""
    atoms = [(3.4, 13), (7, 6.5), (11, 13)]
    icon(
        "optimize",
        "Optimize",
        line("M3.4 13L7 6.5L11 13"),
        dots(atoms, 1.9),
        accent(line("M15.8 3.5V12")),
        head((15.8, 16.8), (15.8, 12), 2.2),
    )
    broom = poly([diag(0.4, -2.4), diag(0.4, 2.4), diag(-7.6, 4.6), diag(-7.6, -4.6)], True)
    icon(
        "cleanup",
        "Cleanup",
        line(poly([diag(8.8), diag(0.6)])),
        tint(broom),
        accent(line(broom) + line(poly([diag(-3.6), diag(-7.6)]))),
    )
    icon(
        "fit",
        "Fit",
        line("M2.8 6.5V2.8H6.5M13.5 2.8H17.2V6.5M17.2 13.5V17.2H13.5M6.5 17.2H2.8V13.5"),
        accent(line(poly(ngon(6, 3.9, (10, 10)), True))),
    )
    icon(
        "conformers",
        "Conformers",
        line(
            "M2 4C2.2 9.5 3 12.4 5.7 12.4C8.4 12.4 8 7.6 9.6 7.6"
            "C11.4 7.6 10.6 16.6 14 16.6C17 16.6 17.8 10 18 3.5"
        ),
        accent(dots([(5.7, 9.4), (14, 13.5)], 1.6)),
    )
    icon(
        "to-2d",
        "To2D",
        line(
            "M3 7A2.6 2.6 0 0 1 8 7.6C8 10 3 11 3 14H8.4"
            "M11.4 5V14H13A4.5 4.5 0 0 0 13 5Z"
        ),
        accent(line("M3 17.2H17.2")),
    )
    icon(
        "save-image",
        "SaveImage",
        '<rect x="2.5" y="3.5" width="15" height="13" rx="1.5"/>',
        line("M2.8 14L7.5 9L11.5 13.2L13.6 11.2L17.2 14.6"),
        accent(dots([(13.4, 7.2)], 1.6)),
    )
    square = "M4.5 4.5H15.5V15.5H4.5Z"
    icon("stop", "Stop", tint(square), accent(line(square)))


def svg(body, orange="#E4482A"):
    """The icon as a file: the ink takes the text colour around it, the accent brand orange."""
    body = body.replace('class="accent"', f'class="accent" color="{orange}" stroke="{orange}"')
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" width="20" height="20"'
        f' fill="none" stroke="currentColor" stroke-width="{WIDTH}" stroke-linecap="round"'
        f' stroke-linejoin="round">{body}</svg>\n'
    )


# ---- the table: the SVGs flattened -----------------------------------------------------

# How far a flattened curve may stray, in the grid's units: 0.03 px at 64 px.
TOLERANCE = 0.01


def arc_points(center, rx, ry, start, sweep):
    """Points along an ellipse's arc, both ends included."""
    step = 2 * acos(1 - TOLERANCE / max(rx, ry))
    n = max(1, ceil(abs(sweep) / step))
    angles = [start + sweep * k / n for k in range(n + 1)]
    return [(center[0] + rx * cos(a), center[1] + ry * sin(a)) for a in angles]


def svg_arc(p, rx, ry, large, sweep, q):
    """The points after `p` of the path command A with no rotation (SVG 1.1, F.6.5)."""
    x, y = (p[0] - q[0]) / 2 / rx, (p[1] - q[1]) / 2 / ry
    squared = x * x + y * y
    scale = sqrt(max(0, 1 / squared - 1)) * (1 if large != sweep else -1)
    # A chord longer than the ellipse is wide widens it to fit.
    grow = max(1, sqrt(squared))
    rx, ry, x, y = rx * grow, ry * grow, x / grow, y / grow
    ux, uy = scale * y, -scale * x
    center = (p[0] + q[0]) / 2 + ux * rx, (p[1] + q[1]) / 2 + uy * ry
    start, end = atan2(y - uy, x - ux), atan2(-y - uy, -x - ux)
    turn = (end - start) % (2 * pi) if sweep else -((start - end) % (2 * pi))
    return arc_points(center, rx, ry, start, turn)[1:]


def cubic(p, a, b, q):
    """The points after `p` of a cubic Bezier curve."""
    bend = max(
        hypot(p[0] - 2 * a[0] + b[0], p[1] - 2 * a[1] + b[1]),
        hypot(a[0] - 2 * b[0] + q[0], a[1] - 2 * b[1] + q[1]),
    )
    n = max(1, ceil(sqrt(0.75 * bend / TOLERANCE)))

    def at(t):
        s = 1 - t
        w = s**3, 3 * s * s * t, 3 * s * t * t, t**3
        return tuple(sum(k * v[i] for k, v in zip(w, (p, a, b, q))) for i in (0, 1))

    return [at(k / n) for k in range(1, n + 1)]


def subpaths(d):
    """The (points, closed) of a path of absolute M, L, H, V, C, A and Z."""
    out, points = [], []
    for command, text in re.findall(r"([A-Za-z])([^A-Za-z]*)", d):
        v = [float(n) for n in re.findall(r"-?[\d.]+", text)]
        if command == "M":
            points = [(v[0], v[1])]
            out.append([points, False])
        elif command == "L":
            points.append((v[0], v[1]))
        elif command == "H":
            points.append((v[0], points[-1][1]))
        elif command == "V":
            points.append((points[-1][0], v[0]))
        elif command == "C":
            points += cubic(points[-1], *zip(v[::2], v[1::2]))
        elif command == "A":
            assert v[2] == 0, "a rotated arc"
            points += svg_arc(points[-1], v[0], v[1], v[3], v[4], (v[5], v[6]))
        elif command == "Z":
            out[-1][1] = True
        else:
            raise ValueError(f"path command {command}")
    return [(tidy(points, closed), closed) for points, closed in out]


def tidy(points, closed):
    """`points` rounded for the table, without repeats."""
    out = []
    for x, y in points:
        p = round(x, 3), round(y, 3)
        if not out or hypot(p[0] - out[-1][0], p[1] - out[-1][1]) > 0.002:
            out.append(p)
    if closed and hypot(out[0][0] - out[-1][0], out[0][1] - out[-1][1]) <= 0.002:
        out.pop()
    return out


def outline(element):
    """The (points, closed) of an SVG shape."""
    a = {k: element.get(k) for k in element.keys()}
    get = lambda *names: [float(a[n]) for n in names]
    kind = element.tag.rpartition("}")[2]
    if kind == "path":
        return subpaths(a["d"])
    if kind in ("circle", "ellipse"):
        rx, ry = get("r", "r") if kind == "circle" else get("rx", "ry")
        return [(tidy(arc_points(get("cx", "cy"), rx, ry, 0, 2 * pi), True), True)]
    if kind == "rect":
        x, y, w, h, r = get("x", "y", "width", "height", "rx")
        corners = [(x + w - r, y + h - r), (x + r, y + h - r), (x + r, y + r), (x + w - r, y + r)]
        points = [p for k, c in enumerate(corners) for p in arc_points(c, r, r, k * pi / 2, pi / 2)]
        return [(tidy(points, True), True)]
    raise ValueError(f"element {kind}")


def cross(o, a, b):
    return (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])


def is_convex(points):
    """Whether `points`, clockwise on the screen (as `clockwise` puts them), turn one way only."""
    n = len(points)
    return all(cross(points[k - 1], points[k], points[(k + 1) % n]) > -1e-3 for k in range(n))


def clockwise(points):
    area = sum(a[0] * b[1] - b[0] * a[1] for a, b in zip(points, points[1:] + points[:1]))
    return points if area > 0 else points[::-1]


def convex_pieces(points):
    """A simple polygon cut into convex ones: ears are cut off, then joined while they can be."""
    points = clockwise(points)
    if is_convex(points):
        return [points]
    rest, pieces = points[:], []
    while len(rest) > 3:
        n = len(rest)
        for k in range(n):
            a, b, c = rest[k - 1], rest[k], rest[(k + 1) % n]
            others = (p for p in rest if p not in (a, b, c))
            inside = any(min(cross(a, b, p), cross(b, c, p), cross(c, a, p)) >= 0 for p in others)
            if cross(a, b, c) > 0 and not inside:
                pieces.append([a, b, c])
                del rest[k]
                break
        else:
            raise ValueError("not a simple polygon")
    pieces.append(rest)

    def join():
        for i, p in enumerate(pieces):
            for j, q in enumerate(pieces[:i]):
                for k in range(len(p)):
                    a, b = p[k - 1], p[k]
                    if b in q and q[(q.index(b) + 1) % len(q)] == a:
                        m = q.index(a)
                        # Round p from b to a, then round q from after a to before b.
                        joined = p[k:] + p[:k] + (q[m:] + q[:m])[1:-1]
                        if is_convex(joined):
                            pieces[j] = joined
                            del pieces[i]
                            return True
        return False

    while join():
        pass
    return pieces


def rounded(points, r):
    """A convex polygon grown by `r`, its corners round: a solid with a round-joined outline."""
    points = clockwise(points)
    assert is_convex(points), "a solid with an outline is convex"
    out, n = [], len(points)
    for k in range(n):
        (ax, ay), p, (bx, by) = points[k - 1], points[k], points[(k + 1) % n]
        start = atan2(p[1] - ay, p[0] - ax) - pi / 2
        turn = (atan2(by - p[1], bx - p[0]) - pi / 2 - start) % (2 * pi)
        out += arc_points(p, r, r, start, turn)
    return tidy(out, True)


def parts(text):
    """The primitives of an SVG, back to front: (role, paint, points)."""
    out = []

    def walk(element, role, style):
        style = {**style, **{k: element.get(k) for k in style if element.get(k) is not None}}
        role = "Accent" if element.get("class") == "accent" else role
        role = "Value" if element.get("id") == "value" else role
        if len(element) or element.tag.endswith(("svg", "}g")):
            for child in element:
                walk(child, role, style)
            return
        width = float(style["stroke-width"]) if style["stroke"] != "none" else 0
        for points, closed in outline(element):
            if style["fill"] != "none":
                opacity = float(style["fill-opacity"])
                # A solid's outline is in its own colour, so the two are one shape.
                pieces = [rounded(points, width / 2)] if width else convex_pieces(points)
                assert not width or opacity == 1
                out.extend((role, f"Fill({opacity})", piece) for piece in pieces)
            else:
                kind = "Loop" if closed else "Line"
                out.append((role, f"{kind}({round(width, 3)})", points))

    style = {"fill": "none", "fill-opacity": "1", "stroke": "none", "stroke-width": "1"}
    walk(ET.fromstring(text), "Ink", style)
    return out


def digest(svgs):
    """SHA-256 of the SVGs in the order of the table, as the test in icons.rs takes it."""
    return hashlib.sha256("".join(svgs.values()).encode()).hexdigest()


def table(svgs):
    out = [
        "// Generated by scripts/icons.py from the icons it draws (assets/icons/*.svg); do not edit",
        "// by hand. To change an icon, change it there and run: python scripts/icons.py",
        "",
        "//! The icons' shapes, flattened, on the 20 x 20 grid.",
        "",
        "// A coordinate may happen to read as pi or the square root of 2.",
        "#![allow(clippy::approx_constant)]",
        "",
        "use super::Paint::{Fill, Line, Loop};",
        "use super::Role::{Accent, Ink, Value};",
        "use super::{Icon, Part};",
        "",
        "/// The shapes of `icon`, back to front.",
        "pub(super) fn parts(icon: Icon) -> &'static [Part] {",
        "    match icon {",
    ]
    for name, text in svgs.items():
        out.append(f"        // {name}.svg")
        out.append(f"        Icon::{ICONS[name][0]} => &[")
        for role, paint, points in parts(text):
            listed = ", ".join(f"({float(x)}, {float(y)})" for x, y in points)
            fields = f"role: {role}, paint: {paint}, points: &[{listed}]"
            out.append(f"            Part {{ {fields} }},")
        out.append("        ],")
    out += [
        "    }",
        "}",
        "",
        "/// Every icon with its SVG.",
        "#[cfg(test)]",
        f"pub(super) const ALL: [(Icon, &str); {len(svgs)}] = [",
        *(
            f'    (Icon::{ICONS[name][0]}, include_str!("../../../assets/icons/{name}.svg")),'
            for name in svgs
        ),
        "];",
        "",
        "/// SHA-256 of the SVGs, in that order, the table was made with.",
        "#[cfg(test)]",
        f'pub(super) const SVGS_SHA256: &str = "{digest(svgs)}";',
    ]
    return "\n".join(out) + "\n"


# ---- the preview: the states, as `button_colors` in src/widgets/icons.rs works them out ------

STATES = ("normal", "hover", "mixed", "selected", "disabled")


def themes():
    """The colours of each theme, from src/theme.rs."""
    tokens, module = {"WHITE": "#FFFFFF"}, ""
    for text in THEME.read_text(encoding="utf-8").splitlines():
        if m := re.match(r"pub mod (\w+)", text):
            module = m[1] + "."
        elif text == "}":
            module = ""
        elif m := re.match(r"\s*pub const (\w+): Color32 = Color32::from_rgb\((.*)\);", text):
            tokens[module + m[1]] = "#" + "".join(f"{int(v, 16):02X}" for v in m[2].split(", "))
    keys = ("surface", "tile", "hover", "ink", "accent", "border", "tint", "on_tint")
    light = "light.PANEL WHITE light.HOVER light.TEXT ORANGE light.BORDER TINT ORANGE_TEXT"
    dark = (
        "DARK_SURFACE dark.RAISED dark.HOVER dark.TEXT ORANGE_ON_DARK dark.BORDER dark.TINT"
        " ORANGE_ON_DARK"
    )
    return {
        theme: dict(zip(keys, (tokens[name] for name in names.split())))
        for theme, names in (("light", light), ("dark", dark))
    }


def mix(a, b, t):
    pairs = ((int(a[i : i + 2], 16), int(b[i : i + 2], 16)) for i in (1, 3, 5))
    return "#" + "".join(f"{round(x + (y - x) * t):02X}" for x, y in pairs)


def colors(c, state):
    """The four colours of a button of the theme `c`: ground, border, ink and accent."""
    if state == "selected":
        return c["tint"], c["accent"], c["ink"], c["on_tint"]
    if state == "mixed":
        border = mix(c["border"], c["accent"], 0.5)
        return mix(c["tile"], c["tint"], 0.5), border, c["ink"], c["on_tint"]
    if state == "disabled":
        faded = mix(c["tile"], c["ink"], 0.35)
        return c["tile"], c["border"], faded, faded
    ground = c["hover"] if state == "hover" else c["tile"]
    return ground, c["border"], c["ink"], c["accent"]


def preview():
    out = [
        "<!DOCTYPE html><meta charset=utf-8><title>Icons</title><style>",
        "body{margin:0;font:14px sans-serif}section{padding:16px 24px}",
        "div{display:grid;grid-template-columns:repeat(25,34px);gap:5px}",
        "i{display:grid;place-items:center;width:32px;height:32px;border:1px solid;",
        "border-radius:6px}svg{width:18px;height:18px}</style>",
    ]
    for theme, c in themes().items():
        out.append(f'<section style="background:{c["surface"]};color:{c["ink"]}">')
        for state in STATES:
            ground, border, ink, orange = colors(c, state)
            style = f"background:{ground};border-color:{border};color:{ink}"
            tiles = (
                f'<i style="{style}" title="{name}">{svg(body, orange)}</i>'
                for name, (_, body) in ICONS.items()
            )
            out += [f"<h3>{theme}, {state}</h3><div>", *tiles, "</div>"]
        out.append("</section>")
    return "\n".join(out)


def main():
    drawings = draw_tools, draw_bonds, draw_rings, draw_marks, draw_format, draw_files, draw_panels
    for draw in (*drawings, draw_actions):
        draw()
    svgs = {name: svg(body) for name, (_, body) in ICONS.items()}
    files = {SVGS / f"{name}.svg": text for name, text in svgs.items()}
    files[TABLE] = table(svgs)
    unknown = sorted(set(SVGS.glob("*.svg")) - set(files))
    if sys.argv[1:] == ["--check"]:
        read = lambda path: path.read_text(encoding="utf-8") if path.exists() else None
        stale = [path for path, text in files.items() if read(path) != text] + unknown
        for path in stale:
            print(f"not what scripts/icons.py draws: {path.relative_to(ROOT)}")
        sys.exit(1 if stale else 0)
    if len(sys.argv) == 3 and sys.argv[1] == "--preview":
        Path(sys.argv[2]).write_text(preview(), encoding="utf-8")
        return
    if sys.argv[1:]:
        sys.exit(__doc__)
    for path, text in files.items():
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8", newline="\n")
    for path in unknown:
        print(f"no icon of scripts/icons.py: {path.relative_to(ROOT)}")
    print(f"{len(svgs)} icons")


if __name__ == "__main__":
    main()
