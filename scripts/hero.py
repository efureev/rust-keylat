"""Draws docs/img/hero.png: what keylat times, from the key press to the frame on screen.

python3 scripts/hero.py   (needs Pillow)
"""

from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

S = 2  # pixels per point
W, H = 960, 470
BG = (16, 19, 24)
FG = (230, 233, 238)
DIM = (130, 138, 150)
LINE = (58, 64, 74)
ACCENT = (255, 184, 76)
BLUE = (110, 170, 255)

SANS = "/System/Library/Fonts/SFNS.ttf"
MONO = "/System/Library/Fonts/SFNSMono.ttf"


def font(path, size, weight=None):
    f = ImageFont.truetype(path, size * S)
    try:
        axes = f.get_variation_axes()
    except OSError:
        return f
    values = {b"Width": 100, b"Optical Size": max(17, min(size, 96)), b"Weight": weight or 400}
    f.set_variation_by_axes([values.get(a["name"], a["default"]) for a in axes])
    return f


img = Image.new("RGB", (W * S, H * S), BG)
d = ImageDraw.Draw(img)


def p(*xy):
    return [v * S for v in xy]


def text(x, y, s, f, fill=FG, anchor="la"):
    d.text(p(x, y), s, font=f, fill=fill, anchor=anchor)


def arrow(x0, y, x1, color=DIM, width=2):
    d.line(p(x0, y, x1 - 8, y), fill=color, width=width * S)
    d.polygon(p(x1, y, x1 - 10, y - 6, x1 - 10, y + 6), fill=color)


title = font(SANS, 44, 700)
tag = font(SANS, 19, 400)
label = font(SANS, 14, 500)
small = font(SANS, 13, 400)
mono = font(MONO, 15, 400)
key = font(SANS, 30, 600)

text(48, 40, "keylat", title)
text(50, 100, "Time from a key press to the letter on screen, for any macOS window.", tag, DIM)

# The path of one press: the key, the measured window, the captured frame.
top = 170
d.rounded_rectangle(p(60, top, 140, top + 80), radius=12 * S, fill=(34, 38, 46), outline=LINE, width=2 * S)
d.rounded_rectangle(p(68, top + 6, 132, top + 66), radius=9 * S, fill=(44, 49, 58))
text(100, top + 36, "A", key, anchor="mm")
text(100, top + 100, "key press", label, DIM, anchor="mm")

arrow(156, top + 40, 300)
text(228, top + 22, "CGEventPostToPid", small, DIM, anchor="mm")

wx, wy, ww, wh = 314, top - 10, 290, 100
d.rounded_rectangle(p(wx, wy, wx + ww, wy + wh), radius=10 * S, fill=(26, 29, 35), outline=LINE, width=2 * S)
for i, c in enumerate([(255, 95, 86), (255, 189, 46), (39, 201, 63)]):
    d.ellipse(p(wx + 14 + i * 18, wy + 12, wx + 24 + i * 18, wy + 22), fill=c)
d.line(p(wx, wy + 32, wx + ww, wy + 32), fill=LINE, width=1 * S)
text(wx + 16, wy + 44, "$ cat", mono, DIM)
text(wx + 16, wy + 68, "aaa", mono)
cx = wx + 16 + d.textlength("aaa", font=mono) / S
d.rectangle(p(cx, wy + 67, cx + 9, wy + 86), fill=ACCENT)
d.rectangle(p(wx + 6, wy + 62, wx + ww - 6, wy + 92), outline=ACCENT, width=1 * S)
text(wx + ww / 2, top + 100, "the measured window: typing row", label, DIM, anchor="mm")

arrow(620, top + 40, 764)
text(692, top + 22, "ScreenCaptureKit", small, DIM, anchor="mm")

fx = 778
d.rounded_rectangle(p(fx, top, fx + 132, top + 80), radius=10 * S, fill=(26, 29, 35), outline=LINE, width=2 * S)
for i in range(4):
    y = top + 14 + i * 15
    d.rectangle(p(fx + 14, y, fx + 118, y + 7), fill=(40, 45, 54))
d.rectangle(p(fx + 14, top + 44, fx + 62, top + 51), fill=ACCENT)
text(fx + 66, top + 100, "frame diff", label, DIM, anchor="mm")

# The timeline: display refreshes, the press, the first changed frame.
ty = 380
x0, x1 = 60, 910
d.line(p(x0, ty, x1, ty), fill=LINE, width=2 * S)
step = 68
for i in range(13):
    x = x0 + 20 + i * step
    d.line(p(x, ty - 8, x, ty + 8), fill=LINE, width=2 * S)
text(x1, ty + 28, "display refreshes", small, DIM, anchor="ra")

press_x = x0 + 20 + 1 * step + 23
shown_x = x0 + 20 + 5 * step
arrive_x = shown_x + 30
d.line(p(press_x, ty - 34, press_x, ty), fill=FG, width=2 * S)
text(press_x, ty - 40, "key posted", label, FG, anchor="md")
d.line(p(shown_x, ty - 34, shown_x, ty), fill=ACCENT, width=3 * S)
text(shown_x, ty - 40, "changed frame on screen", label, ACCENT, anchor="md")
d.line(p(arrive_x, ty, arrive_x, ty + 22), fill=BLUE, width=2 * S)
text(arrive_x + 6, ty + 28, "frame reaches keylat", small, BLUE)
by = ty + 22
d.line(p(press_x, by, shown_x, by), fill=ACCENT, width=2 * S)
for x in (press_x, shown_x):
    d.line(p(x, by - 5, x, by + 5), fill=ACCENT, width=2 * S)
text((press_x + shown_x) / 2, by + 8, "latency", label, ACCENT, anchor="ma")

out = Path(__file__).resolve().parent.parent / "docs" / "img" / "hero.png"
out.parent.mkdir(parents=True, exist_ok=True)
img.save(out, optimize=True)
print(out)
