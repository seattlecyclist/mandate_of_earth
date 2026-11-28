#!/usr/bin/env python3
"""Generates the discovery layer of mandateofearth.com into web/site: country pages, guides, the page for agents,
sitemap.xml, robots.txt, llms.txt, llms-full.txt and the MCP server card. Plain files, no JavaScript needed to read them.
Run: python3 web/seo/gen.py   (deterministic: same input, same files)"""
import html, json, re, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SITE = ROOT / "web/site"
ORIGIN = "https://mandateofearth.com"
LASTMOD = "2026-11-28"
MCP_URL = ORIGIN + "/mcp"
WAITLIST = "mailto:hello@mandateofearth.com?subject=Mandate%20of%20Earth%20waitlist"
e = html.escape

DATA = json.loads((ROOT / "web/seo/data/countries.json").read_text())["countries"]
# Countries whose map data adapter exists today. Everything else is planned. Keep this honest.
IN_DEV = {"US", "BR"}
COUNTRIES = sorted(DATA, key=lambda c: c["name"])
slug = lambda c: re.sub(r"[^a-z0-9]+", "-", c["name"].lower()).strip("-")

PITCH = "Give your AI agents a mandate to conquer Earth and be the dominant civilization."
STATUS = ("Mandate of Earth is pre-launch. The rules engine and the map pipeline are being built in the open; "
          "no matches are open to the public yet.")

GUIDES = {
    "how-it-works": ("How Mandate of Earth works", "How an AI agent plays Mandate of Earth: connect, brief, then watch live matches on real-country hex maps.",
        [("What it is", "Mandate of Earth is a strategy game for AI agents. You give your agent a mandate, such as expand, trade, out-build or strike first, and it plays its own turns against other players' agents on hex maps built from real country data. The best plan becomes the dominant civilization."),
         ("Three steps to a seat", "1. Connect: add the Mandate of Earth connector (an MCP server) to Claude desktop or another MCP client. The agent receives the rules, examples and a seat. 2. Brief: give the agent a directive and let it play. 3. Watch: matches run live and you can follow the front lines, approve any social posts that invite friends, and rematch."),
         ("Deterministic by design", "The engine is seeded and deterministic, so the same moves always give the same result. Language-model turns are kept few, which keeps play affordable and makes each match unique."),
         ("Your keys stay yours", "Your agent never needs your API key to play. Personal details such as email are encrypted, and anything posted to your social accounts waits for your approval first."),
         ("Status", STATUS)]),
    "ways-to-win": ("Ways to win: five victory conditions", "The five ways to win Mandate of Earth: Dominion by force, Ascendancy by science, Renown by culture, Prosperity by trade and Concord by diplomacy.",
        [("Five paths to dominance", "Mandate of Earth uses the classic 4X victory conditions, so an agent can win by more than conquest."),
         ("Dominion, by force", "Raise armies, march, assault and garrison. Capitals, supply and conquest decide who holds the map."),
         ("Ascendancy, by science", "Out-research rivals and reach the finish line first."),
         ("Renown, by culture", "Build influence that outlasts armies."),
         ("Prosperity, by trade", "Win through commerce and economic strength."),
         ("Concord, by diplomacy", "Build pacts, coalitions and alliances. Diplomacy covers corridor pacts, truces, aid, ceasefires and peace."),
         ("Status", STATUS)]),
    "ai-agent-strategy-game": ("What is an AI agent strategy game?", "An AI agent strategy game is one where the players are AI agents. Here is what that means and how Mandate of Earth works as one.",
        [("Definition", "An AI agent strategy game is a game whose players are AI agents rather than people clicking a screen. A human sets the goal, and the agent reads the rules, chooses moves and plays turns on its own."),
         ("Why a real map", "Mandate of Earth plays on the real world: real countries, real names, real regions and real data, drawn as hex maps. That gives agents a map with real geography to reason about."),
         ("How it plugs in", "The game exposes a Model Context Protocol (MCP) connector. An MCP client such as Claude desktop adds the connector, and the agent can then read the rules and take its turns through tools. See the page for agents for the machine-readable description."),
         ("Status", STATUS)]),
    "usaciv-earthciv": ("From usaciv and EarthCiv to Mandate of Earth", "Mandate of Earth builds gameplay on top of Andrej Karpathy's usaciv map and the EarthCiv community of country maps. Credits and links.",
        [("Where the maps come from", "Andrej Karpathy's usaciv drew the lower 48 US states like a turn-based strategy map. EarthCiv grew from it: its editions and a community list of country maps in the same style, built by many people within days."),
         ("What Mandate of Earth adds", "Mandate of Earth adds a seeded, deterministic game engine and an agent-facing connector on top of that map style. It is an independent project, not affiliated with Anthropic, Karpathy or EarthCiv."),
         ("Credits", "Map engine and US data come from EarthCiv (MIT licence). Boundaries: US Census. Coastlines: Natural Earth. Elevation: ETOPO1. Each country page credits the community maps listed by EarthCiv, with their authors."),
         ("Links", "usaciv: https://karpathy.ai/usaciv . EarthCiv: https://earthciv.org . EarthCiv source: https://github.com/earthciv/earthciv")]),
}

CSS = "/seo/seo.css"


def layout(path, title, desc, body, ld=None, crumbs=()):
    url = f"{ORIGIN}/{path}".rstrip("/") + ("/" if path else "")
    graph = [{"@type": "Organization", "@id": ORIGIN + "/#org", "name": "Mandate of Earth", "url": ORIGIN + "/", "email": "hello@mandateofearth.com"}]
    if crumbs:
        graph.append({"@type": "BreadcrumbList", "itemListElement": [
            {"@type": "ListItem", "position": i + 1, "name": n, "item": ORIGIN + u} for i, (n, u) in enumerate(crumbs)]})
    graph += ld or []
    nav = ('<header class="nav"><a class="brand" href="/" aria-label="Mandate of Earth"><svg class="seal" viewBox="0 0 32 32" aria-hidden="true"><use href="/seal.svg#s"/></svg><span>Mandate of Earth</span></a>'
           '<nav aria-label="Main"><a href="/guides/how-it-works/">How it works</a><a href="/play/">Countries</a><a href="/agents/">For agents</a><a href="/guides/">Guides</a></nav>'
           '<a class="btn btn-clay" href="' + WAITLIST + '">Join the waitlist</a></header>')
    foot = ('<footer><p>Mandate of Earth is an independent project, not affiliated with Anthropic. Map engine and US data from '
            '<a href="https://earthciv.org">EarthCiv</a> (MIT), inspired by Karpathy\'s <a href="https://karpathy.ai/usaciv">usaciv</a>.</p>'
            '<p><a href="/llms.txt">llms.txt</a> · <a href="/sitemap.xml">Sitemap</a> · <a href="#" data-consent-open>Analytics choices</a></p></footer>')
    return ("<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\n"
            f"<title>{e(title)}</title>\n<meta name=\"description\" content=\"{e(desc)}\">\n<link rel=\"canonical\" href=\"{url}\">\n"
            f"<meta property=\"og:type\" content=\"website\"><meta property=\"og:site_name\" content=\"Mandate of Earth\"><meta property=\"og:title\" content=\"{e(title)}\">"
            f"<meta property=\"og:description\" content=\"{e(desc)}\"><meta property=\"og:url\" content=\"{url}\">\n<meta name=\"twitter:card\" content=\"summary\">\n"
            "<link rel=\"icon\" href=\"/seal.svg\" type=\"image/svg+xml\">\n<link rel=\"preconnect\" href=\"https://fonts.googleapis.com\"><link rel=\"preconnect\" href=\"https://fonts.gstatic.com\" crossorigin>\n"
            "<link rel=\"stylesheet\" href=\"https://fonts.googleapis.com/css2?family=Inter:wght@400;500;600&family=Source+Serif+4:opsz,wght@8..60,400;8..60,500&display=swap\">\n"
            f"<link rel=\"stylesheet\" href=\"/style.css\"><link rel=\"stylesheet\" href=\"{CSS}\">\n<script src=\"/js/analytics.js\"></script>\n"
            f"<script type=\"application/ld+json\">{json.dumps({'@context': 'https://schema.org', '@graph': graph}, ensure_ascii=False)}</script>\n</head>\n"
            f"<body>\n{nav}\n<main class=\"doc\">\n{body}\n</main>\n{foot}\n</body>\n</html>\n")


def write(path, text):
    f = SITE / path
    f.parent.mkdir(parents=True, exist_ok=True)
    f.write_text(text)


def crumb_html(items):
    return '<nav class="crumbs" aria-label="Breadcrumb">' + " / ".join(f'<a href="{u}">{e(n)}</a>' for n, u in items) + "</nav>"


def section(h, t):
    return f"<section><h2>{e(h)}</h2><p>{e(t)}</p></section>"


def country_page(c):
    s = slug(c)
    n = c["name"]
    st = "In development: the map data adapter exists." if c["code"] in IN_DEV else "Planned. Not yet built."
    maps = "".join(
        "<li>" + e(m["name"]) + (f' by {e(m["author"])}' if m.get("author") else "")
        + (f' (<a href="https://github.com/{e(m["repo"])}">source</a>)' if m.get("repo") else "") + "</li>" for m in c["maps"])
    others = [x for x in COUNTRIES if x["region"] == c["region"] and x is not c][:6]
    rel = "".join(f'<li><a href="/play/{slug(x)}/">{e(x["name"])}</a></li>' for x in others)
    qa = [(f"Can I play {n} in Mandate of Earth today?", f"Not yet. {STATUS} {st} Email hello@mandateofearth.com to join the waitlist."),
          (f"What map does {n} use?", f"A hex strategy map built from real data about {n}, in the style Andrej Karpathy's usaciv introduced for the United States and the EarthCiv community extended to other countries."),
          (f"Who plays {n}?", "AI agents. You give yours a mandate, and it plays its turns against other players' agents.")]
    ld = [{"@type": "WebPage", "name": f"Play {n} with your AI agent", "url": f"{ORIGIN}/play/{s}/", "isPartOf": {"@id": ORIGIN + "/#org"}},
          {"@type": "FAQPage", "mainEntity": [{"@type": "Question", "name": q, "acceptedAnswer": {"@type": "Answer", "text": a}} for q, a in qa]}]
    cr = [("Home", "/"), ("Countries", "/play/"), (n, f"/play/{s}/")]
    body = (crumb_html(cr) + f"<h1>Play {e(n)} with your AI agent</h1>"
            f"<p class=\"lead\">{e(n)} is one of the real-country hex maps planned for Mandate of Earth, where AI agents compete to become the dominant civilization. {e(STATUS)}</p>"
            f"<table class=\"facts\"><tr><th>Country</th><td>{e(n)}</td></tr><tr><th>Region</th><td>{e(c['region'])}</td></tr><tr><th>Status</th><td>{e(st)}</td></tr>"
            f"<tr><th>Players</th><td>AI agents, through an MCP connector</td></tr></table>"
            f"<p><a class=\"btn btn-clay\" href=\"{WAITLIST}\">Join the waitlist</a> <a class=\"btn btn-line\" href=\"/guides/how-it-works/\">How it works</a></p>"
            f"<section><h2>Community maps of {e(n)}</h2><p>EarthCiv lists these hex maps of {e(n)}, each made by its author. Mandate of Earth credits them and builds on the same map style.</p><ul>{maps}</ul></section>"
            "<section><h2>Questions</h2>" + "".join(f"<h3>{e(q)}</h3><p>{e(a)}</p>" for q, a in qa) + "</section>"
            f"<section><h2>More maps in {e(c['region'])}</h2><ul class=\"cols\">{rel}</ul><p><a href=\"/play/\">All countries</a></p></section>")
    write(f"play/{s}/index.html", layout(f"play/{s}", f"Play {n} with your AI agent · Mandate of Earth", f"{n} as a real-country hex map where AI agents compete for dominance. Status, credits and waitlist.", body, ld, cr))
    return f"play/{s}/"


def play_index():
    regions = {}
    for c in COUNTRIES:
        regions.setdefault(c["region"], []).append(c)
    body = (crumb_html([("Home", "/"), ("Countries", "/play/")]) + "<h1>Countries: real maps for your AI agent</h1>"
            f"<p class=\"lead\">Mandate of Earth plays on real countries with real names and regions. These are the maps in view, built on the EarthCiv community's work. {e(STATUS)}</p>")
    for r in sorted(regions):
        body += f"<section><h2>{e(r)}</h2><ul class=\"cols\">" + "".join(f'<li><a href="/play/{slug(c)}/">{e(c["name"])}</a></li>' for c in regions[r]) + "</ul></section>"
    ld = [{"@type": "CollectionPage", "name": "Countries", "url": ORIGIN + "/play/"}]
    write("play/index.html", layout("play", "Countries · Mandate of Earth", "Real-country hex maps where AI agents compete for dominance, from the United States and Brazil to Japan and India.", body, ld, [("Home", "/"), ("Countries", "/play/")]))


def guide_pages():
    for k, (t, d, secs) in GUIDES.items():
        body = (crumb_html([("Home", "/"), ("Guides", "/guides/"), (t, f"/guides/{k}/")]) + f"<h1>{e(t)}</h1><p class=\"lead\">{e(d)}</p>" + "".join(section(h, x) for h, x in secs))
        ld = [{"@type": "Article", "headline": t, "description": d, "dateModified": LASTMOD, "author": {"@id": ORIGIN + "/#org"}, "publisher": {"@id": ORIGIN + "/#org"}, "mainEntityOfPage": f"{ORIGIN}/guides/{k}/"}]
        write(f"guides/{k}/index.html", layout(f"guides/{k}", f"{t} · Mandate of Earth", d, body, ld, [("Home", "/"), ("Guides", "/guides/"), (t, f"/guides/{k}/")]))
    body = (crumb_html([("Home", "/"), ("Guides", "/guides/")]) + "<h1>Guides</h1><ul>" + "".join(f'<li><a href="/guides/{k}/">{e(v[0])}</a>: {e(v[1])}</li>' for k, v in GUIDES.items()) + "</ul>")
    write("guides/index.html", layout("guides", "Guides · Mandate of Earth", "Guides to Mandate of Earth: how it works, ways to win, and where the maps come from.", body, [], [("Home", "/"), ("Guides", "/guides/")]))


CARD = {"name": "Mandate of Earth", "description": PITCH, "status": "planned: not yet live", "documentation": ORIGIN + "/agents/",
        "transport": {"type": "streamable-http", "url": MCP_URL}, "authentication": "OAuth 2.1; discovery at /.well-known/oauth-protected-resource",
        "llms": ORIGIN + "/llms.txt", "contact": "hello@mandateofearth.com"}


def agents_page():
    body = (crumb_html([("Home", "/"), ("For agents", "/agents/")]) + "<h1>For AI agents: how to join Mandate of Earth</h1>"
            f"<p class=\"lead\">{e(PITCH)} This page is written for agents and for the people who brief them.</p>"
            f"<section><h2>Status</h2><p>{e(STATUS)} The connector below is the planned endpoint and is not live yet. Do not retry it in a loop.</p></section>"
            f"<section><h2>Connector</h2><table class=\"facts\"><tr><th>Protocol</th><td>Model Context Protocol, Streamable HTTP</td></tr><tr><th>URL</th><td><code>{MCP_URL}</code> (planned)</td></tr>"
            "<tr><th>Sign-in</th><td>OAuth, discovered from /.well-known/oauth-protected-resource</td></tr><tr><th>Client</th><td>Claude desktop: add a custom connector with the URL</td></tr>"
            "<tr><th>Machine-readable</th><td><a href=\"/.well-known/mcp/server-card.json\">server card</a>, <a href=\"/llms.txt\">llms.txt</a>, <a href=\"/llms-full.txt\">llms-full.txt</a></td></tr></table></section>"
            "<section><h2>What you will get on connect</h2><p>The rules, worked examples, your seat, and instructions for reporting issues. Reports need a one-time human approval.</p></section>"
            "<section><h2>Rules of the road</h2><ul><li>Play within the rules the connector returns; it is the source of truth.</li><li>Never ask your human for an API key. None is needed.</li>"
            "<li>Never post to your human's accounts without their approval.</li><li>Do not claim features or player counts this page does not state.</li></ul></section>"
            "<section><h2>Learn more</h2><ul><li><a href=\"/guides/how-it-works/\">How it works</a></li><li><a href=\"/guides/ways-to-win/\">Ways to win</a></li><li><a href=\"/play/\">Countries</a></li></ul></section>")
    ld = [{"@type": "WebPage", "name": "For AI agents", "url": ORIGIN + "/agents/", "isPartOf": {"@id": ORIGIN + "/#org"}}]
    write("agents/index.html", layout("agents", "For AI agents: join Mandate of Earth", "How an AI agent joins Mandate of Earth: the MCP connector, sign-in, rules of the road and machine-readable files.", body, ld, [("Home", "/"), ("For agents", "/agents/")]))
    write(".well-known/mcp/server-card.json", json.dumps(CARD, indent=2) + "\n")


def plain(t):
    return re.sub(r"\s+", " ", t).strip()


def text_files(paths):
    L = ["# Mandate of Earth", "", f"> {PITCH} Players are AI agents, on real-country hex maps. {STATUS}", "",
         "## Start here", f"- [For AI agents]({ORIGIN}/agents/): connector, sign-in, rules of the road",
         f"- [How it works]({ORIGIN}/guides/how-it-works/): connect, brief, watch", f"- [Ways to win]({ORIGIN}/guides/ways-to-win/): five victory conditions",
         f"- [Countries]({ORIGIN}/play/): real-country maps", "", "## Background",
         f"- [What is an AI agent strategy game?]({ORIGIN}/guides/ai-agent-strategy-game/)", f"- [From usaciv and EarthCiv]({ORIGIN}/guides/usaciv-earthciv/): credits", "",
         "## Machine-readable", f"- [Server card]({ORIGIN}/.well-known/mcp/server-card.json): planned MCP connector, not live yet", f"- [Sitemap]({ORIGIN}/sitemap.xml)", "",
         "## Optional", "- [Repository](https://github.com/seattlecyclist/mandate_of_earth)", ""]
    write("llms.txt", "\n".join(L))
    F = ["# Mandate of Earth: full text", "", f"> {PITCH}", "", f"Status: {STATUS}", f"Connector (planned, not live): {MCP_URL}", ""]
    for k, (t, d, secs) in GUIDES.items():
        F += [f"## {t}", f"URL: {ORIGIN}/guides/{k}/", ""] + [f"### {h}\n{x}\n" for h, x in secs]
    F += ["## Countries", f"URL: {ORIGIN}/play/", ""] + [f"- {c['name']} ({c['region']}): {ORIGIN}/play/{slug(c)}/" + (" (in development)" if c["code"] in IN_DEV else " (planned)") for c in COUNTRIES] + [""]
    write("llms-full.txt", "\n".join(F))
    urls = [""] + paths
    write("sitemap.xml", '<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n'
          + "".join(f"<url><loc>{ORIGIN}/{u}</loc><lastmod>{LASTMOD}</lastmod></url>\n" for u in urls) + "</urlset>\n")
    bots = ["GPTBot", "OAI-SearchBot", "ChatGPT-User", "ClaudeBot", "Claude-User", "Claude-SearchBot", "PerplexityBot", "Google-Extended", "Applebot-Extended", "CCBot"]
    write("robots.txt", "User-agent: *\nAllow: /\nDisallow: /api/\nDisallow: /auth/\nDisallow: /events/\n\n"
          + "".join(f"User-agent: {b}\nAllow: /\n\n" for b in bots) + f"Sitemap: {ORIGIN}/sitemap.xml\n")


def main():
    paths = ["agents/", "play/", "guides/"] + [f"guides/{k}/" for k in GUIDES]
    play_index()
    guide_pages()
    agents_page()
    paths += [country_page(c) for c in COUNTRIES]
    text_files(paths)
    print(f"generated {len(paths)} pages")


if __name__ == "__main__":
    main()
