#!/usr/bin/env python3
"""Cargo.toml is the release version; keep npm metadata and notes in sync."""
import argparse
import json
from pathlib import Path
import re
import tomllib

ROOT = Path(__file__).resolve().parent.parent
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--check', action='store_true')
parser.add_argument('--notes', action='store_true')
parser.add_argument('--latest-json', action='store_true', help='print latest.json for the share (notes = the "### In short" bullets)')
parser.add_argument('--update-file', metavar='FILE', help='with --latest-json: also name the SHA-256 of this update package')
parser.add_argument('--update-wiki', action='store_true', help='add the "### In short" bullets to the news list of web/public/wiki.html')
parser.add_argument('--set', metavar='X.Y.Z')
args = parser.parse_args()
cargo = ROOT / 'Cargo.toml'
if args.set:
    if not re.fullmatch(r'(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)', args.set):
        parser.error('Use a stable semantic version: X.Y.Z')
    # `newline='\n'` on every write below: Path.write_text() otherwise
    # translates '\n' to the platform line separator, which silently
    # reintroduces CRLF into these normally-LF files when run from Windows
    # (confirmed root cause of a much bigger build mystery on 2026-10-31 —
    # see the "Resolved 2026-10-31" note in CLAUDE.md).
    cargo.write_text(re.sub(r'^version = "[^"]+"', f'version = "{args.set}"', cargo.read_text(), count=1, flags=re.M), newline='\n')
    for name in ['package.json', 'package-lock.json']:
        p = ROOT / 'web' / name
        data = json.loads(p.read_text())
        data['version'] = args.set
        if name == 'package-lock.json':
            data['packages']['']['version'] = args.set
        p.write_text(json.dumps(data, indent=2) + '\n', newline='\n')
    # Update only our own lock entry; dependency versions remain pinned.
    p = ROOT / 'Cargo.lock'
    p.write_text(re.sub(r'(name = "ungoggled"\nversion = ")[^"]+', lambda m: m[1] + args.set, p.read_text(), count=1), newline='\n')
version = tomllib.loads(cargo.read_text())['package']['version']

def short_notes(section):
    """The plain, user-facing bullets of a changelog section's `### In short` block."""
    block = re.search(r'^### In short[ \t]*\n(.*?)(?=^#{2,3} |\Z)', section, flags=re.M | re.S)
    if not block:
        parser.error(f'Add a "### In short" list (plain bullets for latest.json and the wiki) to the {version} section of CHANGELOG.md')
    items = [' '.join(item.split()) for item in re.split(r'^- ', block[1], flags=re.M)[1:]]
    # A bullet ends with the panel the console's "what's new" card points at
    # (`[live/recording]`); that is for the console only, not for the share or the wiki.
    return [re.sub(r'\s*\[[a-z]+/[a-z0-9-]+\]$', '', item.replace('**', '').replace('`', '')) for item in items if item]


if args.check or args.notes or args.latest_json or args.update_wiki:
    sections = re.split(r'^## ', (ROOT / 'CHANGELOG.md').read_text(encoding='utf-8'), flags=re.M)
    notes = next((s for s in sections[1:] if s.splitlines()[0] == version), None)
    if not notes:
        parser.error(f'Add a ## {version} section to CHANGELOG.md')
    if args.check:
        for name in ['package.json', 'package-lock.json']:
            data = json.loads((ROOT / 'web' / name).read_text())
            assert data['version'] == version, f'{name}: version mismatch'
            if name == 'package-lock.json':
                assert data['packages']['']['version'] == version
        lock = tomllib.loads((ROOT / 'Cargo.lock').read_text())
        assert next(p['version'] for p in lock['package'] if p['name'] == 'ungoggled') == version
    if args.latest_json:
        # ASCII only, with escapes for anything else: the output is redirected into
        # a file, and a console on Windows may write it in another encoding.
        latest = {'version': version, 'file': f'ungoggled-{version}.update.tar.gz', 'notes': short_notes(notes)}
        if args.update_file:
            import hashlib
            package = Path(args.update_file)
            assert package.name == latest['file'], f'{package.name} is not {latest["file"]}'
            latest['sha256'] = hashlib.sha256(package.read_bytes()).hexdigest()
        print(json.dumps(latest, indent=2))
    elif args.update_wiki:
        import html
        wiki = ROOT / 'web' / 'public' / 'wiki.html'
        text = wiki.read_bytes().decode('utf-8')
        marker = '<!-- news:end -->'
        assert text.count(marker) == 1, f'{wiki.name}: the news list needs exactly one {marker} line'
        if f'data-v="{version}"' in text:
            print(f'wiki.html already lists {version}')
        else:
            lines = ''.join(f'              <li data-v="{version}">{html.escape(item, quote=False)}</li>\n' for item in short_notes(notes))
            text = text.replace(f'              {marker}\n', lines + f'              {marker}\n', 1)
            assert lines in text, 'the news marker is not on a line of its own'
            wiki.write_bytes(text.encode('utf-8'))
            print(f'wiki.html: added {version}')
    elif args.notes:
        # The `[tab/id]` hint at the end of an In-short bullet is for the console's cards only.
        print(re.sub(r'[ \t]*\[(?:live|videos|settings|system)/[a-z0-9-]+\][ \t]*$', '', '## ' + notes.strip(), flags=re.M))
    else:
        print(version)
else:
    print(version)
