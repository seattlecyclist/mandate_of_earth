#!/usr/bin/env python3
"""Split the earthciv US edition's states into finer regions built from whole counties.

    subdivide_us.py <edition-dir> <county-data-dir> <out-dir> [--target 140]

<edition-dir> is the fetched earthciv `web/data/us` folder. <county-data-dir> holds the
county tables (see `build_maps.sh`): ACS 5-year tables C24030, B01003, B19013, B23025 and
B25070 (`acsdt5y2023-*.dat`, county rows only), BEA CAGDP2 and the Census county Gazetteer.
<out-dir> receives an edition in the same format whose "states" are the new regions, so
the adapter reads it unchanged.

Rules, all deterministic:
- A state gets regions in proportion to half its share of people and half its share of
  land (at least one). DC plays as part of Maryland.
- Regions grow around the state's largest metro and micro areas (their in-state part),
  spaced apart; further seeds go to the emptiest land. Every county joins its nearest
  seed, so a region is whole counties of one state, and hexes follow their county.
- Each region is named after its seed area's main city in that state, as "City, ST";
  a state with one region keeps the state's name.
- People, GDP and jobs come from the counties and are scaled so every state's totals
  match the edition's own state row: the map's totals do not change, only the split.
"""
import csv
import json
import math
import re
import sys
from collections import defaultdict
from pathlib import Path

# The in-state part of a metro whose first principal city is in another state is named
# after its principal city in this state (OMB delineation, July 2023).
PART_NAMES = {
    ("35620", "NJ"): "Newark",
    ("37980", "NJ"): "Camden",
    ("37980", "DE"): "Wilmington",
    ("28140", "KS"): "Kansas City",
    ("41180", "IL"): "Belleville",
    ("17140", "KY"): "Covington",
    ("17140", "IN"): "Lawrenceburg",
    ("16980", "IN"): "Gary",
    ("16980", "WI"): "Kenosha",
    ("31140", "IN"): "Jeffersonville",
    ("47900", "VA"): "Arlington",
    ("47900", "MD"): "Washington, DC",
    ("47900", "WV"): "Martinsburg",
    ("14460", "NH"): "Nashua",
    ("38900", "WA"): "Vancouver",
    ("16740", "SC"): "Rock Hill",
    ("12060", "GA"): "Atlanta",
    ("19740", "CO"): "Denver",
    ("33460", "WI"): "Hudson",
    ("26420", "TX"): "Houston",
}

# Metros whose first principal city is a small place, named by their best-known city instead.
AREA_NAMES = {
    "28880": "Poughkeepsie",  # Kiryas Joel-Poughkeepsie-Newburgh
}

JOBS = {  # earthciv job group -> ACS C24030 line (male; female is +27)
    "agriculture": 4, "mining": 5, "construction": 6, "manufacturing": 7, "wholesale": 8,
    "retail": 9, "transportation": 11, "utilities": 12, "information": 13, "finance": 15,
    "real_estate": 16, "professional": 18, "management": 19, "admin": 20, "education": 22,
    "health": 23, "arts": 25, "accommodation": 26, "other": 27, "public_admin": 28,
}


def acs(path):
    rows = list(csv.reader(open(path), delimiter="|"))
    head = rows[0]
    return {r[0][-5:]: dict(zip(head, r)) for r in rows[1:]}


def num(v):
    try:
        x = float(v)
        return x if x >= 0 else None
    except (TypeError, ValueError):
        return None


def km(a, b):
    (la1, lo1), (la2, lo2) = a, b
    p1, p2 = math.radians(la1), math.radians(la2)
    h = math.sin((p2 - p1) / 2) ** 2 + math.cos(p1) * math.cos(p2) * math.sin(math.radians(lo2 - lo1) / 2) ** 2
    return 6371 * 2 * math.asin(math.sqrt(h))


def slug(s):
    return re.sub(r"[^a-z0-9]+", "-", s.lower()).strip("-")


def neighbours(c, cols, rows):
    col, row = c % cols, c // cols
    d = [(-1, -1), (0, -1), (-1, 0), (1, 0), (-1, 1), (0, 1)] if row % 2 == 0 else \
        [(0, -1), (1, -1), (-1, 0), (1, 0), (0, 1), (1, 1)]
    for dc, dr in d:
        x, y = col + dc, row + dr
        if 0 <= x < cols and 0 <= y < rows:
            yield y * cols + x


def bea_gdp(path, county_names):
    """County GDP (thousands of dollars, latest year); Virginia's combined areas split by people."""
    out, combos = {}, []
    with open(path, encoding="latin-1") as f:
        r = csv.reader(f)
        next(r)
        for x in r:
            if len(x) < 9 or x[4].strip() != "1":
                continue
            fips, name, v = x[0].strip().strip('"').strip(), x[1], num(x[-1])
            if v is None or fips.endswith("000"):
                continue
            if "+" in name:
                combos.append((fips[:2], name.split(",", 1)[0] if name.count(",") == 1 else name.rsplit(",", 1)[0], v))
            else:
                out[fips] = v
    return out, combos


def main():
    a = sys.argv[1:]
    ed, src, dst = Path(a[0]), Path(a[1]), Path(a[2])
    target = int(a[a.index("--target") + 1]) if "--target" in a else 140
    world = json.loads((ed / "world.json").read_text())
    states = json.loads((ed / "states.json").read_text())
    cities = json.loads((ed / "cities.json").read_text())
    cols, rows = world["grid"]["cols"], world["grid"]["rows"]
    abbr_of = [s["abbr"] for s in world["states"]]
    row_of = {s["abbr"]: s for s in states}
    fips_abbr = {s["fips"]: s["abbr"] for s in states}

    gaz = {}
    with open(src / "2023_Gaz_counties_national.txt") as f:
        r = csv.reader(f, delimiter="\t")
        head = [h.strip() for h in next(r)]
        for x in r:
            d = dict(zip(head, [v.strip() for v in x]))
            gaz[d["GEOID"]] = d
    pop = {k: num(v["B01003_E001"]) or 0.0 for k, v in acs(src / "acsdt5y2023-b01003.dat").items()}
    inc = {k: num(v["B19013_E001"]) for k, v in acs(src / "acsdt5y2023-b19013.dat").items()}
    lab = acs(src / "acsdt5y2023-b23025.dat")
    rent = acs(src / "acsdt5y2023-b25070.dat")
    ind = acs(src / "acsdt5y2023-c24030.dat")

    # Counties of the map: every county of a state the edition draws (DC joins Maryland).
    def st(geoid):
        a = fips_abbr.get(geoid[:2])
        return "MD" if a == "DC" else a

    drawn = set(abbr_of) - {"DC"}
    counties = sorted(g for g in pop if st(g) in drawn)
    ll = {g: (float(gaz[g]["INTPTLAT"]), float(gaz[g]["INTPTLONG"])) for g in counties}
    land = {g: float(gaz[g]["ALAND_SQMI"]) for g in counties}

    gdp, combos = bea_gdp(src / "CAGDP2__ALL_AREAS_2001_2024.csv", None)
    for sf, name, v in combos:  # "Albemarle + Charlottesville", "Fairfax, Fairfax City + Falls Church"
        parts = [p.strip() for p in re.split(r"[+,]", name)]
        members = []
        for p in parts:
            cand = [g for g in counties if g[:2] == sf and gaz[g]["NAME"] in (p + " County", p + " city", p.replace(" City", "") + " city")]
            members += [g for g in cand if g not in members]
        tot = sum(pop[g] for g in members) or 1
        for g in members:
            gdp[g] = v * pop[g] / tot

    # Hexes by county; counties with no hex of their own still count, by their centroid.
    county_ix = {c["geoid"]: i for i, c in enumerate(world["counties"])}
    hexes_of = defaultdict(list)
    for cell, k in enumerate(world["county"]):
        if k >= 0 and world["owner"][cell] >= 0:
            hexes_of[world["counties"][k]["geoid"]].append(cell)

    by_state = defaultdict(list)
    for g in counties:
        by_state[st(g)].append(g)
    hex_count = {s: sum(len(hexes_of[g]) for g in gs) for s, gs in by_state.items()}
    tot_pop = sum(pop[g] for g in counties)
    tot_hex = sum(hex_count.values())
    k_of = {}
    for s, gs in by_state.items():
        share = 0.5 * sum(pop[g] for g in gs) / tot_pop + 0.5 * hex_count[s] / tot_hex
        k_of[s] = max(1, round(target * share))

    # Metro and micro areas, by their in-state part.
    areas = defaultdict(list)  # state -> [(pop, id, name, centroid)]
    for c in cities:
        members = defaultdict(list)
        for g in c.get("counties", []):
            if g in ll:
                members[st(g)].append(g)
        for s, gs in members.items():
            p = sum(pop[g] for g in gs)
            if p <= 0:
                continue
            cen = (sum(ll[g][0] * pop[g] for g in gs) / p, sum(ll[g][1] * pop[g] for g in gs) / p)
            first = c["states"][0] if c.get("states") else s
            name = PART_NAMES.get((c["id"], s)) or AREA_NAMES.get(c["id"]) or (c["name"] if first == s or (first == "DC" and s == "MD") else None)
            if name is None:  # flagged below if a region ends up named after it
                name = "?" + c["name"]
            areas[s].append((p, c["id"], name, cen, gs))
    regions = []  # dicts: state, name, seed centroid, counties
    for s in sorted(by_state):
        gs, k = by_state[s], k_of[s]
        area = sum(land[g] for g in gs)
        dmin = 0.45 * math.sqrt(area * 2.59 / k)  # km
        seeds = []
        for p, cid, name, cen, members in sorted(areas[s], key=lambda x: (-x[0], x[1])):
            if len(seeds) == k:
                break
            if all(km(cen, x["at"]) >= dmin for x in seeds):
                seeds.append({"at": cen, "name": name, "area": cid})
        while len(seeds) < k:  # emptiest land: the county farthest from every seed
            g = max(gs, key=lambda g: (min((km(ll[g], x["at"]) for x in seeds), default=0) * math.sqrt(land[g]), g))
            seeds.append({"at": ll[g], "name": None, "area": None})
        for x in seeds:
            x["counties"] = []
        for g in gs:
            min(seeds, key=lambda x: km(ll[g], x["at"]))["counties"].append(g)
        for x in seeds:
            x["state"] = s
            regions.append(x)

    def fix_names():
        """Each region takes the name of the largest area inside it that no bigger region of its
        state already took, else of its largest county."""
        cands = {}
        for i, x in enumerate(regions):
            c = []
            for p, cid, name, cen, members in areas[x["state"]]:
                q = sum(pop[g] for g in members if g in x["counties"])
                if q > 0:
                    c.append((q, name))
            cands[i] = sorted(c, key=lambda t: (-t[0], t[1]))
        taken = defaultdict(set)
        live = [i for i, x in enumerate(regions) if x["counties"]]
        for i in sorted(live, key=lambda i: (-(cands[i][0][0] if cands[i] else 0), i)):
            x = regions[i]
            free = [n for _, n in cands[i] if n.lstrip("?") not in taken[x["state"]]]
            x["name"] = free[0] if free else gaz[max(x["counties"], key=lambda g: pop[g])]["NAME"]
            taken[x["state"]].add(x["name"].lstrip("?"))

    # Hex owner by region; then make every region one piece of the hex grid within its state.
    owner = [-1] * len(world["owner"])
    reg_of_county = {}
    for i, x in enumerate(regions):
        for g in x["counties"]:
            reg_of_county[g] = i
            for c in hexes_of[g]:
                owner[c] = i
    for _ in range(3):
        for i, x in enumerate(regions):
            cells = [c for c in range(len(owner)) if owner[c] == i]
            if not cells:
                continue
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
    # Counties follow where most of their hexes ended up; a region left with no hex merges
    # into its state's nearest region.
    for g in counties:
        hs = hexes_of[g]
        if hs:
            votes = defaultdict(int)
            for c in hs:
                votes[owner[c]] += 1
            reg_of_county[g] = max(sorted(votes), key=lambda j: votes[j])
    has_hex = set(o for o in owner if o >= 0)
    for i, x in enumerate(regions):
        if i not in has_hex:
            others = [j for j in has_hex if regions[j]["state"] == x["state"]]
            j = min(others, key=lambda j: km(x["at"], regions[j]["at"]))
            for g in counties:
                if reg_of_county[g] == i:
                    reg_of_county[g] = j
    for x in regions:
        x["counties"] = []
    for g in counties:
        regions[reg_of_county[g]]["counties"].append(g)
    keep = [i for i, x in enumerate(regions) if x["counties"]]
    fix_names()
    for i in keep:
        x = regions[i]
        if x["name"].startswith("?"):
            x["name"] = x["name"][1:]
            print(f"warning: {x['state']} region named after {x['name']}, a metro based in another state; add it to PART_NAMES", file=sys.stderr)

    # Figures per region, scaled to the edition's state rows.
    def county_jobs(g):
        r = ind.get(g, {})
        return {k: (num(r.get(f"C24030_E{l:03d}")) or 0) + (num(r.get(f"C24030_E{l + 27:03d}")) or 0) for k, l in JOBS.items()}

    jobs = {g: county_jobs(g) for g in counties}
    scale_pop, scale_gdp, scale_job = {}, {}, {}
    for s, gs in by_state.items():
        rows_ = [row_of[s]] + ([row_of["DC"]] if s == "MD" and "DC" in row_of else [])
        scale_pop[s] = sum(r["population"] for r in rows_) / sum(pop[g] for g in gs)
        g_sum = sum(gdp.get(g, 0) for g in gs)
        scale_gdp[s] = sum(r["gdp"] for r in rows_) / (g_sum * 1000) if g_sum else None
        scale_job[s] = {}
        for k in JOBS:
            have = sum(jobs[g][k] for g in gs)
            want = sum((r.get("jobs") or {}).get(k) or 0 for r in rows_)
            scale_job[s][k] = want / have if have else 0
    out_rows, new_states, idx_map = [], [], {}
    used = set()
    for i in keep:
        x = regions[i]
        s, gs = x["state"], x["counties"]
        name = x["name"]
        single = k_of[s] == 1 or sum(1 for j in keep if regions[j]["state"] == s) == 1
        full = row_of[s]["name"] if single else (name if name.endswith(", DC") else f"{name}, {s}")
        code = s if single else f"{s}-{slug(name.replace(', DC', ''))}".upper()
        while code in used:
            code += "-2"  # never happens with unique names per state
        used.add(code)
        p = sum(pop[g] for g in gs)
        miss = [g for g in gs if g not in gdp]
        if miss:
            print(f"warning: {code}: no GDP for {miss}, filled per head", file=sys.stderr)
        per_head = sum(gdp.get(g, 0) for g in by_state[s]) / sum(pop[g] for g in by_state[s] if g in gdp)
        g_k = sum(gdp.get(g, per_head * pop[g]) for g in gs)
        lf = sum(num(lab.get(g, {}).get("B23025_E003")) or 0 for g in gs)
        un = sum(num(lab.get(g, {}).get("B23025_E005")) or 0 for g in gs)
        rt = sum(num(rent.get(g, {}).get("B25070_E001")) or 0 for g in gs)
        rb = sum(num(rent.get(g, {}).get("B25070_E010")) or 0 for g in gs)
        hh = [(inc[g], pop[g]) for g in gs if inc.get(g)]
        idx_map[i] = len(new_states)
        new_states.append({"abbr": code, "name": full})
        out_rows.append({
            "abbr": code,
            "name": full,
            "state": s,
            "counties": sorted(gs),
            "population": round(p * scale_pop[s]),
            "gdp": round(g_k * 1000 * scale_gdp[s]) if scale_gdp[s] else None,
            "jobs": {k: round(sum(jobs[g][k] for g in gs) * scale_job[s][k]) for k in JOBS},
            # Population-weighted mean of county medians: an approximation of the region's median.
            "median_income": round(sum(a * b for a, b in hh) / sum(b for _, b in hh)) if hh else None,
            "unemployment": round(un / lf, 4) if lf else None,
            "rent_burden": round(rb / rt, 4) if rt else None,
        })
    new_owner = [idx_map[o] if o >= 0 else world["owner"][c] for c, o in enumerate(owner)]  # keeps -1 sea, -2 abroad
    region_of_cell = lambda c: new_states[new_owner[c]]["abbr"] if c is not None and 0 <= c < len(new_owner) and new_owner[c] >= 0 else None
    code_of_county = {g: new_states[idx_map[reg_of_county[g]]]["abbr"] for g in counties}

    dst.mkdir(parents=True, exist_ok=True)
    w2 = dict(world)
    w2["owner"] = new_owner
    w2["states"] = new_states
    (dst / "world.json").write_text(json.dumps(w2, separators=(",", ":")))
    (dst / "states.json").write_text(json.dumps(out_rows, indent=1))
    (dst / "nation.json").write_text((ed / "nation.json").read_text())
    (dst / "sources.json").write_text((ed / "sources.json").read_text())
    # A city counts in each region holding its counties, with the people it has there.
    c2 = []
    for c in cities:
        part = defaultdict(float)
        for g in c.get("counties", []):
            if g in code_of_county:
                part[code_of_county[g]] += pop[g] * scale_pop[st(g)]
        for code, p in sorted(part.items()):
            c2.append({"id": c["id"], "name": c["name"], "states": [code], "population": round(p)})
    (dst / "cities.json").write_text(json.dumps(c2, separators=(",", ":")))

    def relocate(items):
        for it in items:
            code = region_of_cell(it.get("cell"))
            if code is None and it.get("county") in code_of_county:
                code = code_of_county[it["county"]]
            if code is not None:
                it["state"] = code
            elif it.get("state"):
                it["state"] = None
        return items

    infra = json.loads((ed / "infrastructure.json").read_text())
    relocate(infra.get("ports", []))
    (dst / "infrastructure.json").write_text(json.dumps(infra, separators=(",", ":")))
    for f, key in (("resources", "items"), ("wonders", "wonders"), ("military", "installations")):
        d = json.loads((ed / f"{f}.json").read_text())
        relocate(d.get(key, []))
        (dst / f"{f}.json").write_text(json.dumps(d, separators=(",", ":")))
    # Hazard records are by state: a region gets the state's events in proportion to its
    # share of the state's hexes, so a state split in many regions isn't hit many times over.
    hexn = defaultdict(int)
    for o in new_owner:
        if o >= 0:
            hexn[new_states[o]["abbr"]] += 1
    share = {}
    for r in out_rows:
        tot = sum(hexn[x["abbr"]] for x in out_rows if x["state"] == r["state"])
        share[r["abbr"]] = hexn[r["abbr"]] / tot if tot else 0
    dis = json.loads((ed / "disasters.json").read_text())
    noaa = dis["noaa"]["states"]
    dis["noaa"]["states"] = {
        r["abbr"]: dict(noaa[r["state"]], count={k: v * share[r["abbr"]] for k, v in noaa[r["state"]].get("count", {}).items()})
        for r in out_rows if r["state"] in noaa
    }
    (dst / "disasters.json").write_text(json.dumps(dis, separators=(",", ":")))
    trade = json.loads((ed / "trade.json").read_text())
    for z in trade.get("zones", []):
        code = region_of_cell((z.get("anchor") or {}).get("cell"))
        z["states"] = [code] if code else []
    (dst / "trade.json").write_text(json.dumps(trade, separators=(",", ":")))
    # Per-state supplement (USGS quakes) spread the same way.
    if "--supplement" in a:
        sp = Path(a[a.index("--supplement") + 1])
        sup = json.loads((sp / "mandate.json").read_text())
        regs = {}
        for r in out_rows:
            e = sup.get("regions", {}).get(r["state"])
            if e:  # annual odds p over the state: 1 - (1 - p)^share over the region
                e = dict(e)
                if "hazards" in e:
                    e["hazards"] = {k: round(1 - (1 - v) ** share[r["abbr"]], 4) for k, v in e["hazards"].items()}
                regs[r["abbr"]] = e
        sup["regions"] = regs
        (dst / "supplement").mkdir(exist_ok=True)
        (dst / "supplement" / "mandate.json").write_text(json.dumps(sup, indent=1, sort_keys=True))
    print(f"{len(out_rows)} regions from {len(counties)} counties", file=sys.stderr)


if __name__ == "__main__":
    main()
