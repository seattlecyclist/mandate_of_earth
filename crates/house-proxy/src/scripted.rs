//! Scripted persona fallback. The agents crate supplies the real personas via [`Scripted`].

/// Produces a free, deterministic answer for a persona.
pub trait Scripted: Send + Sync {
    /// Answer a prompt as the named persona.
    fn answer(&self, persona: &str, prompt: &str) -> String;
}

/// Placeholder used until the agents crate wires its personas: a "hold steady" answer.
#[derive(Debug, Default)]
pub struct DefaultScripted;

impl Scripted for DefaultScripted {
    fn answer(&self, persona: &str, _prompt: &str) -> String {
        let persona: String = persona
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        format!(r#"{{"scripted":true,"persona":"{persona}","stance":"hold"}}"#)
    }
}
