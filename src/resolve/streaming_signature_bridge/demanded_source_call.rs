//! Specialize a demanded source callable with the same constraint system as a checked call, and
//! a demanded member's result from its explicit type arguments, arguments and expectation.
//!
//! Equality unification treats `In<Nothing?>` and `In<Left>` as `E = Left`. Those arguments are
//! upper bounds: their solution is `Nothing? & Left`, which is `Nothing`.

use crate::ast::DeclId;
use crate::fx_hash::HashMap;
use crate::libraries::GenericSig;
use crate::symbol_resolver::{CallArgKind, GSigBinds};
use crate::symbol_source::SymbolSource;
use crate::types::Ty;

use super::super::Signature;
use super::ProductionSignatureSemantics;

/// The demanded signature of a selected source callable and the call's inputs it is specialized by.
#[derive(Clone, Copy)]
pub(super) struct DemandedSourceCall<'a> {
    pub(super) receiver: Option<Ty>,
    pub(super) signature: &'a crate::fir::ResolvedSignature,
    pub(super) arguments: &'a [Ty],
    pub(super) argument_kinds: Option<&'a [CallArgKind]>,
    pub(super) explicit_type_arguments: &'a [Ty],
    pub(super) expected: Option<Ty>,
}

impl<'a> DemandedSourceCall<'a> {
    pub(super) fn with_mapped_arguments(
        receiver: Option<Ty>,
        signature: &'a crate::fir::ResolvedSignature,
        arguments: &'a [Ty],
        explicit_type_arguments: &'a [Ty],
        expected: Option<Ty>,
    ) -> Self {
        Self {
            receiver,
            signature,
            arguments,
            argument_kinds: None,
            explicit_type_arguments,
            expected,
        }
    }
}

impl ProductionSignatureSemantics<'_> {
    pub(super) fn apply_demanded_source_callable(
        &self,
        scope: crate::fir::SignatureScope,
        source: (u32, u32),
        call: DemandedSourceCall<'_>,
    ) -> Result<crate::fir::ResolvedTy, crate::fir::DiagnosticId> {
        let declaration = DeclId(source.1);
        let Some(callable) = self
            .table
            .funs
            .values()
            .flatten()
            .chain(
                self.table
                    .ext_funs
                    .values()
                    .flat_map(HashMap::values)
                    .flatten(),
            )
            .find(|callable| {
                callable.source_file == Some(source.0) && callable.source_decl == Some(declaration)
            })
        else {
            crate::trace_compiler!(
                "signature",
                "demanded source callable missing source={source:?}",
            );
            return Err(Self::failure());
        };
        self.apply_demanded_callable(scope, callable, call)
    }

    /// The same specialization for a selection that carries only its stable declaration identity
    /// and no top-level source key: a member extension imported from an object.
    pub(super) fn apply_demanded_declared_callable(
        &self,
        scope: crate::fir::SignatureScope,
        declaration: crate::fir::DeclarationId,
        call: DemandedSourceCall<'_>,
    ) -> Result<crate::fir::ResolvedTy, crate::fir::DiagnosticId> {
        let Some(callable) = self.callable_signature(declaration) else {
            return Err(Self::failure());
        };
        self.apply_demanded_callable(scope, callable, call)
    }

    fn apply_demanded_callable(
        &self,
        scope: crate::fir::SignatureScope,
        callable: &Signature,
        call: DemandedSourceCall<'_>,
    ) -> Result<crate::fir::ResolvedTy, crate::fir::DiagnosticId> {
        let file = scope.source.raw();
        let module = crate::module_symbols::ModuleSymbols::for_file(self.table, file);
        let semantic_source = self.source_over(&module);
        let result = demanded_source_result(&semantic_source, callable, &call);
        crate::trace_compiler!(
            "signature",
            "apply demanded source callable file={file} expected={:?} arguments={:?} result={result:?}",
            call.expected,
            call.arguments,
        );
        crate::fir::ResolvedTy::new(result).map_err(|_| Self::failure())
    }

    pub(super) fn apply_demanded_member(
        &self,
        scope: crate::fir::SignatureScope,
        receiver: Ty,
        member: &crate::libraries::LibraryMember,
        signature: &crate::fir::ResolvedSignature,
        arguments: &[Ty],
        explicit_type_arguments: &[Ty],
    ) -> Result<crate::fir::ResolvedTy, crate::fir::DiagnosticId> {
        self.apply_demanded_member_expecting(
            scope,
            member,
            DemandedSourceCall::with_mapped_arguments(
                Some(receiver),
                signature,
                arguments,
                explicit_type_arguments,
                None,
            ),
        )
    }

    /// [`Self::apply_demanded_member`] under the call's expectation: a result-only formal the
    /// arguments leave open (`any<T>()` filling an `Instant` parameter) binds from the expected
    /// result, as the source-callable path already does.
    pub(super) fn apply_demanded_member_expecting(
        &self,
        scope: crate::fir::SignatureScope,
        member: &crate::libraries::LibraryMember,
        call: DemandedSourceCall<'_>,
    ) -> Result<crate::fir::ResolvedTy, crate::fir::DiagnosticId> {
        let DemandedSourceCall {
            receiver,
            signature,
            arguments,
            explicit_type_arguments,
            expected,
            ..
        } = call;
        let receiver = receiver.expect("a demanded member has a receiver");
        let module = crate::module_symbols::ModuleSymbols::for_file(self.table, scope.source.raw());
        let semantic_source = self.source_over(&module);
        let captures =
            super::super::receiver_capture::projection_capture::CallCaptures::new(&semantic_source);
        let receiver = captures.operand(receiver);
        let mut bindings = crate::symbol_resolver::GSigBinds::default();
        if let Some(generic) = member.generic_sig.as_ref() {
            bindings.extend(
                generic
                    .formals
                    .iter()
                    .map(crate::types::TyParamName::from)
                    .zip(explicit_type_arguments.iter().copied()),
            );
        }
        // An explicit type argument fixes its formal; argument evidence completes only the others.
        let explicit = bindings.clone();
        let context_count = member.context_count.min(signature.parameters.len());
        for (parameter, argument) in signature.parameters[context_count..].iter().zip(arguments) {
            if *argument == Ty::Error {
                continue;
            }
            let parameter = self.apply_dispatch_receiver(receiver, member, parameter.get());
            crate::symbol_resolver::unify_inferred_ty_with_source(
                &semantic_source,
                parameter,
                captures.operand(*argument),
                &mut bindings,
            );
        }
        bindings.extend(explicit);
        let result = self.apply_dispatch_receiver(receiver, member, signature.result.get());
        if let Some(expected) = expected {
            if result.mentions_ty_param() {
                let mut from_result = crate::symbol_resolver::GSigBinds::default();
                crate::symbol_resolver::unify_inferred_ty_with_source(
                    &semantic_source,
                    result,
                    expected,
                    &mut from_result,
                );
                for (formal, actual) in from_result {
                    bindings.entry(formal).or_insert(actual);
                }
            }
        }
        crate::trace_compiler!(
            "signature",
            "apply demanded member receiver={receiver:?} member_owner={:?} arguments={arguments:?} bindings={bindings:?} signature_result={:?} dispatch_result={result:?}",
            member.owner,
            signature.result.get(),
        );
        crate::fir::ResolvedTy::new(captures.published_result(
            crate::symbol_resolver::ty_subst_keep_unbound(result, &bindings).projection_read_ty(),
        ))
        .map_err(|_| Self::failure())
    }
}

fn demanded_source_result(
    source: &dyn SymbolSource,
    callable: &Signature,
    call: &DemandedSourceCall<'_>,
) -> Ty {
    let DemandedSourceCall {
        receiver,
        signature,
        arguments,
        argument_kinds,
        explicit_type_arguments,
        expected,
    } = *call;
    let captures = super::super::receiver_capture::projection_capture::CallCaptures::new(source);
    let receiver = receiver.map(|receiver| captures.operand(receiver));
    let mut bindings = GSigBinds::default();
    if let Some(generic) = callable.generic_sig.as_ref() {
        bindings.extend(
            generic
                .formals
                .iter()
                .map(crate::types::TyParamName::from)
                .zip(explicit_type_arguments.iter().copied()),
        );
    }
    // A projected receiver supplies a capture, rather than the readable/writeable face of that
    // capture. Retain it before applying the expected result, as checked-call inference does.
    if let (Some(declared), Some(actual)) = (callable.source_receiver, receiver) {
        crate::symbol_resolver::unify_ty_from_symbols(source, declared, actual, &mut bindings);
    }
    let receiver_bindings = bindings.clone();
    let expected_bindings =
        callable
            .generic_sig
            .as_ref()
            .zip(expected)
            .and_then(|(generic, expected)| {
                crate::symbol_resolver::infer_generic_return_bindings_from_symbols(
                    source,
                    generic,
                    expected,
                    |actual, bound| admits(source, actual, bound),
                )
            });
    if let (Some(generic), Some(expected_bindings)) =
        (callable.generic_sig.as_ref(), expected_bindings.clone())
    {
        crate::symbol_resolver::merge_generic_upper_bindings(
            generic,
            explicit_type_arguments,
            &mut bindings,
            expected_bindings,
            |actual, bound| admits(source, actual, bound),
        );
    }
    if let Some(generic) = callable.generic_sig.as_ref() {
        let inferred =
            crate::symbol_resolver::infer_generic_call_constraints_with_receiver_from_symbols(
                source,
                generic,
                receiver,
                argument_constraints(source, callable, generic, arguments, argument_kinds)
                    .into_iter()
                    .map(|(index, actual, spread)| (index, captures.operand(actual), spread)),
                callable.vararg_index,
            );
        let denotable = inferred.denotable_upper_bindings(source);
        crate::symbol_resolver::merge_call_argument_bindings(
            source,
            generic,
            explicit_type_arguments,
            &receiver_bindings,
            &mut bindings,
            inferred.bindings,
        );
        crate::symbol_resolver::publish_denotable_upper_bindings(
            &mut bindings,
            denotable,
            expected_bindings.as_ref(),
            |sub, sup| admits(source, sub, sup),
        );
        crate::symbol_resolver::complete_bottom_constraint_bindings(
            generic,
            &mut bindings,
            explicit_type_arguments,
        );
    }
    captures.published_result(crate::symbol_resolver::instantiate_slot(
        source,
        callable.generic_sig.as_ref(),
        signature.result.get(),
        &bindings,
        crate::symbol_resolver::TypePosition::Out,
        crate::symbol_resolver::UnboundSpecialization::Preserve,
    ))
}

fn admits(source: &dyn SymbolSource, actual: Ty, bound: Ty) -> bool {
    let oracle = crate::symbol_resolver::SourceOracle(source);
    crate::assignable::is_assignable(&crate::assignable::TyCtx::new(), &oracle, actual, bound)
}

fn argument_constraints(
    source: &dyn SymbolSource,
    callable: &Signature,
    generic: &GenericSig,
    arguments: &[Ty],
    argument_kinds: Option<&[CallArgKind]>,
) -> Vec<(usize, Ty, bool)> {
    let context_count = callable.context_count.min(generic.params.len());
    let visible_vararg = callable
        .vararg_index
        .and_then(|index| index.checked_sub(context_count));
    let mut actuals = Vec::new();
    for (argument_index, argument) in arguments.iter().enumerate() {
        if *argument == Ty::Error {
            continue;
        }
        let visible_parameter = visible_vararg
            .filter(|vararg| argument_index >= *vararg)
            .unwrap_or(argument_index);
        let parameter_index = context_count + visible_parameter;
        let Some(declared) = generic.params.get(parameter_index).copied() else {
            continue;
        };
        let kind = argument_kinds.and_then(|kinds| kinds.get(argument_index));
        if kind.is_some_and(CallArgKind::is_omitted_default) {
            continue;
        }
        let spread = kind.is_some_and(CallArgKind::is_spread);
        let is_vararg = callable.vararg_index == Some(parameter_index);
        let actual = if spread {
            // Spread arguments are already the element type. The spread kind still carries the
            // source array, which would bind the element variable to that array.
            *argument
        } else if let Some(kind) = kind {
            let shape = if is_vararg {
                declared.array_elem().unwrap_or(declared)
            } else {
                declared
            };
            kind.inference_type(source, shape)
        } else {
            *argument
        };
        if actual == Ty::Error {
            continue;
        }
        // The compact signature graph already maps every vararg input to the element slot.
        // In particular, a positional array value is one element (`T = Array<String>`), while a
        // spread's recorded `argument` is already its element type. Reclassifying either from the
        // runtime array shape would lose that source mapping.
        actuals.push((parameter_index, actual, false));
    }
    actuals
}
