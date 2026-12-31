//! A KLIB function as a common-IR function declaration.
//!
//! The serialized declaration header describes the function: its parameters, in their roles
//! (context parameters, extension receiver, value parameters), and its result, converted
//! structurally into semantic types. A dependency-only callee, one no checked call of the module
//! selected, is declared from that header alone. When a provider record describes the same
//! identity too ([`KlibBodyCallable`], the declaration a checked call selected and the backend
//! handoff froze), the source parameter roles and identities and the result must agree. When a
//! compiler transformed the entry's parameter types, the provider records the compiled types and
//! generated parameter identities for that exact entry. Otherwise the source parameter types must
//! agree too. Authentication also maps each serialized parameter symbol to the value index the
//! body reads it by.

use crate::fx_hash::HashMap;

use super::decline::KlibBodyDeclineReason;
use super::klib_types::{classifier_name, semantic_type, semantic_type_in, KlibTypeParameters};
use crate::fir::ResolvedParameterIdentity;
use crate::ir::{FnParamInfo, FunId, IrFile, IrFunction, IrParameterIdentity};
use crate::klib_libraries::KlibDeclarationBodies;
use crate::libraries::KlibBodyCallable;
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrExprId, KlibIrFunction, KlibIrParameter, KlibIrTypeId,
};
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbol, KlibIrSymbolKind};
use crate::types::{Ty, TyKind, TypeName};

mod class_initializers;
mod closure_headers;
pub(super) use class_initializers::{
    constructor_template_header, initializer_header, local_initializer_header, local_member_header,
    LocalInitializerInstance,
};
mod declared_type_parameters;
pub(super) use closure_headers::{closure_header, local_function_header, CaptureParameter};
pub(super) use declared_type_parameters::{file_private_formals, own as own_type_parameters};
mod reference_headers;
pub(super) use reference_headers::{captured_reference_header, reference_header};
pub(super) mod vararg_parameters;

/// One parameter as the body reads it.
#[derive(Clone, Copy, Debug)]
pub(super) struct ParameterValue {
    pub(super) index: u32,
    /// Whether a read publishes the binding as stable. Authenticated receiver, value and context
    /// parameters are immutable bindings, as are their by-value closure captures.
    pub(super) stable_read: bool,
    /// The type the body reads the parameter at when that is the erasure of its declared type,
    /// as in a prepared-inline copy; `None` when the body reads the declared type itself.
    pub(super) erased: Option<Ty>,
}

/// The declaration a body is lowered into, before the body exists.
pub(super) struct FunctionHeader {
    name: String,
    params: Vec<Ty>,
    ret: Ty,
    identities: Vec<IrParameterIdentity>,
    context_count: usize,
    extension_receiver: bool,
    suspend: bool,
    dispatch_receiver: Option<Ty>,
    /// The serialized symbol of that receiver, which a default value reads as `this`.
    dispatch_receiver_symbol: Option<KlibIrSymbol>,
    /// A member template's dispatch receiver, which the body reads in the value slot ahead of the
    /// parameters, as a same-module member body reads `this`.
    receiver_slot: Option<TypeName>,
    /// A value class member's receiver, which its body reads as its first parameter.
    value_receiver: Option<Ty>,
    singleton_extension_unread_receiver: Option<Ty>,
    values: HashMap<KlibIrSymbol, ParameterValue>,
    /// Each parameter's serialized default, aligned with [`Self::params`].
    defaults: Vec<Option<KlibIrExprId>>,
    type_parameters: KlibTypeParameters,
    /// Each declared type parameter's erasure, by name, for a body serialized with its type
    /// parameters erased; empty for one that names them.
    erasures: HashMap<String, Ty>,
    /// The type the body returns when that is the erasure of the declared result.
    erased_result: Option<Ty>,
}

impl FunctionHeader {
    /// This member's header as the header of the static function that takes its dispatch receiver
    /// as the first parameter, every value slot after it moved up by one. `None` for a header that
    /// has no plain dispatch receiver, or one a receiver parameter would change the meaning of
    /// (context parameters, an extension receiver, a suspend function).
    pub(super) fn with_receiver_parameter(mut self) -> Option<FunctionHeader> {
        if self.receiver_slot.is_some()
            || self.value_receiver.is_some()
            || self.context_count != 0
            || self.extension_receiver
            || self.suspend
        {
            return None;
        }
        let receiver = self.dispatch_receiver.take()?;
        for value in self.values.values_mut() {
            value.index += 1;
        }
        // A default value reads the receiver as `this`, which is now the first parameter.
        if let Some(symbol) = self.dispatch_receiver_symbol.take() {
            self.values.insert(
                symbol,
                ParameterValue {
                    index: 0,
                    stable_read: true,
                    erased: None,
                },
            );
        }
        self.params.insert(0, receiver);
        self.identities.insert(
            0,
            IrParameterIdentity::generated(
                crate::ir::IrGeneratedParameterRole::DelegateMethodReceiver,
                None,
            ),
        );
        self.defaults.insert(0, None);
        Some(self)
    }

    /// Whether `ty` is a formal this function declares `reified`.
    pub(super) fn is_reified(&self, ty: Ty) -> bool {
        self.type_parameters.is_reified(ty)
    }

    /// The formals this header bound for `function`'s own type parameters, with their bounds.
    pub(super) fn own_formals(
        &self,
        function: &KlibIrFunction,
    ) -> Vec<(crate::types::TyParamName, Vec<Ty>)> {
        function
            .type_parameters
            .iter()
            .filter_map(|parameter| {
                let formal = self.type_parameters.bound(&parameter.base.symbol)?;
                let TyKind::TyParam(name, _) = formal.kind() else {
                    return None;
                };
                let bounds = self.type_parameters.declared_bounds(name.as_str())?;
                Some((name, bounds.to_vec()))
            })
            .collect()
    }

    pub(super) fn suspends(&self) -> bool {
        self.suspend
    }

    pub(super) fn result(&self) -> Ty {
        self.ret
    }

    pub(super) fn value(&self, symbol: &KlibIrSymbol) -> Option<ParameterValue> {
        self.values.get(symbol).copied()
    }

    /// The value slot and published identity of the parameter `symbol`, when it is one.
    pub(super) fn parameter_identity(
        &self,
        symbol: &KlibIrSymbol,
    ) -> Option<(u32, &IrParameterIdentity)> {
        let value = self.value(symbol)?;
        let offset = self.parameter_count() - self.params.len();
        let index = usize::try_from(value.index).ok()?.checked_sub(offset)?;
        Some((value.index, self.identities.get(index)?))
    }

    /// How many value slots the parameters take; a body's local variables follow them.
    pub(super) fn parameter_count(&self) -> usize {
        self.params.len()
            + usize::from(self.receiver_slot.is_some() || self.value_receiver.is_some())
    }

    /// The declared type of the value in `slot`: the dispatch receiver of a member template or a
    /// value class member, then the parameters.
    pub(super) fn slot_type(&self, slot: u32) -> Ty {
        match (self.receiver_slot, self.value_receiver, slot) {
            (Some(receiver), _, 0) => Ty::obj_name(receiver),
            (None, Some(receiver), 0) => receiver,
            (Some(_), _, slot) | (None, Some(_), slot) => self.params[slot as usize - 1],
            (None, None, slot) => self.params[slot as usize],
        }
    }

    /// The classifier whose instance a member template's body reads as its dispatch receiver.
    pub(super) fn receiver_slot(&self) -> Option<TypeName> {
        self.receiver_slot
    }

    /// The receiver a value class member's body reads as `this`, value slot 0.
    pub(super) fn value_receiver(&self) -> Option<Ty> {
        self.value_receiver
    }

    /// Each parameter's serialized default, aligned with [`Self::params`].
    pub(super) fn defaults(&self) -> &[Option<KlibIrExprId>] {
        &self.defaults
    }

    pub(super) fn linked_signature(&self) -> (&[Ty], Ty, usize, bool, Option<Ty>) {
        (
            &self.params,
            self.ret,
            self.context_count,
            self.extension_receiver,
            self.dispatch_receiver,
        )
    }

    pub(super) fn singleton_extension_unread_receiver(&self) -> Option<Ty> {
        self.singleton_extension_unread_receiver
    }

    /// The type parameters the body may name.
    pub(super) fn type_parameters(&self) -> &KlibTypeParameters {
        &self.type_parameters
    }

    /// The declared parameter types, context parameters and extension receiver included.
    pub(super) fn params(&self) -> &[Ty] {
        &self.params
    }

    /// The source identity of each declared parameter, parallel to [`Self::params`].
    pub(super) fn identities(&self) -> &[crate::ir::IrParameterIdentity] {
        &self.identities
    }

    /// The declared result type.
    pub(super) fn ret(&self) -> Ty {
        self.ret
    }

    /// The position of the extension receiver among [`Self::params`], when there is one.
    pub(super) fn extension_receiver_index(&self) -> Option<usize> {
        self.extension_receiver.then_some(self.context_count)
    }

    /// `ty` with each declared type parameter replaced by its erasure: the type an erased body
    /// uses for it. `ty` itself for a body that names its type parameters.
    pub(super) fn erased(&self, ty: Ty) -> Ty {
        if self.erasures.is_empty() {
            return ty;
        }
        crate::types::ty_subst(ty, &self.erasures)
    }

    /// Whether the body returns the erasure of a declared result that names a type parameter.
    pub(super) fn erases_result(&self) -> bool {
        self.erased_result.is_some_and(|erased| erased != self.ret)
    }

    /// The type the body's own returns carry.
    pub(super) fn body_result(&self) -> Ty {
        self.erased_result.unwrap_or(self.ret)
    }
}

/// The role a serialized parameter list gives each position.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SerializedRole {
    Context,
    ExtensionReceiver,
    Value,
}

/// The declaration of the serialized function `function`, cross-checked against `selected`, the
/// provider record of the same identity, when there is one.
pub(super) fn function_header(
    selected: Option<KlibBodyCallable<'_>>,
    arena: &KlibIrArena,
    function: &KlibIrFunction,
) -> Result<FunctionHeader, KlibBodyDeclineReason> {
    function_header_with_emitted_dispatch(selected, None, arena, function)
}

/// The declaration of `function`, the prepared-inline copy of `selected` that a call expands
/// from, whose `i`th type parameter is the semantic type parameter `formals[i]` of the provider
/// record. Kotlin serializes the copy with its type parameters erased and its extension receiver as
/// a leading value parameter. The header is the selected declaration; each serialized parameter
/// and the result must be either its selected type or that type's erasure, which the body then
/// reads at. A function-typed parameter is read at its selected type, and its invocations convert
/// the erased operands instead.
///
/// A member of a generic class is copied out of its class, so the copy erases the class's type
/// parameters as well: its dispatch receiver is the class applied to their erasures.
pub(super) fn prepared_inline_header(
    selected: KlibBodyCallable<'_>,
    formals: &[Ty],
    classifiers: &dyn crate::symbol_source::SymbolSource,
    main_bodies: &KlibDeclarationBodies,
    arena: &KlibIrArena,
    function: &KlibIrFunction,
) -> Result<FunctionHeader, KlibBodyDeclineReason> {
    validate_selected_function_modifiers(Some(selected), function, false)?;
    if function.base.symbol.kind != KlibIrSymbolKind::Function {
        return Err(mismatch(
            "the serialized declaration's symbol is not a function".to_owned(),
        ));
    }
    if function.constructor {
        return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
            "a constructor",
        ));
    }
    if function.companion_extension_class.is_some() {
        return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
            "a companion extension",
        ));
    }
    let compiled = compiled_function_header(selected, main_bodies)?;
    let declared = compiled
        .as_ref()
        .map_or_else(|| selected.params(), FunctionHeader::params);
    let mut identities = selected.parameter_identities().to_vec();
    if let Some(compiled) = selected.compiled_parameters() {
        identities.extend(compiled.appended_identities());
    }
    // Kotlin's prepared copy of a member declares the dispatch receiver as its leading value
    // parameter, ahead of the selected declaration's parameters; a copy may instead keep it in
    // its own slot.
    let flattened_dispatch = selected.is_member()
        && function.dispatch_receiver.is_none()
        && function.context_parameters.is_empty()
        && function.extension_receiver.is_none()
        && function.regular_parameters.len() == declared.len() + 1;
    let dispatch_receiver = if flattened_dispatch {
        function.regular_parameters.first()
    } else {
        function.dispatch_receiver.as_ref()
    };
    vararg_parameters::reject_dispatch_marker(dispatch_receiver)?;
    match (dispatch_receiver.is_some(), selected.is_member()) {
        (true, true) => {}
        (false, false) if selected.is_top_level() => {}
        (false, false) => {
            return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
                "a declaration neither top-level nor a member",
            ))
        }
        _ => {
            return Err(mismatch(
                "the serialized dispatch receiver disagrees with the selected declaration"
                    .to_owned(),
            ))
        }
    }
    if selected.name() != function.name {
        return Err(mismatch(format!(
            "the declaration is `{}` serialized and `{}` selected",
            function.name,
            selected.name()
        )));
    }
    if formals.len() != function.type_parameters.len() {
        return Err(mismatch(format!(
            "{} serialized type parameters, {} selected",
            function.type_parameters.len(),
            formals.len()
        )));
    }
    let mut type_parameters = KlibTypeParameters::default();
    let mut erasures = HashMap::default();
    let class_formals = selected
        .class_contract()
        .map_or(&[][..], |class| &*class.parameters.formals);
    for formal in class_formals {
        let TyKind::TyParam(name, bound) = formal.kind() else {
            return Err(mismatch(format!(
                "a class type parameter is selected as {formal:?}"
            )));
        };
        let Some(erasure) = erased_upper_bound(classifiers, &[bound])? else {
            return Err(mismatch(format!(
                "a class type parameter bounded by {bound:?} has no class erasure"
            )));
        };
        if erasures.insert(name.as_str().to_owned(), erasure).is_some() {
            return Err(mismatch(
                "a class repeats a type parameter identity".to_owned(),
            ));
        }
    }
    let declared_bounds = selected
        .generic_signature()
        .map(|signature| &signature.formal_bounds);
    for (index, (parameter, formal)) in function.type_parameters.iter().zip(formals).enumerate() {
        let TyKind::TyParam(name, bound) = formal.kind() else {
            return Err(mismatch(format!(
                "the type parameter `{}` is selected as {formal:?}",
                parameter.name
            )));
        };
        if parameter.base.symbol.kind != KlibIrSymbolKind::TypeParameter
            || !type_parameters.bind(&parameter.base.symbol, *formal)
        {
            return Err(mismatch(format!(
                "the type parameter `{}` has no identity of its own",
                parameter.name
            )));
        }
        if parameter.is_reified() {
            type_parameters.mark_reified(*formal);
        }
        // The copy names this parameter by its erasure: the class of its first class bound, or
        // else of its first bound, star-projected.
        let bounds = match declared_bounds.and_then(|bounds| bounds.get(index)) {
            Some(bounds) => bounds.as_slice(),
            None => std::slice::from_ref(&bound),
        };
        let Some(erasure) = erased_upper_bound(classifiers, bounds)? else {
            return Err(mismatch(format!(
                "the type parameter `{}` bounded by {bound:?} has no class erasure",
                parameter.name
            )));
        };
        // A reified parameter is not erased: the copy keeps it, so a call site can bind it. It
        // maps to itself, since a substitution would otherwise replace an unbound parameter by
        // its bound.
        let kept = if parameter.is_reified() {
            *formal
        } else {
            erasure
        };
        if erasures.insert(name.as_str().to_owned(), kept).is_some() {
            return Err(mismatch(format!(
                "the type parameter `{}` repeats a class type parameter's identity",
                parameter.name
            )));
        }
    }
    // The extension receiver is serialized either in its own slot or as the leading value
    // parameter; both orders follow the selected declaration's.
    if let Some(signature) = selected.generic_signature() {
        if signature.formal_bounds.len() != formals.len() {
            return Err(mismatch(
                "the prepared template has non-parallel declared bounds".to_owned(),
            ));
        }
        for (formal, bounds) in formals.iter().zip(&signature.formal_bounds) {
            if !type_parameters.record_bounds(*formal, bounds.clone()) {
                return Err(mismatch(
                    "a prepared template repeats a formal identity".to_owned(),
                ));
            }
        }
    }
    let regular = &function.regular_parameters[usize::from(flattened_dispatch)..];
    let serialized = function
        .context_parameters
        .iter()
        .chain(&function.extension_receiver)
        .chain(regular)
        .collect::<Vec<_>>();
    if serialized.len() != declared.len() || identities.len() != declared.len() {
        return Err(mismatch(format!(
            "{} serialized parameters, {} selected parameters with {} identities",
            serialized.len(),
            declared.len(),
            identities.len()
        )));
    }
    // Kotlin 2.4 declares every parameter of a prepared copy a regular one, in the declaration's
    // order: its context parameters lead the serialized list either way.
    if !function.context_parameters.is_empty()
        && function.context_parameters.len() != selected.context_count()
    {
        return Err(mismatch(format!(
            "{} serialized context parameters, {} selected",
            function.context_parameters.len(),
            selected.context_count()
        )));
    }
    let read_type = |serialized: KlibIrTypeId, declared: Ty| -> Result<Option<Ty>, _> {
        let read = semantic_type(arena, &type_parameters, serialized)?;
        let erased = crate::types::ty_subst(declared, &erasures);
        match read {
            read if read == declared => Ok(None),
            read if read == erased => Ok(Some(read)),
            // The erasure also drops a function type's use-site annotations, which mark its
            // context parameters and receiver: the copy keeps the plain function class.
            read if read == plain_function_type(erased) => Ok(Some(read)),
            read => Err(mismatch(format!(
                "{read:?} is serialized for the selected {declared:?}"
            ))),
        }
    };
    let mut values = HashMap::default();
    // A member's body reads its dispatch receiver in the slot ahead of the parameters. Its type
    // names the selected classifier, applied to the erasures of its class's type parameters.
    let receiver_slot = match dispatch_receiver {
        Some(receiver) => {
            let TyKind::Obj(classifier, arguments) =
                semantic_type(arena, &type_parameters, receiver.ty)?.kind()
            else {
                return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
                    "a dispatch receiver of a non-class type",
                ));
            };
            let erased_formals = class_formals
                .iter()
                .map(|formal| crate::types::ty_subst(*formal, &erasures))
                .collect::<Vec<_>>();
            if arguments[..] != erased_formals[..] {
                return Err(mismatch(format!(
                    "the dispatch receiver applies {arguments:?} to its class, whose type parameters erase to {erased_formals:?}"
                )));
            }
            // Metadata is authoritative for the member's owner: the copy must be its member.
            if selected.declaration_owner()
                != Some(crate::types::SemanticCallableOwner::Classifier(classifier))
            {
                return Err(mismatch(format!(
                    "a prepared inline copy is a member of {classifier:?}, selected as one of {:?}",
                    selected.declaration_owner()
                )));
            }
            values.insert(
                receiver.base.symbol.clone(),
                ParameterValue {
                    index: 0,
                    stable_read: true,
                    erased: None,
                },
            );
            Some(classifier)
        }
        None => None,
    };
    let first_slot = u32::from(receiver_slot.is_some());
    let first_regular =
        function.context_parameters.len() + usize::from(function.extension_receiver.is_some());
    let mut defaults = Vec::with_capacity(serialized.len());
    let mut extension_receiver = false;
    let mut varargs = vararg_parameters::VarargParameters::default();
    for (index, ((parameter, &ty), identity)) in
        serialized.iter().zip(declared).zip(&identities).enumerate()
    {
        if let ResolvedParameterIdentity::ProducerValue(name) = identity {
            if index < first_regular {
                return Err(mismatch(
                    "a prepared copy places an appended parameter outside its regular value slots"
                        .to_owned(),
                ));
            }
            if parameter.base.symbol.kind != KlibIrSymbolKind::ValueParameter
                || parameter.name != name.as_ref()
            {
                return Err(mismatch(
                    "a prepared copy changes an appended parameter's identity".to_owned(),
                ));
            }
        }
        if let Some(element) = parameter.vararg_element_type {
            varargs.record(
                index,
                matches!(
                    identity,
                    ResolvedParameterIdentity::Source(_)
                        | ResolvedParameterIdentity::Unnamed { .. }
                ) && parameter.base.symbol.kind == KlibIrSymbolKind::ValueParameter,
                semantic_type(arena, &type_parameters, parameter.ty)?,
                semantic_type(arena, &type_parameters, element)?,
            )?;
        }
        defaults.push(parameter.default_value);
        let receiver = matches!(identity, ResolvedParameterIdentity::ExtensionReceiver);
        if receiver && index != selected.context_count() {
            return Err(mismatch(format!(
                "the extension receiver is selected at parameter {index}"
            )));
        }
        extension_receiver |= receiver;
        let erased = read_type(parameter.ty, ty)?.filter(|_| !ty.is_fun());
        let index = u32::try_from(index).expect("a parameter list fits u32") + first_slot;
        let value = ParameterValue {
            index,
            stable_read: true,
            erased,
        };
        if values
            .insert(parameter.base.symbol.clone(), value)
            .is_some()
        {
            return Err(mismatch(format!(
                "parameter {index} repeats another serialized parameter's identity"
            )));
        }
    }
    varargs.authenticate(Some(selected), false)?;
    let erased_result = read_type(function.return_type, selected.ret())?;
    Ok(FunctionHeader {
        name: function.name.clone(),
        params: declared.to_vec(),
        ret: selected.ret(),
        identities: identities
            .iter()
            .map(IrParameterIdentity::resolved)
            .collect(),
        context_count: selected.context_count(),
        suspend: function.base.flags & crate::metadata::function_flags::IS_SUSPEND != 0,
        extension_receiver,
        dispatch_receiver: None,
        dispatch_receiver_symbol: None,
        receiver_slot,
        value_receiver: None,
        singleton_extension_unread_receiver: None,
        values,
        defaults,
        type_parameters,
        erasures,
        erased_result,
    })
}

/// Authenticate the main serialized declaration before comparing a prepared copy with its ABI.
/// A prepared copy is indexed by the exact public producer identity, but its own symbol and types
/// can be private and erased. The main entry is where the provider's raw ABI proof applies.
pub(super) fn compiled_function_header(
    selected: KlibBodyCallable<'_>,
    bodies: &KlibDeclarationBodies,
) -> Result<Option<FunctionHeader>, KlibBodyDeclineReason> {
    if selected.compiled_parameters().is_none() {
        return Ok(None);
    }
    if selected.is_member() {
        let class = super::class_headers::authenticate(selected, bodies)?;
        super::class_headers::authenticate_receiver(class.contract, class.arena, class.function)?;
        return raw_function_header_with_class(
            Some(selected),
            HeaderPurpose::External,
            class.arena,
            class.function,
            class.types,
        )
        .map(Some);
    }
    let (arena, function) = bodies.function(selected.identity()).ok_or_else(|| {
        mismatch("the compiled function has no main serialized declaration".to_owned())
    })?;
    raw_function_header(Some(selected), HeaderPurpose::External, arena, function).map(Some)
}

/// The erasure kotlinc's prepared copy gives a type parameter with the declared `bounds`, each
/// classifier's kind read from the calling compilation's declaration records.
fn erased_upper_bound(
    classifiers: &dyn crate::symbol_source::SymbolSource,
    bounds: &[Ty],
) -> Result<Option<Ty>, KlibBodyDeclineReason> {
    let flagged = bounds
        .iter()
        .map(|&bound| {
            let is_interface = match bound.non_null().obj_parts() {
                Some((class, _)) => classifiers
                    .classifier(class)
                    .ok_or_else(|| {
                        mismatch(format!(
                            "the type-parameter bound {bound:?} is not a selected classifier"
                        ))
                    })?
                    .is_interface(),
                None => false,
            };
            Ok((bound, is_interface))
        })
        .collect::<Result<Vec<_>, KlibBodyDeclineReason>>()?;
    Ok(crate::ir::erased_upper_bound(&flagged))
}

/// Cross-check a header linked to an earlier support unit. That unit's selected singleton is part
/// of the frozen semantic contract even when this source module did not itself select the member.
pub(super) fn function_header_with_emitted_dispatch(
    selected: Option<KlibBodyCallable<'_>>,
    emitted_singleton_dispatch: Option<Ty>,
    arena: &KlibIrArena,
    function: &KlibIrFunction,
) -> Result<FunctionHeader, KlibBodyDeclineReason> {
    raw_function_header(
        selected,
        HeaderPurpose::Body(emitted_singleton_dispatch),
        arena,
        function,
    )
}

/// An external call retains its declaration's dispatch operand. It does not emit the raw body,
/// so the receiver-erasure/body-read constraints of support function emission do not apply.
#[derive(Clone, Copy)]
pub(super) enum HeaderPurpose {
    Body(Option<Ty>),
    External,
    /// The body of a private member of the materialized class `TypeName`, which no provider records. A
    /// private member is called only from its class, so the calling member's authenticated class
    /// is its class ([`super::class_headers::authenticate_private_member`] proves the raw header
    /// against it first), and it is emitted as that class's other members are.
    PrivateClassMember(TypeName, crate::types::Visibility),
}

pub(super) fn raw_function_header(
    selected: Option<KlibBodyCallable<'_>>,
    purpose: HeaderPurpose,
    arena: &KlibIrArena,
    function: &KlibIrFunction,
) -> Result<FunctionHeader, KlibBodyDeclineReason> {
    raw_function_header_with_class(
        selected,
        purpose,
        arena,
        function,
        KlibTypeParameters::default(),
    )
}

/// The header of `selected`'s serialized declaration `function`. When `class_bodies` is
/// given, a member is read through its class: the class is authenticated, the raw dispatch
/// receiver is proved against it, and the member header binds that class's type parameters.
/// Semantic conversion interns the receiver's class path, so the proof comes first. A
/// singleton edge carries the class it dispatches to, so the same proof selects that edge.
/// A top-level callable, or a member whose caller has no class bodies, keeps `function`.
pub(super) fn selected_function_header(
    selected: KlibBodyCallable<'_>,
    purpose: HeaderPurpose,
    arena: &KlibIrArena,
    function: &KlibIrFunction,
    class_bodies: Option<&crate::klib_libraries::KlibDeclarationBodies>,
) -> Result<FunctionHeader, KlibBodyDeclineReason> {
    match class_bodies.filter(|_| selected.is_member()) {
        Some(bodies) => super::class_headers::authenticate(selected, bodies).and_then(|class| {
            super::class_headers::authenticate_receiver(
                class.contract,
                class.arena,
                class.function,
            )?;
            raw_function_header_with_class(
                Some(selected),
                purpose,
                class.arena,
                class.function,
                class.types,
            )
        }),
        None => raw_function_header(Some(selected), purpose, arena, function),
    }
}

pub(super) fn raw_function_header_with_class(
    selected: Option<KlibBodyCallable<'_>>,
    purpose: HeaderPurpose,
    arena: &KlibIrArena,
    function: &KlibIrFunction,
    class_parameters: KlibTypeParameters,
) -> Result<FunctionHeader, KlibBodyDeclineReason> {
    checked_raw_function_header(selected, purpose, arena, function, class_parameters, false)
}

/// A bodyless method of an exact external class inherits the class's external status.
/// Kotlin metadata can omit the member bit even when the producer wrote it on the IR function.
pub(super) fn external_class_method_header(
    selected: KlibBodyCallable<'_>,
    member: &super::class_headers::ClassMemberHeader<'_, '_>,
) -> Result<FunctionHeader, KlibBodyDeclineReason> {
    super::class_headers::authenticate_external_classifier(member.contract, member.class)?;
    super::class_headers::authenticate_receiver(member.contract, member.arena, member.function)?;
    if member.function.body.is_some() {
        return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
            "an external class method with its own implementation",
        ));
    }
    checked_raw_function_header(
        Some(selected),
        HeaderPurpose::External,
        member.arena,
        member.function,
        member.types.clone(),
        true,
    )
}

fn checked_raw_function_header(
    selected: Option<KlibBodyCallable<'_>>,
    purpose: HeaderPurpose,
    arena: &KlibIrArena,
    function: &KlibIrFunction,
    class_parameters: KlibTypeParameters,
    inherits_external_status: bool,
) -> Result<FunctionHeader, KlibBodyDeclineReason> {
    if function.base.symbol.kind != KlibIrSymbolKind::Function {
        return Err(mismatch(
            "the serialized declaration's symbol is not a function".to_owned(),
        ));
    }
    if function.constructor {
        return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
            "a constructor",
        ));
    }
    validate_selected_function_modifiers(selected, function, inherits_external_status)?;
    let type_parameters =
        declared_type_parameters::bind(selected, purpose, arena, function, class_parameters)?;
    header(selected, purpose, type_parameters, arena, function)
}

/// Authenticate serialized function flags against the exact selected declaration for both raw
/// bodies and prepared inline copies. Prepared suspend templates use the latter path too.
fn validate_selected_function_modifiers(
    selected: Option<KlibBodyCallable<'_>>,
    function: &KlibIrFunction,
    inherits_external_status: bool,
) -> Result<(), KlibBodyDeclineReason> {
    if let Some(modifiers) = selected.and_then(KlibBodyCallable::declaration_modifiers) {
        // Serialized FunctionFlags reuse the function declaration prefix; accessor metadata has a
        // different layout and has already been normalized by its provider.
        use crate::metadata::function_flags;
        let flags = function.base.flags;
        let metadata_external = modifiers.is_external || inherits_external_status;
        let serialized_external =
            flags & function_flags::IS_EXTERNAL != 0 || inherits_external_status;
        if modifiers.is_inline != (flags & function_flags::IS_INLINE != 0)
            || modifiers.is_suspend != (flags & function_flags::IS_SUSPEND != 0)
            || metadata_external != serialized_external
            || modifiers.modality != crate::metadata::semantic::declaration_modality(flags)
        {
            return Err(mismatch(
                "the serialized function modifiers disagree with its selected declaration"
                    .to_owned(),
            ));
        }
    }
    Ok(())
}

fn header(
    selected: Option<KlibBodyCallable<'_>>,
    purpose: HeaderPurpose,
    type_parameters: KlibTypeParameters,
    arena: &KlibIrArena,
    function: &KlibIrFunction,
) -> Result<FunctionHeader, KlibBodyDeclineReason> {
    let types = &type_parameters;
    vararg_parameters::reject_dispatch_marker(function.dispatch_receiver.as_ref())?;
    let emitted_singleton_dispatch = match purpose {
        HeaderPurpose::Body(singleton) => singleton,
        HeaderPurpose::External | HeaderPurpose::PrivateClassMember(..) => None,
    };
    let private_member_class = match purpose {
        HeaderPurpose::PrivateClassMember(class, class_visibility) => {
            let unpublished = super::class_headers::is_unpublished(
                crate::metadata::semantic::declaration_visibility(function.base.flags),
                class_visibility,
            );
            if selected.is_some() || !unpublished {
                return Err(mismatch(
                    "a class member without a provider record is neither private nor internal"
                        .to_owned(),
                ));
            }
            Some(class)
        }
        _ => None,
    };
    // Validate the producer's qualified marker even for a header-only transitive callee. Such a
    // callee can be exported with its unread-receiver effect and selected by a later source
    // module, so deferring validation until a provider selection is present would publish an
    // effect from malformed metadata.
    let companion_extension_classifier = companion_extension_classifier(function)?;
    if let Some(classifier) = companion_extension_classifier {
        let Some(receiver) = function.extension_receiver.as_ref() else {
            return Err(mismatch(
                "the serialized companion extension marker has no extension receiver".to_owned(),
            ));
        };
        if semantic_type(arena, types, receiver.ty)? != Ty::obj_name(classifier) {
            return Err(mismatch(
                "the serialized companion extension classifier disagrees with its receiver"
                    .to_owned(),
            ));
        }
    }
    // The dispatch receiver of a value class member whose body reads it, and its type.
    let mut value_receiver = None;
    let dispatch_receiver = if matches!(purpose, HeaderPurpose::External) {
        let receiver = function
            .dispatch_receiver
            .as_ref()
            .map(|receiver| semantic_type(arena, types, receiver.ty))
            .transpose()?;
        if let Some(selected) = selected {
            match (receiver, selected.is_member(), selected.declaration_owner()) {
                (
                    Some(receiver),
                    true,
                    Some(crate::types::SemanticCallableOwner::Classifier(owner)),
                ) if receiver.kotlin_class_internal() == Some(owner) => {}
                (None, false, _) if selected.is_top_level() => {}
                _ => return Err(mismatch(
                    "the external dispatch receiver disagrees with its selected declaration owner"
                        .to_owned(),
                )),
            }
        }
        receiver
    } else {
        match (function.dispatch_receiver.as_ref(), selected) {
            (None, Some(selected)) if !selected.is_top_level() => {
                return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
                    "a dispatch receiver",
                ));
            }
            (None, _) if emitted_singleton_dispatch.is_some() => {
                return Err(mismatch(
                    "the emitted singleton contract has no serialized dispatch receiver".to_owned(),
                ));
            }
            (Some(_), Some(selected)) if !selected.is_member() => {
                return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
                    "a dispatch receiver",
                ));
            }
            (Some(receiver), None) if private_member_class.is_some() => {
                let serialized = semantic_type(arena, types, receiver.ty)?;
                if serialized.kotlin_class_internal() != private_member_class {
                    return Err(mismatch(
                        "a private class member's receiver is not its calling class".to_owned(),
                    ));
                }
                value_receiver = Some((&receiver.base.symbol, serialized));
                Some(serialized)
            }
            (None, None) if private_member_class.is_some() => {
                return Err(mismatch(
                    "a private class member has no dispatch receiver".to_owned(),
                ));
            }
            (Some(_), None) if emitted_singleton_dispatch.is_none() => {
                return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
                    "a dispatch receiver",
                ));
            }
            (Some(receiver), Some(selected))
                if selected
                    .class_contract()
                    .is_some_and(crate::libraries::KlibBodyClassContract::emits_members) =>
            {
                // A member of a class the unit materializes dispatches statically and is emitted
                // as a member of its class, whose `this` is the instance it is called on. Semantic
                // conversion interns the class path, so the raw receiver proves the exact class
                // identity first.
                let class = selected
                    .class_contract()
                    .expect("the guard selected a materialized class member");
                super::class_headers::authenticate_receiver(class, arena, function)?;
                let serialized = semantic_type(arena, types, receiver.ty)?;
                if selected.declaration_owner()
                    != serialized
                        .kotlin_class_internal()
                        .map(crate::types::SemanticCallableOwner::Classifier)
                {
                    return Err(mismatch(
                        "a class member's receiver is not its declaring class".to_owned(),
                    ));
                }
                value_receiver = Some((&receiver.base.symbol, serialized));
                Some(serialized)
            }
            (Some(receiver), Some(selected))
                if selected.class_contract().is_some_and(|class| {
                    class.emits_receiver_members() || class.emits_default_members()
                }) =>
            {
                // A builtin type's member is a function of its receiver value, which its body
                // reads as the value the target carries; an interface's default body is a
                // function of the implementing instance, typed as the interface.
                let serialized = semantic_type(arena, types, receiver.ty)?;
                if selected.declaration_owner()
                    != serialized
                        .kotlin_class_internal()
                        .map(crate::types::SemanticCallableOwner::Classifier)
                {
                    return Err(mismatch(
                        "a builtin type member's receiver is not its declaring type".to_owned(),
                    ));
                }
                value_receiver = Some((&receiver.base.symbol, serialized));
                Some(serialized)
            }
            (Some(receiver), selected) => {
                // A member body can be emitted with an erased dispatch slot only when its serialized
                // body never observes that slot. The backend still accepts a source edge only when its
                // exact dispatch expression is the provider-selected singleton; ordinary instances,
                // inherited fake overrides, and bodies which read `this` remain unsupported.
                if arena.body_reads_value(function, &receiver.base.symbol) {
                    return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
                        "a used dispatch receiver",
                    ));
                }
                let serialized = semantic_type(arena, types, receiver.ty)?;
                let selected_singleton = selected.and_then(|selected| {
                    selected
                        .is_member()
                        .then(|| selected.singleton_dispatch())
                        .flatten()
                });
                if let (Some(selected), Some(emitted)) =
                    (selected_singleton, emitted_singleton_dispatch)
                {
                    if selected != emitted {
                        return Err(mismatch(
                            "the selected and emitted singleton dispatch receivers disagree"
                                .to_owned(),
                        ));
                    }
                }
                let expected = selected_singleton.or(emitted_singleton_dispatch);
                if expected != Some(serialized) {
                    return Err(mismatch(
                    "the serialized dispatch receiver disagrees with the selected or emitted singleton"
                        .to_owned(),
                ));
                }
                Some(serialized)
            }
            (None, _) => None,
        }
    };
    let serialized = function
        .context_parameters
        .iter()
        .map(|parameter| (SerializedRole::Context, parameter))
        .chain(
            function
                .extension_receiver
                .iter()
                .map(|parameter| (SerializedRole::ExtensionReceiver, parameter)),
        )
        .chain(
            function
                .regular_parameters
                .iter()
                .map(|parameter| (SerializedRole::Value, parameter)),
        )
        .collect::<Vec<_>>();
    let compiled = selected.and_then(|selected| {
        let compiled = selected.compiled_parameters()?;
        Some((selected.signature(), compiled))
    });
    let declared_count = if let Some((signature, compiled)) = compiled {
        let exact_entry = matches!(
            (signature, &function.base.symbol.signature),
            (
                crate::libraries::KlibDeclarationSignature::Public(selected),
                KlibIrSignature::Public(serialized)
            ) if selected == serialized
        ) || matches!(
            (signature, &function.base.symbol.signature),
            (
                crate::libraries::KlibDeclarationSignature::Accessor(selected),
                KlibIrSignature::Accessor(serialized)
            ) if selected == serialized
        );
        if !exact_entry
            || !compiled.authenticates(arena, serialized.iter().map(|(_, parameter)| *parameter))
        {
            return Err(mismatch(
                "the serialized parameters disagree with the provider's compiled entry".to_owned(),
            ));
        }
        if !compiled.authenticates_result(arena, function) {
            return Err(mismatch(
                "the serialized result disagrees with the provider's compiled entry".to_owned(),
            ));
        }
        compiled.declared_count()
    } else {
        serialized.len()
    };
    // A support body which never reads its exact extension-receiver parameter can accept an inert
    // ABI value when the checked call's receiver is an exact singleton value. Ordinary receiver
    // expressions remain evaluated by the target. This covers both a serialized
    // classifier-associated marker and an ordinary extension on a companion object, as Wasm's
    // primitive `fromBits` declarations are encoded.
    let singleton_extension_unread_receiver = match function.extension_receiver.as_ref() {
        Some(receiver) if !arena.body_reads_value(function, &receiver.base.symbol) => {
            Some(semantic_type(arena, types, receiver.ty)?)
        }
        _ => None,
    };
    let mut params = Vec::with_capacity(serialized.len());
    let mut identities = Vec::with_capacity(serialized.len());
    let mut varargs = vararg_parameters::VarargParameters::default();
    for (index, (role, parameter)) in serialized.iter().enumerate() {
        let packed = semantic_type(arena, types, parameter.ty)?;
        if let Some(element) = parameter.vararg_element_type {
            varargs.record(
                index,
                *role == SerializedRole::Value
                    && parameter.base.symbol.kind == KlibIrSymbolKind::ValueParameter,
                packed,
                semantic_type(arena, types, element)?,
            )?;
        }
        params.push(packed);
        identities.push(serialized_identity(*role, function, parameter));
    }
    varargs.authenticate(selected, function.companion_extension_class.is_some())?;
    let ret = semantic_type(arena, types, function.return_type)?;
    identities.truncate(declared_count);
    let resolved = match selected {
        None => identities.into_iter().collect::<Option<Vec<_>>>().ok_or(
            KlibBodyDeclineReason::UnsupportedDeclaration(
                "a context parameter no selected declaration describes",
            ),
        )?,
        Some(selected) => cross_check(
            selected,
            function,
            companion_extension_classifier,
            &params[..declared_count],
            ret,
            identities,
        )?,
    };
    let mut values = HashMap::default();
    let mut identities = resolved
        .iter()
        .map(IrParameterIdentity::resolved)
        .collect::<Vec<_>>();
    if let Some((_, compiled)) = compiled {
        identities.extend(
            compiled
                .appended_identities()
                .map(|identity| IrParameterIdentity::resolved(&identity)),
        );
    }
    let first_parameter = match value_receiver {
        Some(_) if !function.context_parameters.is_empty() => {
            return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
                "a value class member with context parameters",
            ));
        }
        Some((symbol, _)) => {
            // The receiver is the member's `this`, value index 0, ahead of its parameters.
            values.insert(
                symbol.clone(),
                ParameterValue {
                    index: 0,
                    stable_read: true,
                    erased: None,
                },
            );
            1
        }
        None => 0,
    };
    for (index, (role, parameter)) in serialized.iter().enumerate() {
        let stable_read = match resolved.get(index) {
            Some(identity) => parameter_role(*role, identity).ok_or_else(|| {
                mismatch(format!(
                    "parameter {index} is a {role:?} parameter serialized and {identity:?} selected"
                ))
            })?,
            // These trailing value slots have the provider's generated identity.
            None => true,
        };
        let index = u32::try_from(index + first_parameter).expect("a parameter list fits u32");
        if values
            .insert(
                parameter.base.symbol.clone(),
                ParameterValue {
                    index,
                    stable_read,
                    erased: None,
                },
            )
            .is_some()
        {
            return Err(mismatch(format!(
                "parameter {index} repeats another serialized parameter's identity"
            )));
        }
    }
    Ok(FunctionHeader {
        name: function.name.clone(),
        params,
        ret,
        identities,
        context_count: function.context_parameters.len(),
        suspend: function.base.flags & crate::metadata::function_flags::IS_SUSPEND != 0,
        extension_receiver: function.extension_receiver.is_some(),
        dispatch_receiver,
        dispatch_receiver_symbol: matches!(purpose, HeaderPurpose::External)
            .then(|| {
                function
                    .dispatch_receiver
                    .as_ref()
                    .map(|receiver| receiver.base.symbol.clone())
            })
            .flatten(),
        receiver_slot: None,
        value_receiver: value_receiver.map(|(_, receiver)| receiver),
        singleton_extension_unread_receiver,
        values,
        defaults: serialized
            .iter()
            .map(|(_, parameter)| parameter.default_value)
            .collect(),
        type_parameters,
        erasures: HashMap::default(),
        erased_result: None,
    })
}

/// The identity a serialized parameter has by its role alone: an extension receiver is the
/// receiver, a value parameter its source name. The value of a compiler-generated property
/// setter declares no name, whatever placeholder the producer spells it with. A context
/// parameter's role among the context kinds (named, anonymous, legacy receiver) is recorded only
/// by a provider, so the header alone gives it none.
fn serialized_identity(
    role: SerializedRole,
    function: &KlibIrFunction,
    parameter: &KlibIrParameter,
) -> Option<ResolvedParameterIdentity> {
    match role {
        SerializedRole::Context => None,
        SerializedRole::ExtensionReceiver => Some(ResolvedParameterIdentity::ExtensionReceiver),
        SerializedRole::Value if generates_setter_value(function) => {
            Some(ResolvedParameterIdentity::setter_value(None))
        }
        SerializedRole::Value => Some(ResolvedParameterIdentity::Source(
            parameter.name.as_str().into(),
        )),
    }
}

/// The origin a producer records for a member a class delegates (`class C : I by d`).
const DELEGATED_MEMBER: &str = "DELEGATED_MEMBER";

/// Whether `function` is a property accessor the producer generated, whose value parameter
/// declares no name: a default accessor, or the accessor of a property a class delegates.
fn generates_setter_value(function: &KlibIrFunction) -> bool {
    function.base.origin == crate::klib_libraries::DEFAULT_PROPERTY_ACCESSOR
        || (function.base.origin == DELEGATED_MEMBER
            && matches!(function.base.symbol.signature, KlibIrSignature::Accessor(_)))
}

/// The parameter identities of `selected`, after checking that it describes the serialized
/// declaration: the same name, parameter list, parameter types and identities, and result.
fn cross_check(
    selected: KlibBodyCallable<'_>,
    function: &KlibIrFunction,
    marker: Option<crate::types::TypeName>,
    params: &[Ty],
    ret: Ty,
    serialized: Vec<Option<ResolvedParameterIdentity>>,
) -> Result<Vec<ResolvedParameterIdentity>, KlibBodyDeclineReason> {
    if selected.name() != function.name {
        return Err(mismatch(format!(
            "the declaration is `{}` serialized and `{}` selected",
            function.name,
            selected.name()
        )));
    }
    let companion_receiver = selected.companion_receiver();
    let expected_serialized = selected.params().len() + usize::from(companion_receiver.is_some());
    if params.len() != expected_serialized
        || selected.params().len() != selected.parameter_identities().len()
    {
        return Err(mismatch(format!(
            "{} serialized parameters, {} selected parameters with {} identities{}",
            params.len(),
            selected.params().len(),
            selected.parameter_identities().len(),
            if companion_receiver.is_some() {
                " plus a companion receiver"
            } else {
                ""
            }
        )));
    }
    if function.context_parameters.len() != selected.context_count() {
        return Err(mismatch(format!(
            "{} serialized context parameters, {} selected",
            function.context_parameters.len(),
            selected.context_count()
        )));
    }
    match (companion_receiver, marker) {
        (None, None) => {}
        (None, Some(_)) => {
            return Err(mismatch(
                "the serialized companion extension has no selected receiver contract".to_owned(),
            ));
        }
        (Some(_), None) => {
            return Err(mismatch(
                "the selected companion receiver has no serialized classifier marker".to_owned(),
            ));
        }
        (Some(receiver), Some(marker)) if marker != receiver.classifier() => {
            return Err(mismatch(
                "the serialized companion extension classifier disagrees with the selected one"
                    .to_owned(),
            ));
        }
        (Some(_), Some(_)) => {}
    }
    let receiver_index = companion_receiver.map(|_| selected.context_count());
    if let Some(receiver) = companion_receiver {
        if function.extension_receiver.is_none()
            || serialized.get(receiver_index.expect("a companion receiver has an index"))
                != Some(&Some(receiver.identity().clone()))
        {
            return Err(mismatch(
                "the serialized companion receiver is absent from its selected coordinate"
                    .to_owned(),
            ));
        }
    }
    let mut checked = Vec::with_capacity(params.len());
    for (index, (ty, identity)) in params.iter().zip(serialized).enumerate() {
        if receiver_index == Some(index) {
            checked.push(
                companion_receiver
                    .expect("a receiver coordinate has a contract")
                    .identity()
                    .clone(),
            );
            continue;
        }
        let selected_index = index - usize::from(receiver_index.is_some_and(|slot| index > slot));
        let chosen = &selected.params()[selected_index];
        if !selected
            .compiled_parameters()
            .is_some_and(|compiled| compiled.rewrites_parameter(index))
            && !same_type_ignoring_type_use_annotations(*ty, *chosen)
        {
            return Err(mismatch(format!(
                "parameter {index} is {ty:?} serialized and {chosen:?} selected"
            )));
        }
        let chosen = &selected.parameter_identities()[selected_index];
        if let Some(identity) = identity.filter(|identity| identity != chosen) {
            // The metadata of a setter whose visibility differs from its property's records the
            // value parameter under a placeholder name, though the producer generated the accessor
            // and its serialized declaration says the value has none. The declaration is the
            // authority on a generated accessor, so its unnamed value is the identity.
            if generates_setter_value(function)
                && identity == ResolvedParameterIdentity::setter_value(None)
                && matches!(chosen, ResolvedParameterIdentity::Source(_))
            {
                checked.push(identity);
                continue;
            }
            return Err(mismatch(format!(
                "parameter {index} is {identity:?} serialized and {chosen:?} selected"
            )));
        }
        checked.push(chosen.clone());
    }
    if !selected
        .compiled_parameters()
        .is_some_and(crate::libraries::KlibCompiledFunctionParameters::rewrites_result)
        && !same_type_ignoring_type_use_annotations(ret, selected.ret())
    {
        return Err(mismatch(format!(
            "the result is {ret:?} serialized and {:?} selected",
            selected.ret()
        )));
    }
    Ok(checked)
}

/// Whether a serialized type and a selected one are one type. A type-use annotation on a function
/// type (`@DisallowComposableCalls () -> T`) is written in the metadata, but an older producer
/// serializes the function type without it; the annotation is no part of the type's identity.
pub(super) fn same_type_ignoring_type_use_annotations(serialized: Ty, selected: Ty) -> bool {
    crate::types::ty_without_type_use_annotations(serialized)
        == crate::types::ty_without_type_use_annotations(selected)
}

/// The exact classifier carried by a serialized companion-extension marker. A malformed marker
/// is a disagreement with the selected provider contract, not a type the body may reinterpret.
fn companion_extension_classifier(
    function: &KlibIrFunction,
) -> Result<Option<crate::types::TypeName>, KlibBodyDeclineReason> {
    let Some(marker) = function.companion_extension_class.as_ref() else {
        return Ok(None);
    };
    if marker.kind != KlibIrSymbolKind::Class {
        return Err(mismatch(
            "the serialized companion extension marker is not a class".to_owned(),
        ));
    }
    let KlibIrSignature::Public(signature) = &marker.signature else {
        return Err(mismatch(
            "the serialized companion extension marker is not a public classifier".to_owned(),
        ));
    };
    if signature.member_id().is_some() || signature.declaration().is_empty() {
        return Err(mismatch(
            "the serialized companion extension marker has no classifier identity".to_owned(),
        ));
    }
    classifier_name(signature).map(Some).map_err(|_| {
        mismatch(
            "the serialized companion extension marker has an invalid classifier identity"
                .to_owned(),
        )
    })
}

/// Whether the selected identity has the serialized role, and if so whether a read of it is a
/// stable binding read.
fn parameter_role(role: SerializedRole, identity: &ResolvedParameterIdentity) -> Option<bool> {
    match (role, identity) {
        (
            SerializedRole::Context,
            ResolvedParameterIdentity::LegacyContextReceiver { .. }
            | ResolvedParameterIdentity::ContextValue { .. }
            | ResolvedParameterIdentity::AnonymousContextParameter { .. },
        )
        | (SerializedRole::ExtensionReceiver, ResolvedParameterIdentity::ExtensionReceiver)
        | (
            SerializedRole::Value,
            ResolvedParameterIdentity::Source(_)
            | ResolvedParameterIdentity::Unnamed { .. }
            | ResolvedParameterIdentity::PropertySetterValue,
        ) => Some(true),
        _ => None,
    }
}

/// The function class application `ty` is, without the annotations that mark its context
/// parameters and receiver; any other type unchanged.
pub(super) fn plain_function_type(ty: Ty) -> Ty {
    match ty.kind() {
        TyKind::Fun(signature) => Ty::fun_with_shape(
            signature.params.to_vec(),
            signature.ret,
            0,
            false,
            signature.suspend,
        )
        .with_function_kind(signature.kind),
        TyKind::Nullable(inner) => Ty::nullable(plain_function_type(inner)),
        _ => ty,
    }
}

/// Realize a bound declaration identity in a generated continuation's generic frame.
pub(super) fn continuation_type_parameter(
    types: &KlibTypeParameters,
    name: &str,
    is_interface: impl Fn(TypeName) -> Result<bool, KlibBodyDeclineReason>,
) -> Result<crate::ir::IrTypeParameter, KlibBodyDeclineReason> {
    let declared = types
        .declared_bounds(name)
        .ok_or_else(|| mismatch("a continuation formal has no declaration".to_owned()))?;
    let mut bounds = Vec::new();
    for &bound in declared {
        if bound == Ty::nullable(Ty::obj_name(crate::types::wk::any())) {
            continue;
        }
        let interface = match bound.non_null().kotlin_class_internal() {
            Some(classifier) => is_interface(classifier)?,
            None => false,
        };
        bounds.push((bound, interface));
    }
    let erased_upper_bound = crate::ir::erased_upper_bound(&bounds);
    Ok(crate::ir::IrTypeParameter {
        name: crate::types::type_parameter_source_name(name).to_owned(),
        semantic_name: name.to_owned(),
        bounds,
        variance: types.declared_variance(name),
        reified: false,
        captured_from_enclosing: false,
        erased_upper_bound,
    })
}

fn mismatch(detail: String) -> KlibBodyDeclineReason {
    KlibBodyDeclineReason::SignatureMismatch(detail)
}

/// Declare the function to `ir`, with the parameter facts checked FIR lowering publishes for a
/// top-level function. Its body is attached once lowered: a call cycle reaches the declaration
/// before its body exists.
/// The frame of a function the compiler adds to run part of a file's initialization: no receiver
/// or parameters, and a `Unit` result.
pub(super) fn initialization_header(name: &str) -> FunctionHeader {
    support_entry_header(name, Vec::new(), Vec::new(), Ty::Unit)
}

/// The frame of a compiler-generated support entry exported for cross-unit static access or file
/// initialization.
pub(super) fn support_entry_header(
    name: &str,
    params: Vec<Ty>,
    identities: Vec<IrParameterIdentity>,
    ret: Ty,
) -> FunctionHeader {
    FunctionHeader {
        name: name.to_owned(),
        params,
        ret,
        identities,
        context_count: 0,
        extension_receiver: false,
        suspend: false,
        dispatch_receiver: None,
        dispatch_receiver_symbol: None,
        receiver_slot: None,
        value_receiver: None,
        singleton_extension_unread_receiver: None,
        values: HashMap::default(),
        defaults: Vec::new(),
        type_parameters: KlibTypeParameters::default(),
        erasures: HashMap::default(),
        erased_result: None,
    }
}

pub(super) fn declare_function(ir: &mut IrFile, header: &FunctionHeader) -> FunId {
    let function = ir.add_fun(IrFunction {
        name: header.name.clone(),
        // A dependency declaration's parameters were checked where it was compiled; the
        // entry guards a backend adds are those of the module's own visible functions.
        param_checks: vec![None; header.params.len()],
        params: header.params.clone(),
        ret: header.ret,
        body: None,
        // A value class member keeps its receiver as `this`; the target represents it.
        is_static: header.value_receiver.is_none(),
        dispatch_receiver: header
            .value_receiver
            .and_then(|receiver| receiver.kotlin_class_internal()),
    });
    ir.facts_mut(function).source_name = Some(header.name.clone());
    ir.facts_mut(function).params = Some(FnParamInfo::identities(header.identities.clone()));
    // A materialized dependency method, including an abstract slot, has the same
    // continuation-passing signature as a source declaration. Inline templates retain their
    // membership so the inliner identifies calls to them as suspension points.
    if header.suspend {
        ir.suspend_funs.push(function);
    }
    if header.extension_receiver {
        ir.extension_receiver_fns.insert(function);
    }
    if header.context_count != 0 {
        ir.declared_parameters_mut(function).context_count = header.context_count;
    }
    if let Some(receiver) = header.singleton_extension_unread_receiver() {
        ir.singleton_extension_unread_receivers
            .insert(function, receiver);
    }
    function
}

/// Record the type parameters of the generic `function`, as checked FIR records a source
/// declaration's: the identities a call binds and the reified ones an inline target patches.
pub(super) fn sign_type_parameters(
    ir: &mut IrFile,
    function: FunId,
    declaration: &KlibIrFunction,
    header: &FunctionHeader,
    selected: Option<KlibBodyCallable<'_>>,
    is_interface: &mut dyn FnMut(TypeName) -> Result<bool, KlibBodyDeclineReason>,
) -> Result<(), KlibBodyDeclineReason> {
    // A declaration no provider records, a private one, binds the formals its own header mints
    // and writes which of them are reified in its own serialized type parameters.
    let (formals, reified) = match selected {
        Some(selected) => (
            selected.type_parameters().to_vec(),
            selected.reified_type_parameter_ordinals().to_vec(),
        ),
        None => {
            let mut formals = Vec::with_capacity(declaration.type_parameters.len());
            for serialized in &declaration.type_parameters {
                formals.push(
                    header
                        .type_parameters()
                        .bound(&serialized.base.symbol)
                        .ok_or_else(|| {
                            KlibBodyDeclineReason::SignatureMismatch(
                                "the generic function's header binds no formal for a type parameter"
                                    .to_owned(),
                            )
                        })?,
                );
            }
            let reified = (0..)
                .zip(&declaration.type_parameters)
                .filter(|(_, serialized)| serialized.is_reified())
                .map(|(ordinal, _)| ordinal)
                .collect();
            (formals, reified)
        }
    };
    if formals.len() != declaration.type_parameters.len()
        || reified
            .iter()
            .any(|&ordinal| ordinal as usize >= formals.len())
    {
        return Err(KlibBodyDeclineReason::SignatureMismatch(
            "the generic function's type parameters are not parallel to its selected formals"
                .to_owned(),
        ));
    }
    let mut type_params = Vec::with_capacity(formals.len());
    for (index, (formal, serialized)) in
        formals.iter().zip(&declaration.type_parameters).enumerate()
    {
        let TyKind::TyParam(semantic, _) = formal.kind() else {
            return Err(KlibBodyDeclineReason::SignatureMismatch(format!(
                "the type parameter `{}` is selected as {formal:?}",
                serialized.name
            )));
        };
        let mut bounds = Vec::new();
        for &bound in header
            .type_parameters()
            .declared_bounds(semantic.as_str())
            .unwrap_or_default()
        {
            // The implicit `Any?` bound is no declared constraint.
            if bound == Ty::nullable(Ty::obj("kotlin/Any")) {
                continue;
            }
            // A bound naming another type parameter names no classifier.
            let interface = match bound.non_null().kotlin_class_internal() {
                Some(classifier) => is_interface(classifier)?,
                None => false,
            };
            bounds.push((bound, interface));
        }
        let erased_upper_bound = crate::ir::erased_upper_bound(&bounds);
        type_params.push(crate::ir::IrTypeParameter {
            name: serialized.name.clone(),
            semantic_name: semantic.as_str().to_owned(),
            bounds,
            // Kotlin declares no variance on a function's type parameter.
            variance: crate::types::TypeVariance::Invariant,
            reified: reified.contains(&(index as u32)),
            captured_from_enclosing: false,
            erased_upper_bound,
        });
    }
    let declared = &ir.functions[function as usize];
    let signature = crate::ir::IrGenericSig {
        type_params,
        params: declared.params.clone(),
        ret: Some(declared.ret),
        supers: Vec::new(),
    };
    ir.signatures.insert(function, signature);
    Ok(())
}
