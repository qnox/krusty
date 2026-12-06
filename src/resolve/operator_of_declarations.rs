//! Declaration-side checks of a companion `operator fun of`, the factory a collection literal
//! calls.
//!
//! A checked `of` is recorded once, with its result type, as its declaration is visited: an
//! inferred result exists only after the body has been checked. The facts that compare overloads
//! of one companion with each other are reported together after the whole file is checked, so
//! every overload's result is known by then.

use super::*;
use crate::assignable::same_flexible_type;
use crate::diag::names;
use crate::fir::{
    DeclarationFlags, DeclarationId, ResolvedModuleIndex, ResolvedTypeParameterHeader,
};
use crate::types::{ty_canonicalize_params, ty_rename_params, Ty, TyKind, TyParamName};

/// Parameter types of `of` agree when their shapes do, including a Java platform type's flexible
/// nullability. A definitely-not-null bound is part of that shape, so `K & Any` stays distinct
/// from `K` and `Box<K & Any>` stays distinct from `Box<K>`.
fn same_operator_parameter(left: Ty, right: Ty) -> bool {
    let left = compact_definitely_not_null(left);
    let right = compact_definitely_not_null(right);
    match (left.kind(), right.kind()) {
        (TyKind::Obj(left_name, left_args), TyKind::Obj(right_name, right_args)) => {
            left_name == right_name
                && left_args.len() == right_args.len()
                && left_args
                    .iter()
                    .zip(right_args)
                    .all(|(&left, &right)| same_operator_parameter(left, right))
        }
        (TyKind::Nullable(left), TyKind::Nullable(right))
        | (TyKind::OutProjection(left), TyKind::OutProjection(right))
        | (TyKind::InProjection(left), TyKind::InProjection(right)) => {
            same_operator_parameter(left, right)
        }
        (TyKind::TyParam(..), TyKind::TyParam(..)) | (TyKind::Var(..), TyKind::Var(..)) => {
            left == right
        }
        _ => same_flexible_type(left, right),
    }
}

/// `T & Any` is either the provenance wrapper or the compact parameter whose bound excludes null.
/// Both are the compact parameter, so the two spellings compare as one type.
fn compact_definitely_not_null(ty: Ty) -> Ty {
    match ty.kind() {
        TyKind::DefinitelyNotNull(inner) => match inner.kind() {
            TyKind::TyParam(_, bound) | TyKind::Var(_, bound) => {
                inner.with_symbol_bound(bound.definitely_non_null())
            }
            _ => ty,
        },
        _ => ty,
    }
}

/// One companion `operator fun of`, as its declaration was checked.
pub(super) struct OperatorOfOverload {
    companion: DeclarationId,
    declaration: DeclarationId,
    declaration_span: Span,
    type_parameter_span: Option<Span>,
    type_parameter_count: usize,
    context_count: usize,
    value_parameter_spans: Box<[Span]>,
    /// The function name, where kotlinc reports a fact about an inferred result.
    name_span: Span,
    /// The written result type, where kotlinc reports a fact about an explicit result.
    result_span: Option<Span>,
    result: Ty,
    /// The value-parameter ordinal of the vararg, when this is a principal overload.
    vararg: Option<usize>,
}

impl OperatorOfOverload {
    fn report_span(&self) -> Span {
        self.result_span.unwrap_or(self.name_span)
    }
}

impl Checker<'_> {
    /// Record `function` when it is a companion `operator fun of`. A revisit of the same
    /// declaration replaces its record, so a result refined by a later pass is the one reported.
    pub(super) fn record_operator_of_overload(
        &mut self,
        function: &FunDecl,
        result: Ty,
        declaration: Option<DeclarationId>,
    ) {
        if self.file.language.unsupported_collection_literals.is_some()
            || !function.is_operator()
            || function.name != "of"
            || result == Ty::Error
        {
            return;
        }
        let Some(index) = self.resolved_index else {
            return;
        };
        let Some(declaration) = declaration else {
            return;
        };
        let Some(companion) = index
            .declaration_header(declaration)
            .and_then(|header| header.owner)
            .filter(|&owner| {
                index
                    .declaration_header(owner)
                    .is_some_and(|header| header.flags.has(DeclarationFlags::COMPANION))
            })
        else {
            return;
        };
        let parameters = &function.params[function.context_count..];
        let record = OperatorOfOverload {
            companion,
            declaration,
            declaration_span: function.declaration_span,
            type_parameter_span: function.type_parameter_list_span,
            type_parameter_count: function.type_params.len(),
            context_count: function.context_count,
            value_parameter_spans: parameters.iter().map(|parameter| parameter.span).collect(),
            name_span: function.name_span,
            result_span: function.ret.as_ref().map(|written| written.span),
            result,
            vararg: function
                .receiver
                .is_none()
                .then(|| parameters.iter().position(|parameter| parameter.is_vararg))
                .flatten(),
        };
        match self
            .operator_of_overloads
            .iter_mut()
            .find(|known| known.name_span == record.name_span)
        {
            Some(known) => *known = record,
            None => self.operator_of_overloads.push(record),
        }
    }

    pub(super) fn report_operator_of_overloads(&mut self) {
        let overloads = std::mem::take(&mut self.operator_of_overloads);
        for overload in &overloads {
            let mut siblings = overloads
                .iter()
                .filter(|other| other.companion == overload.companion && other.vararg.is_some());
            if let (Some(principal), None) = (siblings.next(), siblings.next()) {
                self.check_operator_of_overload(principal, overload);
            }
        }
        for overload in &overloads {
            let span = overload.report_span();
            if overload.result.is_nullable() {
                self.diags.error_named(
                    span,
                    names::NULLABLE_RETURN_TYPE_OF_OPERATOR_OF,
                    "return type of 'operator fun of' cannot be nullable.",
                );
            } else if overload.result_span.is_none()
                && matches!(overload.result.kind(), TyKind::PlatformNullable(_))
            {
                self.diags.error_named(
                    span,
                    names::POTENTIALLY_NULLABLE_RETURN_TYPE_OF_OPERATOR_OF,
                    "return type of operator 'of' is inferred from a platform call, which can \
                     lead to unchecked nullability issues. Specify return type explicitly.",
                );
            }
        }
    }

    fn check_operator_of_overload(
        &mut self,
        principal: &OperatorOfOverload,
        overload: &OperatorOfOverload,
    ) {
        let Some(index) = self.resolved_index else {
            return;
        };
        let Some((main_formals, main_headers)) = operator_formals(index, principal) else {
            return;
        };
        let Some((formals, headers)) = operator_formals(index, overload) else {
            return;
        };
        if !matching_formals(&main_formals, &main_headers, &formals, &headers) {
            let description = index
                .classifier_identity(principal.companion)
                .and_then(|owner| {
                    self.module
                        .finalized_function(principal.declaration, owner, false)
                })
                .map_or_else(
                    || "fun of".to_owned(),
                    |function| {
                        super::declaration_rendering::declared_function(
                            &self.fed_source(),
                            &function,
                        )
                    },
                );
            self.diags.error_named(
                overload
                    .type_parameter_span
                    .unwrap_or(overload.declaration_span),
                names::INCONSISTENT_TYPE_PARAMETERS_IN_OF_OVERLOADS,
                format!(
                    "Type parameters of operator 'of' must match type parameters of overload with \
                     'vararg' parameter: '{description}'."
                ),
            );
            return;
        }
        let vararg = principal
            .vararg
            .expect("the principal overload has a vararg");
        if let Some((main_signature, signature)) = index
            .signature(principal.declaration)
            .zip(index.signature(overload.declaration))
        {
            let main_type = main_signature
                .parameters
                .get(principal.context_count + vararg);
            if let Some(element) = main_type
                .and_then(|ty| ty.get().array_read_elem())
                .filter(|ty| !ty.mentions_error())
            {
                let expected = ty_canonicalize_params(element, &main_formals);
                for (ordinal, (parameter, &span)) in signature
                    .parameters
                    .iter()
                    .skip(overload.context_count)
                    .zip(&overload.value_parameter_spans)
                    .enumerate()
                {
                    if (principal.declaration == overload.declaration && ordinal == vararg)
                        || parameter.get().mentions_error()
                        || same_operator_parameter(
                            ty_canonicalize_params(parameter.get(), &formals),
                            expected,
                        )
                    {
                        continue;
                    }
                    let expected =
                        self.describe_operator_type(element, &main_formals, &formals, &headers);
                    self.diags.error_named(
                        span,
                        names::INCONSISTENT_PARAMETER_TYPES_IN_OF_OVERLOADS,
                        format!(
                            "Parameter types in operator 'of' must match the type of 'vararg' parameter: \
                             '{expected}' expected."
                        ),
                    );
                }
            }
        }
        if principal.declaration != overload.declaration
            && !same_flexible_type(
                ty_canonicalize_params(overload.result, &formals),
                ty_canonicalize_params(principal.result, &main_formals),
            )
        {
            let expected =
                self.describe_operator_type(principal.result, &main_formals, &formals, &headers);
            self.diags.error_named(
                overload.report_span(),
                names::INCONSISTENT_RETURN_TYPES_IN_OF_OVERLOADS,
                format!(
                    "return type of operator 'of' must match return type of overload with \
                     'vararg' parameter: '{expected}' expected."
                ),
            );
        }
    }

    /// Render the principal overload's type as a type in the overload being diagnosed.
    fn describe_operator_type(
        &mut self,
        ty: Ty,
        main_formals: &[TyParamName],
        formals: &[TyParamName],
        headers: &[&ResolvedTypeParameterHeader],
    ) -> String {
        if formals.is_empty() {
            return self.diagnostic_type_name(ty, &[ty]);
        }
        let rename = main_formals
            .iter()
            .zip(formals)
            .map(|(main, other)| (main.as_str(), other.as_str()))
            .collect();
        let ty = ty_rename_params(ty, &rename);
        let names = formals
            .iter()
            .map(|name| name.as_str().to_owned())
            .collect::<Vec<_>>();
        let bounds = headers
            .iter()
            .map(|header| header.bounds.iter().map(|bound| bound.ty.get()).collect())
            .collect::<Vec<_>>();
        let formals_text = super::declaration_rendering::type_parameter_owner_formals(
            &self.fed_source(),
            &names,
            &bounds,
            &[],
        );
        let previous = self.publish_formal_identity_owners(
            formals.iter().map(|name| (name.as_str(), None)),
            format!("fun <{formals_text}> of"),
        );
        let result = self.diagnostic_type_name(ty, &[ty]);
        self.restore_type_parameter_owners(previous);
        result
    }
}

fn operator_formals<'a>(
    index: &'a ResolvedModuleIndex,
    overload: &OperatorOfOverload,
) -> Option<(Vec<TyParamName>, Vec<&'a ResolvedTypeParameterHeader>)> {
    (0..overload.type_parameter_count as u32)
        .map(|ordinal| {
            let id = index.type_parameter(overload.declaration, ordinal)?;
            Some((
                TyParamName::from(index.type_parameter_semantic_name(id)?),
                index.type_parameter_header(id)?,
            ))
        })
        .collect::<Option<Vec<_>>>()
        .map(|parameters| parameters.into_iter().unzip())
}

fn matching_formals(
    main_names: &[TyParamName],
    main_headers: &[&ResolvedTypeParameterHeader],
    names: &[TyParamName],
    headers: &[&ResolvedTypeParameterHeader],
) -> bool {
    main_headers.len() == headers.len()
        && main_headers.iter().zip(headers).all(|(main, other)| {
            main.flags.is_reified() == other.flags.is_reified()
                && main.bounds.len() == other.bounds.len()
                && main.bounds.iter().all(|bound| {
                    let expected = ty_canonicalize_params(bound.ty.get(), main_names);
                    other.bounds.iter().any(|bound| {
                        same_flexible_type(expected, ty_canonicalize_params(bound.ty.get(), names))
                    })
                })
        })
}
