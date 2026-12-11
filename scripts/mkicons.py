"""Builds ui/icons.slint from 24x24 stroke icons (SVG fragments)."""
import re, sys, pathlib

ICONS = {
  'select': '<path d="M5 3l14 8-6 2-3 6z"/>',
  'pan': '<path d="M8 13V5.5a1.5 1.5 0 013 0V12m0-6.5v-1a1.5 1.5 0 013 0V12m0-5.5a1.5 1.5 0 013 0V12m0-3.5a1.5 1.5 0 013 0V15a6 6 0 01-6 6h-2a6 6 0 01-4.5-2L4 15.5a1.6 1.6 0 012.3-2.2L8 15"/>',
  'pen': '<path d="M17 3l4 4L8 20l-5 1 1-5z"/><path d="M14 6l4 4"/>',
  'highlighter': '<path d="M9 11l-5 5v3h3l5-5"/><path d="M14 4l6 6-6 6-6-6z"/><path d="M3 21h8"/>',
  'eraser': '<path d="M7 21l-4-4 11-11 7 7-8 8z"/><path d="M10 21h11"/><path d="M8 10l7 7"/>',
  'lasso': '<path d="M7 18c-3-1.5-4-3.5-4-6 0-4.4 4-8 9-8s9 3.6 9 8-4 8-9 8c-1.3 0-2.6-.2-3.7-.7"/><circle cx="7" cy="19" r="2"/>',
  'shapes': '<rect x="3" y="12" width="9" height="9" rx="1"/><circle cx="16.5" cy="7.5" r="4.5"/>',
  'line': '<path d="M5 19L19 5"/><path d="M10 5h9v9"/>',
  'sticky': '<path d="M4 4h16v10l-6 6H4z"/><path d="M14 20v-6h6"/>',
  'text': '<path d="M5 6V4h14v2"/><path d="M12 4v16"/><path d="M9 20h6"/>',
  'image': '<rect x="3" y="4" width="18" height="16" rx="2"/><circle cx="9" cy="10" r="2"/><path d="M21 16l-5-5-9 9"/>',
  'table': '<rect x="3" y="4" width="18" height="16" rx="1.5"/><path d="M3 10h18M3 15h18M9 4v16M15 4v16"/>',
  'chart': '<path d="M4 20V10M10 20V4M16 20v-7M21 20H3"/>',
  'template': '<rect x="3" y="3" width="8" height="8" rx="1"/><rect x="13" y="3" width="8" height="5" rx="1"/><rect x="13" y="10" width="8" height="11" rx="1"/><rect x="3" y="13" width="8" height="8" rx="1"/>',
  'laser': '<circle cx="12" cy="12" r="3"/><path d="M12 2v3M12 19v3M2 12h3M19 12h3M5 5l2 2M17 17l2 2M5 19l2-2M17 7l2-2"/>',
  'reaction': '<circle cx="12" cy="12" r="9"/><path d="M8 14s1.5 2 4 2 4-2 4-2"/><path d="M9 9h.01M15 9h.01"/>',
  'undo': '<path d="M9 14L4 9l5-5"/><path d="M4 9h10.5a5.5 5.5 0 010 11H11"/>',
  'redo': '<path d="M15 14l5-5-5-5"/><path d="M20 9H9.5a5.5 5.5 0 000 11H13"/>',
  'export': '<path d="M12 3v12"/><path d="M7 8l5-5 5 5"/><path d="M5 15v4a2 2 0 002 2h10a2 2 0 002-2v-4"/>',
  'settings': '<circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.7 1.7 0 00.3 1.8l.1.1a2 2 0 11-2.8 2.8l-.1-.1a1.7 1.7 0 00-1.8-.3 1.7 1.7 0 00-1 1.5V21a2 2 0 11-4 0v-.1a1.7 1.7 0 00-1.1-1.5 1.7 1.7 0 00-1.8.3l-.1.1a2 2 0 11-2.8-2.8l.1-.1a1.7 1.7 0 00.3-1.8 1.7 1.7 0 00-1.5-1H3a2 2 0 110-4h.1a1.7 1.7 0 001.5-1.1 1.7 1.7 0 00-.3-1.8l-.1-.1a2 2 0 112.8-2.8l.1.1a1.7 1.7 0 001.8.3H9a1.7 1.7 0 001-1.5V3a2 2 0 114 0v.1a1.7 1.7 0 001 1.5 1.7 1.7 0 001.8-.3l.1-.1a2 2 0 112.8 2.8l-.1.1a1.7 1.7 0 00-.3 1.8V9a1.7 1.7 0 001.5 1H21a2 2 0 110 4h-.1a1.7 1.7 0 00-1.5 1z"/>',
  'back': '<path d="M15 18l-6-6 6-6"/>',
  'plus': '<path d="M12 5v14M5 12h14"/>',
  'minus': '<path d="M5 12h14"/>',
  'fit': '<path d="M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5"/>',
  'trash': '<path d="M3 6h18M8 6V4h8v2M6 6l1 14h10l1-14"/>',
  'copy': '<rect x="8" y="8" width="13" height="13" rx="2"/><path d="M16 8V5a2 2 0 00-2-2H5a2 2 0 00-2 2v9a2 2 0 002 2h3"/>',
  'front': '<rect x="8" y="8" width="12" height="12" rx="1.5"/><path d="M4 16V5a1 1 0 011-1h11"/>',
  'backward': '<rect x="4" y="4" width="12" height="12" rx="1.5"/><path d="M20 8v11a1 1 0 01-1 1H8"/>',
  'lock': '<rect x="5" y="11" width="14" height="10" rx="2"/><path d="M8 11V7a4 4 0 018 0v4"/>',
  'unlock': '<rect x="5" y="11" width="14" height="10" rx="2"/><path d="M8 11V7a4 4 0 017.5-2"/>',
  'file': '<path d="M14 3H6a2 2 0 00-2 2v14a2 2 0 002 2h12a2 2 0 002-2V9z"/><path d="M14 3v6h6"/>',
  'folder': '<path d="M3 7a2 2 0 012-2h4l2 2h8a2 2 0 012 2v8a2 2 0 01-2 2H5a2 2 0 01-2-2z"/>',
  'dots': '<circle cx="5" cy="12" r="1"/><circle cx="12" cy="12" r="1"/><circle cx="19" cy="12" r="1"/>',
  'edit': '<path d="M12 20h9"/><path d="M16.5 3.5a2.1 2.1 0 013 3L7 19l-4 1 1-4z"/>',
  'magic': '<path d="M15 4V2M15 16v-2M8 9h2M20 9h2M17.8 11.8L19 13M17.8 6.2L19 5M3 21l9-9M12.2 6.2L11 5"/>',
  'bold': '<path d="M7 4h6a4 4 0 010 8H7zM7 12h7a4 4 0 010 8H7z"/>',
  'help': '<circle cx="12" cy="12" r="9"/><path d="M9.5 9a2.5 2.5 0 015 .5c0 1.5-2.5 2-2.5 3.5M12 17h.01"/>',
  'group': '<rect x="3" y="3" width="18" height="18" rx="2"/><rect x="7" y="7" width="5" height="5"/><rect x="12" y="12" width="5" height="5"/>',
  'ungroup': '<rect x="3" y="3" width="8" height="8" rx="1"/><rect x="13" y="13" width="8" height="8" rx="1"/>',
  'close': '<path d="M6 6l12 12M18 6L6 18"/>',
  'check': '<path d="M5 12.5l4.5 4.5L19 7.5"/>',
  'search': '<circle cx="11" cy="11" r="7"/><path d="M20 20l-4-4"/>',
  'chevron': '<path d="M9 6l6 6-6 6"/>',
  'chevdown': '<path d="M6 9l6 6 6-6"/>',
  'min': '<path d="M5 12h14"/>',
  'max': '<rect x="5" y="5" width="14" height="14" rx="1.5"/>',
  'restore': '<rect x="4" y="8" width="12" height="12" rx="1.5"/><path d="M8 8V5a1 1 0 011-1h10a1 1 0 011 1v10a1 1 0 01-1 1h-3"/>',
  'sun': '<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M2 12h2M20 12h2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/>',
  'moon': '<path d="M20 14.5A8 8 0 019.5 4 8 8 0 1020 14.5z"/>',
  'grid': '<path d="M3 9h18M3 15h18M9 3v18M15 3v18"/><rect x="3" y="3" width="18" height="18" rx="2"/>',
  'dotsgrid': '<circle cx="6" cy="6" r=".8"/><circle cx="12" cy="6" r=".8"/><circle cx="18" cy="6" r=".8"/><circle cx="6" cy="12" r=".8"/><circle cx="12" cy="12" r=".8"/><circle cx="18" cy="12" r=".8"/><circle cx="6" cy="18" r=".8"/><circle cx="12" cy="18" r=".8"/><circle cx="18" cy="18" r=".8"/>',
  'lines': '<path d="M3 7h18M3 12h18M3 17h18"/>',
  'square': '<rect x="4" y="4" width="16" height="16" rx="2"/>',
  'clipboard': '<rect x="6" y="4" width="12" height="17" rx="2"/><path d="M9 4V3h6v1"/>',
  'download': '<path d="M12 3v12"/><path d="M7 10l5 5 5-5"/><path d="M5 19h14"/>',
  'keyboard': '<rect x="2" y="6" width="20" height="12" rx="2"/><path d="M6 10h.01M10 10h.01M14 10h.01M18 10h.01M7 14h10"/>',
  'globe': '<circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3a14 14 0 010 18M12 3a14 14 0 000 18"/>',
  'refresh': '<path d="M20 11a8 8 0 10-2.3 5.7"/><path d="M20 4v7h-7"/>',
  'cut': '<circle cx="6" cy="18" r="3"/><circle cx="18" cy="18" r="3"/><path d="M8 16L18 4M16 16L6 4"/>',
  'dash': '<path d="M3 12h4M10 12h4M17 12h4"/>',
  'arrowstart': '<path d="M19 12H5"/><path d="M10 7l-5 5 5 5"/>',
  'arrowend': '<path d="M5 12h14"/><path d="M14 7l5 5-5 5"/>',
  'aligncenter': '<path d="M5 6h14M8 12h8M5 18h14"/>',
  'rowadd': '<rect x="3" y="4" width="18" height="10" rx="1.5"/><path d="M12 17v4M10 19h4"/>',
  'coladd': '<rect x="4" y="3" width="10" height="18" rx="1.5"/><path d="M17 12h4M19 10v4"/>',
  'rowdel': '<rect x="3" y="4" width="18" height="10" rx="1.5"/><path d="M10 19h4"/>',
  'coldel': '<rect x="4" y="3" width="10" height="18" rx="1.5"/><path d="M17 12h4"/>',
  'brush': '<path d="M12 21a9 9 0 110-18c5 0 9 3.6 9 8a4 4 0 01-4 4h-2a2 2 0 00-1 3.7A1.5 1.5 0 0112 21z"/><circle cx="7.5" cy="11" r="1"/><circle cx="12" cy="7.5" r="1"/><circle cx="16.5" cy="11" r="1"/>',
  'frame': '<path d="M3 7h18M7 3v18M17 3v18M3 17h18"/>',
}

def num(s): return float(s)
def fmt(v):
    s = ('%.3f' % v).rstrip('0').rstrip('.')
    return s if s not in ('-0', '') else '0'

def circle(cx, cy, r):
    return f"M{fmt(cx-r)} {fmt(cy)}a{fmt(r)} {fmt(r)} 0 1 0 {fmt(2*r)} 0a{fmt(r)} {fmt(r)} 0 1 0 {fmt(-2*r)} 0z"

def rect(x, y, w, h, rx):
    if rx <= 0: return f"M{fmt(x)} {fmt(y)}h{fmt(w)}v{fmt(h)}h{fmt(-w)}z"
    r = rx
    return (f"M{fmt(x+r)} {fmt(y)}h{fmt(w-2*r)}a{fmt(r)} {fmt(r)} 0 0 1 {fmt(r)} {fmt(r)}v{fmt(h-2*r)}"
            f"a{fmt(r)} {fmt(r)} 0 0 1 {fmt(-r)} {fmt(r)}h{fmt(-(w-2*r))}a{fmt(r)} {fmt(r)} 0 0 1 {fmt(-r)} {fmt(-r)}"
            f"v{fmt(-(h-2*r))}a{fmt(r)} {fmt(r)} 0 0 1 {fmt(r)} {fmt(-r)}z")

def attrs(tag):
    return dict(re.findall(r'([\w-]+)="([^"]*)"', tag))

out = ['// Generated by scripts/mkicons.py: 24x24 stroke icons.', 'export global Icons {']
for name, svg in ICONS.items():
    parts = []
    for tag in re.findall(r'<\w+[^>]*/>', svg):
        a = attrs(tag); kind = re.match(r'<(\w+)', tag).group(1)
        if kind == 'path': parts.append(a['d'])
        elif kind == 'circle': parts.append(circle(num(a['cx']), num(a['cy']), num(a['r'])))
        elif kind == 'rect': parts.append(rect(num(a['x']), num(a['y']), num(a['width']), num(a['height']), num(a.get('rx', '0'))))
    out.append(f'    out property <string> {name}: "{" ".join(parts)}";')
out.append('}')
pathlib.Path(sys.argv[1]).write_text('\n'.join(out) + '\n', encoding='utf8', newline='\n')
