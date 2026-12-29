//! Local display only. No language travels with a workstation event.

#[derive(Clone, Copy)]
pub struct Language {
    pub code: &'static str,
    pub(crate) singular_zero: bool,
    pub texts: &'static [(&'static str, &'static str)],
}

include!(concat!(env!("OUT_DIR"), "/languages.rs"));

impl Language {
    pub fn known(tag: &str) -> Option<Self> {
        let code = tag.split(['-', '_', '.', '@']).next()?;
        LANGUAGES
            .iter()
            .copied()
            .find(|lang| lang.code.eq_ignore_ascii_case(code))
    }

    /// The choice, or the first language of the system that Banc has, or English
    /// as in a browser. Without any known preference, French.
    pub fn choose(saved: Option<&str>, preferred: &[&str]) -> Self {
        saved
            .and_then(Self::known)
            .or_else(|| preferred.iter().find_map(|tag| Self::known(tag)))
            .or_else(|| {
                let any = preferred.iter().any(|tag| !tag.is_empty());
                any.then(|| Self::known("en")).flatten()
            })
            .unwrap_or_default()
    }

    pub fn get(self, key: &str) -> String {
        self.texts
            .iter()
            .find(|(name, _)| *name == key)
            .map_or(key, |(_, text)| *text)
            .to_owned()
    }

    /// Substitute once. Even a name that looks like a placeholder stays literal.
    pub fn fill(self, text: &str, values: &[(&str, &str)]) -> String {
        let mut result = String::new();
        let mut rest = text;
        while let Some((before, after)) = rest.split_once('{') {
            let Some((pattern, then)) = after.split_once('}') else {
                break;
            };
            result.push_str(before);
            let mut parts = pattern.split('|');
            let name = parts.next().unwrap_or_default();
            if let Some((_, value)) = values.iter().find(|(key, _)| *key == name) {
                let shown = match (parts.next(), parts.next()) {
                    (Some(one), Some(many)) => {
                        if *value == "1" || (self.singular_zero && *value == "0") {
                            one
                        } else {
                            many
                        }
                    }
                    _ => value,
                };
                result.push_str(shown);
            } else {
                result.push_str(&rest[before.len()..rest.len() - then.len()]);
            }
            rest = then;
        }
        result.push_str(rest);
        result
    }
}

impl Default for Language {
    fn default() -> Self {
        Self::known("fr").unwrap_or(LANGUAGES[0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn regional_preferences_and_agreement() {
        let en = Language::choose(Some("en-GB"), &["fr-CA"]);
        let fr = Language::choose(None, &["xx", "fr_CA.UTF-8", "en"]);
        assert_eq!(Language::choose(Some("xx"), &[]).code, "fr");
        assert_eq!(Language::choose(None, &[""]).code, "fr");
        assert_eq!(Language::choose(None, &["de_DE.UTF-8"]).code, "en");
        for (lang, expected) in [(en, ["many", "one", "many"]), (fr, ["one", "one", "many"])] {
            assert_eq!(
                ["0", "1", "2"].map(|n| lang.fill("{n|one|many}", &[("n", n)])),
                expected
            );
        }
    }
}
