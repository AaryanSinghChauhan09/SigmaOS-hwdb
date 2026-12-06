//! Real `.hwdb` file parsing and modalias lookup.
//!
//! Format (see `hwdb(5)`/`systemd.hwdb`): a match line such as
//! `pci:v00008086d*:` followed by indented `KEY=value` property lines.
//! Blank lines and `#` comments are ignored. Later entries override
//! earlier properties with the same key.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

/// Errors for hwdb parsing. Fail-fast: malformed input is rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HwdbError {
    /// A property line appeared before any match line
    OrphanProperty(String),
    /// Property line is not `KEY=value`
    BadProperty(String),
    /// Filesystem error while loading
    Io(String),
}

impl fmt::Display for HwdbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OrphanProperty(l) => write!(f, "property before any match line: {l}"),
            Self::BadProperty(l) => write!(f, "malformed property line: {l}"),
            Self::Io(e) => write!(f, "io error: {e}"),
        }
    }
}

impl std::error::Error for HwdbError {}

/// One match stanza: a modalias glob pattern plus its properties.
#[derive(Debug, Clone, PartialEq)]
pub struct HwdbEntry {
    /// Match pattern (e.g. `pci:v00008086d*`), trailing `:` stripped.
    pub pattern: String,
    /// Property key/value pairs in file order.
    pub properties: Vec<(String, String)>,
}

/// A parsed hwdb database.
#[derive(Debug, Default)]
pub struct Hwdb {
    /// Entries in file order; later entries take precedence.
    pub entries: Vec<HwdbEntry>,
}

impl Hwdb {
    /// Parse hwdb text.
    pub fn parse(text: &str) -> Result<Self, HwdbError> {
        let mut db = Self::default();
        let mut current: Option<HwdbEntry> = None;
        for raw in text.lines() {
            let line = raw.trim_end();
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if line.starts_with(char::is_whitespace) {
                // Indented line: a property of the current match.
                let Some(entry) = current.as_mut() else {
                    return Err(HwdbError::OrphanProperty(trimmed.to_string()));
                };
                let Some((k, v)) = trimmed.split_once('=') else {
                    return Err(HwdbError::BadProperty(trimmed.to_string()));
                };
                entry
                    .properties
                    .push((k.trim().to_string(), unquote(v.trim())));
            } else {
                // Match line; pattern ends with ':' per hwdb(5).
                if let Some(entry) = current.take() {
                    db.entries.push(entry);
                }
                let pattern = trimmed.strip_suffix(':').unwrap_or(trimmed).to_string();
                current = Some(HwdbEntry {
                    pattern,
                    properties: Vec::new(),
                });
            }
        }
        if let Some(entry) = current.take() {
            db.entries.push(entry);
        }
        Ok(db)
    }

    /// Parse all `*.hwdb` files in a directory, sorted by name so that
    /// later files take precedence (hwdb.d ordering).
    pub fn load_dir(dir: &Path) -> Result<Self, HwdbError> {
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
            .map_err(|e| HwdbError::Io(e.to_string()))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "hwdb"))
            .collect();
        files.sort();
        let mut db = Self::default();
        for f in files {
            let text = std::fs::read_to_string(&f).map_err(|e| HwdbError::Io(e.to_string()))?;
            db.entries.extend(Hwdb::parse(&text)?.entries);
        }
        Ok(db)
    }

    /// Look up a modalias string (e.g. `pci:v00008086d*`, `usb:v05e3p0723`).
    /// Returns merged properties from all matching entries; later
    /// entries override earlier ones for the same key.
    pub fn lookup(&self, modalias: &str) -> Vec<(String, String)> {
        let mut merged: BTreeMap<String, String> = BTreeMap::new();
        let mut order: Vec<String> = Vec::new();
        for entry in &self.entries {
            if !glob_match(&entry.pattern, modalias) {
                continue;
            }
            for (k, v) in &entry.properties {
                if !merged.contains_key(k) {
                    order.push(k.clone());
                }
                merged.insert(k.clone(), v.clone());
            }
        }
        order
            .into_iter()
            .filter_map(|k| merged.get(&k).map(|v| (k, v.clone())))
            .collect()
    }
}

/// Strip one layer of matching quotes.
fn unquote(s: &str) -> String {
    let s = s.trim();
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        s[1..s.len() - 1].to_string()
    } else {
        s.to_string()
    }
}

/// Shell-style glob match: `*` matches any sequence, `?` one char.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    glob_inner(&p, &t)
}

fn glob_inner(p: &[char], t: &[char]) -> bool {
    match p.split_first() {
        None => t.is_empty(),
        Some(('*', rest)) => {
            // Collapse consecutive stars.
            let rest = match rest.split_first() {
                Some(('*', r)) => r,
                _ => rest,
            };
            (0..=t.len()).any(|i| glob_inner(rest, &t[i..]))
        }
        Some(('?', rest)) => !t.is_empty() && glob_inner(rest, &t[1..]),
        Some((c, rest)) => !t.is_empty() && t[0] == *c && glob_inner(rest, &t[1..]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_stanzas() {
        let text = "# comment\nacpi:3GVR*:\n ID_VENDOR_FROM_DATABASE=VR Tech\n\npci:v00008086d*:\n PCI_VENDOR_ID=0x8086\n";
        let db = Hwdb::parse(text).unwrap();
        assert_eq!(db.entries.len(), 2);
        assert_eq!(db.entries[0].pattern, "acpi:3GVR*");
        assert_eq!(
            db.entries[0].properties,
            vec![("ID_VENDOR_FROM_DATABASE".to_string(), "VR Tech".to_string())]
        );
    }

    #[test]
    fn orphan_property_rejected() {
        assert!(matches!(
            Hwdb::parse(" KEY=value\n"),
            Err(HwdbError::OrphanProperty(_))
        ));
    }

    #[test]
    fn lookup_merges_with_precedence() {
        let text =
            "usb:v05e3*:\n ID_VENDOR=Linux\n ID_MODEL=Hub\nusb:v05e3p0723*:\n ID_MODEL=Keyboard\n";
        let db = Hwdb::parse(text).unwrap();
        let props = db.lookup("usb:v05e3p0723d5001");
        assert_eq!(
            props,
            vec![
                ("ID_VENDOR".to_string(), "Linux".to_string()),
                ("ID_MODEL".to_string(), "Keyboard".to_string())
            ]
        );
    }

    #[test]
    fn glob_basic() {
        assert!(glob_match("pci:v00008086d*", "pci:v00008086d*"));
        assert!(glob_match("acpi:AANT*", "acpi:AANT0001"));
        assert!(!glob_match("acpi:AANT*", "acpi:BANT0001"));
        assert!(glob_match("usb:v?p1234", "usb:v1p1234"));
        assert!(!glob_match("usb:v?p1234", "usb:v12p1234"));
    }
}
