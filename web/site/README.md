# web/site: mandateofearth.com

Static landing page (no build step), Landing B "Situation Room" in the dark War Room look. Preview: `python3 -m http.server -d web/site 8000`.
`js/mock.js` is the recorded match behind a small interface (`getMatch()`); swap it for the match-server feed later. The hero map is `board/?embed=1` (the live EarthCiv board, map only). Credits: EarthCiv (MIT), US Census, Natural Earth, ETOPO1.

## board/
The War Room board (`/board/`): EarthCiv's renderer (MIT, `board/EARTHCIV-LICENSE.txt`) and US data, plus our match layers.
`board/match-source.js` holds the recorded sample match; replace it with the match-server feed or an engine replay.
