#!/usr/bin/env python3
"""Draws the icon of this version of the app. usage: own-icon.py <1-4> <icon.icns> [icon.png]
1 a letterbox on a post, which is also a P, on lime   2 the same on coral   3 a letter with the sun in it, on mint   4 two letters on white
Two or three filled shapes that lie over each other, clear edges, and nothing that is lost at 16 points."""
import subprocess
import sys
import tempfile
from pathlib import Path
from PIL import Image

LEFT, SIDE, RADIUS = 100, 824, 185.4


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


def fade(name, first, last, x1=0, y1=0, x2=0, y2=1):
    return f'<linearGradient id="{name}" x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}"><stop stop-color="{first}"/><stop offset="1" stop-color="{last}"/></linearGradient>'


def icon(ground, shadow, art, *fades):
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024" width="1024" height="1024"><defs><clipPath id="shape"><path d="{shape()}"/></clipPath>
{fade('ground', *ground)}{''.join(fade(*one) for one in fades)}
<linearGradient id="rim" x2="0" y2="1"><stop stop-color="#fff" stop-opacity=".5"/><stop offset=".22" stop-color="#fff" stop-opacity="0"/><stop offset=".85" stop-color="#fff" stop-opacity="0"/><stop offset="1" stop-color="#fff" stop-opacity=".22"/></linearGradient>
<filter id="under" x="-20%" y="-20%" width="140%" height="140%"><feDropShadow dx="0" dy="10" stdDeviation="12" flood-opacity=".26"/></filter>
<filter id="lift" x="-30%" y="-30%" width="160%" height="170%"><feDropShadow dx="0" dy="12" stdDeviation="16" flood-color="{shadow}" flood-opacity=".28"/></filter></defs>
<g filter="url(#under)"><g clip-path="url(#shape)"><rect width="1024" height="1024" fill="url(#ground)"/>{art}</g><path d="{shape()}" fill="none" stroke="url(#rim)" stroke-width="7" clip-path="url(#shape)"/></g></svg>'''


def letterbox(ground, box, post, fold, shadow):
    art = f'''<path d="M268 334H408V756A70 70 0 0 1 268 756Z" fill="url(#post)" filter="url(#lift)"/>
<rect x="268" y="222" width="508" height="372" rx="112" fill="url(#box)" filter="url(#lift)"/>
<path d="M372 340L492 437.6Q522 462 552 437.6L672 340" fill="none" stroke="{fold}" stroke-width="50" stroke-linecap="round" stroke-linejoin="round"/>'''
    return icon(ground, shadow, art, ('box', *box), ('post', *post))


def sunrise():
    x, y, w, h, r, dip, soft = 222, 450, 580, 372, 104, 214, 64
    m, k = x + w / 2, dip / (w / 2)
    front = (f'M{x} {y + r}Q{x} {y} {x + r * .95} {y + r * .62}L{m - soft} {y + dip - soft * k}Q{m} {y + dip + 4} {m + soft} {y + dip - soft * k}L{x + w - r * .95} {y + r * .62}Q{x + w} {y} {x + w} {y + r}'
             f'V{y + h - r}Q{x + w} {y + h} {x + w - r} {y + h}H{x + r}Q{x} {y + h} {x} {y + h - r}Z')
    art = f'''<rect x="222" y="452" width="580" height="370" rx="104" fill="#fff" fill-opacity=".4"/><circle cx="512" cy="398" r="166" fill="url(#sun)" filter="url(#lift)"/>
<path d="{front}" fill="url(#front)" filter="url(#lift)"/>'''
    return icon(('#3ce8b8', '#0a9db8', .1, 0, .7, 1), '#04505f', art, ('sun', '#ffe873', '#ffc02e'), ('front', '#ffffff', '#eefaf8'))


def letters():
    art = '''<rect x="352" y="214" width="430" height="330" rx="92" fill="url(#back)" transform="rotate(12 567 379)" filter="url(#lift)"/>
<g transform="rotate(-5 500 556)"><rect x="246" y="368" width="508" height="376" rx="104" fill="url(#front)" filter="url(#lift)"/>
<path d="M330 500L458 594Q500 624 542 594L670 500" fill="none" stroke="#fff" stroke-width="50" stroke-linecap="round" stroke-linejoin="round"/></g>'''
    return icon(('#ffffff', '#eaeef6'), '#20306a', art, ('back', '#ffcf4a', '#ff9d2e'), ('front', '#5a7dff', '#3448ee'))


ALL = {
    '1': lambda: letterbox(('#d4fb5e', '#7ee04a', .15, 0, .75, 1), ('#17402f', '#0a2419'), ('#2f7446', '#1f5a36'), '#dcff70', '#0b3d1f'),
    '2': lambda: letterbox(('#ff9f63', '#ff3d6e', .15, 0, .75, 1), ('#ffffff', '#fff1ef'), ('#ffd9cf', '#ffc2bd'), '#ff5a66', '#8a1033'),
    '3': sunrise,
    '4': letters,
}


def draw(svg):
    browser = next(name for name in ('chromium', 'google-chrome', '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome') if subprocess.run(['which', name], capture_output=True).returncode == 0)
    with tempfile.TemporaryDirectory() as folder:
        page, shot = Path(folder, 'icon.html'), Path(folder, 'icon.png')
        page.write_text(f'<body style="margin:0;font:0/0 a">{svg}')
        subprocess.run([browser, '--headless', '--no-sandbox', '--disable-gpu', '--hide-scrollbars', '--default-background-color=00000000',
                        '--window-size=1024,1024', f'--screenshot={shot}', f'file://{page}'], check=True, capture_output=True, timeout=60)
        return Image.open(shot).convert('RGBA')


full = draw(ALL[sys.argv[1]]())
sizes = {n: full.resize((n, n), Image.LANCZOS) for n in (16, 32, 64, 128, 256, 512)}
full.save(sys.argv[2], append_images=[sizes[n] for n in (32, 64, 128, 256, 512)])
if len(sys.argv) > 3:
    sizes[512].save(sys.argv[3], optimize=True)
