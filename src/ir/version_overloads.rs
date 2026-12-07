//! `@IntroducedAt` version overloads: which parameter sets a declaration keeps for binary
//! compatibility with the releases before a parameter was introduced.
//!
//! A parameter annotated `@IntroducedAt("v")` was added in version `v`; the others belong to the
//! initial version. The declaration itself is the newest signature. For every older version the
//! compiler also publishes a deprecated wrapper keeping the parameters introduced up to and
//! including that version, newest wrapper first and the initial version last. Versions compare as
//! kotlinc's vendored `MavenComparableVersion` does, so `"1"` and `"01"` are one version and
//! `"1.10-beta2"` precedes `"1.10"`.

use std::cmp::Ordering;

use krusty_core::maven_version::ComparableVersion;

/// One wrapper a declaration with versioned parameters publishes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VersionOverload {
    /// The version the wrapper corresponds to as the first parameter introduced at it spells it;
    /// `None` for the initial version, which keeps the parameters nothing introduced.
    pub version: Option<String>,
    /// The kept parameters, as indices into the declaration's parameters, in declaration order.
    pub kept: Vec<usize>,
}

/// The wrappers of a declaration whose parameter `p` was introduced at `versions[p]`, newest first.
/// Empty when no parameter is versioned.
pub fn plan(versions: &[Option<&str>]) -> Vec<VersionOverload> {
    let parsed = versions
        .iter()
        .map(|version| version.map(ComparableVersion::new))
        .collect::<Vec<_>>();
    // The distinct introduced versions, each spelled by its first parameter, oldest first.
    let mut distinct: Vec<(usize, &ComparableVersion)> = Vec::new();
    for (parameter, version) in parsed.iter().enumerate() {
        let Some(version) = version else { continue };
        if distinct
            .iter()
            .all(|(_, seen)| seen.cmp_as_kotlinc(version) != Ordering::Equal)
        {
            distinct.push((parameter, version));
        }
    }
    distinct.sort_by(|left, right| left.1.cmp_as_kotlinc(right.1));
    // The newest version is the declaration itself.
    distinct.pop();
    let kept_at = |limit: Option<&ComparableVersion>| {
        parsed
            .iter()
            .enumerate()
            .filter(|(_, version)| match (version, limit) {
                (None, _) => true,
                (Some(version), Some(limit)) => version.cmp_as_kotlinc(limit) != Ordering::Greater,
                (Some(_), None) => false,
            })
            .map(|(parameter, _)| parameter)
            .collect::<Vec<_>>()
    };
    if parsed.iter().all(Option::is_none) {
        return Vec::new();
    }
    let mut overloads = distinct
        .iter()
        .rev()
        .map(|&(parameter, version)| VersionOverload {
            version: versions[parameter].map(str::to_string),
            kept: kept_at(Some(version)),
        })
        .collect::<Vec<_>>();
    overloads.push(VersionOverload {
        version: None,
        kept: kept_at(None),
    });
    overloads
}

pub const INTRODUCED_AT: &str = "kotlin/IntroducedAt";
const DEPRECATED: &str = "kotlin/Deprecated";
const DEPRECATION_LEVEL: &str = "kotlin/DeprecationLevel";

/// The version each physical parameter of `fid` was introduced at, `None` for one nothing
/// introduced.
pub fn parameter_versions(
    declared: &super::IrDeclaredParameters,
    arity: usize,
) -> Vec<Option<String>> {
    (0..arity)
        .map(|parameter| {
            declared
                .annotations_of(parameter)
                .and_then(parameter_version)
        })
        .collect()
}

pub(super) fn parameter_version(annotations: &super::DeclarationAnnotations) -> Option<String> {
    let annotation = annotations
        .applications()
        .find(|annotation| annotation.internal.matches(INTRODUCED_AT))?;
    annotation
        .values
        .iter()
        .find_map(|(name, value)| match (name.as_str(), value) {
            ("version", super::AnnoValue::Const(super::IrConst::String(text))) => {
                text.as_str().map(str::to_string)
            }
            _ => None,
        })
}

/// The annotations of the wrapper for `version`: the declaration's, then the deprecation that hides
/// it from Kotlin callers.
pub fn wrapper_annotations(
    declared: &super::DeclarationAnnotations,
    version: Option<&str>,
) -> super::DeclarationAnnotations {
    let corresponds = match version {
        Some(version) => format!("version {version}"),
        None => "the initial version".to_string(),
    };
    let message = format!(
        "This method is kept for binary compatibility purposes, please use the main overload. \
         This overload corresponds to {corresponds}."
    );
    let mut annotations = declared.clone();
    annotations.push_metadata_visible(super::RetainedAnnotation {
        retention: crate::types::AnnotationRetention::Runtime,
        annotation: super::AppliedAnnotation {
            internal: crate::types::type_name(DEPRECATED),
            values: vec![
                (
                    "message".to_string(),
                    super::AnnoValue::Const(super::IrConst::String(message.as_str().into())),
                ),
                (
                    "level".to_string(),
                    super::AnnoValue::Enum(
                        crate::types::type_name(DEPRECATION_LEVEL),
                        "ERROR".to_string(),
                    ),
                ),
            ],
            written_order: None,
        },
        facts: crate::types::AnnotationSemanticFacts {
            deprecated_error: true,
            ..Default::default()
        },
    });
    annotations
}

#[cfg(test)]
mod tests {
    use super::{plan, VersionOverload};

    #[test]
    fn a_nested_version_segment_with_a_leading_zero_shares_the_wrapper() {
        let overloads = plan(&[Some("1"), Some("1-0.1"), Some("2")]);
        assert_eq!(
            overloads,
            [
                VersionOverload {
                    version: Some("1".into()),
                    kept: vec![0, 1],
                },
                VersionOverload {
                    version: None,
                    kept: vec![],
                },
            ]
        );
    }

    #[test]
    fn wrappers_are_published_newest_first_and_the_newest_version_is_the_declaration() {
        let overloads = plan(&[None, Some("1"), Some("2")]);
        assert_eq!(
            overloads,
            vec![
                VersionOverload {
                    version: Some("1".into()),
                    kept: vec![0, 1],
                },
                VersionOverload {
                    version: None,
                    kept: vec![0],
                },
            ]
        );
    }

    #[test]
    fn equivalent_versions_are_one_wrapper_spelled_by_the_first_parameter() {
        let overloads = plan(&[Some("1"), Some("01"), Some("2")]);
        assert_eq!(
            overloads,
            vec![
                VersionOverload {
                    version: Some("1".into()),
                    kept: vec![0, 1],
                },
                VersionOverload {
                    version: None,
                    kept: vec![],
                },
            ]
        );
    }

    #[test]
    fn a_declaration_without_versioned_parameters_has_no_wrappers() {
        assert!(plan(&[None, None]).is_empty());
    }
}
