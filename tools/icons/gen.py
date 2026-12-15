#!/usr/bin/env python3
import json, os, struct, sys, zlib

src = sys.argv[1]
root = os.path.join(os.path.dirname(__file__), "..", "..")
theme = json.load(open(os.path.join(src, "src", "symbol-icon-theme.json")))

icons = []
for name, d in sorted(theme["iconDefinitions"].items()):
    svg = open(os.path.join(src, "src", d["iconPath"]), "rb").read()
    if len(svg) > 30_000:
        d["iconPath"] = ""
        continue
    d["iconPath"] = name
    icons.append((name.encode(), zlib.compress(svg, 9)))

keep = ("iconDefinitions", "fileExtensions", "fileNames", "folderNames", "languageIds", "file", "folder")
index = zlib.compress(json.dumps({k: theme[k] for k in keep}, separators=(",", ":")).encode(), 9)

with open(os.path.join(root, "assets", "symbols.pack"), "wb") as f:
    f.write(struct.pack("<I", len(index)) + index)
    for name, data in icons:
        f.write(struct.pack("<H", len(name)) + name + struct.pack("<I", len(data)) + data)
    print(len(icons), "icons,", f.tell(), "bytes")
