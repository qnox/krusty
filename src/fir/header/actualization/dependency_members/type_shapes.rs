//! Compare a compact expect header with declaration types supplied by a dependency.

use super::*;

pub(super) struct DependencyTypes<'a> {
    headers: &'a StreamedHeaderModule,
    bindings: &'a ActualizationTypeBindings,
    actualized_aliases: &'a [(crate::types::TypeName, HeaderTypeId, SourceFileId)],
    source: SourceFileId,
    expect_formals: &'a [HeaderTypeParameter],
    actual_formals: &'a [String],
    declaration_shape: bool,
}

impl<'a> DependencyTypes<'a> {
    pub(super) fn new(
        headers: &'a StreamedHeaderModule,
        bindings: &'a ActualizationTypeBindings,
        actualized_aliases: &'a [(crate::types::TypeName, HeaderTypeId, SourceFileId)],
        expect: &DeclarationStub,
        member: &'a InheritedDependencyMember,
    ) -> Self {
        let owner = headers
            .declarations
            .anchor(expect.id)
            .and_then(|anchor| anchor.owner)
            .and_then(|owner| headers.syntax.declaration(owner));
        let expect_formals = match owner.map(|owner| owner.kind) {
            Some(HeaderDeclarationKind::Classifier {
                type_parameters, ..
            }) => headers.syntax.type_parameters(type_parameters),
            _ => &[],
        };
        Self {
            headers,
            bindings,
            actualized_aliases,
            source: expect.source,
            expect_formals,
            actual_formals: &member.constructor_class_formals,
            // A callable identity also accompanies inherited functions whose projected types
            // may lack declaration detail. Constructors are read from their provider signature.
            declaration_shape: member.kind == DeclarationKind::Constructor
                && member.actual_target.is_some(),
        }
    }

    fn realized_classifier(&self, classifier: crate::types::TypeName) -> crate::types::TypeName {
        crate::symbol_source::realized_classifier(classifier, &|classifier| {
            let mut matching = self
                .actualized_aliases
                .iter()
                .filter(|(name, _, _)| *name == classifier);
            let ((_, target, source), None) = (matching.next()?, matching.next()) else {
                return None;
            };
            self.bindings.type_classifier(*source, *target)
        })
        .unwrap_or(classifier)
    }

    fn arguments_agree(&self, written: &[HeaderTypeId], actual: &[Ty]) -> Option<bool> {
        if written.len() != actual.len() {
            return Some(false);
        }
        for (&written, &actual) in written.iter().zip(actual) {
            if !self.matches(written, actual)? {
                return Some(false);
            }
        }
        Some(true)
    }

    /// Some(false) is conclusive incompatibility. Unknown provider shapes propagate as None.
    pub(super) fn matches(&self, written: HeaderTypeId, mut actual: Ty) -> Option<bool> {
        let header = self.headers.syntax.ty(written)?;
        let flags = header.flags;
        // An inherited member projection can erase arguments or type parameters. Only records
        // backed by a checked callable declaration carry proof of the complete argument shape.
        if !self.declaration_shape {
            let HeaderTypeKind::Classifier { detail, .. } = header.kind else {
                return None;
            };
            let detail = self.headers.syntax.classifier_type(detail)?;
            if flags.definitely_non_null()
                || !self
                    .headers
                    .syntax
                    .type_operands(detail.arguments)
                    .is_empty()
                || matches!(actual.non_null().kind(), TyKind::Obj(_, arguments) if !arguments.is_empty())
                || matches!(
                    actual.non_null().kind(),
                    TyKind::TyParam(..) | TyKind::Fun(_)
                )
            {
                return None;
            }
        }
        if flags.star_projection() || matches!(actual.kind(), TyKind::StarProjection(_)) {
            return Some(
                flags.star_projection() && matches!(actual.kind(), TyKind::StarProjection(_)),
            );
        }
        actual = match (flags.in_projection(), flags.out_projection(), actual.kind()) {
            (true, false, TyKind::InProjection(inner))
            | (false, true, TyKind::OutProjection(inner)) => inner,
            (false, false, TyKind::InProjection(_) | TyKind::OutProjection(_)) => {
                return Some(false);
            }
            (false, false, _) => actual,
            _ => return Some(false),
        };
        let flexible = matches!(
            actual.kind(),
            TyKind::PlatformNullable(_) | TyKind::MutabilityFlexible(_)
        );
        actual = match actual.kind() {
            TyKind::PlatformNullable(inner) if !flags.definitely_non_null() => inner,
            TyKind::MutabilityFlexible(inner)
                if !flags.nullable() && !flags.definitely_non_null() =>
            {
                inner
            }
            TyKind::DefinitelyNotNull(inner) if flags.definitely_non_null() => inner,
            TyKind::DefinitelyNotNull(_) => return Some(false),
            _ if flags.definitely_non_null() => return None,
            _ if flags.nullable() != actual.is_nullable() => return Some(false),
            _ => actual.non_null(),
        };
        match (header.kind, actual.kind()) {
            (HeaderTypeKind::Classifier { detail, .. }, actual_kind) => {
                let detail = self.headers.syntax.classifier_type(detail)?;
                let path = self.headers.syntax.type_path(detail.path);
                if let [name] = path {
                    if let Some(position) = self
                        .expect_formals
                        .iter()
                        .position(|formal| formal.name == *name)
                    {
                        let expected = self.actual_formals.get(position)?;
                        let TyKind::TyParam(actual, _) = actual_kind else {
                            return Some(false);
                        };
                        return Some(actual.as_str() == expected);
                    }
                }
                let classifier =
                    self.realized_classifier(self.bindings.type_classifier(self.source, written)?);
                let arguments = self.headers.syntax.type_operands(detail.arguments);
                match actual_kind {
                    TyKind::Obj(actual_name, actual_arguments) => {
                        if classifier == actual_name
                            || flexible
                                && self.bindings.flexible_upper_classifiers.get(&actual_name)
                                    == Some(&classifier)
                            || actual.is_builtin_scalar()
                                && Ty::obj_name(classifier).canonical_semantic()
                                    == actual.canonical_semantic()
                        {
                            self.arguments_agree(arguments, &actual_arguments)
                        } else {
                            Some(false)
                        }
                    }
                    TyKind::Unit => {
                        Some(classifier == crate::types::KOTLIN_UNIT && arguments.is_empty())
                    }
                    TyKind::Nothing => {
                        Some(classifier == crate::types::KOTLIN_NOTHING && arguments.is_empty())
                    }
                    TyKind::TyParam(..) | TyKind::Fun(_) => Some(false),
                    _ => None,
                }
            }
            (
                HeaderTypeKind::Function {
                    parameters,
                    result,
                    context_count,
                },
                TyKind::Fun(actual),
            ) => {
                if flags.function_receiver() != actual.has_receiver
                    || flags.suspend_function() != actual.suspend
                    || context_count as usize != actual.context_count
                {
                    return Some(false);
                }
                Some(
                    self.arguments_agree(
                        self.headers.syntax.type_operands(parameters),
                        &actual.params,
                    )? && self.matches(result?, actual.ret)?,
                )
            }
            (HeaderTypeKind::Function { .. }, TyKind::Obj(..)) => Some(false),
            _ => None,
        }
    }
}
