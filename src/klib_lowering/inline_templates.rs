//! Inline dependency functions as call-site templates.
//!
//! A call of an inline dependency function is expanded where it is made, as a call of a
//! same-module inline function is: common lowering copies the function's checked body into the
//! caller, splicing each lambda argument into its invocations. A KLIB serializes that body, so it
//! is lowered here into the calling file's common IR as an inline-only template function: the
//! same IR checked FIR lowering produces for an equivalent source inline function, with the
//! parameter facts it publishes (identities and each parameter's inline expansion mode). The
//! selected provider record describes the function, including the semantic type parameters its
//! types name; the serialized header must agree with it, and each serialized type parameter is
//! that record's. A template is never a target function itself: a call it makes of an ordinary
//! dependency function is the same external call a source call of that function is, through the
//! identity the calling compilation's provider gives the exact serialized callee, a member's with
//! its dispatch receiver, which the target dispatches as it dispatches that source call. A call of
//! another inline function uses the target's authenticated operation or expands the selected
//! declaration. A declined template leaves the file as it was.

use super::body_lowering::{
    publish_parameter_defaults, BodyLowering, CallLinker, LinkedAccessorCall,
    LinkedCallableReference, LinkedCallee, LinkedConstructor, LoweredFunction,
};
use super::decline::{KlibBodyDecline, KlibBodyDeclineReason};
use super::function_lowering::function_header;
use super::function_lowering::{
    declare_function, prepared_inline_header, selected_function_header, FunctionHeader,
    HeaderPurpose,
};
use super::ir_builtins::IrBuiltinOperators;
use super::klib_types::{member_owner, semantic_type, KlibTypeParameters};
use super::lowering_checkpoint::LoweringCheckpoint;
use crate::fir::ExternalCallableId;
use crate::fx_hash::{HashMap, HashSet};
use crate::ir::{Callee, FunId, IrFile};
use crate::klib_libraries::{
    KlibDeclarationBodies, KlibReferenceBinding, KlibReferenceBindings, KlibReferenceDispatch,
    KlibReferenceOrigin,
};
use crate::libraries::{
    ExternalCallableKind, ExternalCallableRealization, KlibBodyCallable, KlibDeclarationSignature,
    KlibDependencyCallable,
};
use crate::metadata::id_signature::{KlibAccessorIdSignature, KlibPublicIdSignature};
use crate::metadata::klib_ir::tree::KlibIrBody;
use crate::types::SemanticCallableOwner;
use crate::types::{InlineExpansionMode, InlineParameterModifier, Ty, TyKind};

/// An inline dependency function's template in a file.
#[derive(Clone, Debug)]
pub struct KlibInlineTemplate {
    /// The inline-only function holding the template.
    pub function: FunId,
    /// The semantic identities of the function's type parameters, in declaration order.
    pub type_parameters: Vec<crate::types::TyParamName>,
    /// The semantic identities of the type parameters of a member's generic class, in
    /// declaration order: a call binds them from its dispatch receiver's type arguments.
    pub class_type_parameters: Vec<crate::types::TyParamName>,
}

/// The functions a template's body may call.
#[derive(Clone, Copy)]
pub struct TemplateCallees<'a> {
    /// The ordinary serialized declarations of the loaded KLIBs, which resolve each call's
    /// producer and describe its callee.
    pub declarations: &'a KlibDeclarationBodies,
    /// Already normalized reference identities. Template lowering performs no hierarchy lookup.
    pub references: &'a KlibReferenceBindings,
    /// The calling compilation's normalized declaration records, used to authenticate exact
    /// serialized references and validate classifier forms.
    pub source: &'a dyn crate::symbol_source::SymbolSource,
    /// Checker-frozen hierarchy for the selected inline body and its reachable callees. Required
    /// so template type checks cannot fall back to provider queries.
    pub(crate) dependency_facts: &'a crate::ir::CheckedKlibDependencyFacts,
    /// Whether the compiler, not its body, gives a dependency callable its meaning: an intrinsic,
    /// or a declaration a compiler plugin replaces. A template keeps such a call as a call, even
    /// of an inline callable, as a source call keeps it.
    pub compiler_implemented: &'a dyn Fn(crate::fir::ExternalCallableId) -> bool,
}

impl TemplateCallees<'_> {
    fn hierarchy(&self) -> &crate::ir::CheckedKlibTypeFacts {
        self.dependency_facts
            .type_hierarchy()
            .expect("checked inline dependency hierarchy")
    }

    fn applied_supertype(&self, sub: Ty, owner: crate::types::TypeName) -> Option<Ty> {
        crate::assignable::applied_supertype(self.hierarchy(), sub, Ty::obj_name(owner))
    }

    fn is_subtype(
        &self,
        parameters: &super::klib_types::KlibTypeParameters,
        sub: Ty,
        sup: Ty,
    ) -> bool {
        super::type_evidence::ordinary_subtype(Some(self.hierarchy()), parameters, sub, sup)
    }

    fn same_type(&self, left: Ty, right: Ty) -> bool {
        super::type_evidence::same_type(Some(self.hierarchy()), left, right)
    }

    fn classifier_parameter_bounds(&self, owner: crate::types::TypeName, index: usize) -> Vec<Ty> {
        super::type_evidence::classifier_parameter_bounds(Some(self.hierarchy()), owner, index)
    }

    fn classifier_parameter_variance(
        &self,
        owner: crate::types::TypeName,
        index: usize,
    ) -> crate::types::TypeVariance {
        super::type_evidence::classifier_parameter_variance(Some(self.hierarchy()), owner, index)
    }

    fn constructor_bound(
        &self,
        parameters: &super::klib_types::KlibTypeParameters,
        argument: Ty,
        bound: Ty,
    ) -> bool {
        super::type_evidence::satisfies(Some(self.hierarchy()), parameters, argument, bound)
    }
}

/// Lower the prepared-inline body of the dependency function `selected`, from `prepared`, into
/// `ir` as an inline-only template function. `None` when `selected` is not a KLIB declaration.
pub fn lower_inline_template<'a>(
    ir: &mut IrFile,
    selected: &ExternalCallableRealization,
    prepared: &'a KlibDeclarationBodies,
    callees: TemplateCallees<'a>,
) -> Option<Result<KlibInlineTemplate, KlibBodyDecline>> {
    let callable = selected.klib_body_callable()?;
    let mut dependencies = InlineDependencies::default();
    dependencies.active.insert(callable.identity().clone());
    lower_template(ir, selected, prepared, callees, Some(&mut dependencies))
}

/// A producer's first-stage body is serialized as published. Extra consumer-side expansion
/// would remove its dependency call identities from the written body.
pub(crate) fn lower_serialized_inline_template<'a>(
    ir: &mut IrFile,
    selected: &ExternalCallableRealization,
    prepared: &'a KlibDeclarationBodies,
    callees: TemplateCallees<'a>,
) -> Option<Result<KlibInlineTemplate, KlibBodyDecline>> {
    lower_template(ir, selected, prepared, callees, None)
}

fn lower_template<'a>(
    ir: &mut IrFile,
    selected: &ExternalCallableRealization,
    prepared: &'a KlibDeclarationBodies,
    callees: TemplateCallees<'a>,
    dependencies: Option<&mut InlineDependencies>,
) -> Option<Result<KlibInlineTemplate, KlibBodyDecline>> {
    let callable = selected.klib_body_callable()?;
    let first = ir.exprs.len();
    let checkpoint = LoweringCheckpoint::of(ir);
    let expand = dependencies.is_some();
    let result = lower_selected(ir, selected, callable, prepared, callees, dependencies)
        .and_then(|template| {
            if expand {
                super::body_unit::inline_functions::expand_calls_from(ir, first)?;
            }
            Ok(template)
        })
        .map_err(|reason| {
            checkpoint.restore(ir);
            KlibBodyDecline::new(callable.signature().clone(), reason)
        });
    Some(result)
}

fn lower_selected<'a>(
    ir: &mut IrFile,
    selected: &ExternalCallableRealization,
    callable: KlibBodyCallable<'_>,
    prepared: &'a KlibDeclarationBodies,
    callees: TemplateCallees<'a>,
    dependencies: Option<&mut InlineDependencies>,
) -> Result<KlibInlineTemplate, KlibBodyDeclineReason> {
    let (type_parameters, formals) = match selected.callable.generic_sig.as_deref() {
        None => (Vec::new(), Vec::new()),
        Some(generic) => (
            generic.formals.clone(),
            generic
                .formals
                .iter()
                .enumerate()
                .map(|(index, name)| Ty::ty_param(name, generic.primary_formal_bound(index)))
                .collect(),
        ),
    };
    let declaration = Declaration {
        callable,
        formals: &formals,
        formal_bounds: selected
            .callable
            .generic_sig
            .as_deref()
            .map_or(&[][..], |generic| &generic.formal_bounds),
        reified: &selected.callable.reified_type_parameter_ordinals,
        inline_modifiers: &selected.callable.inline_modifiers,
    };
    let (function, class_type_parameters) =
        lower(ir, declaration, prepared, callees, dependencies)?;
    Ok(KlibInlineTemplate {
        function,
        type_parameters,
        class_type_parameters,
    })
}

/// The provider record of the function a template is lowered for.
#[derive(Clone, Copy)]
struct Declaration<'a> {
    callable: KlibBodyCallable<'a>,
    /// The semantic type parameters the record's types name, in declaration order.
    formals: &'a [Ty],
    /// Each formal's declared upper bounds, parallel to [`Self::formals`]; empty for none.
    formal_bounds: &'a [Vec<Ty>],
    /// The ordinals of the formals the record declares `reified`.
    reified: &'a [u32],
    /// Each value parameter's `noinline`/`crossinline` modifier, context parameters included and
    /// the extension receiver excluded, in declaration order.
    inline_modifiers: &'a [InlineParameterModifier],
}

fn lower<'a>(
    ir: &mut IrFile,
    declaration: Declaration<'_>,
    prepared_bodies: &'a KlibDeclarationBodies,
    callees: TemplateCallees<'a>,
    dependencies: Option<&mut InlineDependencies>,
) -> Result<(FunId, Vec<crate::types::TyParamName>), KlibBodyDeclineReason> {
    let callable = declaration.callable;
    // A call expands from the copy its library prepared and, when the library prepared none (every
    // producer before Kotlin 2.4.20), from the serialized declaration itself, as kotlinc does.
    let (bodies, prepared, (arena, function)) = match prepared_bodies.function(callable.identity())
    {
        Some(found) => (prepared_bodies, true, found),
        None => (
            callees.declarations,
            false,
            callees
                .declarations
                .function(callable.identity())
                .ok_or(KlibBodyDeclineReason::Unjoined)?,
        ),
    };
    let mut calls = TemplateCalls {
        identity: callable.identity(),
        module: &callable.identity().module,
        callees,
        bodies,
        prepared_bodies,
        dependencies,
        owned_layout: None,
    };
    let statements = match &function.body {
        None => return Err(KlibBodyDeclineReason::NoBody),
        Some(KlibIrBody::Synthetic(_)) => return Err(KlibBodyDeclineReason::SyntheticBody),
        Some(KlibIrBody::Block(statements)) => statements,
    };
    // A member of a generic class reads the class's type parameters at their erasures; the call
    // binds them from its dispatch receiver.
    let class_type_parameters = callable
        .class_contract()
        .map(|class| {
            class
                .parameters
                .formals
                .iter()
                .map(|formal| match formal.kind() {
                    TyKind::TyParam(name, _) => Ok(name),
                    _ => Err(KlibBodyDeclineReason::SignatureMismatch(format!(
                        "a class type parameter is selected as {formal:?}"
                    ))),
                })
                .collect::<Result<Vec<_>, _>>()
        })
        .transpose()?
        .unwrap_or_default();
    if function.constructor {
        return lower_constructor(ir, declaration, arena, function, statements, calls)
            .map(|function| (function, class_type_parameters));
    }
    let header = if prepared {
        prepared_inline_header(
            callable,
            declaration.formals,
            calls.callees.source,
            calls.callees.declarations,
            arena,
            function,
        )?
    } else {
        selected_function_header(
            callable,
            HeaderPurpose::Body(None),
            arena,
            function,
            Some(calls.callees.declarations),
        )?
    };
    let (modifiers, modes) =
        compiled_expansion_modes(&header, declaration.inline_modifiers, Some(callable))?;
    let template = declare_function(ir, &header);
    if let Some(classifier) = header.receiver_slot() {
        let declared = &mut ir.functions[template as usize];
        declared.is_static = false;
        declared.dispatch_receiver = Some(classifier);
    }
    let info = ir
        .facts_mut(template)
        .params
        .as_mut()
        .expect("a declared function publishes its parameters");
    info.inline_modifiers = modifiers;
    info.expansion_modes = modes;
    sign_template(ir, template, declaration, function, &calls)?;
    let builtins = IrBuiltinOperators::new();
    let body = BodyLowering::new(
        arena,
        LoweredFunction {
            symbol: &function.base.symbol,
            function: template,
        },
        &header,
        &builtins,
        ir,
        &mut calls,
    )?
    .body(statements)?;
    ir.functions[template as usize].body = Some(body);
    publish_parameter_defaults(
        arena,
        LoweredFunction {
            symbol: &function.base.symbol,
            function: template,
        },
        &header,
        &builtins,
        ir,
        &mut calls,
        None,
    )?;
    ir.inline_fns.insert(template);
    ir.inline_only_fns.insert(template);
    // A suspend template is a suspend function of the file, as a same-module inline one is: its
    // body may suspend, and every expansion runs in a suspend caller.
    if callable
        .declaration_modifiers()
        .is_some_and(|modifiers| modifiers.is_suspend)
    {
        ir.suspend_funs.push(template);
    }
    Ok((template, class_type_parameters))
}

/// The template of a secondary constructor that delegates to another constructor of its class and
/// then runs statements of its own. A call expands it as the construction the delegation makes,
/// followed by those statements run on the new instance. A constructor that only delegates has no
/// statements to run: it stays the construction its target realizes.
fn lower_constructor(
    ir: &mut IrFile,
    declaration: Declaration<'_>,
    arena: &crate::metadata::klib_ir::tree::KlibIrArena,
    function: &crate::metadata::klib_ir::tree::KlibIrFunction,
    statements: &[crate::metadata::klib_ir::tree::KlibIrStatement],
    mut calls: TemplateCalls<'_, '_>,
) -> Result<FunId, KlibBodyDeclineReason> {
    let callable = declaration.callable;
    let represents = |classifier| ir.target_represents(classifier);
    let target = super::class_initialization::ConstructorExpansionTarget {
        represents: &represents,
        inlining: ir.same_module_inlining(),
    };
    let Some(delegation) =
        super::class_initialization::expanded_constructor(callable, calls.bodies, target)?
    else {
        return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
            "a constructor its callers leave to the target",
        ));
    };
    let class = delegation.header;
    calls.owned_layout = Some(class.contract.classifier);
    let this = class
        .class
        .this_receiver
        .as_ref()
        .ok_or_else(|| {
            KlibBodyDeclineReason::SignatureMismatch(
                "a constructor's class has no instance receiver".to_owned(),
            )
        })?
        .base
        .symbol
        .clone();
    let header = super::function_lowering::constructor_template_header(&class)?;
    let template = declare_constructor_template(ir, &header);
    let builtins = IrBuiltinOperators::new();
    let lowered = LoweredFunction {
        symbol: &function.base.symbol,
        function: template,
    };
    let body = BodyLowering::new(arena, lowered, &header, &builtins, ir, &mut calls)?
        .constructor_template_body(&this, statements, |lowering, _| lowering)?;
    ir.functions[template as usize].body = Some(body);
    publish_parameter_defaults(arena, lowered, &header, &builtins, ir, &mut calls, None)?;
    Ok(template)
}

/// Declare the template of a constructor of a class the target lays out itself, which every
/// caller expands as it expands an inline function: the template builds the instance its
/// delegation names and runs the constructor's own statements on it.
pub(super) fn declare_constructor_template(ir: &mut IrFile, header: &FunctionHeader) -> FunId {
    let template = declare_function(ir, header);
    let info = ir
        .facts_mut(template)
        .params
        .as_mut()
        .expect("a declared function publishes its parameters");
    info.inline_modifiers = vec![InlineParameterModifier::None; header.params().len()];
    // A constructor's parameters are all values: its lambda arguments are passed, never spliced.
    info.expansion_modes = vec![InlineExpansionMode::Materialize; header.params().len()];
    ir.inline_fns.insert(template);
    ir.inline_only_fns.insert(template);
    template
}

/// Record the template's own type parameters, as checked FIR records a source declaration's.
///
/// The template keeps the declaration's body in the file together with the anonymous objects and
/// lambdas it declares. Its signature is the provenance that tells every target which of their
/// type operations name a parameter the template itself declares `reified`.
fn sign_template(
    ir: &mut IrFile,
    template: FunId,
    declaration: Declaration<'_>,
    function: &crate::metadata::klib_ir::tree::KlibIrFunction,
    calls: &TemplateCalls<'_, '_>,
) -> Result<(), KlibBodyDeclineReason> {
    if declaration.formals.is_empty() {
        return Ok(());
    }
    if function.type_parameters.len() != declaration.formals.len()
        || !(declaration.formal_bounds.is_empty()
            || declaration.formal_bounds.len() == declaration.formals.len())
        || declaration
            .reified
            .iter()
            .any(|&ordinal| ordinal as usize >= declaration.formals.len())
    {
        return Err(KlibBodyDeclineReason::SignatureMismatch(
            "the template's type parameters are not parallel to its selected formals".to_owned(),
        ));
    }
    let mut type_params = Vec::with_capacity(declaration.formals.len());
    for (index, (formal, serialized)) in declaration
        .formals
        .iter()
        .zip(&function.type_parameters)
        .enumerate()
    {
        let TyKind::TyParam(semantic, _) = formal.kind() else {
            return Err(KlibBodyDeclineReason::SignatureMismatch(format!(
                "the type parameter `{}` is selected as {formal:?}",
                serialized.name
            )));
        };
        let mut bounds = Vec::new();
        for &bound in declaration
            .formal_bounds
            .get(index)
            .map_or(&[][..], Vec::as_slice)
        {
            // A bound naming another type parameter names no classifier.
            let interface = match bound.non_null().kotlin_class_internal() {
                Some(classifier) => calls.is_interface(classifier)?,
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
            reified: declaration.reified.contains(&(index as u32)),
            captured_from_enclosing: false,
            erased_upper_bound,
        });
    }
    let declared = &ir.functions[template as usize];
    let signature = crate::ir::IrGenericSig {
        type_params,
        params: declared.params.clone(),
        ret: Some(declared.ret),
        supers: Vec::new(),
    };
    ir.signatures.insert(template, signature);
    Ok(())
}

/// How a call expands each parameter, as checked FIR publishes it for a source inline function:
/// the extension receiver is a receiver, and a value or context parameter splices when it is a
/// non-null function type that did not write `noinline`.
pub(super) fn expansion_modes(
    params: &[Ty],
    receiver: Option<usize>,
    modifiers: &[InlineParameterModifier],
) -> Result<Vec<InlineExpansionMode>, KlibBodyDeclineReason> {
    if modifiers.len() + usize::from(receiver.is_some()) != params.len() {
        return Err(KlibBodyDeclineReason::SignatureMismatch(format!(
            "{} parameters serialized, {} inline modifiers selected",
            params.len(),
            modifiers.len()
        )));
    }
    let modifiers = modifiers_with_receiver(modifiers, receiver);
    Ok(params
        .iter()
        .zip(modifiers)
        .enumerate()
        .map(|(index, (ty, modifier))| {
            InlineExpansionMode::declared(receiver == Some(index), ty.is_fun(), modifier)
        })
        .collect())
}

/// Preserve the source inliner's decisions for its declaration's slots. A parameter appended by
/// a producer is a value supplied by the compiled caller and has no source inline modifier.
pub(super) fn compiled_expansion_modes(
    header: &FunctionHeader,
    modifiers: &[InlineParameterModifier],
    callable: Option<KlibBodyCallable<'_>>,
) -> Result<(Vec<InlineParameterModifier>, Vec<InlineExpansionMode>), KlibBodyDeclineReason> {
    let compiled_callable = callable.filter(|callable| callable.compiled_parameters().is_some());
    let appended = compiled_callable
        .and_then(KlibBodyCallable::compiled_parameters)
        .map_or(
            0,
            crate::libraries::KlibCompiledFunctionParameters::appended_count,
        );
    let declared_count = header.params().len().checked_sub(appended).ok_or_else(|| {
        KlibBodyDeclineReason::SignatureMismatch(
            "the compiled inline body is missing appended parameters".to_owned(),
        )
    })?;
    let receiver = header.extension_receiver_index();
    let source_params =
        compiled_callable.map_or(&header.params()[..declared_count], KlibBodyCallable::params);
    // A companion extension holds its implicit receiver outside the normalized source parameters.
    let separate_receiver =
        compiled_callable.is_some_and(|callable| callable.companion_receiver().is_some());
    let source_receiver = if separate_receiver { None } else { receiver };
    let mut modes = expansion_modes(source_params, source_receiver, modifiers)?;
    if separate_receiver {
        let index = receiver
            .filter(|&index| index <= modes.len())
            .ok_or_else(|| {
                KlibBodyDeclineReason::SignatureMismatch(
                    "the compiled inline body is missing its companion receiver".to_owned(),
                )
            })?;
        modes.insert(index, InlineExpansionMode::Receiver);
    }
    if modes.len() != declared_count {
        return Err(KlibBodyDeclineReason::SignatureMismatch(
            "the compiled inline body has a different number of source parameters".to_owned(),
        ));
    }
    let mut modifiers = modifiers_with_receiver(modifiers, receiver);
    modes.resize(header.params().len(), InlineExpansionMode::Materialize);
    modifiers.resize(header.params().len(), InlineParameterModifier::None);
    Ok((modifiers, modes))
}

/// The modifiers aligned with every parameter: the extension receiver writes none.
pub(super) fn modifiers_with_receiver(
    modifiers: &[InlineParameterModifier],
    receiver: Option<usize>,
) -> Vec<InlineParameterModifier> {
    let mut aligned = modifiers.to_vec();
    if let Some(receiver) = receiver {
        aligned.insert(receiver, InlineParameterModifier::None);
    }
    aligned
}

/// A template's calls. The template is copied into its callers rather than emitted, so each call
/// is linked as its caller would link it: an external call of the provider's identity for the
/// exact serialized callee.
/// Templates share the caller's file and rollback boundary. Cache completed declarations and
/// reject cycles before allocating another copy of an active declaration.
#[derive(Default)]
struct InlineDependencies {
    active: HashSet<KlibDependencyCallable>,
    lowered: HashMap<KlibDependencyCallable, FunId>,
}

struct TemplateCalls<'a, 'expansion> {
    /// The template's own declaration, whose site names the local classes its body declares.
    identity: &'a KlibDependencyCallable,
    /// The template's declaring module, whose producer graph resolves its calls.
    module: &'a str,
    callees: TemplateCallees<'a>,
    /// The prepared bodies of the template's library, which name its file-local classes.
    bodies: &'a KlibDeclarationBodies,
    /// The prepared templates available across the producer graph, including when this body
    /// came from the ordinary declaration rather than from a prepared copy.
    prepared_bodies: &'a KlibDeclarationBodies,
    dependencies: Option<&'expansion mut InlineDependencies>,
    /// The class a constructor template belongs to when the target lays that class out itself. Its
    /// private storage is the target's, so a statement of the constructor cannot read or write it.
    owned_layout: Option<crate::types::TypeName>,
}

impl TemplateCalls<'_, '_> {
    /// The declaration a call of `callee` in the template's module names.
    fn identity(
        &self,
        callee: &KlibPublicIdSignature,
    ) -> Result<KlibDependencyCallable, KlibBodyDeclineReason> {
        self.origin(&KlibDeclarationSignature::Public(callee.clone()), callee)
    }

    /// The declaration `signature` names in the template's module; `callee` is the public
    /// signature a decline names it by.
    fn origin(
        &self,
        signature: &KlibDeclarationSignature,
        callee: &KlibPublicIdSignature,
    ) -> Result<KlibDependencyCallable, KlibBodyDeclineReason> {
        self.binding(signature, callee)
            .map(|binding| binding.declaration)
    }

    /// `fact` of the provider record of the declaration `signature` names in the template's
    /// module, when the calling compilation's provider realizes it; `callee` is the public
    /// signature a decline names it by.
    fn provider_fact<T>(
        &self,
        signature: &KlibDeclarationSignature,
        callee: &KlibPublicIdSignature,
        fact: impl FnOnce(KlibBodyCallable<'_>) -> Option<T>,
    ) -> Result<Option<T>, KlibBodyDeclineReason> {
        let identity = self.origin(signature, callee)?;
        Ok(self
            .callees
            .source
            .external_callable_by_dependency(&identity)
            .and_then(|(_, realization)| fact(realization.klib_body_callable()?)))
    }

    fn binding(
        &self,
        signature: &KlibDeclarationSignature,
        callee: &KlibPublicIdSignature,
    ) -> Result<KlibReferenceBinding, KlibBodyDeclineReason> {
        match self.callees.references.get(self.module, signature) {
            KlibReferenceOrigin::Exact(binding) => Ok(binding),
            KlibReferenceOrigin::Ambiguous => Err(KlibBodyDeclineReason::AmbiguousCalleeOrigin(
                Box::new(callee.clone()),
            )),
            KlibReferenceOrigin::Missing => Err(KlibBodyDeclineReason::UndeclaredCallee(Box::new(
                callee.clone(),
            ))),
        }
    }
}

impl CallLinker for TemplateCalls<'_, '_> {
    fn bind_foreign_type_parameters(
        &self,
        arena: &crate::metadata::klib_ir::tree::KlibIrArena,
        types: &mut super::klib_types::KlibTypeParameters,
    ) -> Result<(), KlibBodyDeclineReason> {
        super::foreign_type_parameters::bind(types, arena, self.callees.declarations, self.module)
    }

    fn sam_declaration(
        &self,
        classifier: &KlibPublicIdSignature,
    ) -> Result<crate::ir::CheckedKlibSamDeclaration, KlibBodyDeclineReason> {
        self.callees
            .dependency_facts
            .sam_declarations()
            .get(&(self.module.to_owned(), classifier.clone()))
            .cloned()
            .ok_or(KlibBodyDeclineReason::UnsupportedOperation(
                "a SAM conversion without a checked declaration",
            ))
    }

    fn site_container(&self) -> Option<crate::ir::IrSiteClassContainer> {
        super::site_containers::site_container(self.bodies, self.identity)
    }

    fn implement_inherited_members(
        &mut self,
        _ir: &mut IrFile,
        signature: &crate::metadata::klib_ir::KlibIrSignature,
        _owner: crate::types::TypeName,
    ) -> Result<(), KlibBodyDeclineReason> {
        // A template expands into the file being compiled, which declares no dependency body.
        let inherited = self
            .bodies
            .inherited_implementations_of(self.module, signature)
            .map_err(|reason| KlibBodyDeclineReason::SignatureMismatch(reason.to_owned()))?;
        if inherited.is_empty() {
            Ok(())
        } else {
            Err(KlibBodyDeclineReason::UnsupportedOperation(
                "an object literal inheriting a member body",
            ))
        }
    }

    fn is_suspend_callable(&self, target: ExternalCallableId) -> bool {
        self.callees
            .source
            .external_callable(target)
            .is_some_and(|realization| realization.callable.suspend)
    }

    fn continuation_intrinsic(
        &self,
        signature: &KlibDeclarationSignature,
    ) -> Result<
        Option<super::continuation_intrinsics::ContinuationIntrinsicCall>,
        KlibBodyDeclineReason,
    > {
        let KlibDeclarationSignature::Public(_) = signature else {
            return Ok(None);
        };
        let binding = match self.callees.references.get(self.module, signature) {
            KlibReferenceOrigin::Exact(binding) => binding,
            KlibReferenceOrigin::Ambiguous | KlibReferenceOrigin::Missing => return Ok(None),
        };
        let Some((_target, realization)) = self
            .callees
            .source
            .external_callable_by_dependency(&binding.declaration)
        else {
            return Ok(None);
        };
        let Some(callable) = realization.klib_body_callable() else {
            return Ok(None);
        };
        if callable.identity() != &binding.declaration {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "the selected continuation intrinsic resolves to another provider identity"
                    .to_owned(),
            ));
        }
        super::continuation_intrinsics::authenticate(callable)
    }

    fn enum_reflection(
        &self,
        signature: &KlibDeclarationSignature,
    ) -> Result<Option<super::enum_reflection::EnumReflectionCall>, KlibBodyDeclineReason> {
        let KlibDeclarationSignature::Public(_) = signature else {
            return Ok(None);
        };
        let binding = match self.callees.references.get(self.module, signature) {
            KlibReferenceOrigin::Exact(binding) => binding,
            KlibReferenceOrigin::Ambiguous | KlibReferenceOrigin::Missing => return Ok(None),
        };
        let Some((_target, realization)) = self
            .callees
            .source
            .external_callable_by_dependency(&binding.declaration)
        else {
            return Ok(None);
        };
        let Some(callable) = realization.klib_body_callable() else {
            return Ok(None);
        };
        if callable.identity() != &binding.declaration {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "the selected enum reflection intrinsic resolves to another provider identity"
                    .to_owned(),
            ));
        }
        super::enum_reflection::authenticate(callable)
    }

    fn unintercepted_suspension(
        &self,
        signature: &KlibDeclarationSignature,
    ) -> Result<Option<super::body_lowering::UninterceptedSuspensionCall>, KlibBodyDeclineReason>
    {
        let KlibDeclarationSignature::Public(_) = signature else {
            return Ok(None);
        };
        let binding = match self.callees.references.get(self.module, signature) {
            KlibReferenceOrigin::Exact(binding) => binding,
            KlibReferenceOrigin::Ambiguous | KlibReferenceOrigin::Missing => return Ok(None),
        };
        let Some((_target, realization)) = self
            .callees
            .source
            .external_callable_by_dependency(&binding.declaration)
        else {
            return Ok(None);
        };
        let Some(callable) = realization.klib_body_callable() else {
            return Ok(None);
        };
        if super::continuation_intrinsics::unintercepted_suspension(callable).is_none() {
            return Ok(None);
        }
        if callable.identity() != &binding.declaration {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "the selected suspension intrinsic resolves to another provider identity"
                    .to_owned(),
            ));
        }
        let (arena, declaration) = self
            .callees
            .declarations
            .function(&binding.declaration)
            .ok_or(KlibBodyDeclineReason::Unjoined)?;
        super::continuation_intrinsics::authenticate_unintercepted_suspension(
            callable,
            arena,
            declaration,
        )
    }

    /// A template is expanded into a source file, whose read of the constant reaches the enum
    /// through the entry its declaring file exports. The selected library record proves the
    /// enum and its constant.
    fn enum_entry(
        &mut self,
        _ir: &mut IrFile,
        entry: &KlibPublicIdSignature,
    ) -> Result<(crate::types::TypeName, String), KlibBodyDeclineReason> {
        let classifier = member_owner(entry)?;
        let name = entry.declaration().segments().last().ok_or_else(|| {
            KlibBodyDeclineReason::SignatureMismatch("an enum entry has no name".to_owned())
        })?;
        match self.callees.source.classifier(classifier) {
            Some(record) if record.is_enum() && record.is_enum_entry(name) => {
                Ok((classifier, name.clone()))
            }
            _ => Err(KlibBodyDeclineReason::SignatureMismatch(format!(
                "the serialized enum entry {name} of {classifier:?} is selected as no enum entry"
            ))),
        }
    }

    fn singleton(
        &mut self,
        _ir: &mut IrFile,
        classifier: crate::types::TypeName,
    ) -> Result<(), KlibBodyDeclineReason> {
        match self.callees.source.classifier(classifier) {
            Some(record) if record.is_object() => Ok(()),
            _ => Err(KlibBodyDeclineReason::SignatureMismatch(format!(
                "the serialized object {classifier:?} is selected as no object"
            ))),
        }
    }

    fn applied_supertype(&self, sub: Ty, owner: crate::types::TypeName) -> Option<Ty> {
        self.callees.applied_supertype(sub, owner)
    }

    fn is_subtype(
        &self,
        parameters: &super::klib_types::KlibTypeParameters,
        sub: Ty,
        sup: Ty,
    ) -> bool {
        self.callees.is_subtype(parameters, sub, sup)
    }

    fn same_type(&self, left: Ty, right: Ty) -> bool {
        self.callees.same_type(left, right)
    }

    fn classifier_parameter_bounds(&self, owner: crate::types::TypeName, index: usize) -> Vec<Ty> {
        self.callees.classifier_parameter_bounds(owner, index)
    }

    fn classifier_parameter_variance(
        &self,
        owner: crate::types::TypeName,
        index: usize,
    ) -> crate::types::TypeVariance {
        self.callees.classifier_parameter_variance(owner, index)
    }

    fn link_constructor(
        &mut self,
        _ir: &mut IrFile,
        callee: &KlibPublicIdSignature,
        _role: super::body_lowering::ConstructorRole,
    ) -> Result<LinkedConstructor, KlibBodyDeclineReason> {
        let identity = self.identity(callee)?;
        let declined = |reason| {
            KlibBodyDeclineReason::CalleeDeclined(Box::new(KlibBodyDecline::new(
                KlibDeclarationSignature::Public(callee.clone()),
                reason,
            )))
        };
        let Some((target, realization)) = self
            .callees
            .source
            .external_callable_by_dependency(&identity)
        else {
            return Err(declined(KlibBodyDeclineReason::SignatureMismatch(
                "the provider realizes no declaration of the exact serialized callee".to_owned(),
            )));
        };
        let selected = realization
            .klib_body_callable()
            .filter(|selected| selected.identity() == &identity)
            .ok_or_else(|| {
                declined(KlibBodyDeclineReason::SignatureMismatch(
                    "the constructor provider rebound a different declaration".to_owned(),
                ))
            })?;
        let declaration =
            super::constructor_calls::authenticate(selected, self.callees.declarations)
                .map_err(declined)?;
        Ok(LinkedConstructor {
            target: super::body_lowering::ConstructorTarget::External(target),
            declaration,
            materialized: None,
            body: None,
        })
    }

    fn local_class(
        &self,
        signature: &crate::metadata::klib_ir::KlibIrSignature,
    ) -> Result<Option<crate::types::TypeName>, KlibBodyDeclineReason> {
        super::same_library_class::classifier(self.bodies, self.module, signature)
    }

    fn external_override(
        &self,
        identity: &KlibDependencyCallable,
    ) -> Result<ExternalCallableId, KlibBodyDeclineReason> {
        self.callees
            .source
            .external_callable_by_dependency(identity)
            .map(|(target, _)| target)
            .ok_or_else(|| {
                KlibBodyDeclineReason::SignatureMismatch(
                    "an override whose declaration handle was not registered".to_owned(),
                )
            })
    }

    fn dependency_overrides(
        &self,
        symbol: &crate::metadata::klib_ir::KlibIrSymbol,
        supertypes: &[crate::types::Ty],
        declared_supertypes: &[crate::metadata::id_signature::KlibPublicIdSignature],
        accessor: Option<crate::libraries::KlibAccessorRole>,
    ) -> Result<Vec<super::same_library_class::MemberOverride>, KlibBodyDeclineReason> {
        use crate::metadata::id_signature::KlibDeclarationSignature;
        use crate::metadata::klib_ir::KlibIrSignature;
        let signature = match &symbol.signature {
            KlibIrSignature::Public(public) => KlibDeclarationSignature::Public(public.clone()),
            KlibIrSignature::Accessor(accessor) => {
                KlibDeclarationSignature::Accessor(accessor.clone())
            }
            KlibIrSignature::FileLocal { .. } | KlibIrSignature::TypeParameter { .. } => {
                return Ok(Vec::new())
            }
        };
        let ambiguous = || {
            let KlibDeclarationSignature::Public(callee) = &signature else {
                return KlibBodyDeclineReason::SignatureMismatch(
                    "an object literal overrides an ambiguous accessor".to_owned(),
                );
            };
            KlibBodyDeclineReason::AmbiguousCalleeOrigin(Box::new(callee.clone()))
        };
        // An override symbol is the declaration itself, not a call: a declaration the producer
        // serialized, or a fake override that stands for each declaration its class inherits.
        // The prepared reference index only records calls, and resolves a fake override it
        // records to the one declaration that call reaches, so it answers only when the
        // declarations of the symbol are not found.
        let mut identities = self
            .callees
            .declarations
            .inherited_declarations(self.module, &signature, declared_supertypes)
            .map_err(|()| ambiguous())?;
        match self.callees.references.get(self.module, &signature) {
            KlibReferenceOrigin::Exact(binding) if !identities.contains(&binding.declaration) => {
                identities.push(binding.declaration)
            }
            KlibReferenceOrigin::Ambiguous => return Err(ambiguous()),
            _ => {}
        }
        let mut overrides = Vec::new();
        for identity in identities {
            if let Some(record) = super::same_library_class::declared_override(
                identity,
                self.callees.source,
                self.bodies,
                supertypes,
                accessor,
                &|sub, owner| self.applied_supertype(sub, owner),
            )? {
                overrides.push(record);
            }
        }
        Ok(overrides)
    }

    fn is_interface(&self, name: crate::types::TypeName) -> Result<bool, KlibBodyDeclineReason> {
        let declared = super::same_library_class::classifier_is_interface(
            self.callees.source,
            self.bodies,
            self.module,
            name,
        );
        declared.ok_or_else(|| {
            KlibBodyDeclineReason::SignatureMismatch(format!(
                "an object literal's supertype {name:?} is not a selected classifier"
            ))
        })
    }

    fn same_erased_upper_bound(&self, operand: Ty, target: Ty) -> bool {
        crate::erased_upper_bound::same_erased_upper_bound(self.callees.source, operand, target)
    }

    fn held_as_reference(&self, ty: Ty) -> bool {
        super::type_evidence::held_as_reference(self.callees.source, ty)
    }

    fn constructor_bound(&self, parameters: &KlibTypeParameters, argument: Ty, bound: Ty) -> bool {
        self.callees.constructor_bound(parameters, argument, bound)
    }

    fn link_accessor(
        &mut self,
        _: &mut IrFile,
        callee: &KlibAccessorIdSignature,
    ) -> Result<LinkedAccessorCall, KlibBodyDeclineReason> {
        let signature = KlibDeclarationSignature::Accessor(callee.clone());
        let identity = self.origin(&signature, callee.property())?;
        let declined = |reason| {
            KlibBodyDeclineReason::CalleeDeclined(Box::new(KlibBodyDecline::new(
                signature.clone(),
                reason,
            )))
        };
        let Some((target, realization)) = self
            .callees
            .source
            .external_callable_by_dependency(&identity)
        else {
            return Err(declined(KlibBodyDeclineReason::SignatureMismatch(
                "the provider realizes no declaration of the exact serialized callee".to_owned(),
            )));
        };
        let property = realization
            .callable
            .external_property_identity
            .and_then(|property| {
                Some((property, self.callees.source.external_property(property)?))
            });
        let Some((property, accessors)) = property else {
            return Err(declined(KlibBodyDeclineReason::SignatureMismatch(
                "the serialized accessor is selected as no property's accessor".to_owned(),
            )));
        };
        if realization.callable.inline.can_inline() && !(self.callees.compiler_implemented)(target)
        {
            return Err(KlibBodyDeclineReason::UnsupportedOperation(
                "an access of an inline dependency property from an inline template",
            ));
        }
        let selected = realization
            .klib_body_callable()
            .ok_or_else(|| declined(KlibBodyDeclineReason::Unjoined))?;
        let selected_accessor = selected.accessor().ok_or_else(|| {
            declined(KlibBodyDeclineReason::SignatureMismatch(
                "the selected accessor has no property identity".to_owned(),
            ))
        })?;
        if selected_accessor.property != property
            || (selected_accessor.role == crate::libraries::KlibAccessorRole::Setter)
                != (accessors.setter == Some(target))
        {
            return Err(declined(KlibBodyDeclineReason::SignatureMismatch(
                "the selected callable resolves another accessor of the property".to_owned(),
            )));
        }
        if realization.callable.visibility == crate::types::Visibility::Private
            && self.owned_layout.is_some()
            && selected.class_contract().map(|class| class.classifier) == self.owned_layout
        {
            return Err(KlibBodyDeclineReason::UnsupportedOperation(
                "a constructor statement that reaches the private storage of a class the target lays out",
            ));
        }
        // A call of a callable that must be inlined has no call to fall back to, so its template
        // links the accessor of either role. An optional expansion keeps declining at a setter,
        // as a backend lowers only the writes of the classes it realizes itself.
        let expansion_required = self
            .callees
            .source
            .external_callable_by_dependency(self.identity)
            .is_some_and(|(_, template)| template.callable.inline.must_inline());
        let authenticated = if expansion_required {
            super::accessor_calls::authenticate_export(selected, self.callees.declarations)?
        } else {
            super::accessor_calls::authenticate(selected, self.callees.declarations)?
        };
        let mut linked = authenticated.ok_or_else(|| {
            declined(KlibBodyDeclineReason::UnsupportedOperation(
                "an inline-template property accessor without an exact selected contract",
            ))
        })?;
        linked.callable = Some(target);
        Ok(LinkedAccessorCall::Property(linked))
    }

    fn reads_shared_storage(&self, callee: &crate::metadata::klib_ir::KlibIrSignature) -> bool {
        let crate::metadata::klib_ir::KlibIrSignature::Accessor(accessor) = callee else {
            return false;
        };
        let signature = KlibDeclarationSignature::Accessor(accessor.clone());
        let Ok(identity) = self.origin(&signature, accessor.property()) else {
            return false;
        };
        self.callees
            .source
            .external_callable_by_dependency(&identity)
            .is_some_and(|(_, realization)| {
                realization.callable.semantic_role
                    == Some(crate::types::SemanticCallRole::KotlinSharedVariableBoxElement)
            })
    }

    fn requires_declaration(
        &self,
        _callee: &KlibPublicIdSignature,
    ) -> Result<bool, KlibBodyDeclineReason> {
        // No source edge needs a template's callee as target code.
        Ok(false)
    }

    fn common_primitive(
        &self,
        signature: &KlibDeclarationSignature,
    ) -> Result<Option<super::primitive_calls::CommonPrimitiveCall>, KlibBodyDeclineReason> {
        let KlibDeclarationSignature::Public(callee) = signature else {
            return Ok(None);
        };
        // A prepared body can retain a numeric conversion or comparison even on a builtin whose
        // physical declaration is virtual. Its exact scalar contract is the same as in an ordinary
        // KLIB. A range construction is not read here: whether it is a common operation depends on
        // the range classes the target lays out, which a template does not know.
        use crate::libraries::CompilerIntrinsic::{NumericConversion, PrimitiveCompare};
        self.provider_fact(signature, callee, |callable| {
            matches!(
                callable.compiler_intrinsic(),
                Some(NumericConversion | PrimitiveCompare)
            )
            .then(|| super::primitive_calls::authenticate(callable, self.callees.declarations))
        })?
        .transpose()
        .map(Option::flatten)
    }

    /// A template counts a `for` loop over a range literal as the loop's caller would: the
    /// callee building the progression is never called, so its body never becomes target code.
    fn range_literal(
        &self,
        callee: &KlibPublicIdSignature,
    ) -> Result<Option<crate::fir::FirRangeOperation>, KlibBodyDeclineReason> {
        self.provider_fact(
            &KlibDeclarationSignature::Public(callee.clone()),
            callee,
            super::for_loops::range_literal_operation,
        )
    }

    fn indices_receiver(
        &self,
        getter: &KlibAccessorIdSignature,
    ) -> Result<Option<crate::libraries::IndicesReceiver>, KlibBodyDeclineReason> {
        self.provider_fact(
            &KlibDeclarationSignature::Accessor(getter.clone()),
            getter.property(),
            super::for_loops::indices_receiver,
        )
    }

    fn indices_bound(
        &self,
        getter: &KlibAccessorIdSignature,
    ) -> Result<Option<super::body_lowering::IndicesBound>, KlibBodyDeclineReason> {
        let identity = self.origin(
            &KlibDeclarationSignature::Accessor(getter.clone()),
            getter.property(),
        )?;
        let Some((_, realization)) = self
            .callees
            .source
            .external_callable_by_dependency(&identity)
        else {
            return Ok(None);
        };
        let Some(selected) = realization.klib_body_callable() else {
            return Ok(None);
        };
        let Some(bound) = super::indices_bounds::bound_member(selected, self.callees.declarations)?
        else {
            return Ok(None);
        };
        let KlibDeclarationSignature::Accessor(accessor) = &bound.declaration else {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "an `indices` bound is not a property accessor".to_owned(),
            ));
        };
        let Some((_, bound_realization)) =
            self.callees.source.external_callable_by_dependency(&bound)
        else {
            return Err(KlibBodyDeclineReason::Unjoined);
        };
        let ty = bound_realization
            .klib_body_callable()
            .ok_or(KlibBodyDeclineReason::Unjoined)?
            .ret();
        Ok(Some(super::body_lowering::IndicesBound {
            accessor: accessor.clone(),
            ty,
        }))
    }

    fn reverses_progression(
        &self,
        callee: &KlibPublicIdSignature,
    ) -> Result<bool, KlibBodyDeclineReason> {
        Ok(self
            .provider_fact(
                &KlibDeclarationSignature::Public(callee.clone()),
                callee,
                |callable| super::for_loops::reverses_progression(callable).then_some(()),
            )?
            .is_some())
    }

    fn link(
        &mut self,
        ir: &mut IrFile,
        callee: &KlibPublicIdSignature,
    ) -> Result<LinkedCallee, KlibBodyDeclineReason> {
        self.link_function(ir, callee, true)
    }

    fn link_reference(
        &mut self,
        ir: &mut IrFile,
        callee: &KlibPublicIdSignature,
    ) -> Result<LinkedCallableReference, KlibBodyDeclineReason> {
        let signature = KlibDeclarationSignature::Public(callee.clone());
        let binding = self.binding(&signature, callee)?;
        let (declaration, realization) = self
            .callees
            .source
            .external_callable_by_dependency(&binding.declaration)
            .ok_or(KlibBodyDeclineReason::Unjoined)?;
        if realization.dependency_callable.as_ref() != Some(&binding.declaration) {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "a callable reference provider changed its exact declaration".to_owned(),
            ));
        }
        let call = self.link_function(ir, callee, false)?;
        if !matches!(&call.callee, Callee::External { target, .. } if *target == declaration) {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "a callable reference changed its provider handle while linking".to_owned(),
            ));
        }
        let callable = realization
            .klib_body_callable()
            .ok_or(KlibBodyDeclineReason::Unjoined)?;
        Ok(LinkedCallableReference::new(declaration, callable, call))
    }
}

impl TemplateCalls<'_, '_> {
    fn link_function(
        &mut self,
        ir: &mut IrFile,
        callee: &KlibPublicIdSignature,
        expand: bool,
    ) -> Result<LinkedCallee, KlibBodyDeclineReason> {
        let signature = KlibDeclarationSignature::Public(callee.clone());
        let binding = self.binding(&signature, callee)?;
        let identity = &binding.declaration;
        let callee_declined = |reason| {
            KlibBodyDeclineReason::CalleeDeclined(Box::new(KlibBodyDecline::new(
                identity.declaration.clone(),
                reason,
            )))
        };
        let (arena, declaration) = self
            .callees
            .declarations
            .function(identity)
            .ok_or_else(|| callee_declined(KlibBodyDeclineReason::Unjoined))?;
        let Some((target, realization)) = self
            .callees
            .source
            .external_callable_by_dependency(identity)
        else {
            return Err(callee_declined(KlibBodyDeclineReason::SignatureMismatch(
                "the provider realizes no declaration of the exact serialized callee".to_owned(),
            )));
        };
        // A provider-authenticated primitive operator already has a target implementation.
        let primitive_operator = realization
            .callable
            .compiler_intrinsic
            .and_then(crate::ir::IrBinOp::of_primitive_operator);
        let needs_template = realization.callable.inline.can_inline()
            && primitive_operator.is_none()
            && !(self.callees.compiler_implemented)(target);
        if needs_template && (!expand || self.dependencies.is_none()) {
            return Err(KlibBodyDeclineReason::UnsupportedOperation(
                "a call of an inline dependency function from an inline template",
            ));
        }
        let mut linked = if let Some(receiver) = &declaration.dispatch_receiver {
            let KlibDeclarationSignature::Public(canonical) = &identity.declaration else {
                return Err(callee_declined(KlibBodyDeclineReason::Unjoined));
            };
            let member = MemberDeclaration {
                callee: canonical,
                arena,
                declaration,
                receiver,
                reference_dispatch: binding.dispatch.as_ref(),
            };
            member_call(self.callees.source, member, target, &realization)
                .map_err(callee_declined)?
        } else {
            let formals = realization
                .callable
                .generic_sig
                .as_deref()
                .map(|generic| generic.formals.clone())
                .unwrap_or_default();
            if !formals.is_empty() || !declaration.type_parameters.is_empty() {
                generic_call(declaration, target, &realization, formals).map_err(callee_declined)?
            } else {
                let header = function_header(None, arena, declaration).map_err(callee_declined)?;
                let (params, ret, context_count, extension_receiver, receiver) =
                    header.linked_signature();
                LinkedCallee {
                    callee: Callee::External {
                        delegated_forwarder: None,
                        target,
                        default_provider: None,
                        params: params.to_vec(),
                        ret,
                        substitutions: Vec::new(),
                        defaults: Vec::new(),
                        extension_receiver_parameter: extension_receiver
                            .then_some(context_count as u32),
                        operator: None,
                    },
                    receiver,
                    params: params.to_vec(),
                    ret,
                    context_count,
                    singleton_dispatch: None,
                    type_parameters: Vec::new(),
                    type_parameter_bounds: Some(Vec::new()),
                    class_type_parameters: Vec::new(),
                    parameter_defaults: Vec::new(),
                    vararg: None,
                    edge: Default::default(),
                }
            }
        };
        if needs_template {
            linked.callee = Callee::local(
                self.dependency_template(ir, identity, &realization)
                    .map_err(callee_declined)?,
            );
        }
        Ok(linked)
    }

    fn dependency_template(
        &mut self,
        ir: &mut IrFile,
        identity: &KlibDependencyCallable,
        realization: &ExternalCallableRealization,
    ) -> Result<FunId, KlibBodyDeclineReason> {
        let dependencies = self
            .dependencies
            .as_deref_mut()
            .expect("consumer-side expansion");
        if let Some(&function) = dependencies.lowered.get(identity) {
            return Ok(function);
        }
        let callable = realization
            .klib_body_callable()
            .ok_or(KlibBodyDeclineReason::Unjoined)?;
        if callable.identity() != identity {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "a nested inline call selected another declaration".to_owned(),
            ));
        }
        if !dependencies.active.insert(identity.clone()) {
            return Err(KlibBodyDeclineReason::UnsupportedOperation(
                "a recursive inline function",
            ));
        }
        let template = lower_selected(
            ir,
            realization,
            callable,
            self.prepared_bodies,
            self.callees,
            Some(dependencies),
        );
        dependencies.active.remove(identity);
        let template = template?;
        if !template.class_type_parameters.is_empty() {
            return Err(KlibBodyDeclineReason::UnsupportedOperation(
                "a nested inline call that binds class type parameters",
            ));
        }
        dependencies
            .lowered
            .insert(identity.clone(), template.function);
        Ok(template.function)
    }
}

fn linked_type_parameter_bounds(
    declaration: &crate::metadata::klib_ir::tree::KlibIrFunction,
    realization: &ExternalCallableRealization,
    formal_count: usize,
) -> Result<Option<Vec<Vec<Ty>>>, KlibBodyDeclineReason> {
    if declaration.type_parameters.len() != formal_count {
        return Err(KlibBodyDeclineReason::SignatureMismatch(format!(
            "{} serialized type parameters, {} selected",
            declaration.type_parameters.len(),
            formal_count
        )));
    }
    Ok(realization
        .callable
        .generic_sig
        .as_ref()
        .map(|signature| signature.formal_bounds.clone()))
}

/// A template's call of the generic top-level function or extension `declaration`, by the
/// provider's identity `target`. Its signature is the provider's, naming the provider's type
/// parameters `formals`, which each call binds to its type arguments.
fn generic_call(
    declaration: &crate::metadata::klib_ir::tree::KlibIrFunction,
    target: ExternalCallableId,
    realization: &ExternalCallableRealization,
    formals: Vec<crate::types::TyParamName>,
) -> Result<LinkedCallee, KlibBodyDeclineReason> {
    let type_parameter_bounds =
        linked_type_parameter_bounds(declaration, realization, formals.len())?;
    let extension = declaration.extension_receiver.is_some();
    let expected_kind = if extension {
        ExternalCallableKind::Extension
    } else {
        ExternalCallableKind::TopLevel
    };
    let context_count = realization.callable.context_count;
    let params = realization.callable.params.clone();
    if realization.kind != expected_kind
        || context_count != declaration.context_parameters.len()
        || params.len()
            != context_count + usize::from(extension) + declaration.regular_parameters.len()
    {
        return Err(KlibBodyDeclineReason::SignatureMismatch(format!(
            "the serialized declaration is selected as a {:?} with {} parameters",
            realization.kind,
            params.len()
        )));
    }
    let ret = realization.callable.ret;
    Ok(LinkedCallee {
        callee: Callee::External {
            delegated_forwarder: None,
            target,
            default_provider: None,
            params: params.to_vec(),
            ret,
            substitutions: Vec::new(),
            defaults: Vec::new(),
            extension_receiver_parameter: extension.then_some(context_count as u32),
            operator: None,
        },
        receiver: None,
        params: params.to_vec(),
        ret,
        context_count,
        singleton_dispatch: None,
        type_parameters: formals,
        type_parameter_bounds,
        class_type_parameters: Vec::new(),
        parameter_defaults: Vec::new(),
        vararg: None,
        edge: Default::default(),
    })
}

/// A serialized member declaration a template calls, with the dispatch receiver it declares.
struct MemberDeclaration<'a> {
    callee: &'a KlibPublicIdSignature,
    arena: &'a crate::metadata::klib_ir::tree::KlibIrArena,
    declaration: &'a crate::metadata::klib_ir::tree::KlibIrFunction,
    receiver: &'a crate::metadata::klib_ir::tree::KlibIrParameter,
    reference_dispatch: Option<&'a KlibReferenceDispatch>,
}

/// A template's call of the member `callee`, by the provider's identity `target`. Its signature is
/// the provider's: any type parameters of the member follow the provider's generic signature, an
/// extension receiver remains declined, and the serialized declaration must belong to the class
/// metadata names as its owner. The dispatch receiver is read at its class's type, applied to the
/// class's own type parameters when the class is generic.
fn member_call(
    source: &dyn crate::symbol_source::SymbolSource,
    member: MemberDeclaration<'_>,
    target: ExternalCallableId,
    realization: &ExternalCallableRealization,
) -> Result<LinkedCallee, KlibBodyDeclineReason> {
    let MemberDeclaration {
        callee,
        arena,
        declaration,
        receiver,
        reference_dispatch,
    } = member;
    let formals = realization
        .callable
        .generic_sig
        .as_deref()
        .map(|generic| generic.formals.clone())
        .unwrap_or_default();
    let type_parameter_bounds =
        linked_type_parameter_bounds(declaration, realization, formals.len())?
            .or_else(|| Some(Vec::new()));
    if declaration.extension_receiver.is_some() {
        return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
            "a member extension",
        ));
    }
    let owner = member_owner(callee)?;
    if realization.declaration_owner != Some(SemanticCallableOwner::Classifier(owner)) {
        return Err(KlibBodyDeclineReason::SignatureMismatch(format!(
            "the serialized member of {owner:?} is selected as one of {:?}",
            realization.declaration_owner
        )));
    }
    let (receiver, class_type_parameters) = if let Some(dispatch) = reference_dispatch {
        // The reference binder proved the applied parent before publication. This bounded slice
        // has no class-dependent parameter/result positions; keep the referenced receiver itself
        // rather than redoing a hierarchy walk while lowering its call.
        if dispatch.declaring_receiver.obj_internal() != Some(owner)
            || !formals.is_empty()
            || realization.callable.ret.mentions_ty_param()
            || !realization.callable.params.is_empty()
        {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "an inherited reference disagrees with its frozen dispatch contract".to_owned(),
            ));
        }
        (dispatch.receiver, Vec::new())
    } else {
        class_receiver(source, owner, arena, receiver)?
    };
    let params = realization.callable.params.clone();
    let ret = realization.callable.ret;
    Ok(LinkedCallee {
        callee: Callee::External {
            delegated_forwarder: None,
            target,
            default_provider: None,
            params: params.to_vec(),
            ret,
            substitutions: Vec::new(),
            defaults: Vec::new(),
            extension_receiver_parameter: None,
            operator: None,
        },
        receiver: Some(receiver),
        params: params.to_vec(),
        ret,
        context_count: realization.callable.context_count,
        singleton_dispatch: None,
        type_parameters: formals,
        type_parameter_bounds,
        class_type_parameters,
        parameter_defaults: Vec::new(),
        vararg: None,
        edge: Default::default(),
    })
}

/// The dispatch receiver an access through the non-generic accessor `declaration` reads, by the
/// provider's realization of it: a member's must belong to the class metadata names as its owner
/// and is read at the serialized receiver's type, the argument the call passes.
/// The type a member of `owner` reads its dispatch receiver at, with the class's type parameters
/// a call binds from its receiver: the serialized receiver's type for a non-generic class, and the
/// class applied to its own type parameters, as the provider names them, for a generic one.
fn class_receiver(
    source: &dyn crate::symbol_source::SymbolSource,
    owner: crate::types::TypeName,
    arena: &crate::metadata::klib_ir::tree::KlibIrArena,
    receiver: &crate::metadata::klib_ir::tree::KlibIrParameter,
) -> Result<(Ty, Vec<String>), KlibBodyDeclineReason> {
    let Some(record) = source.classifier(owner) else {
        return Err(KlibBodyDeclineReason::SignatureMismatch(format!(
            "no class {owner:?} declares the serialized member"
        )));
    };
    let formals = record.type_params().clone();
    if formals.is_empty() {
        return Ok((
            semantic_type(arena, &KlibTypeParameters::default(), receiver.ty)?,
            formals,
        ));
    }
    let arguments = formals
        .iter()
        .enumerate()
        .map(|(index, formal)| {
            let bound = record
                .type_param_bounds()
                .get(index)
                .and_then(|bounds| bounds.first().copied())
                .unwrap_or(Ty::nullable(Ty::obj("kotlin/Any")));
            Ty::ty_param(formal, bound)
        })
        .collect::<Vec<_>>();
    Ok((Ty::obj_args_name(owner, &arguments), formals))
}

#[cfg(test)]
mod tests {
    use super::{expansion_modes, modifiers_with_receiver};
    use crate::klib_lowering::decline::KlibBodyDeclineReason;
    use crate::types::{InlineExpansionMode, InlineParameterModifier, Ty};

    fn function() -> Ty {
        Ty::fun_with_shape(vec![Ty::Int], Ty::Unit, 0, false, false)
    }

    #[test]
    fn a_selected_modifier_decides_each_function_parameter_and_the_receiver_writes_none() {
        let params = [
            Ty::Int,
            function(),
            function(),
            function(),
            Ty::nullable(function()),
        ];
        let modifiers = [
            InlineParameterModifier::None,
            InlineParameterModifier::Noinline,
            InlineParameterModifier::Crossinline,
            InlineParameterModifier::None,
        ];
        assert_eq!(
            expansion_modes(&params, Some(0), &modifiers),
            Ok(vec![
                InlineExpansionMode::Receiver,
                InlineExpansionMode::Splice,
                InlineExpansionMode::Materialize,
                InlineExpansionMode::Splice,
                InlineExpansionMode::Materialize,
            ])
        );
        assert_eq!(
            modifiers_with_receiver(&modifiers, Some(0)),
            [
                InlineParameterModifier::None,
                InlineParameterModifier::None,
                InlineParameterModifier::Noinline,
                InlineParameterModifier::Crossinline,
                InlineParameterModifier::None,
            ]
        );
    }

    #[test]
    fn modifiers_for_another_parameter_list_decline() {
        assert_eq!(
            expansion_modes(&[function()], None, &[]),
            Err(KlibBodyDeclineReason::SignatureMismatch(
                "1 parameters serialized, 0 inline modifiers selected".to_owned()
            ))
        );
    }
}
