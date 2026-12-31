#!/usr/bin/env python3
"""Writes THIRD-PARTY-LICENSES.txt: the licenses of everything built into the Zync binaries
(Rust crates linked on this platform, the bundled fonts and the icons), as required to
distribute them (ADR 0013, ADR 0015).

    python3 scripts/licenses.py [output]   # default: target/THIRD-PARTY-LICENSES.txt

License files come from each crate's package (LICENSE*, COPYING*, NOTICE*, UNLICENSE…);
identical texts are written once, with the list of crates that use them. Slint is used under
its GPL-3.0 option, so only that text is included for the Slint crates.
"""

from __future__ import annotations

import hashlib
import json
import re
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FONTS = ROOT / "crates/zync-tray/ui/fonts"
LICENSE_NAME = re.compile(r"^(licen[cs]e|copying|notice|unlicense|copyright)([-_. ].*)?$", re.I)
SLINT_LICENSE = "GPL-3.0-only.txt"

LUCIDE = """ISC License

Copyright (c) for portions of Lucide are held by Cole Bemis 2013-2022 as part of Feather (MIT).
All other copyright (c) for Lucide are held by Lucide Contributors 2022.

Permission to use, copy, modify, and/or distribute this software for any purpose with or
without fee is hereby granted, provided that the above copyright notice and this permission
notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS
SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE
AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT,
NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR
PERFORMANCE OF THIS SOFTWARE.
"""

MIT = """MIT License

Copyright (c) {holders}

Permission is hereby granted, free of charge, to any person obtaining a copy of this software
and associated documentation files (the "Software"), to deal in the Software without
restriction, including without limitation the rights to use, copy, modify, merge, publish,
distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the
Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or
substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING
BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
"""


def run(*args: str) -> str:
    return subprocess.run(args, cwd=ROOT, check=True, capture_output=True, text=True).stdout


def used_packages() -> set[tuple[str, str]]:
    """(name, version) of the crates linked into the binaries on this platform."""
    tree = run("cargo", "tree", "--workspace", "--locked", "-e", "normal", "--prefix", "none", "--format", "{p}")
    used = set()
    for line in tree.splitlines():
        parts = line.split()
        if len(parts) >= 2 and parts[1].startswith("v"):
            used.add((parts[0], parts[1][1:]))
    return used


def license_files(package: dict) -> list[Path]:
    root = Path(package["manifest_path"]).parent
    if package["name"].startswith(("slint", "i-slint")):
        slint = root / "LICENSES" / SLINT_LICENSE
        return [slint] if slint.exists() else []
    files = [p for p in sorted(root.iterdir()) if p.is_file() and LICENSE_NAME.match(p.name)]
    if package.get("license_file"):
        extra = root / package["license_file"]
        if extra.exists() and extra not in files:
            files.append(extra)
    return files


def main() -> int:
    out = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "target/THIRD-PARTY-LICENSES.txt"
    meta = json.loads(run("cargo", "metadata", "--format-version", "1", "--locked"))
    used = used_packages()
    packages = [
        p for p in meta["packages"] if p["source"] is not None and (p["name"], p["version"]) in used
    ]
    packages.sort(key=lambda p: (p["name"], p["version"]))

    texts: dict[str, str] = {}
    users: dict[str, list[str]] = defaultdict(list)
    index = []
    for package in packages:
        label = f"{package['name']} {package['version']}"
        declared = package.get("license") or "see license file"
        if package["name"].startswith(("slint", "i-slint")):
            declared = "GPL-3.0-only (chosen from: " + declared + ")"
        index.append(f"{label} — {declared}" + (f" — {package['repository']}" if package.get("repository") else ""))
        files = license_files(package)
        if not files:
            # No file in the package: the declared license, MIT with the authors as holders,
            # Apache-2.0 from the canonical text other crates ship.
            holders = ", ".join(a.split(" <")[0] for a in package.get("authors") or []) or f"the {package['name']} authors"
            files_text = [MIT.format(holders=holders)] if "MIT" in declared else []
            if not files_text:
                files_text = [f"Licensed under {declared}; see the full text of that license below or at https://spdx.org/licenses/."]
            for text in files_text:
                key = hashlib.sha256(text.encode()).hexdigest()
                texts[key] = text
                users[key].append(label)
            continue
        for path in files:
            text = path.read_text(encoding="utf-8", errors="replace").strip() + "\n"
            key = hashlib.sha256(text.encode()).hexdigest()
            texts[key] = text
            users[key].append(label)

    lines = [
        "Zync — third-party licenses / licenças de terceiros",
        "",
        "Zync is free software of Sincro8, GPL-3.0-or-later (see LICENSE). It is built with the components",
        "below, each under its own license. option-ext (MPL-2.0) is used unmodified; its source is",
        "at https://crates.io/crates/option-ext. Slint is used under its",
        "GPL-3.0 option.",
        "",
        "== Bundled fonts and icons ==",
        "",
        "Inter — SIL Open Font License 1.1 — https://rsms.me/inter/",
        "JetBrains Mono — SIL Open Font License 1.1 — https://www.jetbrains.com/lp/mono/",
        "Lucide icons — ISC — https://lucide.dev",
        "",
        f"== Rust crates ({len(index)}) ==",
        "",
        *index,
        "",
    ]
    lines += ["=" * 78, "Inter", "=" * 78, (FONTS / "Inter-LICENSE.txt").read_text(encoding="utf-8").strip(), ""]
    lines += ["=" * 78, "JetBrains Mono", "=" * 78, (FONTS / "JetBrainsMono-LICENSE.txt").read_text(encoding="utf-8").strip(), ""]
    lines += ["=" * 78, "Lucide", "=" * 78, LUCIDE.strip(), ""]
    for key, text in sorted(texts.items(), key=lambda item: sorted(users[item[0]])[0]):
        names = sorted(set(users[key]))
        lines += ["=" * 78, "Used by: " + ", ".join(names), "=" * 78, text]
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text("\n".join(lines), encoding="utf-8")
    print(f"{out}: {len(index)} crates, {len(texts)} distinct license texts")
    return 0


if __name__ == "__main__":
    sys.exit(main())
