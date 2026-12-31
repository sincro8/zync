#!/usr/bin/env python3
"""Interface text catalogs (ADR 0007): pt-BR is the source, `i18n/{en,es}.po` the translations.

    scripts/i18n.py update      # extract @tr/tr()/tr_plural() into i18n/zync.pot and merge the .po files
    scripts/i18n.py check       # fail if the .pot is stale or a text lacks its en/es translation
    scripts/i18n.py bootstrap   # fill empty translations from the approved prototype (docs/design/v1/i18n.js, via node)

Sources: `crates/zync-tray/ui/**/*.slint` (`@tr("…")`, `@tr("…" | "…" % n, …)`) and the Rust code
(`tr(lang, "…")`, `tr_plural(lang, "…", "…", n)` of `zync_core::catalog`). Placeholders are `{0}`,
`{1}`… and `{n}` (plurals); the three languages use `plural=(n != 1)`.
"""

from __future__ import annotations

import json
import re
import subprocess
import sys
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
I18N = ROOT / "i18n"
POT = I18N / "zync.pot"
LANGS = {"en": "English", "es": "Español"}
SLINT_DIR = ROOT / "crates" / "zync-tray" / "ui"
RUST_DIRS = [ROOT / "crates" / name / "src" for name in ("zync-tray", "zync-cli", "zync-core")]
PROTOTYPE = ROOT / "docs" / "design" / "v1" / "i18n.js"


@dataclass
class Entry:
    msgid: str
    plural: str | None = None
    refs: list[str] = field(default_factory=list)


@dataclass
class Translation:
    msgid: str
    plural: str | None
    strs: list[str]


# ---------------------------------------------------------------- extraction

STRING = r'"((?:[^"\\]|\\.)*)"'


def unescape(literal: str) -> str:
    out, i = [], 0
    while i < len(literal):
        c = literal[i]
        if c != "\\":
            out.append(c)
            i += 1
            continue
        nxt = literal[i + 1] if i + 1 < len(literal) else ""
        if nxt == "n":
            out.append("\n")
            i += 2
        elif nxt == "t":
            out.append("\t")
            i += 2
        elif nxt == "u" and literal[i + 2 : i + 3] == "{":
            end = literal.index("}", i)
            out.append(chr(int(literal[i + 3 : end], 16)))
            i = end + 1
        else:
            out.append(nxt)
            i += 2
    return "".join(out)


SLINT_TR = re.compile(r"@tr\(\s*" + STRING + r"(?:\s*\|\s*" + STRING + r"\s*%)?", re.S)
RUST_TR = re.compile(r"\btr\(\s*[^,()]*(?:\([^()]*\))?[^,()]*,\s*" + STRING + r"\s*,?\s*\)", re.S)
RUST_PLURAL = re.compile(
    r"\btr_plural\(\s*[^,()]*(?:\([^()]*\))?[^,()]*,\s*" + STRING + r"\s*,\s*" + STRING + r"\s*,", re.S
)


def extract() -> list[Entry]:
    entries: dict[str, Entry] = {}

    def add(msgid: str, plural: str | None, ref: str) -> None:
        entry = entries.setdefault(msgid, Entry(msgid, plural))
        if plural and not entry.plural:
            entry.plural = plural
        # Files only: line numbers would make every edit look like a catalog change.
        if ref not in entry.refs:
            entry.refs.append(ref)

    for path in sorted(SLINT_DIR.rglob("*.slint")):
        text = path.read_text(encoding="utf-8")
        rel = path.relative_to(ROOT).as_posix()
        for m in SLINT_TR.finditer(text):
            plural = unescape(m.group(2)) if m.group(2) is not None else None
            add(unescape(m.group(1)), plural, rel)
    for base in RUST_DIRS:
        for path in sorted(base.rglob("*.rs")):
            text = path.read_text(encoding="utf-8")
            rel = path.relative_to(ROOT).as_posix()
            # Tests and the catalog's own examples are not interface text.
            cut = text.find("#[cfg(test)]")
            body = text if cut < 0 else text[:cut]
            if path.name == "catalog.rs":
                continue
            for m in RUST_PLURAL.finditer(body):
                add(unescape(m.group(1)), unescape(m.group(2)), rel)
            for m in RUST_TR.finditer(body):
                add(unescape(m.group(1)), None, rel)
    return list(entries.values())


# ---------------------------------------------------------------- PO files

def quote(text: str) -> str:
    escaped = text.replace("\\", "\\\\").replace('"', '\\"').replace("\n", "\\n").replace("\t", "\\t")
    return f'"{escaped}"'


def header(lang: str | None) -> str:
    lines = [
        'msgid ""',
        'msgstr ""',
        '"Project-Id-Version: zync\\n"',
        '"Content-Type: text/plain; charset=UTF-8\\n"',
        '"Content-Transfer-Encoding: 8bit\\n"',
    ]
    if lang:
        lines.append(f'"Language: {lang}\\n"')
    lines.append('"Plural-Forms: nplurals=2; plural=(n != 1);\\n"')
    return "\n".join(lines) + "\n"


def render(entries: list[Entry], lang: str | None, translations: dict[str, Translation]) -> str:
    parts = [header(lang)]
    for entry in entries:
        lines = [f"#: {ref}" for ref in entry.refs]
        if "{" in entry.msgid:
            lines.append("#, python-brace-format")
        lines.append(f"msgid {quote(entry.msgid)}")
        old = translations.get(entry.msgid)
        if entry.plural is not None:
            lines.append(f"msgid_plural {quote(entry.plural)}")
            strs = (old.strs if old and old.plural is not None else []) + ["", ""]
            lines.append(f"msgstr[0] {quote(strs[0] if lang else '')}")
            lines.append(f"msgstr[1] {quote(strs[1] if lang else '')}")
        else:
            text = old.strs[0] if old and old.plural is None and old.strs else ""
            lines.append(f"msgstr {quote(text if lang else '')}")
        parts.append("\n".join(lines) + "\n")
    return "\n".join(parts)


def parse_po(path: Path) -> dict[str, Translation]:
    if not path.exists():
        return {}
    result: dict[str, Translation] = {}
    msgid = plural = None
    strs: list[str] = []
    target: tuple[str, int] | None = None

    def finish() -> None:
        if msgid:
            result[msgid] = Translation(msgid, plural, strs)

    for raw in path.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        if line.startswith("msgid_plural "):
            plural = unescape(line[13:].strip()[1:-1])
            target = ("plural", 0)
        elif line.startswith("msgid "):
            finish()
            msgid, plural, strs = unescape(line[6:].strip()[1:-1]), None, []
            target = ("msgid", 0)
        elif line.startswith("msgstr["):
            index = int(line[7 : line.index("]")])
            value = unescape(line[line.index("]") + 1 :].strip()[1:-1])
            while len(strs) <= index:
                strs.append("")
            strs[index] = value
            target = ("str", index)
        elif line.startswith("msgstr "):
            strs = [unescape(line[7:].strip()[1:-1])]
            target = ("str", 0)
        elif line.startswith('"') and target:
            more = unescape(line[1:-1])
            kind, index = target
            if kind == "msgid":
                msgid = (msgid or "") + more
            elif kind == "plural":
                plural = (plural or "") + more
            else:
                strs[index] += more
    finish()
    return result


# ---------------------------------------------------------------- commands

def update() -> None:
    entries = extract()
    POT.write_text(render(entries, None, {}), encoding="utf-8")
    for lang in LANGS:
        path = I18N / f"{lang}.po"
        path.write_text(render(entries, lang, parse_po(path)), encoding="utf-8")
    print(f"{len(entries)} texts in {POT.relative_to(ROOT)}")


def missing(lang: str, entries: list[Entry]) -> list[str]:
    translations = parse_po(I18N / f"{lang}.po")
    out = []
    for entry in entries:
        t = translations.get(entry.msgid)
        need = 2 if entry.plural is not None else 1
        if not t or len(t.strs) < need or not all(t.strs[:need]):
            out.append(entry.msgid)
    return out


def check() -> int:
    entries = extract()
    failed = False
    if not POT.exists() or POT.read_text(encoding="utf-8") != render(entries, None, {}):
        print("i18n: i18n/zync.pot is stale; run scripts/i18n.py update", file=sys.stderr)
        failed = True
    for lang in LANGS:
        path = I18N / f"{lang}.po"
        if path.read_text(encoding="utf-8") != render(entries, lang, parse_po(path)):
            print(f"i18n: {path.relative_to(ROOT)} is stale; run scripts/i18n.py update", file=sys.stderr)
            failed = True
        for msgid in missing(lang, entries):
            print(f"i18n: [{lang}] no translation for {msgid!r}", file=sys.stderr)
            failed = True
        translations = parse_po(path)
        for entry in entries:
            t = translations.get(entry.msgid)
            if not t:
                continue
            sources = [entry.msgid] if entry.plural is None else [entry.msgid, entry.plural]
            for source, text in zip(sources, t.strs):
                if text and placeholders(text) != placeholders(source):
                    print(f"i18n: [{lang}] placeholders differ: {source!r} vs {text!r}", file=sys.stderr)
                    failed = True
    return 1 if failed else 0


def placeholders(text: str) -> list[str]:
    return sorted(re.findall(r"\{[a-z0-9_]*\}", text))


NODE_DUMP = r"""
const fs = require('fs'), vm = require('vm');
const ctx = {}; vm.createContext(ctx);
const MESSAGES = vm.runInContext(fs.readFileSync(process.argv[1], 'utf8') + '\n;MESSAGES', ctx);
const out = {};
function walk(node, path) {
  for (const [k, v] of Object.entries(node)) {
    const p = path ? path + '.' + k : k;
    if (typeof v === 'function') {
      const args = Array.from({ length: Math.max(v.length, 1) }, (_, i) => '{' + i + '}');
      out[p] = { many: String(v(...args)) };
      if (v.length === 1) { try { out[p].one = String(v(1)); } catch (e) {} }
    } else if (typeof v === 'string') { out[p] = { many: v }; }
    else if (Array.isArray(v)) { v.forEach((item, i) => walk(typeof item === 'object' ? item : { v: item }, p + '.' + i)); }
    else if (v && typeof v === 'object') { walk(v, p); }
  }
}
const all = {};
for (const lang of ['pt-BR', 'en', 'es']) { for (const k in out) delete out[k]; walk(MESSAGES[lang], ''); all[lang] = { ...out }; }
process.stdout.write(JSON.stringify(all));
"""


def normalize(text: str) -> str:
    text = re.sub(r"<[^>]+>", "", text)
    text = text.replace("{n}", "{0}")
    return re.sub(r"\s+", " ", text).strip()


def bootstrap() -> None:
    dump = subprocess.run(
        ["node", "-e", NODE_DUMP, str(PROTOTYPE)], check=True, capture_output=True, text=True
    ).stdout
    data = json.loads(dump)
    pt = data["pt-BR"]
    # pt-BR text → key, for the plural branch ("many") and the singular ("one", 1 → {0}).
    index: dict[str, tuple[str, str]] = {}
    for key, value in pt.items():
        index.setdefault(normalize(value["many"]), (key, "many"))
        if "one" in value:
            one = re.sub(r"\b1\b", "{0}", value["one"])
            index.setdefault(normalize(one), (key, "one"))

    def lookup(text: str, lang: str) -> str | None:
        hit = index.get(normalize(text))
        if not hit:
            return None
        key, form = hit
        value = data[lang].get(key, {})
        result = value.get(form)
        if result is None:
            return None
        if form == "one":
            result = re.sub(r"\b1\b", "{0}", result)
        result = re.sub(r"<[^>]+>", "", result)
        if "{n}" in text:
            result = result.replace("{0}", "{n}")
        return result

    entries = extract()
    for lang in LANGS:
        path = I18N / f"{lang}.po"
        translations = parse_po(path)
        filled = 0
        for entry in entries:
            t = translations.get(entry.msgid) or Translation(entry.msgid, entry.plural, [])
            if entry.plural is None:
                if t.strs and t.strs[0]:
                    continue
                found = lookup(entry.msgid, lang)
                if found:
                    translations[entry.msgid] = Translation(entry.msgid, None, [found])
                    filled += 1
            else:
                strs = (t.strs + ["", ""])[:2]
                one = strs[0] or lookup(entry.msgid, lang) or ""
                many = strs[1] or lookup(entry.plural, lang) or ""
                if [one, many] != strs:
                    filled += 1
                translations[entry.msgid] = Translation(entry.msgid, entry.plural, [one, many])
        path.write_text(render(entries, lang, translations), encoding="utf-8")
        left = len(missing(lang, entries))
        print(f"{lang}: {filled} filled from the prototype, {left} still empty")


def main() -> int:
    command = sys.argv[1] if len(sys.argv) > 1 else "check"
    if command == "update":
        update()
        return 0
    if command == "check":
        return check()
    if command == "bootstrap":
        update()
        bootstrap()
        return 0
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main())
