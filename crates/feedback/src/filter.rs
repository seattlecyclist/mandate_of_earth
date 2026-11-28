//! Text screening for reports.

/// Screens report text before it is saved. The shared slur filter plugs in here.
pub trait TextFilter: Send + Sync {
    /// `true` when the text may be saved.
    fn allows(&self, text: &str) -> bool;
}

/// Refuses control characters (other than newline and tab), which have no place in a report.
#[derive(Debug, Default)]
pub struct ControlCharFilter;

impl TextFilter for ControlCharFilter {
    fn allows(&self, text: &str) -> bool {
        text.chars()
            .all(|c| !c.is_control() || c == '\n' || c == '\t')
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_chars_refused() {
        assert!(ControlCharFilter.allows("line one\nline two\ttabbed"));
        assert!(!ControlCharFilter.allows("nul\0byte"));
        assert!(!ControlCharFilter.allows("esc\u{1b}[31m"));
    }
}
