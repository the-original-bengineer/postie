#!/usr/bin/env python3
"""Draws the icon of this version of the app: a letter that stands in the pocket of a bag. usage: own-icon.py <icon.icns> [preview.png]"""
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


def star(x, y, r):
    """Four points with hollow sides."""
    k = r * .16
    return f'M{x} {y - r}Q{x + k} {y - k} {x + r} {y}Q{x + k} {y + k} {x} {y + r}Q{x - k} {y + k} {x - r} {y}Q{x - k} {y - k} {x} {y - r}Z'


POCKET = 'M60 610Q512 760 964 610V1000H60Z'
SEAM = 'M60 662Q512 812 964 662'

SVG = f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024" width="1024" height="1024"><defs>
<clipPath id="shape"><path d="{shape()}"/></clipPath>
<linearGradient id="bag" x2="0" y2="1"><stop stop-color="#1c6a68"/><stop offset="1" stop-color="#0c3b40"/></linearGradient>
<linearGradient id="pocket" x2="0" y2="1"><stop stop-color="#ffc24d"/><stop offset="1" stop-color="#e8912b"/></linearGradient>
<linearGradient id="letter" x2="0" y2="1"><stop stop-color="#fffdf7"/><stop offset="1" stop-color="#f3e6cf"/></linearGradient>
<linearGradient id="rim" x2="0" y2="1"><stop stop-color="#fff" stop-opacity=".45"/><stop offset=".3" stop-color="#fff" stop-opacity=".04"/><stop offset="1" stop-color="#fff" stop-opacity=".18"/></linearGradient>
<filter id="lift" x="-20%" y="-30%" width="140%" height="160%"><feDropShadow dx="0" dy="-10" stdDeviation="16" flood-color="#05201f" flood-opacity=".38"/></filter>
<filter id="soft" x="-20%" y="-20%" width="140%" height="140%"><feDropShadow dx="0" dy="10" stdDeviation="16" flood-color="#05201f" flood-opacity=".4"/></filter>
<filter id="ground" x="-20%" y="-20%" width="140%" height="140%"><feDropShadow dx="0" dy="10" stdDeviation="12" flood-opacity=".28"/></filter></defs>
<g filter="url(#ground)"><g clip-path="url(#shape)"><rect width="1024" height="1024" fill="url(#bag)"/>
<g transform="rotate(-7 512 520)" filter="url(#soft)"><rect x="238" y="262" width="548" height="560" rx="34" fill="url(#letter)"/>
<path d="M262 290L484 476Q512 499 540 476L762 290" fill="none" stroke="#d9c3a0" stroke-width="20" stroke-linecap="round" stroke-linejoin="round"/></g>
<path d="{star(694, 262, 96)}" fill="#ff6b4a" transform="rotate(8 694 262)"/>
<path d="{POCKET}" fill="url(#pocket)" filter="url(#lift)"/>
<path d="{SEAM}" fill="none" stroke="#b9681a" stroke-opacity=".55" stroke-width="10" stroke-dasharray="34 24" stroke-linecap="round"/>
<circle cx="512" cy="812" r="40" fill="#0f4a4d"/></g>
<path d="{shape()}" fill="none" stroke="url(#rim)" stroke-width="6"/></g></svg>'''


def draw():
    browser = next(name for name in ('chromium', 'google-chrome', '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome') if subprocess.run(['which', name], capture_output=True).returncode == 0)
    with tempfile.TemporaryDirectory() as folder:
        page, shot = Path(folder, 'icon.html'), Path(folder, 'icon.png')
        page.write_text(f'<body style="margin:0;font:0/0 a">{SVG}')
        subprocess.run([browser, '--headless', '--no-sandbox', '--disable-gpu', '--hide-scrollbars', '--default-background-color=00000000',
                        '--window-size=1024,1024', f'--screenshot={shot}', f'file://{page}'], check=True, capture_output=True, timeout=60)
        return Image.open(shot).convert('RGBA')


full = draw()
sizes = {n: full.resize((n, n), Image.LANCZOS) for n in (16, 32, 64, 128, 256, 512)}
full.save(sys.argv[1], append_images=[sizes[n] for n in (32, 64, 128, 256, 512)])
if len(sys.argv) > 2:
    sheet = Image.new('RGB', (1240, 760), '#e9e6e2')
    sheet.paste('#26282c', (0, 560, 1240, 760))
    for top, row in ((24, (512, 256, 128, 64, 32, 16)), (596, (128, 64, 32, 16))):
        x = 24
        for n in row:
            sheet.paste(sizes[n], (x, top), sizes[n])
            x += n + 40
    sheet.save(sys.argv[2])
