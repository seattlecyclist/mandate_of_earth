#!/usr/bin/env python3
"""Split an earthciv-format edition's first-level areas into finer regions of whole counties.

    subdivide.py <edition-dir> <out-dir> (--target N | --units counties | --units cities)
                 [--drop ST,ST] [--cap 0.06] [--board DIR --map-id ID --slug SLUG --title NAME]

The US has its own splitter (subdivide_us.py) fed by Census tables. Every other port carries
its second-level units in the edition itself: world.json maps each hex to a county
(`county`, `counties`) and counties.json holds a row per county (population and land,
usually income, unemployment and GDP or GDP per head). This tool groups those counties
into regions and writes an edition of the same format whose "states" are the regions, so
the adapter reads it unchanged.

Ways to group, all deterministic:
- `--target N`: about N regions for the country. A first-level area (state, province, Land)
  gets regions in proportion to half its share of people and half its share of land, at
  least one. Regions grow around the area's largest cities, spaced apart; further seeds go
  to the emptiest land. Each county joins its nearest seed, so a region is whole counties
  of one area. Each region is named after its largest city.
- `--units counties`: every county is a region, named after itself (France's departements).
- `--units cities`: every city listed with its counties is a region (Italy's provinces).
- `--drop`: first-level areas left out (France's overseas regions, which border nothing).
- `--cap`: no region holds more than this share of the people while its counties can be
  split (a county too small for its own hex stays with its neighbour).
- `--board`: also write the site board's files for this map (world, cities, regions, nation,
  meta), trimmed to what the board draws; region abbreviations are the engine ids without
  the map prefix, uppercased.

People come from the county rows. GDP comes from county GDP, else GDP per head, else
income times people, else people, and every figure is scaled so each area's totals match
the edition's own row: the map's totals do not change, only the split. The sector mix of
jobs is the area's own (the ports have no county job tables); median income and
unemployment follow the counties' relative values around the area's figure.
"""
import json
import math
import re
import sys
import unicodedata
from collections import defaultdict
from pathlib import Path


def slug(s):
    s = unicodedata.normalize("NFKD", s.replace("ß", "ss").replace("ı", "i").replace("ł", "l").replace("Ł", "L")).encode("ascii", "ignore").decode()
    return re.sub(r"[^a-z0-9]+", "-", s.lower()).strip("-")


def num(v):
    try:
        x = float(v)
        return x if math.isfinite(x) and x >= 0 else None
    except (TypeError, ValueError):
        return None


def neighbours(c, cols, rows):
    col, row = c % cols, c // cols
    d = [(-1, -1), (0, -1), (-1, 0), (1, 0), (-1, 1), (0, 1)] if row % 2 == 0 else \
        [(0, -1), (1, -1), (-1, 0), (1, 0), (0, 1), (1, 1)]
    for dc, dr in d:
        x, y = col + dc, row + dr
        if 0 <= x < cols and 0 <= y < rows:
            yield y * cols + x


def main():
    argv = sys.argv[1:]
    ed, dst = Path(argv[0]), Path(argv[1])
    opt = lambda k, d=None: argv[argv.index(k) + 1] if k in argv else d
    target = int(opt("--target", "0"))
    units = opt("--units")
    drop = set(filter(None, (opt("--drop", "") or "").split(",")))
    cap = float(opt("--cap", "0.06"))
    if not target and units not in ("counties", "cities", "states"):
        sys.exit("give --target N or --units counties|cities|states")

    world = json.loads((ed / "world.json").read_text())
    states = json.loads((ed / "states.json").read_text())
    cities = json.loads((ed / "cities.json").read_text())
    if (ed / "counties.json").exists():
        ctab = json.loads((ed / "counties.json").read_text())
    elif units == "states":  # no county table (Brazil's port): each area is its own county
        world = dict(world, county=list(world["owner"]), counties=[{"geoid": s["abbr"]} for s in world["states"]])
        ctab = {"columns": ["geoid", "name", "state", "population"],
                "rows": [[s["abbr"], s["name"], s["abbr"], s.get("population")] for s in states]}
    else:
        sys.exit("counties.json is needed to split areas")
    cols, rows = world["grid"]["cols"], world["grid"]["rows"]
    abbr_of = [s["abbr"] for s in world["states"]]
    row_of = {s["abbr"]: s for s in states}

    def pos(c):
        r, q = divmod(c, cols)
        return (q + 0.5 * (r % 2), r * 0.8660254)

    def dist(p, q):
        return math.hypot(p[0] - q[0], p[1] - q[1])

    # County rows and hexes. A county's area is the first-level area most of its hexes are in.
    head = ctab["columns"]
    crow = {}
    for r in ctab["rows"]:
        d = dict(zip(head, r))
        crow[str(d["geoid"])] = d
    geo = [str(c["geoid"]) for c in world["counties"]]
    hexes_of, area_votes = defaultdict(list), defaultdict(lambda: defaultdict(int))
    for cell, k in enumerate(world["county"]):
        o = world["owner"][cell]
        if k is not None and k >= 0 and o is not None and o >= 0:
            hexes_of[geo[k]].append(cell)
            area_votes[geo[k]][abbr_of[o]] += 1
    st = {}
    for g, d in crow.items():
        if area_votes[g]:
            st[g] = max(sorted(area_votes[g]), key=lambda s: area_votes[g][s])
        elif d.get("state") in row_of:
            st[g] = d["state"]
    counties = sorted(g for g in st if st[g] not in drop and st[g] in row_of and num(crow[g].get("population")))
    pop = {g: num(crow[g]["population"]) for g in counties}
    land = {g: num(crow[g].get("land_km2")) or num(crow[g].get("area_km2")) or max(1, len(hexes_of[g])) for g in counties}
    at = {}
    for g in counties:
        hs = hexes_of[g]
        if hs:
            ps = [pos(c) for c in hs]
            at[g] = (sum(p[0] for p in ps) / len(ps), sum(p[1] for p in ps) / len(ps))
        elif isinstance(crow[g].get("cell"), int) and 0 <= crow[g]["cell"] < cols * rows:
            at[g] = pos(crow[g]["cell"])
    lost = [g for g in counties if g not in at]
    if lost:
        print(f"warning: {len(lost)} counties have no hex or cell and are left out: {lost[:5]}", file=sys.stderr)
        counties = [g for g in counties if g in at]
    by_state = defaultdict(list)
    for g in counties:
        by_state[st[g]].append(g)

    # Cities by their in-area counties (or their cell when a port lists no counties).
    owner0 = world["owner"]
    county_at_cell = {c: geo[k] for c, k in enumerate(world["county"]) if k is not None and k >= 0}
    areas = defaultdict(list)  # state -> [(pop, name, centroid, counties)]
    for c in cities:
        members = defaultdict(list)
        for g in c.get("counties") or []:
            if str(g) in st and str(g) in at:
                members[st[str(g)]].append(str(g))
        if not members:  # a county of the same name, else the county at the city's hex
            same = [g for g in counties if crow[g]["name"] == c["name"] and (not c.get("states") or st[g] in c["states"])]
            g = same[0] if len(same) == 1 else county_at_cell.get(c.get("cell")) if isinstance(c.get("cell"), int) else None
            if g in at:
                members[st[g]].append(g)
        for s, gs in members.items():
            p = sum(pop.get(g, 0) for g in gs)
            cp = num(c.get("population")) or p
            if p <= 0 or s in drop:
                continue
            cen = (sum(at[g][0] * pop[g] for g in gs) / p, sum(at[g][1] * pop[g] for g in gs) / p)
            areas[s].append((min(p, cp) if c.get("counties") else cp, c["name"], cen, gs))

    regions = []  # dicts: state, at, name, counties
    if units == "states":
        for s in sorted(by_state):
            gs = by_state[s]
            p = sum(pop[g] for g in gs)
            cen = (sum(at[g][0] * pop[g] for g in gs) / p, sum(at[g][1] * pop[g] for g in gs) / p)
            regions.append({"state": s, "at": cen, "name": row_of[s]["name"], "counties": list(gs), "fixed": True})
    elif units == "counties":
        for g in counties:
            regions.append({"state": st[g], "at": at[g], "name": crow[g]["name"], "counties": [g], "fixed": True})
    elif units == "cities":
        seen = set()
        for s in sorted(by_state):
            for p, name, cen, gs in sorted(areas[s], key=lambda x: (-x[0], x[1])):
                gs = [g for g in gs if g not in seen]
                if gs:
                    seen.update(gs)
                    regions.append({"state": s, "at": cen, "name": name, "counties": gs, "fixed": True})
        for g in counties:  # counties no city lists join the nearest city of their area
            if g not in seen:
                near = [x for x in regions if x["state"] == st[g]]
                if not near:
                    regions.append({"state": st[g], "at": at[g], "name": crow[g]["name"], "counties": [g], "fixed": True})
                else:
                    min(near, key=lambda x: dist(at[g], x["at"]))["counties"].append(g)
    else:
        tot_pop = sum(pop.values())
        hexn = {s: sum(len(hexes_of[g]) for g in gs) for s, gs in by_state.items()}
        tot_hex = sum(hexn.values()) or 1
        k_of = {s: max(1, min(len(gs), round(target * (0.5 * sum(pop[g] for g in gs) / tot_pop + 0.5 * hexn[s] / tot_hex))))
                for s, gs in by_state.items()}
        for s in sorted(by_state):
            gs, k = by_state[s], k_of[s]
            span = math.sqrt(max(1, hexn[s]) / k)
            dmin = 0.9 * span
            seeds = []
            for p, name, cen, members in sorted(areas[s], key=lambda x: (-x[0], x[1])):
                if len(seeds) == k:
                    break
                if all(dist(cen, x["at"]) >= dmin for x in seeds):
                    seeds.append({"at": cen, "name": None})
            while len(seeds) < k:  # emptiest land: the county farthest from every seed
                g = max(gs, key=lambda g: (min((dist(at[g], x["at"]) for x in seeds), default=0) * math.sqrt(land[g]), g))
                if any(x["at"] == at[g] for x in seeds):
                    break
                seeds.append({"at": at[g], "name": None})
            for x in seeds:
                x.update(state=s, counties=[], fixed=False)
            for g in gs:
                min(seeds, key=lambda x: dist(at[g], x["at"]))["counties"].append(g)
            regions += [x for x in seeds if x["counties"]]

    # No region holds more than `cap` of the country's people while it has counties to
    # split: the biggest is cut in two around its two most distant large counties.
    total = sum(pop.values())
    whole = set()  # regions two-means could not cut
    while True:
        big = [x for x in regions if sum(pop[g] for g in x["counties"]) > cap * total and len(x["counties"]) > 1 and id(x) not in whole]
        if not big:
            break
        x = max(big, key=lambda x: sum(pop[g] for g in x["counties"]))
        gs = sorted(x["counties"], key=lambda g: (-pop[g], g))
        ga0 = gs[0]
        gb0 = max(gs[1:], key=lambda g: (dist(at[g], at[ga0]) * math.sqrt(pop[g]), g))
        ga, gb = [], []
        for _ in range(4):  # a few rounds of two-means, weighted by people
            ga = [g for g in gs if g != gb0 and (g == ga0 or dist(at[g], at[ga0]) <= dist(at[g], at[gb0]))]
            gb = [g for g in gs if g not in ga]
            if not gb:
                break
            cen = lambda L: (sum(at[g][0] * pop[g] for g in L) / sum(pop[g] for g in L), sum(at[g][1] * pop[g] for g in L) / sum(pop[g] for g in L))
            ca_, cb_ = cen(ga), cen(gb)
            ga0 = min(ga, key=lambda g: (dist(at[g], ca_), g))
            gb0 = min(gb, key=lambda g: (dist(at[g], cb_), g))
        if not gb:
            whole.add(id(x))
            continue
        x["counties"], x["fixed"] = ga, False
        regions.append({"state": x["state"], "at": at[gb0], "name": None, "counties": gb, "fixed": False})

    # Hex owner by region; then make every region one piece of the hex grid within its area.
    owner = [-1] * len(owner0)
    reg_of = {}
    for i, x in enumerate(regions):
        for g in x["counties"]:
            reg_of[g] = i
            for c in hexes_of[g]:
                owner[c] = i
    if units != "counties":
        for _ in range(3):
            cells_of = defaultdict(list)
            for c, o in enumerate(owner):
                if o >= 0:
                    cells_of[o].append(c)
            for i, x in enumerate(regions):
                cells = cells_of.get(i, [])
                seen, comps = set(), []
                for c0 in cells:
                    if c0 in seen:
                        continue
                    comp, todo = [], [c0]
                    seen.add(c0)
                    while todo:
                        c = todo.pop()
                        comp.append(c)
                        for n in neighbours(c, cols, rows):
                            if owner[n] == i and n not in seen:
                                seen.add(n)
                                todo.append(n)
                    comps.append(comp)
                comps.sort(key=len, reverse=True)
                for comp in comps[1:]:
                    votes = defaultdict(int)
                    for c in comp:
                        for n in neighbours(c, cols, rows):
                            j = owner[n]
                            if j >= 0 and j != i and regions[j]["state"] == x["state"]:
                                votes[j] += 1
                    if votes:
                        j = max(sorted(votes), key=lambda j: votes[j])
                        for c in comp:
                            owner[c] = j
        for g in counties:  # counties follow where most of their hexes ended up
            if hexes_of[g]:
                votes = defaultdict(int)
                for c in hexes_of[g]:
                    votes[owner[c]] += 1
                reg_of[g] = max(sorted(votes), key=lambda j: votes[j])
    # A region with no hex merges into its area's nearest region with hexes (or the
    # country's, for an area with no hex at all).
    has_hex = set(o for o in owner if o >= 0)
    for i, x in enumerate(regions):
        if i not in has_hex and x["counties"]:
            others = [j for j in has_hex if regions[j]["state"] == x["state"]] or sorted(has_hex)
            j = min(others, key=lambda j: dist(x["at"], regions[j]["at"]))
            for g in counties:
                if reg_of.get(g) == i:
                    reg_of[g] = j
    for x in regions:
        x["counties"] = []
    for g in counties:
        regions[reg_of[g]]["counties"].append(g)
    keep = [i for i, x in enumerate(regions) if x["counties"] and i in has_hex]

    # Names: each region takes the largest city inside it that no bigger region took, else
    # its largest county. A name used in two areas gets its area's name after it.
    if units != "counties":
        cands = {}
        for i in keep:
            x = regions[i]
            c = []
            for p, name, cen, members in areas[x["state"]]:
                inside = sum(pop[g] for g in members if g in x["counties"])
                if inside > 0:  # the city's own people, in the share of its counties here
                    c.append((p * inside / sum(pop[g] for g in members), name))
            cands[i] = sorted(c, key=lambda t: (-t[0], t[1]))
        taken = set()
        for i in sorted(keep, key=lambda i: (-(cands[i][0][0] if cands[i] else 0), i)):
            x = regions[i]
            if x["fixed"] and x["name"] and x["name"] not in taken:
                taken.add(x["name"])
                continue
            free = [n for _, n in cands[i] if n not in taken]
            free += [crow[g]["name"] for g in sorted(x["counties"], key=lambda g: (-pop[g], g)) if crow[g]["name"] not in taken]
            x["name"] = free[0] if free else f"{cands[i][0][1] if cands[i] else crow[x['counties'][0]]['name']} 2"
            taken.add(x["name"])
    count = defaultdict(int)  # names as shown: a one-region area shows the area's name
    for i in keep:
        x = regions[i]
        alone = sum(1 for j in keep if regions[j]["state"] == x["state"]) == 1
        count[row_of[x["state"]]["name"] if alone else x["name"]] += 1

    # Figures per region, scaled to the edition's area rows.
    def gdp_of(g):
        d = crow[g]
        for k in ("gdp",):
            if num(d.get(k)):
                return num(d[k])
        for k in ("gdp_per_capita", "gpp_pc"):
            if num(d.get(k)):
                return num(d[k]) * pop[g]
        if num(d.get("income")):
            return num(d["income"]) * pop[g]
        return pop[g]

    gsrc = defaultdict(set)
    for g in counties:
        d = crow[g]
        gsrc[st[g]].add("gdp" if num(d.get("gdp")) else "gdp_per_capita" if (num(d.get("gdp_per_capita")) or num(d.get("gpp_pc"))) else "income" if num(d.get("income")) else "people")
    graw = {g: gdp_of(g) for g in counties}

    def wmean(gs, key):
        v = [(num(crow[g].get(key)), pop[g]) for g in gs]
        v = [(x, w) for x, w in v if x is not None]
        return sum(x * w for x, w in v) / sum(w for _, w in v) if v and sum(w for _, w in v) else None

    out_rows, new_states, idx_map, used = [], [], {}, set()
    for i in keep:
        x = regions[i]
        s, gs = x["state"], sorted(x["counties"])
        srow, all_gs = row_of[s], by_state[s]
        n_in_state = sum(1 for j in keep if regions[j]["state"] == s)
        single = n_in_state == 1
        name = srow["name"] if single else x["name"]
        if not single and count[x["name"]] > 1:
            name = f"{x['name']} ({srow['name']})"
        code = s if single else f"{s}-{slug(x['name'])}".upper()
        while code in used:
            code += "-2"
        used.add(code)
        share_pop = sum(pop[g] for g in gs) / sum(pop[g] for g in all_gs)
        share_gdp = sum(graw[g] for g in gs) / sum(graw[g] for g in all_gs)
        r = {"abbr": code, "name": name, "state": s, "counties": gs,
             "population": round((num(srow.get("population")) or sum(pop[g] for g in all_gs)) * share_pop)}
        if num(srow.get("gdp")):
            r["gdp"] = round(num(srow["gdp"]) * share_gdp)
        if srow.get("jobs"):
            r["jobs"] = {k: (round(v * share_pop) if num(v) is not None else v) for k, v in srow["jobs"].items()}
        for out_k, county_k in (("median_income", "income"), ("unemployment", "unemployment")):
            v = num(srow.get(out_k))
            if v is None:
                continue
            here, there = wmean(gs, county_k), wmean(all_gs, county_k)
            r[out_k] = round(v * here / there, 4) if here is not None and there else v
        for k in ("rent_burden", "growth", "growth_years", "gdp_year"):
            if srow.get(k) is not None:
                r[k] = srow[k]
        idx_map[i] = len(new_states)
        new_states.append({"abbr": code, "name": name})
        out_rows.append(r)

    new_owner = [idx_map[o] if o in idx_map else (owner0[c] if owner0[c] is not None and owner0[c] < 0 else -2)
                 for c, o in enumerate(owner)]  # keeps -1 sea, -2 abroad; dropped areas become abroad
    code_of_county = {g: new_states[idx_map[reg_of[g]]]["abbr"] for g in counties if reg_of.get(g) in idx_map}
    region_of_cell = lambda c: new_states[new_owner[c]]["abbr"] if isinstance(c, int) and 0 <= c < len(new_owner) and new_owner[c] >= 0 else None

    dst.mkdir(parents=True, exist_ok=True)
    w2 = dict(world)
    w2["owner"] = new_owner
    w2["states"] = new_states
    (dst / "world.json").write_text(json.dumps(w2, separators=(",", ":"), ensure_ascii=False))
    (dst / "states.json").write_text(json.dumps(out_rows, indent=1, ensure_ascii=False))
    for f in ("nation.json", "sources.json", "counties.json"):
        if (ed / f).exists():
            (dst / f).write_text((ed / f).read_text())
    # A city counts in each region holding its counties, with the people it has there.
    c2 = []
    for c in cities:
        part = defaultdict(float)
        for g in c.get("counties") or []:
            if str(g) in code_of_county:
                part[code_of_county[str(g)]] += pop[str(g)]
        if not part:
            code = region_of_cell(c.get("cell"))
            if code:
                part[code] = num(c.get("population")) or 0
        tot = sum(part.values())
        cp = num(c.get("population")) or tot
        for code, p in sorted(part.items()):
            c2.append({"id": c.get("id"), "name": c["name"], "states": [code], "population": round(cp * p / tot) if tot else 0})
    (dst / "cities.json").write_text(json.dumps(c2, separators=(",", ":"), ensure_ascii=False))

    def relocate(items):
        for it in items:
            code = region_of_cell(it.get("cell"))
            if code is None and str(it.get("county")) in code_of_county:
                code = code_of_county[str(it["county"])]
            it["state"] = code
        return items

    for f, key in (("infrastructure", "ports"), ("resources", "items"), ("wonders", "wonders"), ("military", "installations")):
        if (ed / f"{f}.json").exists():
            d = json.loads((ed / f"{f}.json").read_text())
            if isinstance(d, dict):
                relocate(d.get(key) or [])
            (dst / f"{f}.json").write_text(json.dumps(d, separators=(",", ":"), ensure_ascii=False))
    if (ed / "trade.json").exists():
        trade = json.loads((ed / "trade.json").read_text())
        for z in trade.get("zones", []):
            code = region_of_cell((z.get("anchor") or {}).get("cell"))
            z["states"] = [code] if code else []
        (dst / "trade.json").write_text(json.dumps(trade, separators=(",", ":"), ensure_ascii=False))
    if opt("--board"):
        board = Path(opt("--board"))
        board.mkdir(parents=True, exist_ok=True)
        wb = {k: v for k, v in w2.items() if k not in ("county", "counties")}
        (board / "world.json").write_text(json.dumps(wb, separators=(",", ":"), ensure_ascii=False))
        keep_c = ("id", "name", "full", "states", "metro", "capital", "x", "y", "cell", "population", "growth")
        cb = []
        for c in cities:
            code = region_of_cell(c.get("cell"))
            if code is None:
                gs = [str(g) for g in c.get("counties") or [] if str(g) in code_of_county]
                code = code_of_county[max(gs, key=lambda g: pop[g])] if gs else None
            if code is None or not isinstance(c.get("x"), (int, float)):
                continue
            d = {k: c[k] for k in keep_c if k in c}
            d["states"] = [code]
            cb.append(d)
        (board / "cities.json").write_text(json.dumps(cb, separators=(",", ":"), ensure_ascii=False))
        mid = opt("--map-id")
        regs = [{"id": f"{mid}-{r['abbr'].lower()}", "name": r["name"], "population": r["population"]} for r in out_rows]
        (board / "regions.json").write_text(json.dumps(sorted(regs, key=lambda r: r["id"]), separators=(",", ":"), ensure_ascii=False))
        (board / "nation.json").write_text((ed / "nation.json").read_text())
        meta = {"slug": opt("--slug"), "name": opt("--title"), "map_id": mid}
        (board / "meta.json").write_text(json.dumps(meta, ensure_ascii=False) + "\n")

    srcs = {s: sorted(v) for s, v in gsrc.items() if s not in drop}
    print(f"{len(out_rows)} regions from {len(counties)} counties; GDP split by {srcs}", file=sys.stderr)


if __name__ == "__main__":
    main()
