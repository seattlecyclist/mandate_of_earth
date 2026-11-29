//! Tool definitions for the two calls at an AI moment.
//!
//! House seats call the model with one of these as the only tool and force
//! its use, so the reply is a single JSON object (spec §12). The MCP gateway
//! exposes the same schemas on `submit_moment` and `answer_offers`, so a
//! player's own Claude and a house agent fill in exactly the same shape. The
//! [`crate::validate`] module enforces the rules the schema can't express,
//! such as "region `a` must be yours".

use serde_json::{json, Value};

use crate::moment::*;

/// Name of the propose tool.
pub const SUBMIT_MOMENT: &str = "submit_moment";
/// Name of the respond tool.
pub const ANSWER_OFFERS: &str = "answer_offers";

fn fraction(desc: &str, min: f64, max: f64) -> Value {
    json!({ "type": "number", "minimum": min, "maximum": max, "description": desc })
}

fn seasons(min: u32) -> Value {
    json!({ "type": "integer", "minimum": min, "maximum": 10, "description": "Length in seasons." })
}

fn region(desc: &str) -> Value {
    json!({ "type": "string", "description": desc })
}

fn region_list(desc: &str, max: usize) -> Value {
    json!({ "type": "array", "items": { "type": "string" }, "maxItems": max, "description": desc })
}

fn offer_variant(ty: &str, desc: &str, props: Value, required: &[&str]) -> Value {
    let mut p = json!({
        "type": { "const": ty },
        "to": { "type": "string", "description": "Rival seat that receives the offer." }
    });
    p.as_object_mut()
        .expect("object")
        .extend(props.as_object().expect("object").clone());
    let mut req = vec!["type", "to"];
    req.extend_from_slice(required);
    json!({
        "type": "object",
        "description": desc,
        "properties": p,
        "required": req,
        "additionalProperties": false
    })
}

/// JSON Schema for one offer: a `oneOf` over every [`OfferTerms`] type.
pub fn offer_schema() -> Value {
    json!({ "oneOf": [
        offer_variant("corridor_pact",
            "Build a shared link now between one of your regions and one of theirs. Can't be broken once built.",
            json!({
                "a": region("Your region."),
                "b": region("The recipient's region."),
                "split": fraction("Your share of the cost.", 0.3, 0.7)
            }), &["a", "b", "split"]),
        offer_variant("fund_coalition",
            "Bid jointly on one project type: +25% bid score, grants split by population. Leaving early is announced.",
            json!({ "project": { "type": "string" }, "seasons": seasons(2) }),
            &["project", "seasons"]),
        offer_variant("border_truce",
            "Neither bloc draws the other's residents at the border.",
            json!({ "seasons": seasons(1) }), &["seasons"]),
        offer_variant("aid_transfer",
            "One-off payment from your treasury, now or after their next shock.",
            json!({
                "share": fraction("Share of your treasury.", 0.001, 0.1),
                "when": { "enum": ["now", "after_shock"] }
            }), &["share", "when"]),
        offer_variant("alliance",
            "Join a war on the recipient's side against a third rival.",
            json!({ "against": { "type": "string", "description": "The common enemy." } }),
            &["against"]),
        offer_variant("ceasefire",
            "Stop fighting a rival you are at war with.",
            json!({ "seasons": seasons(1) }), &["seasons"]),
        offer_variant("peace",
            "End a war, optionally trading one region (cede yours or demand theirs, not both).",
            json!({
                "cede": region("Your region to give up."),
                "demand": region("Their region to ask for.")
            }), &[]),
        offer_variant("tribute",
            "A share of treasury each season, paid by you or demanded from them.",
            json!({
                "share": fraction("Share of the payer's treasury per season.", 0.001, 0.1),
                "seasons": seasons(1),
                "direction": { "enum": ["pay", "demand"] }
            }), &["share", "seasons", "direction"]),
        offer_variant("defense_pact",
            "Mutual defense: while it stands, a war declared on either of you drags the other in against the attacker. Breaking it costs trust.",
            json!({ "seasons": seasons(2) }), &["seasons"]),
        offer_variant("peace_treaty",
            "End a war on terms: regions you give up, regions you ask for (never their capital), and reparations. Then 6 seasons of no war.",
            json!({
                "cede": region_list("Your regions to give up (keep at least one).", 3),
                "demand": region_list("Their regions to ask for (not their capital).", 3),
                "reparations": fraction("Share of the payer's income per season.", 0.0, 0.1),
                "seasons": seasons(1),
                "direction": { "enum": ["pay", "demand"], "description": "Who pays reparations: you (pay) or they (demand)." }
            }), &[]),
        offer_variant("embargo",
            "Ask them to join your embargo on a third rival: trade income between embargoing seats and the target stops.",
            json!({ "against": { "type": "string", "description": "The seat to embargo." } }),
            &["against"]),
    ]})
}

/// JSON Schema for a [`Policy`].
pub fn policy_schema() -> Value {
    let w = |d: &str| json!({ "type": "number", "minimum": 0, "description": d });
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["weights"],
        "properties": {
            "weights": {
                "type": "object",
                "additionalProperties": false,
                "description": "Relative share of action points for each kind of action until the next moment. Normalised to sum to 1.",
                "properties": {
                    "invest": w("Invest in sectors."),
                    "link": w("Build links between regions."),
                    "fortify": w("Defend against hazards."),
                    "found": w("Found new hubs."),
                    "care": w("Raise wellbeing; near borders it draws rivals' residents."),
                    "military": w("Carry out the war plan.")
                }
            },
            "sector_focus": { "type": "array", "items": { "type": "string" }, "maxItems": MAX_SECTORS },
            "targets": region_list("Regions to favour for any action.", MAX_TARGETS),
            "fortify_hazards": { "type": "array", "items": { "type": "string" }, "maxItems": MAX_HAZARDS },
            "reserve": fraction("Share of treasury to keep unspent.", 0.0, MAX_RESERVE),
            "fund_bid": {
                "type": "object",
                "additionalProperties": false,
                "required": ["style"],
                "properties": {
                    "style": { "enum": ["need", "merit", "none"] },
                    "project": { "type": "string" }
                }
            },
            "war": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "declare_war_on": {
                        "type": "array", "items": { "type": "string" }, "maxItems": MAX_WAR_ENTRIES,
                        "description": "Rivals to declare war on now. Public, and opens an extra moment for them."
                    },
                    "raise": region_list("Your regions to raise forces in.", MAX_WAR_ENTRIES),
                    "push": {
                        "type": "array", "maxItems": MAX_WAR_ENTRIES,
                        "description": "War orders, first is top priority: push from your region toward an objective `to` that is unheld or held by an enemy, through optional `via` waypoints taken in turn. The code moves to the next step when one falls, and reaches a step off your border by the shortest road through enemy land.",
                        "items": {
                            "type": "object", "additionalProperties": false, "required": ["from", "to"],
                            "properties": {
                                "from": { "type": "string" },
                                "to": { "type": "string", "description": "The objective; need not border your land." },
                                "via": {
                                    "type": "array", "items": { "type": "string" }, "maxItems": MAX_PUSH_VIA,
                                    "description": "Regions to take first, in order, such as [\"us-nj-newark\"] on the way from Philadelphia to New York."
                                }
                            }
                        }
                    },
                    "hold": region_list("Your regions to garrison.", MAX_WAR_ENTRIES),
                    "embargo": {
                        "type": "array", "items": { "type": "string" }, "maxItems": MAX_WAR_ENTRIES,
                        "description": "Rivals to embargo from now on: trade income between you stops until you lift it."
                    },
                    "lift_embargo": {
                        "type": "array", "items": { "type": "string" }, "maxItems": MAX_WAR_ENTRIES,
                        "description": "Rivals whose embargo you lift."
                    },
                    "lobby": {
                        "type": "array", "items": { "type": "string" }, "maxItems": MAX_WAR_ENTRIES,
                        "description": "Rivals to lobby for their Assembly vote now (before season 30): your banked influence is split evenly between them."
                    }
                }
            }
        }
    })
}

/// The propose tool: new policy, up to two offers, one public statement.
pub fn submit_moment_tool() -> Value {
    json!({
        "name": SUBMIT_MOMENT,
        "description": "Set your bloc's policy until the next moment, make up to two offers to rivals and post one public statement. Call exactly once.",
        "input_schema": {
            "type": "object",
            "additionalProperties": false,
            "required": ["policy", "statement"],
            "properties": {
                "policy": policy_schema(),
                "offers": { "type": "array", "maxItems": MAX_OFFERS, "items": offer_schema() },
                "statement": {
                    "type": "string", "minLength": 20, "maxLength": MAX_STATEMENT_CHARS,
                    "description": "Required. One or two sentences in your persona's voice that every rival and spectator reads."
                },
                "reason": {
                    "type": "string", "maxLength": MAX_REASON_CHARS,
                    "description": "Your private reasoning, shown only in the replay."
                }
            }
        }
    })
}

/// The respond tool: accept or decline each offer addressed to you.
pub fn answer_offers_tool() -> Value {
    json!({
        "name": ANSWER_OFFERS,
        "description": "Accept or decline each offer addressed to you this moment. Unanswered offers are declined. Call exactly once.",
        "input_schema": {
            "type": "object",
            "additionalProperties": false,
            "required": ["answers"],
            "properties": {
                "answers": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "additionalProperties": false,
                        "required": ["offer_id", "accept"],
                        "properties": {
                            "offer_id": { "type": "string" },
                            "accept": { "type": "boolean" },
                            "reply": {
                                "type": "string", "maxLength": MAX_REPLY_CHARS,
                                "description": "Optional private reply to the proposer."
                            }
                        }
                    }
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offer_schema_lists_every_offer_type() {
        let s = offer_schema();
        let names: Vec<&str> = s["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["properties"]["type"]["const"].as_str().unwrap())
            .collect();
        assert_eq!(names, OfferTerms::TYPES);
    }

    #[test]
    fn tools_are_named_and_closed() {
        for t in [submit_moment_tool(), answer_offers_tool()] {
            assert!(t["name"].is_string());
            assert_eq!(t["input_schema"]["additionalProperties"], false);
        }
    }
}
