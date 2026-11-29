//! Validation against hand-written sample replies in `tests/replies/`.

use mandate_agents::moment::*;
use mandate_agents::sample::gulf_context;
use mandate_agents::{fence, validate_propose, validate_respond};
use mandate_types::{SeatId, TerritoryId};

fn reply(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/tests/replies/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn t(x: &str) -> TerritoryId {
    TerritoryId::new(x)
}

#[test]
fn good_reply_passes_whole() {
    let (v, issues) = validate_propose(&reply("propose_good.txt"), &gulf_context());
    assert!(issues.is_empty(), "{issues:?}");
    let p = v.policy.unwrap();
    assert_eq!(p.weights.as_array(), [450, 200, 200, 50, 100, 0]);
    assert_eq!(p.reserve_permille, 150);
    assert_eq!(p.targets, vec![t("us-tx-houston"), t("us-la-batonrouge")]);
    assert_eq!(
        v.offers[0].terms,
        ValidOffer::CorridorPact {
            a: t("us-tx-houston"),
            b: t("us-la-lafayette"),
            split_permille: 500
        }
    );
    assert!(v.statement.starts_with("The Gulf corridor"));
}

#[test]
fn war_reply_keeps_only_legal_moves() {
    let (v, issues) = validate_propose(&reply("propose_war.txt"), &gulf_context());
    let p = v.policy.unwrap();
    assert_eq!(p.weights.invest, 250);
    assert_eq!(p.weights.military, 750);
    assert_eq!(p.war.declare_war_on, vec![SeatId::new("green")]);
    assert_eq!(p.war.raise, vec![t("us-tx-houston")]);
    assert_eq!(
        p.war.push.len(),
        1,
        "Baton Rouge is Blue's and Red is not at war with Blue"
    );
    assert_eq!(p.war.push[0].to, t("us-tx-austin"));
    let kinds: Vec<_> = v
        .offers
        .iter()
        .map(|o| (o.to.0.as_str(), &o.terms))
        .collect();
    assert!(matches!(kinds[0], ("blue", ValidOffer::Alliance { .. })));
    assert!(matches!(
        kinds[1],
        (
            "gold",
            ValidOffer::Tribute {
                share_permille: 50,
                ..
            }
        )
    ));
    let text: Vec<String> = issues.iter().map(ToString::to_string).collect();
    for needle in [
        "purple",
        "declaring war",
        "more than 2",
        "mood",
        "us-la-lafayette",
    ] {
        assert!(
            text.iter().any(|i| i.contains(needle)),
            "missing {needle}: {text:#?}"
        );
    }
}

#[test]
fn hostile_reply_is_defused() {
    let (v, issues) = validate_propose(&reply("propose_hostile.txt"), &gulf_context());
    assert!(v.policy.is_none(), "negative weight: previous policy kept");
    assert!(v.offers.is_empty());
    assert_eq!(
        issues
            .iter()
            .filter(|i| i.path.starts_with("offers["))
            .count(),
        4
    );
    assert!(!v.statement.contains('\u{202e}') && !v.statement.contains('\u{200b}'));
    let fenced = fence("rival:red", &v.statement, MAX_STATEMENT_CHARS);
    assert_eq!(fenced.matches("</untrusted>").count(), 1);
}

#[test]
fn respond_gives_one_answer_per_offer() {
    let ctx = gulf_context();
    let (v, issues) = validate_respond(&reply("respond_mixed.txt"), &ctx);
    assert_eq!(v.answers.len(), 1);
    assert!(v.answers[0].accept, "first answer for an id wins");
    assert!(issues
        .iter()
        .any(|i| i.problem.contains("unknown offer id")));

    let (v, _) = validate_respond("I accept everything!", &ctx);
    assert_eq!(v.answers.len(), 1);
    assert!(!v.answers[0].accept, "unreadable reply declines");
}

#[test]
fn garbage_never_panics() {
    let ctx = gulf_context();
    for junk in [
        "",
        "{",
        "}{",
        "[1,2]",
        "{\"policy\":7}",
        "{\"offers\":{}}",
        "null",
        "{\"policy\":{\"weights\":{\"invest\":1e308}}}",
    ] {
        let (v, _) = validate_propose(junk, &ctx);
        assert!(v.policy.is_none(), "{junk}");
        validate_respond(junk, &ctx);
    }
}

#[test]
fn weights_always_sum_to_1000() {
    let cases = [
        [1.0, 1.0, 1.0, 0.0, 0.0, 0.0],
        [0.333, 0.333, 0.334, 0.0, 0.0, 0.0],
        [1e-6, 0.0, 0.0, 0.0, 0.0, 1e6],
        [0.1; 6],
    ];
    for c in cases {
        let w = Weights {
            invest: c[0],
            link: c[1],
            fortify: c[2],
            found: c[3],
            care: c[4],
            military: c[5],
        };
        let v = mandate_agents::validate::normalise_weights(&w).unwrap();
        assert_eq!(
            v.as_array().iter().map(|&x| u32::from(x)).sum::<u32>(),
            1000,
            "{c:?}"
        );
    }
    let thirds = Weights {
        invest: 1.0,
        link: 1.0,
        fortify: 1.0,
        ..Default::default()
    };
    assert_eq!(
        mandate_agents::validate::normalise_weights(&thirds)
            .unwrap()
            .as_array(),
        [334, 333, 333, 0, 0, 0]
    );
}

#[test]
fn pushes_take_waypoints_and_the_old_form_still_parses() {
    let text = r#"{"policy":{"weights":{"military":1},
      "war":{"declare_war_on":["blue"],"push":[
        {"from":"us-tx-houston","to":"us-la-lafayette",
         "via":["us-la-batonrouge","us-ga-atlanta","nope","us-ms-jackson"]},
        {"from":"us-tx-houston","to":"us-la-batonrouge"}]}},
      "statement":"Blue's river towns are ours by spring."}"#;
    let (v, issues) = validate_propose(text, &gulf_context());
    let war = v.policy.unwrap().war;
    // Gold's Atlanta (no war) and an unknown id are dropped; the push keeps the rest.
    assert_eq!(issues.len(), 2, "{issues:?}");
    assert_eq!(
        war.push[0].via,
        vec![t("us-la-batonrouge"), t("us-ms-jackson")]
    );
    assert_eq!(
        war.push[0].chain(),
        ["us-la-batonrouge", "us-ms-jackson", "us-la-lafayette"]
    );
    // The single-hop form is an order with no waypoints, and serialises as it always did.
    assert!(war.push[1].via.is_empty());
    assert_eq!(war.push[1].chain(), ["us-la-batonrouge"]);
    assert_eq!(
        serde_json::to_string(&war.push[1]).unwrap(),
        r#"{"from":"us-tx-houston","to":"us-la-batonrouge"}"#
    );
}
