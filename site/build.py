#!/usr/bin/env python3
"""Build the Patina site (patinalang.org): the book, the language reference and the error
catalogue, as one mdBook.

The pages stay where they are written (docs/book/, docs/reference/, docs/grammar.md,
docs/decisions.md, docs/hosts.md). This stages them into target/site/src with:
- each ```patina fence shown as Rust-highlighted code (the reference test reads the
  fence attributes in the sources; the site drops them);
- each link to a repository file outside the site turned into its GitHub URL;
then writes SUMMARY.md from the outline below, runs mdBook into target/site/book, and fails
on any link between pages that names a page or heading the site doesn't have.

Usage:
    python site/build.py [--mdbook <path>] [--check]

--mdbook defaults to $MDBOOK, else `mdbook` on PATH. --check builds and checks links
only (the same build; nothing else differs, it exists for CI's wording).
"""
import argparse
import os
import re
import shutil
import subprocess
import sys
from html.parser import HTMLParser
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DOCS = ROOT / 'docs'
OUT = ROOT / 'target' / 'site'
REPO = 'https://github.com/Manifold-Game/patina-lang/blob/main/'

BOOK = [
    'getting-started', 'units-and-state', 'values-and-types', 'collections',
    'structs-and-enums', 'functions', 'traits', 'events', 'failure', 'waits-and-tasks',
    'unique-values', 'mods', 'hosts',
]
GUIDES = [
    'coming-from-luau', 'coming-from-gdscript', 'coming-from-python', 'coming-from-rust',
    'effective-patina', 'tooling', 'editor-setup',
]
REFERENCE = [
    'lexical', 'types', 'items', 'statements', 'expressions', 'failure', 'events',
    'waits-and-tasks', 'unique', 'modules', 'host-words', 'interfaces', 'value-encoding',
    'signatures',
]
DESIGN = [('grammar.md', 'Grammar'), ('decisions.md', 'Design decisions'), ('hosts.md', 'Writing a host')]

LINK = re.compile(r'(\]\()([^)\s#]+)(#[^)\s]*)?(\))')
FENCE = re.compile(r'^(\s*)(`{3,}|~{3,})patina\b[^\n]*$', re.M)


def title(path):
    for line in path.read_text(encoding='utf-8').splitlines():
        if line.startswith('# '):
            return line[2:].strip()
    return path.stem


def learn():
    """The beginners' track: docs/learn/README.md, then its lessons in file-name order (each
    lesson's name starts with its two-digit number)."""
    folder = DOCS / 'learn'
    if not (folder / 'README.md').exists():
        return []
    return ['learn/README.md'] + sorted(
        f'learn/{p.name}' for p in folder.glob('*.md') if p.name != 'README.md')


def pages():
    """Every page the site carries: its path under docs/ (the site's paths match)."""
    out = learn() + ['book/introduction.md']
    out += [f'book/{p}.md' for p in BOOK + GUIDES]
    out += ['reference/README.md'] + [f'reference/{p}.md' for p in REFERENCE]
    out += sorted(str(p.relative_to(DOCS)).replace('\\', '/') for p in (DOCS / 'reference' / 'errors').glob('*.md'))
    out += [p for p, _ in DESIGN]
    return out


def summary(carried):
    def entry(rel, indent=''):
        link = rel[:-len('README.md')] + 'index.md' if rel.endswith('README.md') else rel
        return f'{indent}- [{title(DOCS / rel)}]({link})'
    lines = ['# Summary', '', '[Patina](index.md)', '']
    track = learn()
    if track:
        lines += ['# Learn to program', '', entry(track[0])] + [entry(p, '    ') for p in track[1:]] + ['']
    lines += ['# The Patina book', '',
             '- [' + title(DOCS / 'book/introduction.md') + '](book/introduction.md)']
    lines += [entry(f'book/{p}.md') for p in BOOK]
    lines += ['', '# Guides', ''] + [entry(f'book/{p}.md') for p in GUIDES]
    lines += ['', '# Reference', '', entry('reference/README.md')]
    lines += [entry(f'reference/{p}.md', '    ') for p in REFERENCE]
    errors = [p for p in carried if p.startswith('reference/errors/')]
    lines.append(entry('reference/errors/README.md', '    '))
    lines += [entry(p, '        ') for p in errors if p != 'reference/errors/README.md']
    lines += ['', '# Design', ''] + [f'- [{t}]({p})' for p, t in DESIGN]
    return '\n'.join(lines) + '\n'


def stage(carried, src):
    if src.exists():
        shutil.rmtree(src)
    src.mkdir(parents=True)
    on_site = set(carried)
    for rel in carried:
        text = (DOCS / rel).read_text(encoding='utf-8')
        text = FENCE.sub(lambda m: f'{m.group(1)}{m.group(2)}rust', text)
        base = (DOCS / rel).parent

        def relink(m):
            target, anchor = m.group(2), m.group(3) or ''
            if re.match(r'^[a-z]+:', target) or target.startswith('/'):
                return m.group(0)
            resolved = (base / target).resolve()
            try:
                site_rel = str(resolved.relative_to(DOCS)).replace('\\', '/')
            except ValueError:
                site_rel = None
            if site_rel in on_site:
                if site_rel.endswith('README.md'):
                    return f'{m.group(1)}{target[:-len("README.md")]}index.md{anchor}{m.group(4)}'
                return m.group(0)
            repo_rel = str(resolved.relative_to(ROOT)).replace('\\', '/')
            return f'{m.group(1)}{REPO}{repo_rel}{anchor}{m.group(4)}'

        text = LINK.sub(relink, text)
        out = src / (rel[:-len('README.md')] + 'index.md' if rel.endswith('README.md') else rel)
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_text(text, encoding='utf-8', newline='')
    shutil.copy(ROOT / 'site' / 'index.md', src / 'index.md')
    (src / 'SUMMARY.md').write_text(summary(carried), encoding='utf-8', newline='')


class Links(HTMLParser):
    def __init__(self):
        super().__init__()
        self.hrefs, self.ids = [], set()

    def handle_starttag(self, tag, attrs):
        a = dict(attrs)
        if 'id' in a:
            self.ids.add(a['id'])
        if tag == 'a' and a.get('href'):
            self.hrefs.append(a['href'])


def check_links(book):
    parsed = {}
    for html in book.rglob('*.html'):
        p = Links()
        p.feed(html.read_text(encoding='utf-8'))
        parsed[html.resolve()] = p
    errors = []
    for html, p in parsed.items():
        if html.name in ('print.html', '404.html', 'toc.html'):
            continue
        for href in p.hrefs:
            if re.match(r'^[a-z]+:', href) or href.startswith('//'):
                continue
            path, _, anchor = href.partition('#')
            target = (html.parent / path).resolve() if path else html
            if target.is_dir():
                target = target / 'index.html'
            if target.suffix != '.html':
                continue
            if target not in parsed:
                errors.append(f'{html.relative_to(book.resolve())}: link to a missing page: {href}')
            elif anchor and anchor not in parsed[target].ids:
                errors.append(f'{html.relative_to(book.resolve())}: link to a missing heading: {href}')
    return errors


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument('--mdbook', default=os.environ.get('MDBOOK') or shutil.which('mdbook'))
    ap.add_argument('--check', action='store_true')
    args = ap.parse_args()
    if not args.mdbook:
        raise SystemExit('no mdbook: pass --mdbook or set MDBOOK')
    carried = pages()
    missing = [p for p in carried if not (DOCS / p).is_file()]
    if missing:
        raise SystemExit('pages the outline names but docs/ lacks: ' + ', '.join(missing))
    src = OUT / 'src'
    stage(carried, src)
    shutil.copy(ROOT / 'site' / 'book.toml', OUT / 'book.toml')
    theme = ROOT / 'site' / 'theme'
    if theme.is_dir():
        if (OUT / 'theme').exists():
            shutil.rmtree(OUT / 'theme')
        shutil.copytree(theme, OUT / 'theme')
    run = subprocess.run([args.mdbook, 'build', str(OUT)], capture_output=True, text=True)
    sys.stdout.write(run.stdout)
    sys.stderr.write(run.stderr)
    if run.returncode != 0 or 'WARN' in run.stderr or 'ERROR' in run.stderr:
        raise SystemExit('mdbook failed or warned')
    errors = check_links(OUT / 'book')
    for e in errors:
        print(e)
    if errors:
        raise SystemExit(f'{len(errors)} broken link(s)')
    print(f'Patina site built: {len(carried)} pages -> {OUT / "book"}')


if __name__ == '__main__':
    main()
