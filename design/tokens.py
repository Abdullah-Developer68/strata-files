#!/usr/bin/env python3
"""Single source of truth for the design system.

Values marked "measured" were read from Linear's web app (dark theme) with getComputedStyle.
"sampled" ones were read off screenshots of it, so they can be a few steps out per channel.
The light theme starts from the light primitives Linear ships in its stylesheet; the steps in
between are derived with the same LCH ladder, and are marked "derived".

`python3 tokens.py` writes tokens.json (for people and FigCraft) and ../src/ui/tokens.rs.
"""
import json, math, pathlib

def lch(l, c, h, a=1.0):
    """CSS lch() (D50) -> sRGB hex, gamut-clipped, as Chrome paints it."""
    hr = math.radians(h); A, B = c * math.cos(hr), c * math.sin(hr)
    fy = (l + 16) / 116; fx = fy + A / 500; fz = fy - B / 200
    e, k = 216 / 24389, 24389 / 27
    f = lambda t: t ** 3 if t ** 3 > e else (116 * t - 16) / k
    X, Y, Z = 0.9642956764295677 * f(fx), (((l + 16) / 116) ** 3 if l > k * e else l / k), 0.8251046025104602 * f(fz)
    x = 0.955473421488075 * X - 0.02309845494876471 * Y + 0.06325924320057072 * Z
    y = -0.0283697093338637 * X + 1.0099953980813041 * Y + 0.021041441191917323 * Z
    z = 0.012314014864481998 * X - 0.020507649298898964 * Y + 1.330365926242124 * Z
    r = 3.2409699419045226 * x - 1.537383177570094 * y - 0.4986107602930034 * z
    g = -0.9692436362808796 * x + 1.8759675015077202 * y + 0.04155505740717559 * z
    b = 0.05563007969699366 * x - 0.20397695888897652 * y + 1.0569715142428786 * z
    enc = lambda v: 0 if v <= 0 else 1 if v >= 1 else (12.92 * v if v <= 0.0031308 else 1.055 * v ** (1 / 2.4) - 0.055)
    out = "#%02x%02x%02x" % tuple(round(enc(v) * 255) for v in (r, g, b))
    return out if a >= 1 else out + "%02x" % round(a * 255)

M, S, D = "measured", "sampled", "derived"
# name: (dark, dark source, light, light source, what it's for)
COLORS = {
    "bg/sidebar":        (lch(2.595, .4, 272), M, "#efeff0", M, "App background behind the sidebar"),
    "bg/base":           (lch(5.52, .4, 272), M, "#f9f9fa", M, "Content panel"),
    "bg/raised":         (lch(9.232, .85, 272), M, "#ffffff", D, "Cards, settings groups, group headers"),
    "bg/field":          (lch(13.861, 1.139, 272), M, "#ffffff", D, "Selects and inputs on a panel"),
    "bg/popover":        (lch(12.72, .85, 272), M, "#ffffff", D, "Menus, popovers, command palette"),
    "bg/popover-field":  (lch(17.349, 1.139, 272), M, "#f1f1f3", D, "Fields and off-state chips inside a popover"),
    "bg/chip-on":        (lch(23.906, 1.429, 272), M, "#dddde1", D, "Active segment or chip inside a popover"),
    "bg/control":        (lch(10.149, .689, 272), M, "#ececee", D, "Round icon buttons and inactive tabs"),
    "bg/control-active": (lch(18.634, 1.075, 272), M, "#dfdfe3", D, "Pressed or open icon button, active tab"),
    "bg/nav-hover":      (lch(8.445, 1.3, 272), M, "#e6e6e9", D, "Sidebar row under the pointer"),
    "bg/nav-active":     (lch(13.845, 1.3, 272), M, "#dfdfe3", D, "Selected sidebar row"),
    "bg/row-hover":      ("#1a1a1b", S, "#f3f3f5", D, "List row under the pointer"),
    "bg/row-selected":   (lch(13.395, 7, 280), D, "#e6e8f8", D, "Selected list row"),
    "bg/menu-hover":     ("#303234", S, "#f0f0f2", D, "Highlighted menu or palette row"),
    "border/panel":      (lch(9.84, 1.48, 272), M, "#e2e2e2", M, "Content panel outline and hairlines"),
    "border/control":    (lch(16.32, 1.48, 272), M, "#dcdce0", D, "Pills, tags, inputs"),
    "border/popover":    (lch(21.36, 1.93, 272), M, "#d9d9de", D, "Popover outline"),
    "border/checkbox":   (lch(48.72, 1.48, 272), M, "#b0b5c0", D, "Unchecked checkbox"),
    "text/primary":      (lch(100, 0, 272), M, "#23252a", D, "Titles and selected labels"),
    "text/secondary":    (lch(90.451, 1.2, 272), M, "#3c4149", D, "Body text and button labels"),
    "text/tertiary":     (lch(61.803, 1.2, 272), M, "#6f6e77", D, "Metadata, idle nav labels"),
    "text/quaternary":   (lch(36.975, 1.2, 272), M, "#9b9ba3", D, "Placeholders and disabled text"),
    "accent/base":       (lch(47.918, 59.303, 288.421), M, lch(47.918, 59.303, 288.421), D, "Primary buttons, switches on, focus"),
    "accent/hover":      (lch(53.9, 58, 288.421), D, lch(42.5, 60, 288.421), D, "Primary button under the pointer"),
    "accent/on":         (lch(100, 5, 288.421), M, "#ffffff", D, "Text on the accent"),
    "control/off":       (lch(47.551, .913, 272), M, "#c7c7cd", D, "Switch track when off"),
    "status/red":        ("#f04e4e", S, "#d83b3b", D, "Danger, overdue"),
    "status/orange":     ("#f6873f", S, "#d9731a", D, "Archives, warnings"),
    "status/yellow":     ("#dbbe3d", S, "#b98900", D, "In progress, folders starred"),
    "status/green":      ("#5dab69", S, "#2e8f5f", D, "Done, success"),
    "status/blue":       ("#037eee", S, "#1f7fe0", D, "Folders and links"),
    "status/purple":     ("#b987ff", S, "#8b4fe0", D, "Media"),
    "status/teal":       ("#03bdcf", S, "#138299", D, "Code"),
}
# name: (size, weight, line height, letter spacing, use)
TYPE = {
    "title":    (24, 500, 32, -0.16, "Page title"),
    "heading":  (15, 500, 23, 0, "Section heading, dialog title"),
    "palette":  (15, 400, 23, 0, "Command palette row"),
    "ui":       (13, 500, 16, 0, "Navigation, list titles, buttons"),
    "body":     (13, 450, 20, 0, "Values, descriptions"),
    "small":    (12, 500, 15, 0, "Compact buttons, chips, group counts"),
    "meta":     (12, 450, 15, 0, "Dates, sizes, shortcuts"),
    "micro":    (11, 450, 14, 0, "Badges"),
}
RADIUS = {"kbd": 4, "tab": 6, "control": 8, "card": 10, "panel": 12, "tile": 14, "dialog": 21, "full": 9999}
SPACE = {"1": 2, "2": 4, "3": 6, "4": 8, "5": 10, "6": 12, "7": 16, "8": 20, "9": 24, "10": 32}
SIZE = {"nav-row": 28, "list-row": 44, "group-row": 36, "menu-row": 32, "palette-row": 46, "icon-button": 28,
        "button-sm": 24, "button": 28, "button-lg": 32, "sidebar": 244, "header": 44, "icon": 14, "icon-lg": 16, "switch-w": 28, "switch-h": 18}
SHADOW = {
    "panel":   [(0, .5, 1, 1, .30)],
    "popover": [(0, 3, 8, 0, .125), (0, 2, 5, 0, .125), (0, 1, 1, 0, .125)],
    "dialog":  [(0, 4, 40, 0, .10), (0, 3, 20, 0, .125), (0, 3, 12, 0, .125), (0, 2, 8, 0, .125), (0, 1, 1, 0, .125)],
}
MOTION = {"fast": 150}

def write():
    here = pathlib.Path(__file__).resolve().parent
    doc = {"colors": {n: {"dark": d, "darkSource": ds, "light": l, "lightSource": ls, "use": u} for n, (d, ds, l, ls, u) in COLORS.items()},
           "type": {n: dict(zip(("size", "weight", "lineHeight", "letterSpacing", "use"), v)) for n, v in TYPE.items()},
           "radius": RADIUS, "space": SPACE, "size": SIZE, "motionMs": MOTION,
           "shadow": {n: [dict(zip(("x", "y", "blur", "spread", "alpha"), s)) for s in v] for n, v in SHADOW.items()}}
    (here / "tokens.json").write_text(json.dumps(doc, indent=2) + "\n")
    ident = lambda n: n.replace("/", "_").replace("-", "_")
    r = ["//! Generated by design/tokens.py. Don't edit by hand.\n\n#![allow(dead_code)]\n\nuse rune::Color;\nuse rune::tok::TextStyle;\n",
         "/// Every colour of the design system, resolved for one theme.\n#[derive(Clone, Copy)]\npub struct Colors {"]
    r += [f"    /// {u}.\n    pub {ident(n)}: Color," for n, (_, _, _, _, u) in COLORS.items()]
    r.append("}\n")
    for mode, i in (("dark", 0), ("light", 2)):
        r.append(f"pub fn {mode}() -> Colors {{\n    Colors {{")
        r += [f"        {ident(n)}: Color::srgb(0x{v[i][1:7]})," for n, v in COLORS.items()]
        r.append("    }\n}\n")
    r.append("pub mod ty {\n    use super::TextStyle;")
    r += [f"    /// {u}.\n    pub fn {n}() -> TextStyle {{ TextStyle::new({s}.0, {w}.0).lh({lh}.0) }}" for n, (s, w, lh, _, u) in TYPE.items()]
    r.append("}\n\npub mod radius {")
    r += [f"    pub const {n.upper()}: f32 = {v}.0;" for n, v in RADIUS.items()]
    r.append("}\n\npub mod size {")
    r += [f"    pub const {n.upper().replace('-', '_')}: f32 = {v}.0;" for n, v in SIZE.items()]
    r.append("}")
    out = here.parent / "src" / "ui" / "tokens.rs"; out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text("\n".join(r) + "\n")
    return doc

if __name__ == "__main__":
    write()
