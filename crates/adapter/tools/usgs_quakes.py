#!/usr/bin/env python3
"""Regenerate data/fixtures/supplements/us/mandate.json quake odds from the USGS ComCat catalog.

Counts earthquakes of magnitude >= 5.5 in the lower 48 over 1980-2024 per state (state taken from
the catalog's `place` string, e.g. "10 km W of Ridgecrest, CA") and writes annual odds r/(1+r)
where r is events per year. Needs network access to earthquake.usgs.gov.
Run: python3 -I crates/adapter/tools/usgs_quakes.py > data/fixtures/supplements/us/mandate.json
"""
import csv, io, json, re, urllib.request

STATES = {"Alabama":"AL","Arizona":"AZ","Arkansas":"AR","California":"CA","Colorado":"CO","Connecticut":"CT","Delaware":"DE","Florida":"FL","Georgia":"GA","Idaho":"ID","Illinois":"IL","Indiana":"IN","Iowa":"IA","Kansas":"KS","Kentucky":"KY","Louisiana":"LA","Maine":"ME","Maryland":"MD","Massachusetts":"MA","Michigan":"MI","Minnesota":"MN","Mississippi":"MS","Missouri":"MO","Montana":"MT","Nebraska":"NE","Nevada":"NV","New Hampshire":"NH","New Jersey":"NJ","New Mexico":"NM","New York":"NY","North Carolina":"NC","North Dakota":"ND","Ohio":"OH","Oklahoma":"OK","Oregon":"OR","Pennsylvania":"PA","Rhode Island":"RI","South Carolina":"SC","South Dakota":"SD","Tennessee":"TN","Texas":"TX","Utah":"UT","Vermont":"VT","Virginia":"VA","Washington":"WA","West Virginia":"WV","Wisconsin":"WI","Wyoming":"WY"}
START, END, MAG = 1980, 2024, 5.5
URL = ("https://earthquake.usgs.gov/fdsnws/event/1/query?format=csv&eventtype=earthquake"
       f"&starttime={START}-01-01&endtime={END}-12-31&minmagnitude={MAG}"
       "&minlatitude=24&maxlatitude=50&minlongitude=-125&maxlongitude=-66&orderby=time-asc")
rows = csv.DictReader(io.StringIO(urllib.request.urlopen(URL, timeout=60).read().decode()))
counts = {}
for r in rows:
    tail = r["place"].strip().rsplit(",", 1)[-1].strip()
    st = tail if tail in STATES.values() else STATES.get(tail)
    if st:
        counts[st] = counts.get(st, 0) + 1
years = END - START + 1
out = {"source": f"USGS ComCat, M>={MAG}, {START}-{END}", "regions": {}}
for st, n in sorted(counts.items()):
    rate = n / years
    out["regions"][st] = {"hazards": {"quake": round(rate / (1 + rate), 3)}}
print(json.dumps(out, indent=1, sort_keys=True))
