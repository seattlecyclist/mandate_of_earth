// App tools (MCP Apps, appCapabilities.tools): Claude draws on the map in this view while the player has it open.
// Display only: no tool here changes the game. The definitions never change (names, titles, descriptions,
// schemas), so a player's "Always allow" keeps applying; what changes goes in the result text. Claude reads only
// the text blocks of a result, and sees only the first line of a description (200 chars) when it lists tools.
// Bad input gets a normal result that says what to change (Claude may not see an error result's text).
// Regions are the game's ids ("us-oh-columbus"), the board's abbreviations ("OH-COLUMBUS") or names ("Columbus, OH"); a
// state ("us-oh", "OH", "Ohio") stands for all its regions, and for its first region when one place is needed.

const SEATS = ["red", "blue", "green", "gold"];
const REGION = "A region id as the game names it, such as us-oh-columbus, or a state (us-oh, OH or Ohio) for its regions; a state's arrow or note goes on its first region.";
const STATES = { AL: "Alabama", AK: "Alaska", AZ: "Arizona", AR: "Arkansas", CA: "California", CO: "Colorado", CT: "Connecticut", DE: "Delaware", DC: "District of Columbia", FL: "Florida", GA: "Georgia", HI: "Hawaii", ID: "Idaho", IL: "Illinois", IN: "Indiana", IA: "Iowa", KS: "Kansas", KY: "Kentucky", LA: "Louisiana", ME: "Maine", MD: "Maryland", MA: "Massachusetts", MI: "Michigan", MN: "Minnesota", MS: "Mississippi", MO: "Missouri", MT: "Montana", NE: "Nebraska", NV: "Nevada", NH: "New Hampshire", NJ: "New Jersey", NM: "New Mexico", NY: "New York", NC: "North Carolina", ND: "North Dakota", OH: "Ohio", OK: "Oklahoma", OR: "Oregon", PA: "Pennsylvania", RI: "Rhode Island", SC: "South Carolina", SD: "South Dakota", TN: "Tennessee", TX: "Texas", UT: "Utah", VT: "Vermont", VA: "Virginia", WA: "Washington", WV: "West Virginia", WI: "Wisconsin", WY: "Wyoming" };
const ONLY = "Display only: the game and the player's plan are unchanged.";

export const TOOLS = [
  {
    name: "focus_regions",
    title: "Focus the map on regions",
    description: `Zoom the Mandate of Earth map in this view to one or more regions and ring them, to point the player at them.\n${ONLY} The focus stays until clear_board or another focus_regions call.`,
    inputSchema: {
      type: "object",
      properties: { regions: { type: "array", items: { type: "string", description: REGION }, minItems: 1, maxItems: 12, description: "The regions to frame, 1 to 12." } },
      required: ["regions"],
      additionalProperties: false,
      examples: [{ regions: ["us-oh", "us-in"] }],
    },
  },
  {
    name: "draw_arrow",
    title: "Draw an arrow on the map",
    description: `Draw an arrow on the Mandate of Earth map in this view from one region to another, such as a planned push.\n${ONLY} The board keeps the 8 newest arrows; clear_board removes them.`,
    inputSchema: {
      type: "object",
      properties: {
        from: { type: "string", description: `Where the arrow starts. ${REGION}` },
        to: { type: "string", description: `Where the arrow points. ${REGION}` },
        label: { type: "string", maxLength: 60, description: "A short label shown on the arrow, up to 60 characters." },
        seat: { type: "string", enum: SEATS, description: "Colour the arrow in this seat's colour. Brass when left out." },
      },
      required: ["from", "to"],
      additionalProperties: false,
      examples: [{ from: "us-il", to: "us-oh", label: "Push here", seat: "red" }],
    },
  },
  {
    name: "pin_note",
    title: "Pin a note on the map",
    description: `Pin a short note to a region on the Mandate of Earth map in this view, such as why it matters.\n${ONLY} A second note on the same region replaces the first; the board keeps 6 notes.`,
    inputSchema: {
      type: "object",
      properties: {
        region: { type: "string", description: REGION },
        note: { type: "string", minLength: 1, maxLength: 140, description: "The note, up to 140 characters." },
      },
      required: ["region", "note"],
      additionalProperties: false,
      examples: [{ region: "us-oh", note: "Blue's capital: take it and Dominion is in reach." }],
    },
  },
  {
    name: "show_season",
    title: "Show a season on the map",
    description: `Jump the Mandate of Earth replay in this view to a season, to show who held what then.\n${ONLY} A live board shows only the current season and says so.`,
    inputSchema: {
      type: "object",
      properties: { season: { type: "integer", minimum: 1, maximum: 40, description: "The season, 1 to 40." } },
      required: ["season"],
      additionalProperties: false,
      examples: [{ season: 20 }],
    },
  },
  {
    name: "clear_board",
    title: "Clear the map drawings",
    description: `Remove every arrow, note and focus Claude drew on the Mandate of Earth map in this view, and show the whole map.\n${ONLY}`,
    inputSchema: { type: "object", properties: {}, additionalProperties: false, examples: [{}] },
  },
];

export const REPLACED = "This board was replaced by a newer one further down the chat.";
const text = (t, isError) => ({ content: [{ type: "text", text: t }], ...(isError ? { isError: true } : {}) });
const list = (xs) => (xs.length < 3 ? xs.join(" and ") : `${xs.slice(0, -1).join(", ")} and ${xs.at(-1)}`);
const plural = (k, one, many = one + "s") => `${k} ${k === 1 ? one : many}`;
const str = (v) => (typeof v === "string" ? v.trim() : "");

/**
 * The tools for one board. `draw` is an overlay (lib/overlay.js) or anything with its methods; `regions` is
 * [{id, abbr, name}] (board.js `regions`). `season(n)` answers show_season with text: the replay jumps, the
 * live board explains that it shows the live season only. Pass the result to connect() as `tools`.
 */
export function telestrator({ draw, regions, season }) {
  // A place is a region, or a state standing for all its regions: { name, abbrs, at: the region to point at }.
  const find = new Map(), byState = new Map();
  for (const r of regions) { const s = r.abbr.slice(0, 2); byState.set(s, [...(byState.get(s) || []), r]); }
  for (const [s, rs] of byState) {
    const place = { name: STATES[s] || s, abbrs: rs.map((r) => r.abbr), at: rs[0].abbr };
    for (const k of [`us-${s}`, s, STATES[s]]) if (k) find.set(k.toLowerCase(), place);
  }
  for (const r of regions) { const place = { name: r.name, abbrs: [r.abbr], at: r.abbr }; for (const k of [r.id, r.abbr, r.name]) find.set(String(k).toLowerCase(), place); }
  const region = (v) => find.get(str(v).toLowerCase()) || null;
  let retired = false;
  const unknown = (v) => `Nothing changed: ${JSON.stringify(v ?? null)} is not a region on this map. Use the game's region ids, such as us-oh-columbus, or a state such as us-oh or Ohio.`;

  const run = {
    focus_regions({ regions: rs }) {
      if (!Array.isArray(rs) || !rs.length || rs.length > 12) return "Nothing changed: pass regions as a list of 1 to 12 region ids, such as [\"us-oh\", \"us-in\"].";
      const got = rs.map(region), bad = rs.find((_, i) => !got[i]);
      if (bad !== undefined) return unknown(bad);
      draw.focus([...new Set(got.flatMap((p) => p.abbrs))]);
      return `Zoomed to ${[...new Set(got.map((p) => p.name))].join(", ")}.`;
    },
    draw_arrow({ from, to, label, seat }) {
      const a = region(from), b = region(to);
      if (!a) return unknown(from);
      if (!b) return unknown(to);
      if (a.at === b.at) return "Nothing changed: from and to are the same region. Give two different regions.";
      if (seat != null && !SEATS.includes(seat)) return `Nothing changed: seat must be one of ${SEATS.join(", ")}, or left out for a brass arrow.`;
      if (label != null && (typeof label !== "string" || label.length > 60)) return "Nothing changed: label must be text of up to 60 characters.";
      draw.arrow(a.at, b.at, seat || null, str(label) || null);
      return `Drew an arrow ${a.name} → ${b.name}${seat ? ` in ${seat}` : ""}${str(label) ? `, labelled "${str(label)}"` : ""}.`;
    },
    pin_note({ region: r, note }) {
      const at = region(r);
      if (!at) return unknown(r);
      const t = str(note);
      if (!t || t.length > 140) return "Nothing changed: note must be text of 1 to 140 characters.";
      draw.pin(at.at, t);
      return `Pinned a note on ${at.name}: "${t}"`;
    },
    show_season({ season: n }) {
      if (!Number.isInteger(n) || n < 1 || n > 40) return "Nothing changed: season must be a whole number from 1 to 40.";
      return season(n);
    },
    clear_board() {
      const c = draw.clear();
      const parts = [c.arrows && plural(c.arrows, "arrow"), c.pins && plural(c.pins, "note"), c.focused && "the focus"].filter(Boolean);
      return parts.length ? `Cleared ${list(parts)}. The map shows the whole country again.` : "The board had no drawings. The map shows the whole country.";
    },
  };

  return {
    /** tools/list: the definitions, or none once a newer board replaced this one. */
    list: () => (retired ? [] : TOOLS),
    /** tools/call: a CallToolResult with one text block. */
    async call(name, args) {
      if (!run[name]) return text(`Unknown tool ${JSON.stringify(name)}. This board's tools: ${TOOLS.map((t) => t.name).join(", ")}.`, true);
      if (retired) return text(REPLACED);
      if (args != null && (typeof args !== "object" || Array.isArray(args))) return text("Nothing changed: arguments must be an object.");
      return text(await run[name](args || {}));
    },
    /** A newer board took over: list no tools and answer every call with REPLACED. */
    retire() { retired = true; },
    retired: () => retired,
  };
}
