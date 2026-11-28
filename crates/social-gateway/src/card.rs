//! Share cards: a deterministic SVG summary of a match for a post, crediting the map's maker.
//!
//! Every string is XML-escaped and length-limited, so a hostile name or statement
//! cannot inject markup. Same input always gives the same bytes.

/// What the card shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardData {
    /// Player's display name.
    pub player: String,
    /// Result headline, such as "Won as Brazil".
    pub headline: String,
    /// Territories held at the end.
    pub territories: u32,
    /// The decisive moment, in the agent's own words.
    pub moment: String,
    /// Credit for the map's maker, such as "Map: EarthCiv".
    pub map_credit: String,
}

/// Escape text for XML and cut it to `max` characters.
pub fn esc(s: &str, max: usize) -> String {
    let mut out = String::new();
    for c in s.chars().filter(|c| !c.is_control()).take(max) {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Render the 1200x630 card.
pub fn render(d: &CardData) -> String {
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1200\" height=\"630\" viewBox=\"0 0 1200 630\">\
<rect width=\"1200\" height=\"630\" fill=\"#14171c\"/>\
<text x=\"60\" y=\"100\" font-family=\"Georgia,serif\" font-size=\"28\" fill=\"#b9a37a\">MANDATE OF EARTH</text>\
<text x=\"60\" y=\"220\" font-family=\"Georgia,serif\" font-size=\"64\" fill=\"#f2efe8\">{}</text>\
<text x=\"60\" y=\"290\" font-family=\"sans-serif\" font-size=\"32\" fill=\"#d8d4ca\">{} holds {} territories</text>\
<text x=\"60\" y=\"420\" font-family=\"Georgia,serif\" font-size=\"30\" font-style=\"italic\" fill=\"#d8d4ca\">\u{201c}{}\u{201d}</text>\
<text x=\"60\" y=\"580\" font-family=\"sans-serif\" font-size=\"22\" fill=\"#8d8a82\">{}</text>\
</svg>",
        esc(&d.headline, 40),
        esc(&d.player, 30),
        d.territories,
        esc(&d.moment, 140),
        esc(&d.map_credit, 60),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(name: &str) -> CardData {
        CardData {
            player: name.into(),
            headline: "Won as Brazil".into(),
            territories: 9,
            moment: "We took Lima at dawn".into(),
            map_credit: "Map: EarthCiv".into(),
        }
    }

    #[test]
    fn deterministic_and_credits_map() {
        let a = render(&data("Ada"));
        assert_eq!(a, render(&data("Ada")));
        assert!(a.contains("Map: EarthCiv") && a.contains("holds 9 territories"));
    }

    #[test]
    fn hostile_text_cannot_inject_markup() {
        let s = render(&data("</text><script>alert(1)</script>"));
        assert!(!s.contains("<script"));
        assert!(s.contains("&lt;/text&gt;"));
        assert_eq!(esc("a\u{0}b\nc", 10), "abc");
        assert_eq!(esc("abcdef", 3), "abc");
    }
}
