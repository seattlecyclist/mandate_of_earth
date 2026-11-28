#!/usr/bin/env python3
"""Build data/hero-map.json (compact US hex grid for the landing page) from the EarthCiv US world.json.
Usage: make_hero_map.py <path/to/world.json>. Map data: EarthCiv (MIT), Census + Natural Earth + ETOPO1."""
import json, sys
w = json.load(open(sys.argv[1]))
st = w["states"]
BLOC = {}
for i, s in enumerate(st):
    a = s["abbr"]
    BLOC[i] = ("P" if a in "WA OR CA NV AZ ID UT AK HI".split() else
               "K" if a in "MT WY CO NM TX OK KS NE SD ND".split() else
               "H" if a in "MN IA MO AR LA WI IL MI IN OH KY TN MS AL".split() else "A")
cols, rows = w["grid"]["cols"], w["grid"]["rows"]
t, b = [], []
for r in range(rows):
    tr, br = "", ""
    for c in range(cols):
        i = r * cols + c
        wt = w["water"][i]
        if wt == 0:
            tr += str(min(w["relief"][i], 3)); o = w["owner"][i]
            br += BLOC.get(o, "A") if o >= 0 else "-"
        else:
            tr += "~" if wt in (1, 2) else "l"; br += "-"
    t.append(tr); b.append(br)
json.dump({"cols": cols, "rows": rows, "radius": w["grid"]["radius"], "margin": w["margin"],
           "terrain": t, "bloc": b}, open("data/hero-map.json", "w"), separators=(",", ":"))
