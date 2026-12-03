//! Binary-compatibility programs compile against one KLIB and run against its replacement.

use super::{case_directive_region, directive_payload, ModuleUnit};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// A `// REPLACE_MODULE: original replacement` gives two source units the same library identity.
/// Dependencies use the original until the final program is linked.
#[derive(Default)]
pub struct ModuleReplacements<'a> {
    replacements: BTreeMap<&'a str, &'a str>,
}

impl<'a> ModuleReplacements<'a> {
    pub fn parse(source: &'a str, units: &[ModuleUnit]) -> Result<Self, String> {
        let mut replacements = BTreeMap::new();
        let mut used = BTreeSet::new();
        let position = |name| units.iter().position(|unit| unit.name == name);
        for directive in case_directive_region(source)
            .lines()
            .filter_map(|line| directive_payload(line, "REPLACE_MODULE"))
        {
            let mut names = directive.split_whitespace();
            let (Some(original), Some(replacement), None) =
                (names.next(), names.next(), names.next())
            else {
                return Err(format!(
                    "expected two modules in REPLACE_MODULE: {directive}"
                ));
            };
            let (Some(old), Some(new)) = (position(original), position(replacement)) else {
                return Err(format!(
                    "REPLACE_MODULE names an unknown module: {directive}"
                ));
            };
            if old >= new || new + 1 == units.len() {
                return Err(format!(
                    "REPLACE_MODULE must name two libraries in build order: {directive}"
                ));
            }
            if !used.insert(original) || !used.insert(replacement) {
                return Err(format!(
                    "REPLACE_MODULE names a module more than once: {directive}"
                ));
            }
            replacements.insert(original, replacement);
        }
        Ok(Self { replacements })
    }

    /// The module name stored in the built library and the consumers compiled against it.
    pub fn library_name<'b>(&'b self, unit: &'b str) -> &'b str {
        self.replacements
            .iter()
            .find_map(|(&original, &replacement)| (replacement == unit).then_some(original))
            .unwrap_or(unit)
    }

    /// The source unit that supplies a library at runtime.
    pub fn linked_unit<'b>(&'b self, unit: &'b str) -> &'b str {
        self.replacements.get(unit).copied().unwrap_or(unit)
    }

    /// Substitute the replacement archives in a resolved dependency closure.
    pub fn link_archives<'b>(
        &self,
        paths: &mut Vec<PathBuf>,
        archive: impl Fn(&str) -> Option<&'b Path>,
    ) -> Result<(), String> {
        for (&original, &replacement) in &self.replacements {
            let old =
                archive(original).ok_or_else(|| format!("module {original} was not built"))?;
            let new = archive(replacement)
                .ok_or_else(|| format!("replacement module {replacement} was not built"))?;
            for path in paths.iter_mut().filter(|path| path.as_path() == old) {
                *path = new.to_path_buf();
            }
        }
        if !self.replacements.is_empty() {
            let mut seen = BTreeSet::new();
            paths.retain(|path| seen.insert(path.clone()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replacement_keeps_the_compiled_library_identity_and_links_once() {
        let source = "// REPLACE_MODULE: old new\n\
                      // MODULE: old\n// FILE: api.kt\nclass Old\n\
                      // MODULE: client(old)\n// FILE: client.kt\nfun client() = Old()\n\
                      // MODULE: new\n// FILE: api.kt\nclass Old\nclass Added\n\
                      // MODULE: main(new, client)\n// FILE: box.kt\nfun box() = \"OK\"";
        let units = super::super::module_units(&super::super::split_modules(source).unwrap());
        let replacements = ModuleReplacements::parse(source, &units).unwrap();
        assert_eq!(replacements.library_name("new"), "old");
        assert_eq!(replacements.linked_unit("old"), "new");
        let old = Path::new("/old.klib");
        let new = Path::new("/new.klib");
        let client = Path::new("/client.klib");
        let mut paths = [old, client, new].map(Path::to_path_buf).to_vec();
        replacements
            .link_archives(&mut paths, |name| match name {
                "old" => Some(old),
                "new" => Some(new),
                _ => None,
            })
            .unwrap();
        assert_eq!(paths, [new, client].map(Path::to_path_buf));
    }
}
