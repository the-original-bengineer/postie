#!/usr/bin/env python3
"""Draws the icon of this version of the app, for a light Mac and for a dark one: a letter of frosted glass before one that is lit.
usage: own-icon.py   writes mac/IconLight.icns, mac/IconDark.icns and the pictures of both for the README. Needs: pip install pillow numpy opencv-python-headless cairosvg

Each layer is a slab with a round rim. The rim bends what lies behind it and catches the light, and glass blurs what is behind it."""
import io
from pathlib import Path
import cairosvg
import cv2
import numpy as np
from PIL import Image

LEFT, SIDE, RADIUS = 100, 824, 185.4
# Drawn at twice the size.
S = 2
N = 1024 * S
Y, X = np.mgrid[0:N, 0:N].astype(np.float32)


def shape():
    """The rounded square that macOS uses, whose corners grow slowly out of the sides."""
    def at(corner, x, y):
        x, y = x * RADIUS, y * RADIUS
        return [(LEFT + SIDE - x, LEFT + y), (LEFT + SIDE - y, LEFT + SIDE - x), (LEFT + x, LEFT + SIDE - y), (LEFT + y, LEFT + x)][corner]
    path = ''
    for c in range(4):
        p = lambda *xy: '%.2f %.2f' % at(c, *xy)
        path += f"{'L' if path else 'M'}{p(1.52866, 0)}C{p(1.08849, 0)} {p(.86841, 0)} {p(.66993, .0655)}L{p(.63149, .07491)}"
        path += f"C{p(.37282, .16906)} {p(.16906, .37282)} {p(.07491, .63149)}C{p(0, .86841)} {p(0, 1.08849)} {p(0, 1.52866)}"
    return path + 'Z'


def mask(art):
    png = cairosvg.svg2png(bytestring=f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024" width="{N}" height="{N}">{art}</svg>'.encode())
    return np.asarray(Image.open(io.BytesIO(png)).convert('RGBA'))[..., 3].astype(np.float32) / 255


def color(text):
    """In the light itself, not as a screen counts it."""
    return np.array([int(text[i:i + 2], 16) / 255 for i in (1, 3, 5)], np.float32) ** 2.2


def flat(text):
    return np.broadcast_to(color(text), (N, N, 3)).astype(np.float32)


def fade(first, last, start, end):
    way = np.array(end, np.float32) - np.array(start, np.float32)
    t = np.clip(((X / S - start[0]) * way[0] + (Y / S - start[1]) * way[1]) / (way @ way), 0, 1)[..., None]
    t = t * t * (3 - 2 * t)
    return color(first) * (1 - t) + color(last) * t


def blur(image, much):
    return cv2.GaussianBlur(image, (0, 0), much * S) if much else image


def glow(image, text, x, y, wide, much):
    return image + color(text) * np.exp(-(((X / S - x) ** 2 + (Y / S - y) ** 2) / (2 * wide * wide)))[..., None] * much


def facing(m, bevel):
    """Which way the surface looks, from a rim that is a quarter of a circle."""
    # A slanted edge is a stair in a mask, and light shows each step. What the mask says about half points and a little blur take them away.
    far = blur(np.maximum(cv2.distanceTransform((m > .5).astype(np.uint8), cv2.DIST_L2, cv2.DIST_MASK_PRECISE) - 1 + np.clip(m, .5, 1), 0) / S, 1.2)
    t = np.clip(far / bevel, 0, 1)
    high = blur(np.sqrt(np.clip(1 - (1 - t) ** 2, 0, 1)) * bevel, 2.4)
    across, down = (cv2.Sobel(high, cv2.CV_32F, *way, ksize=3) / 8 * S for way in ((1, 0), (0, 1)))
    k = 1 / np.sqrt(across * across + down * down + 1)
    return -across * k, -down * k, k, t


def shine(n, lamp, sharp):
    lamp = np.array(lamp, np.float32)
    half = lamp / np.linalg.norm(lamp) + np.array([0, 0, 1], np.float32)
    half /= np.linalg.norm(half)
    return np.clip(n[0] * half[0] + n[1] * half[1] + n[2] * half[2], 0, 1) ** sharp


def slab(image, art, paint, tint=1.0, frost=0, bevel=20, bend=26, shade=.4, light=.8, rim=.55, shadow=(16, 22, .45), dark='#000000'):
    """Lays a layer on the image. `tint` is how much of it is paint and not glass, and `frost` how much it blurs what is behind."""
    m = mask(art)
    down, soft, much = shadow
    under = blur(np.roll(m, int(down * S), 0), soft)[..., None] * much
    out = image * (1 - under) + color(dark) * under
    nx, ny, nz, t = n = facing(m, bevel)
    behind = cv2.remap(blur(image, frost), X - nx * bend * S, Y - ny * bend * S, cv2.INTER_LINEAR, borderMode=cv2.BORDER_REFLECT)
    base = (behind * (1 - tint) + paint * tint) * (1 + shade * (nx * -.35 + ny * -.85 + nz * .55 - .55)[..., None])
    base = base + (shine(n, (-.45, -1, .55), 38) * light + shine(n, (.5, 1, .5), 46) * light * .38)[..., None]
    base = base + ((1 - t) ** 5 * rim * np.clip(.35 - ny * .9 - nx * .35, .05, 1))[..., None] * .5
    return out * (1 - m[..., None]) + base * m[..., None]


def finish(image, rim):
    s = mask(f'<path d="{shape()}"/>')
    _, ny, _, t = facing(s, 10)
    image = image + ((1 - t) ** 4 * rim * np.clip(-ny + .12 + ny * ny * .35, 0, 1))[..., None] * .6
    # A little grain, or the dark would show steps.
    seen = np.clip(np.clip(image, 0, 1) ** (1 / 2.2) + np.random.default_rng(1).normal(0, .0035, (N, N, 1)), 0, 1)
    alpha = s + blur(np.roll(s, 10 * S, 0), 12) * .3 * (1 - s)
    out = np.dstack([seen * (s / np.maximum(alpha, 1e-6))[..., None], alpha])
    return Image.fromarray((np.clip(out, 0, 1) * 255 + .5).astype(np.uint8), 'RGBA').resize((1024, 1024), Image.LANCZOS)


def letters(ground, warm, back, front, tick, rim):
    lean = 'transform="rotate(-5 500 566)"'
    image = glow(fade(*ground, (300, 100), (620, 930)), *warm)
    image = slab(image, '<rect x="356" y="222" width="436" height="330" rx="92" transform="rotate(12 574 387)"/>', fade('#ffc04d', '#ff6a1f', (420, 210), (700, 560)), **back)
    image = slab(image, f'<rect x="238" y="372" width="524" height="388" rx="108" {lean}/>', bevel=26, bend=40, frost=22, **front)
    fold = 'M326 508L465.2 613.6Q500 640 534.8 613.6L674 508'
    image = slab(image, f'<path d="{fold}" {lean} fill="none" stroke="#000" stroke-width="46" stroke-linecap="round" stroke-linejoin="round"/>', bevel=12, rim=0, **tick)
    return finish(image, rim)


def night():
    return letters(('#2b3048', '#0b0d15'), ('#ff8a2a', 600, 360, 190, .20), dict(shade=.5, light=.75, shadow=(18, 26, .5)),
                   dict(paint=flat('#aebcff'), tint=.10, shade=.35, light=1.0, rim=.9, shadow=(22, 30, .5)), dict(paint=flat('#ffffff'), shade=.25, light=.25, shadow=(5, 8, .28)), .35)


def day():
    return letters(('#fdfdff', '#d5d9e6'), ('#ff9a4a', 600, 360, 200, .10), dict(shade=.42, light=.75, shadow=(18, 28, .30), dark='#7a3a10'),
                   dict(paint=flat('#f3f5fd'), tint=.37, shade=.46, light=.9, rim=.35, shadow=(24, 32, .31), dark='#2a3050'),
                   dict(paint=fade('#343a55', '#12141f', (360, 500), (640, 640)), shade=.3, light=.22, shadow=(4, 7, .20), dark='#2a3050'), .2)


root = Path(__file__).resolve().parents[2]
for name, full in (('Light', day()), ('Dark', night())):
    small = {n: full.resize((n, n), Image.LANCZOS) for n in (32, 64, 128, 256, 512)}
    full.save(root / f'mac/Icon{name}.icns', append_images=list(small.values()))
    small[512].save(root / f'docs/images/postie-{name.lower()}.png', optimize=True)
