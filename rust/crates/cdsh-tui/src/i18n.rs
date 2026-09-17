//! The i18n table shipped in the bootstrap `ui.strings` (`{key: {lang:
//! text}}`) plus `{{param}}` substitution — mirrors `t()` in i18n.ts.
//! Missing keys render the key itself so a typo is visible, never blank.

use std::collections::HashMap;

#[derive(Debug, Clone, Default)]
pub struct Strings {
    pub lang: String,
    table: HashMap<String, HashMap<String, String>>,
}

impl Strings {
    pub fn new(lang: String, table: HashMap<String, HashMap<String, String>>) -> Self {
        Self { lang, table }
    }

    pub fn t(&self, key: &str) -> String {
        self.tp(key, &[])
    }

    /// `t(key)` with `{{name}}` substitution.
    pub fn tp(&self, key: &str, params: &[(&str, String)]) -> String {
        let template = self
            .table
            .get(key)
            .and_then(|entry| entry.get(&self.lang))
            .cloned()
            .unwrap_or_else(|| key.to_string());
        let mut out = template;
        for (name, value) in params {
            out = out.replace(&format!("{{{{{name}}}}}"), value);
        }
        out
    }

    /// Convenience for numeric params.
    pub fn tn(&self, key: &str, params: &[(&str, u64)]) -> String {
        let owned: Vec<(&str, String)> = params.iter().map(|(k, v)| (*k, v.to_string())).collect();
        self.tp(key, &owned)
    }
}
