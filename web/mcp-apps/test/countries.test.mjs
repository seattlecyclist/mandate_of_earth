import { test } from "node:test";
import assert from "node:assert/strict";
import { COUNTRY, countryName, countryOf, abbr } from "../src/lib/countries.js";

test("every approved country has a name, from its slug or a match id", () => {
  for (const s of ["us", "brazil", "canada", "germany", "france", "italy", "poland", "turkey", "thailand", "peru"]) assert.ok(COUNTRY[s], s);
  assert.equal(countryName("germany-7f3a"), "Germany");
  assert.equal(countryName("us"), "United States");
  assert.equal(countryName("narnia"), "Narnia");
  assert.equal(countryOf("thailand-001"), "thailand");
  assert.equal(countryOf("narnia-1"), null);
});

test("region ids lose the map's short id, whatever the country", () => {
  assert.equal(abbr("us-oh-columbus"), "OH-COLUMBUS");
  assert.equal(abbr("de-ni-bremen"), "NI-BREMEN");
  assert.equal(abbr("br-sp"), "SP");
});
