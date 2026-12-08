//! Compiler-required annotations and arguments queried during early annotation resolution.

use std::sync::OnceLock;

use crate::compilation_target::CompilationTarget;
use crate::kotlin_version::KotlinVersion;
use crate::resolve::Checker;
use crate::types::{type_name, TypeName};

struct RequiredEnum {
    from: KotlinVersion,
    parameter: &'static str,
    classifier: TypeName,
}

pub(in crate::resolve) struct RequiredAnnotation {
    classifier: TypeName,
    jvm_only: bool,
    from: Option<KotlinVersion>,
    until: Option<KotlinVersion>,
    literals: &'static str,
    early_enum: Option<RequiredEnum>,
}

impl RequiredAnnotation {
    pub(super) fn requires_literal(&self, parameter: &str) -> bool {
        self.literals.split(',').any(|literal| literal == parameter)
    }

    pub(super) fn enum_parameter(
        &self,
        release: KotlinVersion,
    ) -> Option<(&'static str, TypeName)> {
        let rule = self.early_enum.as_ref()?;
        (release >= rule.from).then_some((rule.parameter, rule.classifier))
    }
}

fn release(value: &str) -> Option<KotlinVersion> {
    (value != "-").then(|| KotlinVersion::parse(value).expect("a compiler annotation release"))
}

fn definitions() -> &'static [RequiredAnnotation] {
    static DEFINITIONS: OnceLock<Vec<RequiredAnnotation>> = OnceLock::new();
    DEFINITIONS.get_or_init(|| {
        include_str!("releases/required_annotations.tsv")
            .lines()
            .filter(|line| !line.starts_with('#') && !line.is_empty())
            .map(|line| {
                let fields = line.split('\t').collect::<Vec<_>>();
                let [classifier, scope, from, until, literals, enum_from, parameter, enum_classifier] =
                    fields.as_slice()
                else {
                    panic!("invalid compiler-required annotation: {line}");
                };
                let jvm_only = match *scope {
                    "all" => false,
                    "jvm" => true,
                    _ => panic!("invalid compiler-required annotation target: {scope}"),
                };
                RequiredAnnotation {
                    classifier: type_name(classifier),
                    jvm_only,
                    from: release(from),
                    until: release(until),
                    literals,
                    early_enum: release(enum_from).map(|from| RequiredEnum {
                        from,
                        parameter,
                        classifier: type_name(enum_classifier),
                    }),
                }
            })
            .collect()
    })
}

impl Checker<'_> {
    pub(in crate::resolve) fn compiler_required_annotation(
        &self,
        classifier: TypeName,
    ) -> Option<&'static RequiredAnnotation> {
        let release = self.file.language.reference.release();
        definitions().iter().find(|rule| {
            rule.classifier == classifier
                && (!rule.jvm_only || self.compilation_target == CompilationTarget::Jvm)
                && rule.from.is_none_or(|from| release >= from)
                && rule.until.is_none_or(|until| release < until)
        })
    }
}
