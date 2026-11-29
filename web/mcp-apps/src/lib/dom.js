// Small DOM helpers shared by the views. All text from tools or rivals goes through esc().
export const $ = (sel, root = document) => root.querySelector(sel);
export const esc = (t) => String(t ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);

// Seats are named by colour in the engine; each gets its War Room bloc colour.
export const SEAT_COLOR = { red: "#f0503b", blue: "#5b93e6", green: "#b783e0", gold: "#f0a72e" };
export const seatColor = (s) => SEAT_COLOR[s] || "#a9b8ac";
export const seatChip = (s, label) => `<span class="seat" style="background:${seatColor(s)}"></span>${esc((label ?? s).toUpperCase())}`;
