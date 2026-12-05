//! Which module graphs of a box case declare one classifier in several modules.
//!
//! kotlinc links such a graph through KLIBs: each library serializes its own declaration, and the
//! linker binds every use of the classifier's signature to a single one of them. A graph lowered
//! from source into one program has no such link, so a runnable lane sends these graphs through the
//! KLIB route instead of the source route.

use super::ModuleUnit;
use crate::ast::Decl;
use crate::{diag::DiagSink, types::Visibility};
use std::collections::BTreeMap;

/// Whether two units contain distinct definitions of the same top-level classifier.
///
/// The same fragment can be folded into several units through `dependsOn`. Its definitions
/// retain their original fragment identity even when another module uses the same file name.
pub fn declares_a_classifier_in_several_units(units: &[ModuleUnit]) -> bool {
    let mut declared_by: BTreeMap<String, Vec<(&str, &str)>> = BTreeMap::new();
    for unit in units {
        let mut files = unit.files.iter();
        for fragment in &unit.fragments {
            for (_, text) in files.by_ref().take(fragment.kotlin_file_count) {
                for classifier in top_level_classifiers(text) {
                    let definitions = declared_by.entry(classifier).or_default();
                    if definitions.iter().any(|&(other_unit, other_fragment)| {
                        other_unit != unit.name && other_fragment != fragment.name
                    }) {
                        return true;
                    }
                    definitions.push((&unit.name, &fragment.name));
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
            Decl::Class(class)
                if class.visibility != Visibility::Private
                    && !file
                        .expect_decls
                        .iter()
                        .any(|expect| expect.declaration == id) =>
            {
                Some(if package.is_empty() {
                    class.name.clone()
                } else {
                    format!("{package}.{}", class.name)
                })
            }
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn duplicates(source: &str) -> bool {
        let modules = super::super::split_modules(source).expect("module graph");
        declares_a_classifier_in_several_units(&super::super::module_units(&modules))
    }

    #[test]
    fn two_modules_declaring_one_qualified_class_are_duplicates() {
        assert!(duplicates(
            "// MODULE: a\n// FILE: same.kt\npackage p\nclass K\n\
             // MODULE: b(a)\n// FILE: same.kt\npackage p\nclass K\n"
        ));
    }

    #[test]
    fn the_same_simple_name_in_two_packages_is_not_a_duplicate() {
        assert!(!duplicates(
            "// MODULE: a\n// FILE: a.kt\npackage p\nclass K\n\
             // MODULE: b(a)\n// FILE: b.kt\npackage q\nclass K\n"
        ));
    }

    #[test]
    fn one_file_folded_into_two_units_is_one_declaration() {
        assert!(!duplicates(
            "// MODULE: common\n// FILE: common.kt\npackage p\nclass K\n\
             // MODULE: a()()(common)\n// FILE: a.kt\npackage p\nclass A\n\
             // MODULE: b()()(common)\n// FILE: b.kt\npackage p\nclass B\n"
        ));
    }

    #[test]
    fn headers_and_file_private_classes_do_not_compete_for_a_signature() {
        assert!(!duplicates(
            "// MODULE: a\n// FILE: a.kt\nexpect class K\nprivate class Local\n\
             // MODULE: b(a)\n// FILE: b.kt\nclass K\nprivate class Local\n"
        ));
    }
}
