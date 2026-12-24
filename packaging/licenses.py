#!/usr/bin/env python3
"""Sammelt die Lizenztexte aller einkompilierten Bibliotheken: licenses.py ZIELDATEI"""
import json
import pathlib
import subprocess
import sys

root = pathlib.Path(__file__).resolve().parent.parent
meta = json.loads(subprocess.check_output(["cargo", "metadata", "--format-version", "1", "--locked"], cwd=root))
packages = {p["id"]: p for p in meta["packages"]}
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}

# Nur normale Abhängigkeiten der App; Test- und Bauwerkzeuge werden nicht ausgeliefert.
todo = [p["id"] for p in meta["packages"] if p["name"] == "pixelflop"]
seen = set()
while todo:
    i = todo.pop()
    if i in seen:
        continue
    seen.add(i)
    todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]

out = ["PixelFlop verwendet die folgenden Bibliotheken und Schriften.\n"]
texts: dict[str, list[str]] = {}
for p in sorted((packages[i] for i in seen), key=lambda p: (p["name"], p["version"])):
    if p["source"] is None:
        continue
    name = f"{p['name']} {p['version']}"
    out.append(f"{name}: {p['license'] or 'siehe Lizenztext'} ({p['repository'] or 'crates.io'})")
    folder = pathlib.Path(p["manifest_path"]).parent
    files = [f for f in folder.rglob("*") if f.is_file() and len(f.relative_to(folder).parts) <= 2 and f.suffix.lower() in ("", ".txt", ".md")
             and any(w in f.name.upper() for w in ("LICENSE", "LICENCE", "COPYING", "NOTICE", "OFL", "UFL"))]
    for f in sorted(files):
        texts.setdefault(f.read_text("utf-8", "replace").strip(), []).append(name)
for text, names in texts.items():
    out.append("\n" + "=" * 78 + "\n" + ", ".join(dict.fromkeys(names)) + "\n" + "-" * 78 + "\n" + text)
pathlib.Path(sys.argv[1]).write_text("\n".join(out) + "\n", "utf-8")
