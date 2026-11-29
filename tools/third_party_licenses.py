#!/usr/bin/env python3
"""Writes the licenses of the open-source Rust libraries ("crates") that GoLoGo is built from.

The licenses of many libraries ask that their copyright notice and license text travel with
every copy of the program, so the release package carries the file this script writes.

    python3 tools/third_party_licenses.py dist/gologo-1.0.0/THIRD-PARTY-LICENSES.txt

Run it from the project folder (after a build, so the libraries have been downloaded).
It needs only Python 3 and cargo. Identical license texts are written once, with the list of
libraries they belong to.
"""

import json
import os
import re
import subprocess
import sys

TARGET = "x86_64-unknown-linux-gnu"
OUR_OWN = {"gologo", "gologo-core"}  # covered by the project's own LICENSE file

# Files that hold a license text at the top of a library's folder...
LICENSE_FILE = re.compile(r"^(licen[sc]e|copying|unlicense|notice|copyright)", re.I)
# ...and folders that hold license texts (the default fonts of egui have theirs in `fonts/`).
LICENSE_FOLDERS = {"fonts": ".txt", "licenses": "", "licences": ""}

MIT_TEXT = """Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE."""


def cargo_metadata():
    result = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--filter-platform", TARGET, "--locked"],
        check=True,
        capture_output=True,
        text=True,
    )
    return json.loads(result.stdout)


def libraries_in_the_program(meta):
    """The libraries our program depends on (directly or not) - what ends up in the executable."""
    by_id = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    root = next(p["id"] for p in meta["packages"] if p["name"] == "gologo")
    seen, todo = set(), [root]
    while todo:
        current = todo.pop()
        if current in seen:
            continue
        seen.add(current)
        for dep in nodes[current]["deps"]:
            if any(kind.get("kind") in (None, "normal") for kind in dep["dep_kinds"]):
                todo.append(dep["pkg"])
    libraries = [by_id[i] for i in seen if by_id[i]["name"] not in OUR_OWN]
    return sorted(libraries, key=lambda p: (p["name"], p["version"]))


def read_text(path):
    with open(path, encoding="utf-8", errors="replace") as f:
        text = f.read()
    return text.replace("\r\n", "\n").strip("\n").rstrip()


def license_texts(folder):
    """All license texts a library ships: [(file name, text)]."""
    found = []
    for name in sorted(os.listdir(folder)):
        path = os.path.join(folder, name)
        if os.path.isfile(path) and LICENSE_FILE.match(name):
            found.append((name, read_text(path)))
        elif os.path.isdir(path) and name.lower() in LICENSE_FOLDERS:
            suffix = LICENSE_FOLDERS[name.lower()]
            for inner in sorted(os.listdir(path)):
                if inner.endswith(suffix) and os.path.isfile(os.path.join(path, inner)):
                    if suffix or LICENSE_FILE.match(inner):
                        found.append((name + "/" + inner, read_text(os.path.join(path, inner))))
    return [(n, t) for n, t in found if t]


def main(output):
    meta = cargo_metadata()
    libraries = libraries_in_the_program(meta)
    groups = {}  # license text -> libraries that use it
    generated = []  # libraries that ship no license text
    unresolved = []

    for lib in libraries:
        folder = os.path.dirname(lib["manifest_path"])
        label = "%s %s (%s)" % (lib["name"], lib["version"], lib.get("license") or "no license field")
        texts = [t for _, t in license_texts(folder)]
        if not texts:
            if "MIT" in (lib.get("license") or ""):
                # Dual-licensed "MIT OR Apache-2.0" without a license file in the package:
                # take the MIT license, with the authors the library names in its manifest.
                holders = ", ".join(lib.get("authors") or []) or "the %s authors" % lib["name"]
                texts = ["MIT License\n\nCopyright (c) %s\n\n%s" % (holders, MIT_TEXT)]
                generated.append(label)
            else:
                unresolved.append(label)
        for text in texts:
            groups.setdefault(text, []).append(label)

    with open(output, "w", encoding="utf-8") as out:
        out.write(
            "THIRD-PARTY LICENSES\n\n"
            "GoLoGo itself is released under the MIT License (see the file LICENSE).\n"
            "It is built with the open-source libraries listed below. Each group of libraries is\n"
            "followed by the license text that applies to it.\n"
        )
        if generated:
            out.write(
                "\nNote: %d libraries (%s, ...) are published without a license file, but say\n"
                "\"MIT OR Apache-2.0\" in their package information. For those, the MIT License is\n"
                "used below, with the authors named in the package information.\n"
                % (len(generated), generated[0].split(" ")[0])
            )
        for text, labels in sorted(groups.items(), key=lambda item: item[1][0]):
            out.write("\n" + "=" * 78 + "\n")
            out.write("Used by:\n")
            for label in labels:
                out.write("  - %s\n" % label)
            out.write("-" * 78 + "\n\n")
            out.write(text + "\n")
        for label in unresolved:
            out.write("\n%s\nNo license text was included in the package.\n" % label)

    print(
        "%d libraries, %d distinct license texts, %d with a generated MIT text, %d without any text"
        % (len(libraries), len(groups), len(generated), len(unresolved)),
        file=sys.stderr,
    )
    print("wrote %s (%d KB)" % (output, os.path.getsize(output) // 1024), file=sys.stderr)
    if unresolved:
        print("WARNING: no license text for: " + ", ".join(unresolved), file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    sys.exit(main(sys.argv[1]))
