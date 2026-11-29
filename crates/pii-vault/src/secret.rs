//! Secrets from the environment: `<NAME>_FILE` (a secret file) wins, else `<NAME>`
//! itself (Kamal passes secrets only as env vars). Values are zeroized on drop.

use zeroize::Zeroizing;

/// Read secret `name`. `Ok(None)` when neither `<name>_FILE` nor `<name>` is set.
/// Errors name the variable only, never the value.
pub fn from_env(name: &str) -> Result<Option<Zeroizing<String>>, String> {
    from(name, |k| std::env::var(k).ok())
}

fn from(
    name: &str,
    var: impl Fn(&str) -> Option<String>,
) -> Result<Option<Zeroizing<String>>, String> {
    let file = format!("{name}_FILE");
    if let Some(path) = var(&file).filter(|p| !p.is_empty()) {
        let text = std::fs::read_to_string(path).map_err(|_| format!("{file} unreadable"))?;
        return Ok(Some(Zeroizing::new(text.trim().to_string())));
    }
    Ok(var(name)
        .filter(|v| !v.trim().is_empty())
        .map(|v| Zeroizing::new(v.trim().to_string())))
}

#[cfg(test)]
mod tests {
    use super::from;
    use std::collections::HashMap;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let m: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |k| m.get(k).cloned()
    }

    #[test]
    fn file_wins_then_env_then_none() {
        let dir = std::env::temp_dir().join(format!("moe-secret-{}", std::process::id()));
        std::fs::write(&dir, "from-file\n").unwrap();
        let path = dir.to_str().unwrap();
        let both = env(&[("S_FILE", path), ("S", "from-env")]);
        assert_eq!(from("S", both).unwrap().unwrap().as_str(), "from-file");
        let only_env = env(&[("S", " from-env\n")]);
        assert_eq!(from("S", only_env).unwrap().unwrap().as_str(), "from-env");
        assert!(from("S", env(&[("S", "  ")])).unwrap().is_none());
        assert!(from("S", env(&[])).unwrap().is_none());
        std::fs::remove_file(dir).unwrap();
    }

    #[test]
    fn missing_file_is_an_error_without_falling_back() {
        let e = from("S", env(&[("S_FILE", "/nonexistent/x"), ("S", "v")])).unwrap_err();
        assert_eq!(e, "S_FILE unreadable");
    }
}
