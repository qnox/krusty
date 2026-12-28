//! Left-to-right qualified-name resolution over the common symbol-source boundary.

use crate::ast::{Expr, ExprId, File, IncDecAccess, Stmt};
use crate::libraries::ClassifierDeclaration;
use crate::symbol_resolver::qualified_classifiers::written_nested_classifier;
use crate::symbol_source::{SymbolNamespace, SymbolSource};
use crate::types::TypeName;

/// The committed meaning of a dotted expression's prefix. Once the root is a value, a later miss
/// never backtracks and reinterprets it as a package or classifier.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ResolvedQualifier {
    Value,
    Package(TypeName),
    Classifier(TypeName),
}

impl ResolvedQualifier {
    pub(super) fn classifier(self) -> Option<TypeName> {
        match self {
            Self::Classifier(internal) => Some(internal),
            Self::Value | Self::Package(_) => None,
        }
    }
}

/// The subpackage of `parent` that the written segment `segment` names. kotlinc joins a
/// qualifier's segments into one fully qualified name, so a backticked segment that contains dots
/// names one package edge per dot-separated part: protobuf's generated Kotlin DSL qualifies its
/// own package as `` `com.example`.FooKt ``. A declaration name cannot contain a dot, so the
/// segment can only name a package.
pub(super) fn subpackage<S: SymbolSource + ?Sized>(
    source: &S,
    parent: TypeName,
    segment: &str,
) -> Option<TypeName> {
    segment.split('.').try_fold(parent, |package, part| {
        (!part.is_empty() && source.package_exists(package, part))
            .then(|| crate::types::type_name_child(package, part))
    })
}

/// Why a qualifier walk could not commit its next segment. The syntax path that owns the final
/// expression decides whether and where to report it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum QualifierError {
    NotANameChain {
        expression: ExprId,
    },
    UnresolvedSegment {
        expression: Option<ExprId>,
        name: String,
        /// Zero-based position of the failing segment in a written type path. An expression chain
        /// locates its segment by `expression` and has none.
        segment: Option<u32>,
    },
    AmbiguousRoot {
        expression: Option<ExprId>,
        name: String,
    },
}

pub(super) enum QualifierInput<'a> {
    Expression(ExprId),
    Root(&'a str),
}

/// Collect the expanded `++`/`--` operands that evaluate to runtime values and must be bound once
/// before the read and write.
pub(super) fn incdec_runtime_operands(
    file: &File,
    access: &IncDecAccess,
    mut resolve_qualifier: impl FnMut(ExprId) -> Result<ResolvedQualifier, QualifierError>,
) -> Vec<ExprId> {
    let index_access = matches!(
        file.stmt(access.store),
        Stmt::AssignIndex { .. } | Stmt::AssignSafeIndex { .. }
    );
    access
        .operands
        .iter()
        .copied()
        .filter(|operand| {
            !matches!(file.expr(*operand), Expr::Name(name) if super::super_calls::is_super_qualifier(name))
                && is_incdec_runtime_operand(resolve_qualifier(*operand), index_access)
        })
        .collect()
}

/// Whether an expanded `++`/`--` operand evaluates to a runtime value that must be bound once
/// before the read and write. Property accesses treat a classifier prefix (`A.x++`, `Host.y++`)
/// as a static qualifier; index accesses (`A[1]++`, `Host[1]++`, `m[Key]++`) evaluate object
/// and companion classifiers as runtime singleton values.
fn is_incdec_runtime_operand(
    qualifier: Result<ResolvedQualifier, QualifierError>,
    index_access: bool,
) -> bool {
    match qualifier {
        Ok(ResolvedQualifier::Value) | Err(QualifierError::NotANameChain { .. }) => true,
        Ok(ResolvedQualifier::Classifier(_)) => index_access,
        Ok(ResolvedQualifier::Package(_)) | Err(_) => false,
    }
}

pub(super) fn classifier_identity<S: SymbolSource + ?Sized>(
    source: &S,
    namespace: SymbolNamespace,
    name: &str,
) -> Option<TypeName> {
    source.classifier_symbols(namespace, name).classifier_name
}

pub(super) fn walk_qualifier<S: SymbolSource + ?Sized>(
    source: &S,
    prefix: ResolvedQualifier,
    segments: &[(Option<ExprId>, String)],
) -> Result<ResolvedQualifier, QualifierError> {
    walk_qualifier_with_declaration_identity(source, prefix, segments).map(|(resolved, _)| resolved)
}

/// Walk the same committed namespace path while retaining the stable identity of the final
/// classifier declaration selected from a provider record. A typealias record normalizes its
/// classifier facet to the target, so callers that need the alias template must carry both facts.
fn walk_qualifier_with_binding_identity<S: SymbolSource + ?Sized>(
    source: &S,
    mut prefix: ResolvedQualifier,
    segments: &[(Option<ExprId>, String)],
    first_segment: u32,
) -> Result<
    (
        ResolvedQualifier,
        Option<ClassifierDeclaration>,
        Option<u32>,
    ),
    QualifierError,
> {
    let mut declaration_identity = None;
    let mut classifier_segment = prefix.classifier().map(|_| first_segment.saturating_sub(1));
    for (offset, (segment_expression, segment)) in segments.iter().enumerate() {
        let written = first_segment + u32::try_from(offset).expect("too many qualifier segments");
        prefix = match prefix {
            ResolvedQualifier::Value => {
                return Ok((ResolvedQualifier::Value, None, classifier_segment))
            }
            ResolvedQualifier::Package(package) => {
                let namespace = SymbolNamespace::Package(package);
                let record = source.classifier_symbols(namespace, segment);
                if let Some(classifier) = record.classifier_name {
                    declaration_identity = record.classifier_declaration.clone();
                    classifier_segment.get_or_insert(written);
                    ResolvedQualifier::Classifier(classifier)
                } else if let Some(child) = subpackage(source, package, segment) {
                    declaration_identity = None;
                    ResolvedQualifier::Package(child)
                } else {
                    return Err(QualifierError::UnresolvedSegment {
                        expression: *segment_expression,
                        name: segment.clone(),
                        segment: Some(written),
                    });
                }
            }
            ResolvedQualifier::Classifier(owner) => {
                let selected = written_nested_classifier(source, owner, segment)
                    .and_then(|record| Some((record.classifier_name?, record)));
                let Some((classifier, record)) = selected else {
                    return Err(QualifierError::UnresolvedSegment {
                        expression: *segment_expression,
                        name: segment.clone(),
                        segment: Some(written),
                    });
                };
                declaration_identity = record.classifier_declaration.clone();
                ResolvedQualifier::Classifier(classifier)
            }
        };
    }
    Ok((prefix, declaration_identity, classifier_segment))
}

pub(super) fn walk_qualifier_with_declaration_identity<S: SymbolSource + ?Sized>(
    source: &S,
    prefix: ResolvedQualifier,
    segments: &[(Option<ExprId>, String)],
) -> Result<(ResolvedQualifier, Option<ClassifierDeclaration>), QualifierError> {
    walk_qualifier_with_binding_identity(source, prefix, segments, 1)
        .map(|(resolved, declaration, _)| (resolved, declaration))
}

/// Commit the first namespace facet after value-root selection has declined the spelling. A scoped
/// classifier outranks a root package with the same spelling; once selected, a later missing segment
/// is that classifier path's error and must not reinterpret the root as the package.
///
/// Namespace-facet walk plus the zero-based written segment that first bound as a classifier.
/// The package/classifier boundary is selected while the path is walked and must not be recovered
/// later from the final classifier's nesting or the source spelling.
pub(super) fn walk_qualifier_namespace_facets_with_binding_identity<S: SymbolSource + ?Sized>(
    source: &S,
    classifier_root: Option<TypeName>,
    root_expression: Option<ExprId>,
    root_name: &str,
    segments: &[(Option<ExprId>, String)],
) -> Result<
    (
        ResolvedQualifier,
        Option<ClassifierDeclaration>,
        Option<u32>,
    ),
    QualifierError,
> {
    if let Some(classifier) = classifier_root {
        return walk_qualifier_with_binding_identity(
            source,
            ResolvedQualifier::Classifier(classifier),
            segments,
            1,
        );
    }
    if let Some(package) = subpackage(source, TypeName::ROOT, root_name) {
        return walk_qualifier_with_binding_identity(
            source,
            ResolvedQualifier::Package(package),
            segments,
            1,
        );
    }
    Err(QualifierError::UnresolvedSegment {
        expression: root_expression,
        name: root_name.to_string(),
        segment: Some(0),
    })
}

/// Walk an absolute import/package spelling once, without flattening it or retrying alternative
/// nested-class separator placements.
pub(super) fn qualifier_path<S: SymbolSource + ?Sized>(
    path: &str,
    source: &S,
    scoped_root: Option<TypeName>,
) -> Result<ResolvedQualifier, QualifierError> {
    let segments = path
        .split(['.', '/'])
        .filter(|segment| !segment.is_empty())
        .map(|segment| (None, segment.to_string()))
        .collect::<Vec<_>>();
    let Some((root_expression, root_name)) = segments.first() else {
        return Err(QualifierError::UnresolvedSegment {
            expression: None,
            name: String::new(),
            segment: Some(0),
        });
    };
    let prefix = if let Some(classifier) = scoped_root {
        ResolvedQualifier::Classifier(classifier)
    } else if let Some(classifier) =
        classifier_identity(source, SymbolNamespace::Package(TypeName::ROOT), root_name)
    {
        ResolvedQualifier::Classifier(classifier)
    } else if source.package_exists(TypeName::ROOT, root_name) {
        ResolvedQualifier::Package(crate::types::type_name_child(TypeName::ROOT, root_name))
    } else {
        return Err(QualifierError::UnresolvedSegment {
            expression: *root_expression,
            name: root_name.clone(),
            segment: Some(0),
        });
    };
    walk_qualifier(source, prefix, &segments[1..])
}

impl super::SymbolTable {
    /// The library classifier an absolute import path names, walked segment by segment as the
    /// import directive itself is resolved. An import of a callable, or one that names nothing,
    /// has none.
    pub fn library_import_classifier(&self, path: &str) -> Option<TypeName> {
        classifier_path(path, &*self.libraries, None).ok()
    }
}

pub(super) fn classifier_path<S: SymbolSource + ?Sized>(
    path: &str,
    source: &S,
    scoped_root: Option<TypeName>,
) -> Result<TypeName, QualifierError> {
    classifier_path_with_declaration_identity(path, source, scoped_root)
        .map(|(classifier, _)| classifier)
}

/// Resolve an absolute classifier import once and retain the declaration identity carried by the
/// provider record. The identity differs from the selected classifier for a typealias and must not
/// be reconstructed from `path` after selection.
pub(super) fn classifier_path_with_declaration_identity<S: SymbolSource + ?Sized>(
    path: &str,
    source: &S,
    scoped_root: Option<TypeName>,
) -> Result<(TypeName, Option<ClassifierDeclaration>), QualifierError> {
    classifier_path_with_binding_identity(path, source, scoped_root)
        .map(|(classifier, declaration, _)| (classifier, declaration))
}

/// Resolve an absolute classifier import once and retain both the selected declaration and the
/// zero-based written segment where this same walk first entered a classifier namespace.
pub(super) fn classifier_path_with_binding_identity<S: SymbolSource + ?Sized>(
    path: &str,
    source: &S,
    scoped_root: Option<TypeName>,
) -> Result<(TypeName, Option<ClassifierDeclaration>, u32), QualifierError> {
    let segments = path
        .split(['.', '/'])
        .filter(|segment| !segment.is_empty())
        .map(|segment| (None, segment.to_string()))
        .collect::<Vec<_>>();
    let Some((root_expression, root_name)) = segments.first() else {
        return Err(QualifierError::UnresolvedSegment {
            expression: None,
            name: String::new(),
            segment: Some(0),
        });
    };
    let (prefix, root_declaration) = if let Some(classifier) = scoped_root {
        (ResolvedQualifier::Classifier(classifier), None)
    } else {
        let namespace = SymbolNamespace::Package(TypeName::ROOT);
        let record = source.classifier_symbols(namespace, root_name);
        if let Some(classifier) = record.classifier_name {
            (
                ResolvedQualifier::Classifier(classifier),
                record.classifier_declaration.clone(),
            )
        } else if source.package_exists(TypeName::ROOT, root_name) {
            (
                ResolvedQualifier::Package(crate::types::type_name_child(
                    TypeName::ROOT,
                    root_name,
                )),
                None,
            )
        } else {
            return Err(QualifierError::UnresolvedSegment {
                expression: *root_expression,
                name: root_name.clone(),
                segment: Some(0),
            });
        }
    };
    let (resolved, selected_declaration, classifier_segment) =
        walk_qualifier_with_binding_identity(source, prefix, &segments[1..], 1)?;
    match resolved {
        ResolvedQualifier::Classifier(internal) => Ok((
            internal,
            selected_declaration.or(root_declaration),
            classifier_segment.expect("a completed classifier path must retain its boundary"),
        )),
        ResolvedQualifier::Package(_) | ResolvedQualifier::Value => {
            Err(QualifierError::UnresolvedSegment {
                expression: None,
                name: path
                    .rsplit(['.', '/'])
                    .find(|segment| !segment.is_empty())
                    .unwrap_or_default()
                    .to_string(),
                segment: u32::try_from(segments.len().saturating_sub(1)).ok(),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct CollidingRoot;

    impl SymbolSource for CollidingRoot {
        fn package_exists(&self, parent: TypeName, name: &str) -> bool {
            parent == TypeName::ROOT && name == "Clash"
        }

        fn symbols(
            &self,
            namespace: SymbolNamespace,
            name: &str,
        ) -> std::sync::Arc<crate::libraries::ResolvedSymbols> {
            let package = crate::types::type_name("Clash");
            if namespace == SymbolNamespace::Package(package) && name == "Tail" {
                return std::sync::Arc::new(crate::libraries::ResolvedSymbols {
                    classifier_name: Some(crate::types::type_name("Clash/Tail")),
                    classifier_declaration: Some(ClassifierDeclaration::Ordinary(
                        crate::types::type_name("Clash/Tail"),
                    )),
                    classifier: Some(std::sync::Arc::new(
                        crate::libraries::LibraryType::declaration_header(),
                    )),
                    ..Default::default()
                });
            }
            std::sync::Arc::new(crate::libraries::ResolvedSymbols::default())
        }
    }

    #[test]
    fn a_later_classifier_miss_does_not_reinterpret_its_root_as_a_package() {
        let result = walk_qualifier_namespace_facets_with_binding_identity(
            &CollidingRoot,
            Some(crate::types::type_name("scope/Clash")),
            None,
            "Clash",
            &[(None, "Tail".to_string())],
        )
        .map(|(resolved, _, _)| resolved);
        assert_eq!(
            result,
            Err(QualifierError::UnresolvedSegment {
                expression: None,
                name: "Tail".to_string(),
                segment: Some(1),
            })
        );
    }

    /// `A` at the root, `A.A` nested in it, and nothing else.
    struct RepeatedNesting;

    impl SymbolSource for RepeatedNesting {
        fn package_exists(&self, _: TypeName, _: &str) -> bool {
            false
        }

        fn symbols(
            &self,
            namespace: SymbolNamespace,
            name: &str,
        ) -> std::sync::Arc<crate::libraries::ResolvedSymbols> {
            let classifier = |internal: &str| {
                std::sync::Arc::new(crate::libraries::ResolvedSymbols {
                    classifier_name: Some(crate::types::type_name(internal)),
                    classifier_declaration: Some(ClassifierDeclaration::Ordinary(
                        crate::types::type_name(internal),
                    )),
                    classifier: Some(std::sync::Arc::new(
                        crate::libraries::LibraryType::declaration_header(),
                    )),
                    ..Default::default()
                })
            };
            match (namespace, name) {
                (SymbolNamespace::Package(package), "A") if package == TypeName::ROOT => {
                    classifier("A")
                }
                (SymbolNamespace::Classifier(owner), "A")
                    if owner == crate::types::type_name("A") =>
                {
                    classifier("A$A")
                }
                _ => std::sync::Arc::new(crate::libraries::ResolvedSymbols::default()),
            }
        }
    }

    fn failing_segment(path: &[&str]) -> (String, Option<u32>) {
        let segments = path
            .iter()
            .map(|segment| (None, segment.to_string()))
            .collect::<Vec<_>>();
        match walk_qualifier_namespace_facets_with_binding_identity(
            &RepeatedNesting,
            Some(crate::types::type_name("A")),
            None,
            path[0],
            &segments[1..],
        ) {
            Err(QualifierError::UnresolvedSegment { name, segment, .. }) => (name, segment),
            other => panic!("expected an unresolved segment, got {other:?}"),
        }
    }

    #[test]
    fn the_failing_segment_is_located_by_position_not_by_spelling() {
        // `A.Q.C` fails at its middle segment; `A.A.Z` after a repeated `A`; `A.A.A` fails at the
        // second `A`, whose spelling the resolved first `A` shares.
        assert_eq!(
            failing_segment(&["A", "Q", "C"]),
            ("Q".to_string(), Some(1))
        );
        assert_eq!(
            failing_segment(&["A", "A", "Z"]),
            ("Z".to_string(), Some(2))
        );
        assert_eq!(
            failing_segment(&["A", "A", "A"]),
            ("A".to_string(), Some(2))
        );
    }

    #[test]
    fn a_qualified_alias_keeps_the_selected_declaration_identity() {
        struct AliasSource;

        impl SymbolSource for AliasSource {
            fn package_exists(&self, parent: TypeName, name: &str) -> bool {
                parent == TypeName::ROOT && name == "fixture"
            }

            fn symbols(
                &self,
                namespace: SymbolNamespace,
                name: &str,
            ) -> std::sync::Arc<crate::libraries::ResolvedSymbols> {
                let package = crate::types::type_name("fixture");
                if namespace == SymbolNamespace::Package(package) && name == "Transform" {
                    return std::sync::Arc::new(crate::libraries::ResolvedSymbols {
                        classifier_name: Some(crate::types::type_name("fixture/Outer$Nested")),
                        classifier_declaration: Some(ClassifierDeclaration::TypeAlias(
                            crate::libraries::AliasExpansion {
                                identity: crate::types::type_name("fixture/Transform"),
                                declaration_name: None,
                                target: crate::types::type_name("fixture/Outer$Nested"),
                                formals: Vec::new(),
                                expansion: crate::types::Ty::obj("fixture/Outer$Nested"),
                                expansion_spelling: Default::default(),
                            },
                        )),
                        classifier: Some(std::sync::Arc::new(
                            crate::libraries::LibraryType::declaration_header(),
                        )),
                        ..Default::default()
                    });
                }
                std::sync::Arc::new(crate::libraries::ResolvedSymbols::default())
            }
        }

        let alias = crate::types::type_name("fixture/Transform");
        let target = crate::types::type_name("fixture/Outer$Nested");
        assert_eq!(
            walk_qualifier_namespace_facets_with_binding_identity(
                &AliasSource,
                None,
                None,
                "fixture",
                &[(None, "Transform".to_string())],
            ),
            Ok((
                ResolvedQualifier::Classifier(target),
                Some(ClassifierDeclaration::TypeAlias(
                    crate::libraries::AliasExpansion {
                        identity: alias,
                        declaration_name: None,
                        target,
                        formals: Vec::new(),
                        expansion: crate::types::Ty::obj("fixture/Outer$Nested"),
                        expansion_spelling: Default::default(),
                    }
                )),
                Some(1),
            )),
        );
    }

    #[test]
    fn incdec_runtime_operand_spills_classifiers_only_for_index_accesses() {
        let classifier = crate::types::type_name("example/Singleton");
        let package = crate::types::type_name("example");

        assert!(is_incdec_runtime_operand(
            Ok(ResolvedQualifier::Value),
            false
        ));
        assert!(is_incdec_runtime_operand(
            Ok(ResolvedQualifier::Value),
            true
        ));
        assert!(is_incdec_runtime_operand(
            Err(QualifierError::NotANameChain {
                expression: ExprId(0),
            }),
            false,
        ));
        assert!(is_incdec_runtime_operand(
            Err(QualifierError::NotANameChain {
                expression: ExprId(0),
            }),
            true,
        ));

        assert!(!is_incdec_runtime_operand(
            Ok(ResolvedQualifier::Classifier(classifier)),
            false,
        ));
        assert!(is_incdec_runtime_operand(
            Ok(ResolvedQualifier::Classifier(classifier)),
            true,
        ));

        for index_access in [false, true] {
            assert!(!is_incdec_runtime_operand(
                Ok(ResolvedQualifier::Package(package)),
                index_access,
            ));
            assert!(!is_incdec_runtime_operand(
                Err(QualifierError::UnresolvedSegment {
                    expression: None,
                    name: "Missing".to_string(),
                    segment: None,
                }),
                index_access,
            ));
            assert!(!is_incdec_runtime_operand(
                Err(QualifierError::AmbiguousRoot {
                    expression: None,
                    name: "Clash".to_string(),
                }),
                index_access,
            ));
        }
    }

    #[test]
    fn package_only_qualified_classifier_failure_reports_the_missing_tail() {
        let result = walk_qualifier_namespace_facets_with_binding_identity(
            &crate::libraries::EmptySymbolSource,
            None,
            None,
            "kotlin",
            &[(None, "Missing".to_string())],
        )
        .map(|(resolved, _, _)| resolved);

        assert_eq!(
            result,
            Err(QualifierError::UnresolvedSegment {
                expression: None,
                name: "Missing".to_string(),
                segment: Some(1),
            })
        );
    }
}
