#!/usr/bin/env python3
"""Builds linear-design-system.figcraft from tokens.py and icons.py with figcraft-cli."""
import json, pathlib, re, subprocess, sys
from tokens import COLORS, TYPE, RADIUS, SPACE, SIZE, SHADOW, write
from icons import ICONS

HERE = pathlib.Path(__file__).resolve().parent
OUT = HERE / "linear-design-system.figcraft"
steps, n = [], 0
def cmd(command, _as=None, **params):
    s = {"command": command, "params": params}
    if _as: s["as"] = _as
    steps.append(s)
def uid(p="n"):
    global n; n += 1; return f"{p}{n}"
ref = lambda name, field=None: {"$ref": name, **({"field": field} if field else {})}
var = lambda name: {"$var": name}

# ---- node helpers: each returns a node.create params tree ----
def text(s, style="ui", color="text/primary", x=None, y=None, **props):
    size, weight, lh, ls, _ = TYPE[style]
    p = {"type": "text", "text": s, "name": props.pop("name", s[:40]),
         "props": {"fontFamily": "Inter", "fontSize": size, "fontWeight": weight, "lineHeight": lh, "letterSpacing": ls,
                   "textAutoResize": "widthAndHeight", "fill": var(color), **props}}
    if x is not None: p["x"], p["y"] = x, y
    return p
def scaled(d, k):
    """Scales path data. An arc's rotation and flags stay as they are."""
    out, args, op = [], 0, ""
    for t in re.findall(r"[A-Za-z]|-?(?:\d+\.\d+|\.\d+|\d+)", d):
        if t.isalpha(): op, args = t, 0; out.append(t); continue
        out.append(t if op in "aA" and args % 7 in (2, 3, 4) else f"{float(t) * k:g}"); args += 1
    return " ".join(out)
def icon(name, color="text/tertiary", size=14, **props):
    d = scaled(ICONS[name], size / 16)
    return {"type": "frame", "name": f"icon/{name}", "width": size, "height": size,
            "props": {"fill": "none", "clip": False, **props},
            "children": [{"type": "vector", "path": d, "x": 0, "y": 0, "name": name,
                          "props": {"fill": "none", "stroke": var(color), "strokeWeight": 1.35 * size / 16, "strokeCap": "round", "strokeJoin": "round", "strokeAlign": "center",
                                    "constraints": {"horizontal": "scale", "vertical": "scale"}}}]}
def box(name, children=(), fill=None, w=None, h=None, r=0, stroke=None, layout=None, pad=0, gap=0, main="min", cross="center", x=None, y=None, shadow=None, sizing=("hug", "hug"), **props):
    pr = {"fill": var(fill) if fill else "none", "cornerRadius": r, "clip": props.pop("clip", False)}
    if stroke: pr.update(stroke=var(stroke), strokeWeight=1, strokeAlign="inside")
    if shadow: pr["effects"] = [{"type": "dropShadow", "offset": [a, b], "radius": c, "spread": d, "color": "#000000%02x" % round(al * 255)} for a, b, c, d, al in SHADOW[shadow]]
    if layout: pr.update(layout=layout, gap=gap, padding=pad, mainAlign=main, crossAlign=cross, sizingH="fixed" if w else sizing[0], sizingV="fixed" if h else sizing[1])
    pr.update(props)
    p = {"type": "frame", "name": name, "width": w or 100, "height": h or 32, "props": pr, "children": list(children)}
    if x is not None: p["x"], p["y"] = x, y
    return p
row = lambda name, ch, **k: box(name, ch, layout="horizontal", **k)
col = lambda name, ch, **k: box(name, ch, layout="vertical", cross=k.pop("cross", "min"), **k)
FILL = {"sizingH": "fill"}
def fill(node, **more): node["props"].update(sizingH="fill", **more); return node
spacer = lambda: {"type": "frame", "name": "spacer", "width": 10, "height": 1, "props": {"fill": "none", "sizingH": "fill"}}

# ---- components ----
def button(kind, state="default", label="New folder", lead=None):
    f, t = {"primary": ("accent/base", "accent/on"), "secondary": ("bg/field", "text/secondary"), "ghost": (None, "text/tertiary"), "danger": ("status/red", "accent/on")}[kind]
    if state == "hover": f = {"primary": "accent/hover", "secondary": "bg/control-active", "ghost": "bg/control", "danger": "status/red"}[kind]
    ch = ([icon(lead, t)] if lead else []) + [text(label, "ui", t)]
    return row(f"Button/{kind}/{state}", ch, fill=f, h=32, r=9999, pad=[0, 12, 0, 12], gap=6, opacity=.5 if state == "disabled" else 1)
def icon_button(name, state="default"):
    f = {"default": "bg/control", "active": "bg/control-active", "ghost": None}[state]
    return row(f"IconButton/{state}", [icon(name, "text/primary" if state == "active" else "text/secondary")], fill=f, w=28, h=28, r=9999, main="center")
def nav(label, ic, state="default", count=None, w=220, color=None):
    t = "text/primary" if state == "active" else "text/tertiary"
    ch = [icon(ic, color or t), text(label, "ui", t)] + ([spacer(), text(str(count), "meta", "text/tertiary")] if count else [])
    return row(f"NavItem/{state}", ch, fill={"active": "bg/nav-active", "hover": "bg/nav-hover"}.get(state), w=w, h=28, r=8, pad=[0, 8, 0, 9], gap=8)
def tab(label, on):
    return row(f"Tab/{'on' if on else 'off'}", [text(label, "small", "text/primary" if on else "text/tertiary")], fill="bg/control-active" if on else "bg/control", h=28, r=9999, pad=[0, 10, 0, 10])
def switch(on):
    return row(f"Switch/{'on' if on else 'off'}", [{"type": "ellipse", "name": "knob", "width": 13, "height": 13, "props": {"fill": "#ffffff"}}], fill="accent/base" if on else "control/off", w=28, h=18, r=9999, pad=[0, 2.5, 0, 2.5], main="max" if on else "min")
def checkbox(on):
    return row(f"Checkbox/{'on' if on else 'off'}", [icon("check", "accent/on", 10)] if on else [], fill="accent/base" if on else None, stroke=None if on else "border/checkbox", w=14, h=14, r=4, main="center")
def select(label="Name"):
    return row("Select", [text(label, "small", "text/secondary"), spacer(), icon("chevron-down", "text/tertiary", 12)], fill="bg/popover-field", w=117, h=24, r=8, pad=[0, 6, 0, 8])
def field(ph="Search…", focus=False, lead="search"):
    return row(f"TextField/{'focus' if focus else 'default'}", ([icon(lead, "text/tertiary")] if lead else []) + [text(ph, "body", "text/quaternary")], fill="bg/field", stroke="accent/base" if focus else "border/control", w=240, h=32, r=9999, pad=[0, 12, 0, 10], gap=8)
def pill(label, color=None):
    dot = [{"type": "ellipse", "name": "dot", "width": 8, "height": 8, "props": {"fill": var(color)}}] if color else []
    return row("Pill", dot + [text(label, "small", "text/tertiary")], stroke="border/control", h=24, r=48, pad=[0, 8, 0, 8], gap=6)
def list_row(name, ic, icol, size, when, state="default", tag=None, w=900):
    ch = [checkbox(state == "selected"), icon(ic, icol, 16), text(name, "ui", "text/primary"), spacer()]
    if tag: ch.append(pill(*tag))
    ch += [row("size", [text(size, "meta", "text/tertiary")], w=72, main="max"), row("date", [text(when, "meta", "text/tertiary")], w=72, main="max")]
    return row(f"ListRow/{state}", ch, fill={"hover": "bg/row-hover", "selected": "bg/row-selected"}.get(state), w=w, h=44, r=8, pad=[0, 12, 0, 12], gap=12)
def group_header(label, count, w=900):
    return row("GroupHeader", [icon("chevron-down", "text/tertiary", 12), text(label, "ui", "text/primary"), text(str(count), "ui", "text/tertiary")], fill="bg/raised", w=w, h=36, r=8, pad=[0, 12, 0, 12], gap=8)
def menu_item(label, ic, key="", state="default", danger=False, sub=False):
    inner = [icon(ic, "status/red" if danger else "text/tertiary"), text(label, "body", "status/red" if danger else "text/secondary"), spacer()]
    if key: inner.append(text(key, "meta", "text/tertiary"))
    if sub: inner.append(icon("chevron-right", "text/tertiary", 10))
    return fill(row(f"MenuItem/{state}", inner, fill="bg/menu-hover" if state == "hover" else None, w=210, h=32, r=8, pad=[0, 10, 0, 10], gap=10))
sep = lambda w=210: {"type": "rectangle", "name": "separator", "width": w, "height": 1, "props": {"fill": var("border/popover"), "sizingH": "fill"}}
def menu(items, name="Menu"):
    return col(name, items, fill="bg/popover", stroke="border/popover", r=12, pad=4, gap=0, w=220, shadow="popover")
def palette():
    def r(label, ic, key, hot=False):
        return fill(row("PaletteRow", [icon(ic, "text/secondary", 16), text(label, "palette", "text/primary" if hot else "text/secondary"), spacer(), text(key, "meta", "text/tertiary")], fill="bg/menu-hover" if hot else None, w=708, h=46, r=8, pad=[0, 12, 0, 12], gap=12))
    return col("CommandPalette", [fill(row("search", [text("Type a command or search…", "body", "text/quaternary")], w=708, h=40, pad=[0, 12, 0, 12])),
        fill(row("label", [text("Actions", "small", "text/tertiary")], w=708, h=28, pad=[0, 12, 0, 12])), r("New folder", "folder-plus", "Ctrl Shift N", True), r("Open terminal here", "terminal", "Ctrl Alt T"),
        r("Show hidden files", "eye", "Ctrl H"), r("Compress selection…", "archive", "")], fill="bg/popover", stroke="border/popover", r=12, pad=6, w=720, shadow="dialog")
def dialog():
    return col("Dialog", [text("New folder", "heading"), fill(field("Folder name", True, None)), fill(row("actions", [button("ghost", label="Cancel"), button("primary", label="Create")], w=400, gap=8, main="max"))],
               fill="bg/raised", r=21, pad=20, gap=16, w=440, shadow="dialog", stroke="border/control")
def toast():
    return row("Toast", [icon("trash", "text/secondary", 16), text("Moved 3 items to Trash", "ui", "text/primary"), button("ghost", label="Undo")], fill="bg/popover", stroke="border/popover", r=12, h=44, pad=[0, 6, 0, 14], gap=10, shadow="popover")
def tile(name, ic, icol, state="default"):
    return col(f"GridTile/{state}", [row("thumb", [icon(ic, icol, 40)], w=112, h=84, r=8, main="center", fill="bg/raised" if state == "default" else None), text(name, "small", "text/primary")], fill={"hover": "bg/row-hover", "selected": "bg/row-selected"}.get(state), w=128, h=128, r=10, pad=8, gap=8, cross="center")

# ---- the app screen ----
def screen():
    side = [("Recent", "clock"), ("Starred", "star"), ("Home", "home"), ("Desktop", "desktop"), ("Documents", "text"), ("Downloads", "download"), ("Pictures", "image"), ("Trash", "trash")]
    files = [("Projects", "folder", "status/blue", "12 items", "Today"), ("Screenshots", "folder", "status/blue", "48 items", "Dec 21"), ("budget-2027.xlsx", "sheet", "status/green", "84 kB", "Dec 20"),
             ("demo.mp4", "video", "status/purple", "128 MB", "Dec 18"), ("backup.tar.gz", "archive", "status/orange", "2.1 GB", "Dec 12"), ("main.rs", "code", "status/teal", "14 kB", "Dec 10")]
    sidebar = col("Sidebar", [row("Workspace", [text("Home", "ui"), icon("chevron-down", "text/tertiary", 12), spacer(), icon_button("search", "ghost"), icon_button("folder-plus")], w=220, h=28, gap=6, pad=[0, 0, 0, 8])]
        + [nav(a, b, "active" if a == "Home" else "default") for a, b in side] + [row("label", [text("Devices", "small", "text/tertiary")], w=220, h=28, pad=[0, 0, 0, 9]), nav("Zorin OS", "drive"), nav("USB Drive", "usb")], w=244, h=780, pad=[10, 12, 10, 12], gap=1)
    header = row("Header", [icon_button("arrow-left", "ghost"), icon_button("arrow-right", "ghost"), text("Home", "ui", "text/tertiary"), icon("chevron-right", "text/quaternary", 10), text("abdullah", "ui"), icon("star", "text/tertiary"), spacer(), button("ghost", label="New folder", lead="plus")], w=1034, h=44, pad=[0, 10, 0, 10], gap=6)
    bar = row("ViewBar", [tab("All", True), tab("Folders", False), tab("Documents", False), tab("Media", False), spacer(), icon_button("filter"), icon_button("sliders", "active"), icon_button("panel")], w=1034, h=44, pad=[0, 10, 0, 10], gap=6)
    body = [group_header("Folders", 2, 1022)] + [list_row(*f, state="default", w=1022) for f in files[:2]] + [group_header("Files", 4, 1022)] + [list_row(*f, state="selected" if i == 1 else "hover" if i == 2 else "default", w=1022, tag=("Work", "status/green") if i == 0 else None) for i, f in enumerate(files[2:])]
    panel = col("Panel", [header, bar, col("Rows", body, w=1034, pad=[0, 6, 0, 6], gap=0)], fill="bg/base", stroke="border/panel", r=12, w=1034, h=764, shadow="panel", clip=True)
    return row("Strata Files", [sidebar, panel], fill="bg/sidebar", w=1286, h=780, r=12, cross="min", pad=[8, 0, 8, 0], clip=True)

# ---- document ----
cmd("file.rename", name="Linear design system for Strata Files")
cmd("variable.createCollection", name="Theme", modes=["Dark", "Light"])
for name, (d, ds, l, ls, use) in COLORS.items():
    cmd("variable.create", collection="Theme", name=name, type="color", values={"Dark": d, "Light": l}, description=f"{use}. Dark: {ds}. Light: {ls}.")
cmd("variable.createCollection", name="Metrics", modes=["Value"])
for group, vals in (("radius", RADIUS), ("space", SPACE), ("size", SIZE)):
    for k, v in vals.items(): cmd("variable.create", collection="Metrics", name=f"{group}/{k}", type="number", value=v)

def place(tree, x, y, mode=None):
    a = uid(); cmd("node.create", _as=a, **{**tree, "x": x, "y": y, "select": False})
    if mode: cmd("variable.setMode", ids=[ref(a)], collection="Theme", mode=mode)
    return a

cmd("page.rename", name="Foundations")
cmd("page.setBackground", color="#050506")
for mi, mode in enumerate(("Dark", "Light")):
    chips = []
    for name, (d, ds, l, ls, use) in COLORS.items():
        chips.append(row(name, [{"type": "rectangle", "name": "swatch", "width": 44, "height": 44, "props": {"fill": var(name), "cornerRadius": 8, "stroke": var("border/control"), "strokeWeight": 1}},
            col("info", [text(name, "ui"), text(f"{d if mode == 'Dark' else l}  ·  {ds if mode == 'Dark' else ls}", "meta", "text/tertiary"), text(use, "meta", "text/quaternary")], gap=2)], w=350, h=56, gap=12))
    cols = [col(f"col{i}", chips[i::3], gap=8, w=350) for i in range(3)]
    place(col(f"Colours / {mode}", [text(f"Colour: {mode.lower()}", "title"), row("cols", cols, gap=16, cross="min")], fill="bg/base", stroke="border/panel", r=12, pad=32, gap=24), mi * 1200, 0, mode)
place(col("Type", [text("Type: Inter", "title")] + [row(k, [row("n", [text(k, "meta", "text/tertiary")], w=80), row("s", [text(f"{s} / {lh}, {w}", "meta", "text/tertiary")], w=110), text(use, k)], gap=12, h=40) for k, (s, w, lh, _, use) in TYPE.items()], fill="bg/base", stroke="border/panel", r=12, pad=32, gap=12), 0, 980, "Dark")
place(col("Radius", [text("Radius", "title"), row("r", [col(k, [{"type": "rectangle", "name": k, "width": 72, "height": 72, "props": {"fill": var("bg/raised"), "stroke": var("border/popover"), "strokeWeight": 1, "cornerRadius": min(v, 36)}}, text(f"{k} {v if v < 999 else 'full'}", "meta", "text/tertiary")], gap=8, cross="center") for k, v in RADIUS.items()], gap=16, cross="min")], fill="bg/base", stroke="border/panel", r=12, pad=32, gap=24), 620, 980, "Dark")
place(col("Elevation", [text("Elevation", "title"), row("e", [col(k, [{"type": "rectangle", "name": k, "width": 160, "height": 90, "props": {"fill": var("bg/popover"), "cornerRadius": 12, "stroke": var("border/popover"), "strokeWeight": 1, "effects": [{"type": "dropShadow", "offset": [a, b], "radius": c, "spread": d, "color": "#000000%02x" % round(al * 255)} for a, b, c, d, al in v]}}, text(k, "meta", "text/tertiary")], gap=10, cross="center") for k, v in SHADOW.items()], gap=32)], fill="bg/base", stroke="border/panel", r=12, pad=32, gap=24), 620, 1200, "Dark")
ic = [col(k, [icon(k, "text/secondary", 20), text(k, "micro", "text/tertiary")], w=84, h=56, gap=8, cross="center") for k in ICONS]
place(col("Icons", [text("Icons: 16 pt grid, 1.35 pt stroke", "title")] + [row(f"row{i}", ic[i:i + 12], gap=8) for i in range(0, len(ic), 12)], fill="bg/base", stroke="border/panel", r=12, pad=32, gap=20), 0, 1560, "Dark")

cmd("page.add", name="Components")
cmd("page.setBackground", color="#121213")
sets = {
    "Button": [button(k, s) for k in ("primary", "secondary", "ghost", "danger") for s in ("default", "hover", "disabled")],
    "IconButton": [icon_button("sliders", s) for s in ("default", "active", "ghost")],
    "NavItem": [nav("Downloads", "download", s, 4) for s in ("default", "hover", "active")],
    "Tab": [tab("All files", o) for o in (True, False)],
    "Switch": [switch(o) for o in (True, False)],
    "Checkbox": [checkbox(o) for o in (True, False)],
    "TextField": [field(focus=o) for o in (False, True)],
    "ListRow": [list_row("budget-2027.xlsx", "sheet", "status/green", "84 kB", "Dec 20", s, ("Work", "status/green"), 760) for s in ("default", "hover", "selected")],
    "MenuItem": [menu_item("Rename…", "pencil", "F2", s) for s in ("default", "hover")],
    "GridTile": [tile("Projects", "folder", "status/blue", s) for s in ("default", "hover", "selected")],
}
y = 0
for name, variants in sets.items():
    place(text(name, "heading"), 0, y); x = 0; ids = []; tall = 0
    for v in variants:
        a = uid("c"); prop = v["name"].split("/")[1:]
        v["name"] = ", ".join(f"{k}={p}" for k, p in zip(("Kind", "State") if len(prop) == 2 else ("State",), prop))
        v["props"].pop("sizingH", None) if name == "MenuItem" else None
        cmd("node.create", _as=a, **{**v, "x": x, "y": y + 36, "select": False}); cmd("component.create", _as=a + "k", ids=[ref(a)])
        ids.append(ref(a + "k")); x += (v["width"] if v["width"] != 100 else 130) + 24; tall = max(tall, v["height"])
    cmd("component.combineVariants", _as=f"set{name}", ids=ids); cmd("node.set", ids=[ref(f"set{name}")], props={"name": name})
    y += 36 + tall + 64
singles = [menu([menu_item("Open", "open", "Enter"), menu_item("Open with", "app", sub=True), menu_item("Open in terminal", "terminal"), sep(), menu_item("Cut", "cut", "Ctrl X"), menu_item("Copy", "copy", "Ctrl C", "hover"), menu_item("Rename…", "pencil", "F2"), menu_item("Compress…", "archive"), sep(), menu_item("Move to Trash", "trash", "Delete", danger=True)]),
           palette(), dialog(), toast(), group_header("Folders", 12, 600), pill("Work", "status/green"), select()]
x, y2 = 2520, 0
for s in singles:
    a = uid("s"); cmd("node.create", _as=a, **{**s, "x": x, "y": y2, "select": False}); cmd("component.create", ids=[ref(a)])
    y2 += {"Menu": 330, "CommandPalette": 310, "Dialog": 200, "Toast": 84, "GroupHeader": 76, "Pill": 64}.get(s["name"], 60)

cmd("page.add", name="File manager")
cmd("page.setBackground", color="#1f1f22")
place(screen(), 0, 0, "Dark"); place(screen(), 1340, 0, "Light")

script = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else "/tmp") / "figcraft-steps.json"
script.write_text(json.dumps(steps)); write()
p = subprocess.run(["figcraft-cli", "run", str(script), "--out", str(OUT)], capture_output=True, text=True)
bad = [l for l in p.stdout.splitlines() if '"ok":false' in l.replace(" ", "")]
print("steps", len(steps), "exit", p.returncode, "failed", len(bad)); print("\n".join(b[:500] for b in bad[:4])); print(p.stderr[-1200:])
