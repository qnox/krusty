//! Check the defaults on a matched expect annotation and its dependency actual typealias.

use crate::ast::{File, ModifierKeyword};
use crate::diag::{names, DiagSink, Span};
use crate::fir::{
    ActualizedDeclarationPair, DeclarationFlags, DeclarationId, DeclarationKind,
    ResolvedModuleIndex, StreamedHeaderModule,
};
use crate::libraries::DefaultValue;
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TyKind, TypeName};

pub(super) struct MatchedAnnotation {
    expect_constructor: DeclarationId,
    alias: TypeName,
    source: u32,
    actual_keyword: Span,
}

/// Keep the frontend's matched identities and the written `actual` location before compacting
/// syntax. The comparison itself waits until both defaults have their checked values.
pub(super) fn collect(
    pairs: &[ActualizedDeclarationPair],
    headers: &StreamedHeaderModule,
    files: &[File],
) -> Vec<MatchedAnnotation> {
    pairs
        .iter()
        .filter_map(|pair| {
            let alias = headers.type_alias_identity(pair.actual)?;
            if !headers
                .stub(pair.expect)?
                .flags
                .has(DeclarationFlags::ANNOTATION_CLASS)
            {
                return None;
            }
            let anchor = headers.declarations.anchor(pair.actual)?;
            let source = anchor.source.raw();
            let file = files.get(source as usize)?;
            let syntax = file.type_alias_decls.get(anchor.sibling as usize)?;
            let prefix = file.declaration_prefixes.at(syntax.span.lo)?;
            let actual_keyword = file.declaration_prefixes.keywords(prefix).iter().find_map(
                |&(keyword, span)| (keyword == ModifierKeyword::Actual).then_some(span),
            )?;
            let expect_constructor = headers
                .stubs
                .iter()
                .find(|stub| {
                    stub.kind == DeclarationKind::Constructor
                        && headers
                            .declarations
                            .anchor(stub.id)
                            .and_then(|anchor| anchor.owner)
                            == Some(pair.expect)
                })?
                .id;
            Some(MatchedAnnotation {
                expect_constructor,
                alias,
                source,
                actual_keyword,
            })
        })
        .collect()
}

pub(super) fn check(
    annotations: &[MatchedAnnotation],
    index: &ResolvedModuleIndex,
    libraries: &dyn SymbolSource,
    diags: &mut DiagSink,
) {
    for annotation in annotations {
        let Some(constructor) = index.callable_for_declaration(annotation.expect_constructor)
        else {
            continue;
        };
        let Some(expected) = index.annotation_constructor_defaults(constructor.id) else {
            continue;
        };
        let Some(actual) = index
            .type_alias_by_identity(annotation.alias)
            .and_then(|alias| libraries.classifier(alias.target))
        else {
            continue;
        };
        let Some(application) = actual.annotation_application() else {
            continue;
        };
        let parameters = application.parameters;
        if expected.len() != parameters.names.len() {
            continue;
        }
        let members = parameters
            .names
            .into_iter()
            .zip(parameters.types)
            .collect::<Vec<_>>();
        let declared =
            crate::resolve::dependency_annotation_defaults::dependency_annotation_defaults(
                libraries, &actual, &members,
            );
        let symbols = crate::fir::StreamedModuleSymbols::for_file(index, annotation.source);
        let realized = |classifier| {
            crate::symbol_source::realized_classifier(classifier, &|classifier| {
                symbols.actualized_expect(classifier)
            })
            .unwrap_or(classifier)
        };
        for (ordinal, expect) in expected.iter().enumerate() {
            let Some(name) = index.callable_parameter_name(constructor.id, ordinal as u32) else {
                continue;
            };
            let Some(actual) = members
                .iter()
                .zip(&declared)
                .find_map(|((member, _), value)| (member == name).then_some(value))
            else {
                continue;
            };
            if let (Some(expect), Some(actual)) = (expect, actual) {
                if !same_default(expect, actual, &realized) {
                    diags.set_file(annotation.source);
                    diags.error_named(
                        annotation.actual_keyword,
                        names::ACTUAL_ANNOTATION_CONFLICTING_DEFAULT_ARGUMENT_VALUE,
                        format!("Parameter '{name}' has conflicting values in 'expect' and 'actual' annotations."),
                    );
                }
            }
        }
    }
}

fn same_default(
    expect: &DefaultValue,
    actual: &DefaultValue,
    realized: &impl Fn(TypeName) -> TypeName,
) -> bool {
    match (expect, actual) {
        (
            DefaultValue::Array {
                elements: expect, ..
            },
            DefaultValue::Array {
                elements: actual, ..
            },
        ) => same_arguments(expect, actual, realized),
        (
            DefaultValue::Annotation {
                classifier: expect_class,
                members: expect_members,
                values: expect,
                defaults: expect_defaults,
                ..
            },
            DefaultValue::Annotation {
                classifier: actual_class,
                members: actual_members,
                values: actual,
                defaults: actual_defaults,
                ..
            },
        ) => {
            realized(*expect_class) == realized(*actual_class)
                && expect_members.len() == actual_members.len()
                && expect_members.iter().zip(actual_members).all(
                    |((expect_name, expect_ty), (actual_name, actual_ty))| {
                        expect_name == actual_name
                            && same_member_type(*expect_ty, *actual_ty, realized)
                    },
                )
                && expect.len() == actual.len()
                && member_values(expect, expect_defaults)
                    .zip(member_values(actual, actual_defaults))
                    .all(|(expect, actual)| match (expect, actual) {
                        (Some(expect), Some(actual)) => same_default(expect, actual, realized),
                        (expect, actual) => expect.is_none() && actual.is_none(),
                    })
        }
        (DefaultValue::KClass(expect), DefaultValue::KClass(actual)) => {
            same_class_literal(*expect, *actual, realized)
        }
        (
            DefaultValue::EnumEntry {
                classifier: expect,
                name: expect_name,
            },
            DefaultValue::EnumEntry {
                classifier: actual,
                name: actual_name,
            },
        ) => realized(*expect) == realized(*actual) && expect_name == actual_name,
        (DefaultValue::Float(expect), DefaultValue::Float(actual)) => {
            expect.to_bits() == actual.to_bits() || (expect.is_nan() && actual.is_nan())
        }
        (DefaultValue::Double(expect), DefaultValue::Double(actual)) => {
            expect.to_bits() == actual.to_bits() || (expect.is_nan() && actual.is_nan())
        }
        _ => expect == actual,
    }
}

fn same_member_type(left: Ty, right: Ty, realized: &impl Fn(TypeName) -> TypeName) -> bool {
    if left == right {
        return true;
    }
    let (TyKind::Obj(left_class, left_args), TyKind::Obj(right_class, right_args)) =
        (left.kind(), right.kind())
    else {
        return false;
    };
    realized(left_class) == realized(right_class)
        && left_args.len() == right_args.len()
        && left_args
            .iter()
            .zip(right_args.iter())
            .all(|(&left, &right)| same_member_type(left, right, realized))
}

/// A class literal names the selected classifier, independently of implicit star projections.
/// A reference-array literal also names its component class, so retain every dimension.
fn same_class_literal(left: Ty, right: Ty, realized: &impl Fn(TypeName) -> TypeName) -> bool {
    if left == right {
        return true;
    }
    let Some(classifier) = left.kotlin_class_internal() else {
        return false;
    };
    if Some(realized(classifier)) != right.kotlin_class_internal().map(realized) {
        return false;
    }
    if !left.is_reference_array() {
        return true;
    }
    match (left.array_elem(), right.array_elem()) {
        (Some(left), Some(right)) => same_class_literal(left, right, realized),
        (None, None) => true,
        _ => false,
    }
}

/// The value each member of a nested annotation instance takes: the one it writes, else its
/// declaration's default.
fn member_values<'a>(
    values: &'a [Option<DefaultValue>],
    defaults: &'a [Option<DefaultValue>],
) -> impl Iterator<Item = Option<&'a DefaultValue>> {
    values
        .iter()
        .zip(defaults)
        .map(|(value, default)| value.as_ref().or(default.as_ref()))
}

fn same_arguments(
    expect: &[DefaultValue],
    actual: &[DefaultValue],
    realized: &impl Fn(TypeName) -> TypeName,
) -> bool {
    expect.len() == actual.len()
        && expect
            .iter()
            .zip(actual)
            .all(|(expect, actual)| same_default(expect, actual, realized))
}
