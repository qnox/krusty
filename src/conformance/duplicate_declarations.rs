//! Which module graphs of a box case declare one classifier in several modules.
//!
//! kotlinc links such a graph through KLIBs: each library serializes its own declaration, and the
//! linker binds every use of the classifier's signature to a single one of them. A graph lowered
//! from source into one program has no such link, so a runnable lane sends these graphs through the
//! KLIB route instead of the source route.

use super::ModuleUnit;
use crate::ast::Decl;
use crate::diag::DiagSink;
use std::collections::BTreeMap;

/// Whether two modules declare the same qualified top-level classifier with different sources.
///
/// A file folded into several units through a `dependsOn` chain is one declaration, so a classifier
/// counts once per distinct file name and text.
pub fn declares_a_classifier_in_several_units(units: &[ModuleUnit]) -> bool {
    let mut declared_by: BTreeMap<String, (&str, &str, &str)> = BTreeMap::new();
    for unit in units {
        for (name, text) in &unit.files {
            for classifier in top_level_classifiers(text) {
                match declared_by.get(&classifier) {
                    Some(&(first_unit, first_name, first_text)) => {
                        if first_unit != unit.name
                            && (first_name != name.as_str() || first_text != text.as_str())
                        {
                            return true;
                        }
                    }
                    None => {
                        declared_by.insert(classifier, (&unit.name, name, text));
                    }
                }
            }
        }
    }
    false
}

/// The qualified names of the classes, interfaces, objects and enums `source` declares at the top
/// level.
fn top_level_classifiers(source: &str) -> Vec<String> {
    let mut diagnostics = DiagSink::new();
    let tokens = crate::lexer::lex(source, &mut diagnostics);
    let file = crate::parser::parse(source, &tokens, &mut diagnostics);
    let package = file.package.as_deref().unwrap_or("");
    file.decls
        .iter()
        .filter_map(|&id| match file.decl(id) {
            Decl::Class(class) => Some(if package.is_empty() {
                class.name.clone()
            } else {
                format!("{package}.{}", class.name)
            }),
            Decl::Fun(_) | Decl::Property(_) => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(name: &str, files: &[(&str, &str)]) -> ModuleUnit {
        ModuleUnit {
            name: name.to_string(),
            deps: Vec::new(),
            friends: Vec::new(),
            files: files
                .iter()
                .map(|(file, text)| (file.to_string(), text.to_string()))
                .collect(),
            common_file_count: 0,
            java_files: Vec::new(),
            fragments: Vec::new(),
        }
    }

    #[test]
    fn two_modules_declaring_one_qualified_class_are_duplicates() {
        let units = [
            unit("m1", &[("m1.kt", "package p\nclass K\n")]),
            unit("m12", &[("m1.kt", "package p\nclass K\nclass K2\n")]),
        ];
        assert!(declares_a_classifier_in_several_units(&units));
    }

    #[test]
    fn the_same_simple_name_in_two_packages_is_not_a_duplicate() {
        let units = [
            unit("m1", &[("m1.kt", "package p\nclass K\n")]),
            unit("m2", &[("m2.kt", "package q\nclass K\n")]),
        ];
        assert!(!declares_a_classifier_in_several_units(&units));
    }

    #[test]
    fn one_file_folded_into_two_units_is_one_declaration() {
        let common = ("common.kt", "package p\nclass K\n");
        let units = [
            unit("a", &[common, ("a.kt", "package p\nclass A\n")]),
            unit("b", &[common, ("b.kt", "package p\nclass B\n")]),
        ];
        assert!(!declares_a_classifier_in_several_units(&units));
    }
}
