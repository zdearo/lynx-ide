#!/usr/bin/env python3
"""Illustrate the compiled Lynx GPUI screen's hierarchy; never a native capture."""
from html import escape
from pathlib import Path

C = dict(bg="#0d0d0d", surface="#121212", card="#171717", hover="#222222",
         border="#2b2b2b", text="#f1f1f1", muted="#a4a4a4", dim="#777777",
         accent="#fba25e", live="#72c79b", warning="#e5bb71", error="#e88d87")
W, H = 1280, 720
OUT = Path(__file__).resolve().parent
FONT = "DejaVu Sans"
MONO = "DejaVu Sans Mono"


def color(value):
    return C.get(value, value)


class View:
    def __init__(self):
        self.parts = []

    def rect(self, x, y, w, h, fill, radius=0, stroke="none"):
        self.parts.append(f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{radius}" '
                          f'fill="{color(fill)}" stroke="{color(stroke)}"/>')

    def text(self, x, y, label, size=13, fill="text", weight=400, family=FONT, anchor="start"):
        self.parts.append(f'<text x="{x}" y="{y}" fill="{color(fill)}" font-size="{size}" '
                          f'font-family="{family}" xml:space="preserve" font-weight="{weight}" text-anchor="{anchor}">'
                          f'{escape(label)}</text>')

    def path(self, points, stroke="border"):
        coords = " L".join(f"{x} {y}" for x, y in points)
        self.parts.append(f'<path d="M{coords}" fill="none" stroke="{color(stroke)}" stroke-width="1"/>')

    def dot(self, x, y, fill):
        self.parts.append(f'<circle cx="{x}" cy="{y}" r="3.5" fill="{color(fill)}"/>')

    def button(self, x, y, w, label, active=False):
        self.rect(x, y, w, 27, "hover" if active else "surface", 5)
        self.text(x + 8, y + 18, label, fill="text" if active else "muted")

    def save(self, route, description):
        art = "".join(self.parts)
        self.parts = []
        width, height = W + 80, H + 142
        self.rect(0, 0, width, height, "#101010")
        self.text(40, 28, "LYNX / EXPERIMENTO GPUI", 11, "accent", 600)
        self.text(40, 55, route, 22, "text", 600)
        self.rect(width - 461, 22, 421, 28, "#241a14", 5, "#523824")
        self.text(width - 53, 40, "PRÉVIA DE LAYOUT  •  NÃO É CAPTURA NATIVA", 12, "accent", 600, anchor="end")
        self.text(40, height - 18, description, 12, "muted")
        self.rect(40, 81, W, H, "bg", 9, "#414141")
        framing = "".join(self.parts)
        svg = (
            f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" '
            f'width="{width}" height="{height}" role="img" aria-labelledby="title desc">'
            f'<title id="title">{escape(route)} — prévia, não captura nativa</title>'
            f'<desc id="desc">{escape(description)}</desc><defs><clipPath id="desktop">'
            f'<rect x="0" y="0" width="{W}" height="{H}" rx="9"/></clipPath></defs>{framing}'
            f'<g transform="translate(40 81)" clip-path="url(#desktop)">{art}</g></svg>'
        )
        (OUT / f"layout-{route.lower()}.svg").write_text(svg + "\n")


def chrome(route):
    v = View()
    v.rect(0, 0, W, H, "bg")
    v.rect(0, 0, W, 48, "surface")
    v.path([(0, 48), (W, 48)])
    v.rect(12, 10, 28, 27, "accent", 5)
    v.text(26, 28, "L", 13, "bg", 700, anchor="middle")
    v.text(48, 29, "Lynx", 13, "text", 700)
    x = 145
    for label, w in (("Projects", 68), ("Team", 49), ("Terminals", 82), ("Files", 43),
                     ("Changes", 73), ("Notes", 54)):
        v.button(x, 10, w, label, label in ("Projects", route))
        x += w + 8
    v.text(W-12, 28, "GPUI PREVIEW", 11, "dim", anchor="end")
    v.rect(0, 49, 231, H - 77, "surface")
    v.path([(231, 48), (231, H - 28)])
    v.text(12, 74, "WORKSPACES", 12, "muted", 600)
    v.button(165, 55, 58, "+ Open")
    v.text(16, 107, "lynx-demo", 13, "text", 600)
    for i, (name, active, live) in enumerate(
        (("main", False, False), ("feat/native-team", True, True), ("docs/field-notes", False, False))
    ):
        y = 116 + 29 * i
        v.button(8, y, 213, name, active)
        v.dot(209, y+13.5, "live" if live else "dim")
    v.path([(0, H-86), (231, H-86)])
    v.button(8, H-78, 168, "Import Lynx profile…")
    v.text(16, H-36, "Reads app.db without modifying it.", 10, "dim")
    v.text(247, 75, "feat/native-team", 13, "text", 600)
    v.text(384, 75, "/home/dev/worktrees/lynx-native-team", 11, "dim")
    v.button(W-79, 56, 67, "Refresh")
    v.path([(231, 91), (W, 91)])
    v.rect(0, H-28, W, 28, "surface")
    v.path([(0, H-28), (W, H-28)])
    v.dot(15, H-14, "live")
    v.text(29, H-10, "2 live  ·  3 worktrees", 11, "dim")
    v.text(W-12, H-10, "LOCAL PROFILE  /  NATIVE RUST", 11, "dim", anchor="end")
    return v


def team():
    v = chrome("Team")
    v.text(247, 116, "TEAM MAP", 12, "muted", 600)
    for x, w, label, active in ((W-323,61,"+ Shell",True),(W-258,68,"+ Codex",False),
                                (W-186,77,"+ Claude",False),(W-101,26,"−",False),(W-37,25,"+",False)):
        v.button(x, 97, w, label, active)
    v.text(W-69, 115, "100%", 11, "dim")
    v.path([(231, 131), (W, 131)])
    right = W - 207
    v.rect(right, 132, 207, H - 160, "surface")
    v.path([(right, 132), (right, H-28)])
    v.text(right + 12, 154, "SELECTION", 12, "muted", 600)
    v.text(right + 12, 177, "Builder")
    v.text(right + 12, 197, "Saved · review", 11, "dim")
    for i, phrase in enumerate(("This role is a saved", "profile record, not a", "live process.")):
        v.text(right+12, 223 + 17*i, phrase, 13, "muted")
    cards = [
        (271,173,"CODEX","Lead","Saved · planned",False,False),
        (517,173,"LOCAL PTY","Shell","Process running",True,False),
        (763,173,"LOCAL PTY","Codex","Process running",True,False),
        (271,297,"CODEX","Builder","Saved · review",False,True),
        (517,297,"CLAUDE","Reviewer","Saved · waiting",False,False),
    ]
    for x in (380, 626):
        v.path([(380,263),(380,280),(x,280),(x,297)])
    for x, y, kind, name, status, live, selected in cards:
        v.rect(x, y, 218, 90, "card", 7, "accent" if selected else "border")
        v.text(x+12, y+21, kind, 10, "dim")
        v.text(x+12, y+41, name, 13, "text", 600)
        v.dot(x+15.5, y+58.5, "live" if live else "dim")
        v.text(x+28, y+62, status, 11, "muted")
    v.save("Team", "Ilustração baseada no código: papéis importados, sessões locais e detalhe de seleção. Dados fictícios.")


def changes():
    v = chrome("Changes")
    x, right = 231, 512
    v.rect(x+1, 92, 280, H-120, "surface")
    v.path([(right, 92), (right, H-28)])
    v.text(x+12, 114, "CHANGES", 12, "muted", 600)
    v.text(right-12, 114, "4 shown", 11, "dim", anchor="end")
    v.rect(x+8, 126, 265, 30, "bg", 5, "border")
    v.text(x+16, 146, "Search file paths…", 13, "dim")
    for xx,w,label,active in ((x+8,34,"All",True),(x+46,76,"Changed",False),
                               (x+126,89,"Untracked",False)):
        v.button(xx, 164, w, label, active)
    for i, (path, status) in enumerate((("src/team/viewport.rs"," M"),("src/team/mod.rs","M "),
                                        ("README.md"," M"),("notes/benchmark.md","??"))):
        y = 200 + 28*i
        v.rect(x+8,y,265,28, "hover" if i == 0 else "surface", 5)
        v.text(x+16,y+18,path,13,"text" if i == 0 else "muted")
        v.text(right-17,y+18,status,11,"warning",family=MONO,anchor="end")
    v.rect(right+1, 92, W-right, 38, "surface")
    v.path([(right, 130), (W, 130)])
    v.text(right+12, 115, "src/team/viewport.rs")
    v.button(W-157, 97, 82, "Unstaged", True)
    v.button(W-70, 97, 58, "Staged")
    data = [
        "diff --git a/src/team/viewport.rs b/src/team/viewport.rs",
        "index 641f24c..5db006e 100644",
        "--- a/src/team/viewport.rs",
        "+++ b/src/team/viewport.rs",
        "@@ -41,7 +41,9 @@ impl TeamViewport {",
        "     fn refresh(&mut self, revision: u64) {",
        "-        self.pending = true;",
        "+        if revision != self.revision {",
        "+            self.pending = true;",
        "+        }",
        "         self.revision = revision;",
        "     }",
        " }",
    ]
    for i, data_line in enumerate(data,1):
        tone = {"+" : "live", "-" : "error", "@" : "accent"}.get(data_line[0], "text")
        y = 157 + 18*(i-1)
        v.text(right+18,y,f"{i:>2}",12,"dim",family=MONO)
        v.text(right+55,y,data_line,12,tone,family=MONO)
    v.save("Changes", "Ilustração baseada no código: busca por caminho, filtros e diff Git somente leitura. Dados fictícios.")


if __name__ == "__main__":
    team()
    changes()
