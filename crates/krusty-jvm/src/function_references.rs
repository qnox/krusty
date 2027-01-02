//! JVM realization of checked dependency function references.
//!
//! FIR has already selected the declaration and fixed the logical invocation signature. This pass
//! performs one provider-identity lookup to attach JVM owner/name/descriptor facts and synthesizes
//! the runtime `FunctionReferenceImpl` carrier; it does not resolve a source name or select an
//! overload.

use krusty::fir::ExternalCallableId;
use krusty::ir::{ExprId, FrDispatch, FuncRef, IrClass, IrExpr, IrFile};
use krusty::jvm::classpath::ExternalCallableKind;
use krusty::types::{type_name, Ty, TyKind};

mod fun_interface_constructor;
mod projected_sam;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum FunctionReferenceRealizationTarget {
    External(ExternalCallableId),
    Module(krusty::fir::CallableId),
    Adapter(krusty::ir::FunId),
    /// kotlinc's JVM lowering fails on this reference ([`kotlinc_cannot_lower_bound_values`]).
    KotlincLoweringFails,
    Invalid,
}

/// The JVM type of a reflected declaration slot specialized through a covariant capture. The
/// capture records its exact upper bound, which is the declaration's erased value type. An `in`
/// projection records only a lower bound and remains intact for the descriptor boundary to erase
/// to `Object`; it cannot be narrowed to its write-only lower bound.
fn reflection_descriptor_ty(ty: Ty) -> Ty {
    match ty.kind() {
        TyKind::OutProjection(upper_bound) | TyKind::StarProjection(upper_bound) => upper_bound,
        _ => ty,
    }
}

/// Reflection names the method the declaration was compiled as. A use-site specialization of
/// that declaration (`::foo` typed `KFunction1<Int, Int>`) belongs to the adapter, not to this
/// descriptor: the generic method is still the declaration's erased JVM signature
/// (`foo(Ljava/lang/Object;)Ljava/lang/Object;` for an unbounded `T`, and
/// `foo(Ljava/lang/CharSequence;)Ljava/lang/CharSequence;` when `T : CharSequence`).
///
/// A companion-associated extension's receiver names the classifier whose static scope it joins.
/// It is not a parameter of the method kotlin-reflect looks up. The receiver is identified by the
/// parameter identity parallel to the declaration parameter; a signature whose identities do not
/// line up is not a different reflection shape.
fn module_declaration_reflection(
    declaration: &krusty::ir::IrModuleCallable,
) -> Result<(Vec<Ty>, Ty), FunctionReferenceRealizationTarget> {
    let companion = declaration
        .flags
        .has(krusty::fir::DeclarationFlags::COMPANION);
    let parameters = if companion {
        if declaration.parameters.len() != declaration.parameter_identities.len() {
            return Err(FunctionReferenceRealizationTarget::Invalid);
        }
        declaration
            .parameters
            .iter()
            .zip(declaration.parameter_identities.iter())
            .filter(|(_, identity)| identity.role != krusty::ir::IrParameterRole::ExtensionReceiver)
            .map(|(parameter, _)| *parameter)
            .collect()
    } else {
        declaration.parameters.to_vec()
    };
    let parameters = super::generic_erasure::erased_callable_parameters(
        &parameters,
        &declaration.type_parameters,
    );
    let result = super::generic_erasure::erased_callable_parameters(
        std::slice::from_ref(&declaration.result),
        &declaration.type_parameters,
    );
    let Some(result) = result.into_iter().next() else {
        return Err(FunctionReferenceRealizationTarget::Invalid);
    };
    Ok((parameters, result))
}

/// The class a callable reference at `expression` compiles to: the name the source file's
/// local-class naming walk gives it. A reference that walk never saw (one lowering synthesized, or
/// a second copy an inline splice made) keeps an internal name.
pub(super) fn reference_class_name(
    ir: &IrFile,
    current_facade: &str,
    expression: usize,
    kind: &str,
) -> krusty::types::TypeName {
    u32::try_from(expression)
        .ok()
        .and_then(|raw| crate::local_class_names::callable_reference_name(ir, raw))
        // A second node carrying the same source name is a copy of the first; it cannot share
        // the class.
        .filter(|name| ir.classes.iter().all(|class| class.fq_name != *name))
        .unwrap_or_else(|| type_name(&format!("{current_facade}$fir${kind}${}", ir.classes.len())))
}

/// What a carrier reflects for a dependency target: kotlinc names the declaration's physical
/// owner and JVM signature, except that a member is owned by the classifier it was referenced on.
/// A top-level or extension function is flagged top-level, as its owner is a file facade; a static
/// function a classifier declares, such as a Java static method, is not. A package
/// builtin the compiler implements has no facade: kotlinc reflects it on `Intrinsics.Kotlin`, not
/// top-level, with the JVM signature its declaration maps to.
fn external_reflection(
    callables: &krusty::backend::CheckedBackendCallables,
    declaration: ExternalCallableId,
    receiver: Option<Ty>,
    suspend: bool,
) -> Result<
    (
        Option<krusty::types::TypeName>,
        String,
        bool,
        Option<String>,
    ),
    FunctionReferenceRealizationTarget,
> {
    let callable = callables
        .callable(declaration)
        .cloned()
        .ok_or(FunctionReferenceRealizationTarget::External(declaration))?;
    let name = callable
        .reflection_name
        .clone()
        .unwrap_or_else(|| callable.name.clone());
    let physical_name = callable.physical_name().to_string();
    let descriptor = if callable.descriptor.is_empty() {
        // A compiler-implemented declaration has no JVM method; its signature is the one its
        // declaration maps to. That includes a member the provider realizes as a compiler
        // operation (an array's `get`), which kotlinc reflects by that same mapped signature.
        let compiler_implemented = callable.compiler_intrinsic.is_some()
            || matches!(
                callable.member_realization,
                krusty::libraries::MemberRealization::Intrinsic(_)
            );
        if !compiler_implemented {
            return Err(FunctionReferenceRealizationTarget::External(declaration));
        }
        let parameters = callable
            .physical_params
            .iter()
            .map(krusty::jvm::physical_type::ir_ty_to_jvm)
            .collect::<Vec<_>>();
        krusty::jvm::names::method_descriptor(
            &parameters,
            krusty::jvm::physical_type::ir_ty_to_jvm(&callable.physical_ret),
        )
    } else {
        callable.descriptor.clone()
    };
    let (owner_class, physical_name, top_level) = match callable.kind {
        ExternalCallableKind::TopLevel | ExternalCallableKind::Extension
            if callable.descriptor.is_empty() =>
        {
            (
                Some(krusty::types::wk::kotlin_intrinsics_reflection_owner()),
                physical_name.as_str(),
                false,
            )
        }
        // A Java static method is owned by its class, not by a file facade.
        ExternalCallableKind::TopLevel | ExternalCallableKind::Extension => (
            // An `@InlineOnly` function has a body on its package-private multifile part only; the
            // reference's reflection owner is the public facade the part's own metadata names, as
            // kotlinc names it.
            Some(callable.multifile_facade.unwrap_or(callable.physical_owner)),
            physical_name.as_str(),
            !matches!(
                callable.declaration_owner,
                Some(krusty::types::SemanticCallableOwner::Classifier(_))
            ),
        ),
        ExternalCallableKind::Member => (
            receiver.and_then(Ty::kotlin_class_internal),
            krusty::jvm::names::mapped_builtin_virtual_name(
                callable.physical_owner,
                &physical_name,
                &descriptor,
            ),
            false,
        ),
        // A selected function reference names a function, never a constructor or a field.
        _ => return Err(FunctionReferenceRealizationTarget::External(declaration)),
    };
    // A suspend declaration is published by its logical signature; the method it reflects takes
    // the continuation and returns `Object`.
    let descriptor = if suspend {
        crate::suspend::cps_descriptor(&descriptor)
    } else {
        descriptor
    };
    let signature = format!("{physical_name}{descriptor}");
    Ok((owner_class, name, top_level, Some(signature)))
}

/// The scope the reference at `expression` is written in, which its class is enclosed by.
pub(super) fn reference_enclosure(
    ir: &IrFile,
    expression: usize,
) -> Option<krusty::ir::IrEnclosure> {
    u32::try_from(expression)
        .ok()
        .and_then(|raw| ir.callable_reference_enclosures.get(&raw))
        .copied()
}

/// The file facades the module's references can name: the one this file compiles to, and each
/// source file's by its stem.
#[derive(Clone, Copy)]
pub(super) struct Facades<'a> {
    pub(super) current: &'a str,
    pub(super) facades: &'a [crate::file_facades::FacadeClass],
}

/// Where a reference sits and what its adapter allows: the node, the class that owns the adapter
/// (when one does) and whether the adapter becomes the carrier's own `invoke`.
struct AdapterSite {
    expression: usize,
    adapter_owner: Option<krusty::types::TypeName>,
    own_invoke: bool,
    /// The reference is the whole of a Kotlin fun interface conversion, so no carrier class is
    /// written: its identity is returned for the converting class to reflect.
    fuse: bool,
}

/// Parameter contracts and receiver evaluation of a carrier's specialized `invoke`.
struct OwnInvokeParameters {
    bound: bool,
    spill_outer_receiver: bool,
    /// The adapter is an array classifier's constructor, which builds the array itself.
    builds_array: bool,
    /// An adapted parameter is omitted in favor of its default value (`$default` follows).
    has_omitted_defaults: bool,
    checks: Vec<Option<krusty::ir::IrParameterCheck>>,
}

impl OwnInvokeParameters {
    fn new(
        ir: &IrFile,
        reference: &krusty::ir::IrCallableReference,
        signature: &krusty::types::FnSig,
    ) -> Result<Self, FunctionReferenceRealizationTarget> {
        let bound = reference.bound_receiver.is_some();
        let constructor = reference.constructs();
        // The declared parameter each invoke parameter reaches: the one at its own position for a
        // plain constructor reference, the one an adapted argument takes it for, and the enclosing
        // instance slot of an unbound inner constructor for the leading invoke parameter.
        let declared_parameters = if constructor {
            // An unbound inner constructor passes its enclosing instance as the first invoke
            // argument. A bound reference removes that slot from invoke, but it is still part
            // of the constructor's recorded declaration signature.
            let parameters = reference
                .declaration_parameters
                .get(usize::from(bound)..)
                .ok_or(FunctionReferenceRealizationTarget::Invalid)?;
            let declared_for = |index: usize| -> Option<Ty> {
                match reference.adaptation.as_deref() {
                    None => (parameters.len() == signature.params.len())
                        .then(|| parameters.get(index).copied())
                        .flatten(),
                    Some(adaptation) => {
                        let enclosing = parameters.len().checked_sub(adaptation.arguments.len())?;
                        if index < enclosing {
                            return parameters.get(index).copied();
                        }
                        let position = adaptation.arguments.iter().position(|argument| {
                            matches!(
                                argument,
                                krusty::fir::FirAdaptedReferenceArgument::Value(source)
                                    if *source as usize == index
                            )
                        })?;
                        parameters.get(position + enclosing).copied()
                    }
                }
            };
            if reference.adaptation.is_none() && parameters.len() != signature.params.len() {
                return Err(FunctionReferenceRealizationTarget::Invalid);
            }
            Some(
                (0..signature.params.len())
                    .map(declared_for)
                    .collect::<Vec<_>>(),
            )
        } else {
            None
        };
        let checks = signature
            .params
            .iter()
            .enumerate()
            .map(|(index, ty)| {
                // A Java platform constructor parameter remains flexible in this adapter even
                // when the use site views the reference as a non-null function type.
                let platform_parameter = declared_parameters.as_ref().is_some_and(|parameters| {
                    parameters[index].is_some_and(|declared| {
                        matches!(declared.kind(), TyKind::PlatformNullable(_))
                    })
                });
                let ty = reference.adapter_input_types.get(index).unwrap_or(ty);
                (!signature.suspend
                    && !platform_parameter
                    && ty.is_reference()
                    && !crate::declared_type_nullability::admits_null_by_some_bound(ir, *ty))
                .then_some(krusty::ir::IrParameterCheck::NonNull)
            })
            .collect();
        Ok(Self {
            bound,
            spill_outer_receiver: constructor && bound,
            builds_array: matches!(
                reference.target,
                krusty::ir::IrCallableReferenceTarget::Classifier {
                    operation: krusty::ir::IrClassifierCallable::ArrayConstructor,
                    ..
                }
            ),
            has_omitted_defaults: reference.adaptation.as_deref().is_some_and(|adaptation| {
                adaptation.arguments.iter().any(|argument| {
                    matches!(argument, krusty::fir::FirAdaptedReferenceArgument::Default)
                })
            }),
            checks,
        })
    }
}

/// The class the first node of a source reference was realized as, with what a copy needs to
/// instantiate it.
struct SharedCarrier {
    adapter: krusty::ir::FunId,
    class: krusty::ir::ClassId,
    /// The captures' physical types, before a bound-context array replaces its values.
    capture_types: Vec<Ty>,
    bound: bool,
}

/// The carrier class of each source reference realized so far, by the name the local-class walk
/// gave it.
type CarrierClasses = krusty::fx_hash::HashMap<krusty::types::TypeName, SharedCarrier>;

fn realize_adapter_reference(
    ir: &mut IrFile,
    callables: &krusty::backend::CheckedBackendCallables,
    facades: Facades<'_>,
    site: AdapterSite,
    carriers: &mut CarrierClasses,
    reference: krusty::ir::IrCallableReference,
) -> Result<Option<(krusty::types::TypeName, FuncRef)>, FunctionReferenceRealizationTarget> {
    let AdapterSite {
        expression,
        adapter_owner,
        own_invoke,
        fuse,
    } = site;
    if kotlinc_cannot_lower_bound_values(
        ir,
        reference.bound_contexts as usize,
        reference.bound_receiver.is_some(),
    ) {
        return Err(FunctionReferenceRealizationTarget::KotlincLoweringFails);
    }
    // Nodes that carry one source reference's name are copies of it (an inline splice copies the
    // node and its adapter, and a lambda keeps a template beside its implementation). They are one
    // class, which each copy instantiates with its own captures. The first copy's own `invoke` may
    // already have taken the adapter apart, so a copy reads nothing from it.
    let named = crate::local_class_names::callable_reference_name(ir, expression as u32);
    let shared = named.and_then(|name| {
        carriers
            .get(&name)
            .filter(|shared| shared.adapter == reference.adapter)
            .map(|shared| {
                (
                    name,
                    shared.class,
                    shared.capture_types.clone(),
                    shared.bound,
                )
            })
    });
    if let Some((name, class, capture_types, bound)) = shared {
        let carrier = carrier_expression(
            ir,
            CarrierShape {
                internal: name,
                class,
                capture_types,
                bound,
                bound_contexts: reference.bound_contexts as usize,
            },
            reference.captures,
            reference.bound_receiver,
        );
        install_carrier(ir, expression, carrier, name);
        return Ok(None);
    }
    let function = ir
        .functions
        .get(reference.adapter as usize)
        .ok_or(FunctionReferenceRealizationTarget::Adapter(
            reference.adapter,
        ))?
        .clone();
    let semantic_type = reference.function_type.non_null();
    let TyKind::Fun(function_type) = semantic_type.kind() else {
        return Err(FunctionReferenceRealizationTarget::Invalid);
    };
    let invoke_type = if own_invoke {
        let inputs = function_type
            .params
            .iter()
            .enumerate()
            .map(|(index, source)| {
                reference
                    .adapter_input_types
                    .get(index)
                    .copied()
                    .filter(|target| {
                        source.non_null().is_reference_array()
                            && target.non_null().is_reference_array()
                            && physical_array_type(*source) != physical_array_type(*target)
                    })
                    .unwrap_or(*source)
            })
            .collect();
        function_type.with_components(inputs, function_type.ret)
    } else {
        semantic_type
    };
    let TyKind::Fun(function_type) = invoke_type.kind() else {
        unreachable!("the carrier's invoke has a function type");
    };
    let arity = u8::try_from(function_type.params.len())
        .map_err(|_| FunctionReferenceRealizationTarget::Invalid)?;
    let own_invoke_parameters = own_invoke
        .then(|| OwnInvokeParameters::new(ir, &reference, function_type))
        .transpose()?;
    // Values bound for context parameters live in the runtime's `boundContextArguments`, ahead
    // of the field captures.
    let bound_contexts = reference.bound_contexts as usize;
    if bound_contexts > reference.captures.len() {
        return Err(FunctionReferenceRealizationTarget::Invalid);
    }
    // A shared mutable capture travels as its JVM holder, as the adapter declares it.
    let capture_types = holder_parameters(
        ir,
        reference.adapter,
        function.params.get(..reference.captures.len()).ok_or(
            FunctionReferenceRealizationTarget::Adapter(reference.adapter),
        )?,
    );
    if adapter_owner.is_some() && !fuse {
        // The carrier is a separate JVM class. A class-owned common adapter therefore crosses a
        // classfile access boundary even though both artifacts represent one Kotlin lexical scope.
        // The adapter has no source declaration or metadata entry, so expose it only physically and
        // mark it synthetic rather than leaking an access-bridge decision into common lowering.
        ir.set_method_visibility(reference.adapter, krusty::types::Visibility::Public);
        ir.synthetic_methods.insert(reference.adapter);
    }
    let adaptation_flags = i32::from(reference.adaptation_flags(ir.reference));
    let adapted = reference.is_adapted();
    let constructor = reference.constructs();
    let (capture_fields, capture_parameters): (Vec<_>, Vec<_>) =
        local_capture_fields(ir, &reference)
            .unwrap_or_else(|| {
                (0..reference.captures.len() - bound_contexts)
                    .map(|index| {
                        let name = format!("$captured${index}");
                        (name.clone(), name)
                    })
                    .collect()
            })
            .into_iter()
            .unzip();
    let mut module_reflection = None;
    let reflected_function = match reference.target {
        krusty::ir::IrCallableReferenceTarget::Module(target) => {
            ir.checked_callable_functions.get(&target).copied()
        }
        _ => None,
    };
    let reflected = match reference.target {
        krusty::ir::IrCallableReferenceTarget::Module(_) => krusty::ir::ReflectedCallable::Source,
        krusty::ir::IrCallableReferenceTarget::Local { function, .. } => {
            krusty::ir::ReflectedCallable::LocalFunction(function)
        }
        krusty::ir::IrCallableReferenceTarget::Constructor { .. } => {
            krusty::ir::ReflectedCallable::Constructor
        }
        // A classifier callable is a source declaration of that classifier, reflected by the
        // operation's Kotlin name.
        krusty::ir::IrCallableReferenceTarget::Classifier { .. } => {
            krusty::ir::ReflectedCallable::Source
        }
        // A conversion is a compiler builtin whose reflected name and signature are fixed.
        krusty::ir::IrCallableReferenceTarget::External { .. }
        | krusty::ir::IrCallableReferenceTarget::FunctionValueConversion { .. }
        | krusty::ir::IrCallableReferenceTarget::FunctionInvoke => {
            krusty::ir::ReflectedCallable::Physical
        }
        // A property reference value is the property reference's carrier, never this one.
        krusty::ir::IrCallableReferenceTarget::Property(_) => {
            return Err(FunctionReferenceRealizationTarget::Invalid);
        }
    };
    // A local function is reflected by the physical signature it was lifted to, in which a
    // shared mutable capture is its JVM holder.
    let lifted = match reference.target {
        krusty::ir::IrCallableReferenceTarget::Local { function, .. } => {
            let lifted = ir
                .functions
                .get(function as usize)
                .ok_or(FunctionReferenceRealizationTarget::Adapter(function))?;
            Some((holder_parameters(ir, function, &lifted.params), lifted.ret))
        }
        _ => None,
    };
    let fun_interface_constructor = matches!(
        &reference.target,
        krusty::ir::IrCallableReferenceTarget::Classifier {
            operation: krusty::ir::IrClassifierCallable::SamConstructor,
            ..
        }
    );
    let inherited_owner = reference.reflection_owner;
    // The name a module callable is signed under when `@JvmName` renames it; `fn_name` stays the
    // Kotlin name `getName` reports.
    let mut physical_name = None;
    let module_target = match reference.target {
        krusty::ir::IrCallableReferenceTarget::Module(target) => Some(target),
        _ => None,
    };
    let (owner_class, name, top_level, reflection_signature) = match reference.target {
        krusty::ir::IrCallableReferenceTarget::Module(target) => {
            let declaration = ir
                .referenced_module_callables
                .get(&target)
                .ok_or(FunctionReferenceRealizationTarget::Module(target))?;
            // A companion-block member is reflected on the class that declared its block, like
            // any member of it; only a package declaration is owned by a file facade, the one of
            // the file declaring it.
            let (owner, top_level) = match (declaration.placement, declaration.owner) {
                (krusty::ir::IrStaticPlacement::CompanionBlock { declaring_class }, _) => {
                    (Some(declaring_class), false)
                }
                (krusty::ir::IrStaticPlacement::Package, Some(owner)) => {
                    // `A::foo` names the member on A even when the declaration lives on a supertype.
                    // kotlin-reflect substitutes the return type from that owner (`test.A?`), not
                    // from the declaring class (`T?`). `H<A>::foo` still names H.
                    (Some(inherited_owner.unwrap_or(owner)), false)
                }
                (krusty::ir::IrStaticPlacement::Package, None) => (
                    Some(
                        super::module_calls::facade_for(declaration.source, facades.facades)
                            .ok_or(FunctionReferenceRealizationTarget::Module(target))?,
                    ),
                    true,
                ),
            };
            module_reflection = Some(module_declaration_reflection(declaration)?);
            physical_name = super::module_calls::header_jvm_name(&declaration.annotations)
                .map_err(|()| FunctionReferenceRealizationTarget::Module(target))?
                .map(str::to_owned);
            (owner, declaration.name.to_string(), top_level, None)
        }
        krusty::ir::IrCallableReferenceTarget::Constructor { classifier, .. } => {
            (Some(classifier), "<init>".to_string(), false, None)
        }
        krusty::ir::IrCallableReferenceTarget::Classifier {
            classifier,
            operation,
        } => match operation {
            krusty::ir::IrClassifierCallable::EnumValueOf => {
                (Some(classifier), "valueOf".to_string(), false, None)
            }
            krusty::ir::IrClassifierCallable::ArrayConstructor => {
                (Some(classifier), "<init>".to_string(), false, None)
            }
            krusty::ir::IrClassifierCallable::SamConstructor => {
                // The runtime carrier stores only the interface `Class`. A capture or a bound
                // receiver has no slot on `FunInterfaceConstructorReference`.
                if !reference.captures.is_empty() || reference.bound_receiver.is_some() {
                    return Err(FunctionReferenceRealizationTarget::Invalid);
                }
                (Some(classifier), "<init>".to_string(), false, None)
            }
        },
        // A local function has no declaration of its own on the JVM: kotlinc reflects it on
        // `Intrinsics.Kotlin`, not top-level, under the function it was lifted to.
        krusty::ir::IrCallableReferenceTarget::Local { name, .. } => (
            Some(krusty::types::wk::kotlin_intrinsics_reflection_owner()),
            name.into(),
            false,
            None,
        ),
        krusty::ir::IrCallableReferenceTarget::External {
            declaration,
            receiver,
        } => external_reflection(
            callables,
            declaration,
            receiver,
            reference.declaration_suspend,
        )?,
        // kotlinc reflects every function-value conversion, suspend or `Unit`, as a synthesized
        // `suspendConversion<N>` compiler builtin on `Intrinsics.Kotlin`.
        krusty::ir::IrCallableReferenceTarget::FunctionValueConversion { ordinal } => (
            Some(krusty::types::wk::kotlin_intrinsics_reflection_owner()),
            format!("suspendConversion{ordinal}"),
            false,
            None,
        ),
        krusty::ir::IrCallableReferenceTarget::FunctionInvoke => {
            let arity =
                reference.declaration_parameters.len() + usize::from(reference.declaration_suspend);
            let owner = type_name(&krusty::jvm::names::function_interface_internal_name(arity));
            let erased = if krusty::jvm::names::uses_function_n(arity) {
                "[Ljava/lang/Object;".to_string()
            } else {
                "Ljava/lang/Object;".repeat(arity)
            };
            (
                Some(owner),
                "invoke".to_string(),
                false,
                Some(format!("invoke({erased})Ljava/lang/Object;")),
            )
        }
        krusty::ir::IrCallableReferenceTarget::Property(_) => {
            return Err(FunctionReferenceRealizationTarget::Invalid);
        }
    };
    let bound = reference.bound_receiver.is_some();
    let continuation = Ty::obj("kotlin/coroutines/Continuation");
    let mut invoke_parameters = function_type.params.clone();
    let mut target_parameters = holder_parameters(ir, reference.adapter, &function.params);
    let mut invoke_result = function_type.ret;
    let mut target_result = function.ret;
    if function_type.suspend {
        invoke_parameters.push(continuation);
        target_parameters.push(continuation);
        invoke_result = Ty::obj("kotlin/Any");
        target_result = Ty::obj("kotlin/Any");
    }
    let (mut reflection_parameters, mut reflection_result) = if let Some(lifted) = lifted {
        lifted
    } else if let Some(declared) = module_reflection {
        // The published declaration signature, not the use-site specialization stored on the
        // reference. A local function is reflected by the signature it was lifted to instead.
        declared
    } else {
        // A constructor is reflected by its `<init>` descriptor, which returns `V` whatever
        // class it constructs.
        let result = if constructor {
            Ty::Unit
        } else {
            reference.declaration_result
        };
        (reference.declaration_parameters.into_vec(), result)
    };
    // A projection left in that signature is not a JVM value type: the carrier's physical
    // reflection descriptor uses its readable upper bound. This is representation of an
    // already-selected declaration, not another resolution or a descriptor fallback.
    reflection_parameters = reflection_parameters
        .into_iter()
        .map(reflection_descriptor_ty)
        .collect();
    reflection_result = reflection_descriptor_ty(reflection_result);
    if reference.declaration_suspend {
        reflection_parameters.push(continuation);
        reflection_result = Ty::obj("kotlin/Any");
    }
    let (internal, class) = {
        let internal = reference_class_name(ir, facades.current, expression, "function");
        let mut class = IrClass::synthetic(internal);
        class.enclosure = reference_enclosure(ir, expression);
        class.superclass = type_name(if fun_interface_constructor {
            "kotlin/jvm/internal/FunInterfaceConstructorReference"
        } else if adapted {
            "kotlin/jvm/internal/AdaptedFunctionReference"
        } else {
            "kotlin/jvm/internal/FunctionReferenceImpl"
        });
        class.func_ref = Some(FuncRef {
            adapted,
            fun_interface_constructor,
            bound,
            bound_contexts: reference.bound_contexts,
            field_capture_count: u32::try_from(reference.captures.len())
                .map_err(|_| FunctionReferenceRealizationTarget::Invalid)?,
            capture_fields,
            capture_parameters,
            arity,
            is_suspend: function_type.suspend,
            declaration_suspend: reference.declaration_suspend,
            module_target,
            local_target: Some(reference.adapter),
            owner_class,
            fn_name: name,
            flags: i32::from(top_level) | (adaptation_flags << 1),
            dispatch: if bound {
                FrDispatch::StaticBound
            } else {
                FrDispatch::Static
            },
            call_owner: adapter_owner,
            call_name: function.name,
            reflection_name: physical_name,
            reflection_receiver_parameter: false,
            reflection_target_ret_ty: Some(reflection_result),
            reflection_target_param_tys: Some(reflection_parameters),
            call_interface: false,
            param_tys: invoke_parameters,
            ret_ty: invoke_result,
            target_param_tys: target_parameters,
            target_ret_ty: target_result,
            unbox_params: vec![None; function_type.params.len()],
            unbox_param_nullable: vec![false; function_type.params.len()],
            box_ret: None,
            staticbound_recv_unbox: None,
            bound_context_unbox: Vec::new(),
            invoke: None,
            function_type: invoke_type,
            reflection_signature,
            reflected,
            reflected_function,
            invoke_renamed: false,
        });
        if fuse {
            let func_ref = class
                .func_ref
                .take()
                .expect("a reference's identity was just recorded");
            return Ok(Some((internal, func_ref)));
        }
        let class = ir.add_generated_class(class);
        if let Some(parameters) = own_invoke_parameters {
            realize_own_invoke(
                ir,
                expression,
                class,
                reference.adapter,
                function_type,
                parameters,
            );
        }
        if named == Some(internal) {
            carriers.insert(
                internal,
                SharedCarrier {
                    adapter: reference.adapter,
                    class,
                    capture_types: capture_types.clone(),
                    bound,
                },
            );
        }
        (internal, class)
    };
    let carrier = carrier_expression(
        ir,
        CarrierShape {
            internal,
            class,
            capture_types,
            bound,
            bound_contexts,
        },
        reference.captures,
        reference.bound_receiver,
    );
    install_carrier(ir, expression, carrier, internal);
    Ok(None)
}

/// The JVM 2.4 carrier has one object slot, shared with the ordinary bound receiver.
pub(crate) fn context_uses_receiver_slot(ir: &IrFile, contexts: usize, bound: bool) -> bool {
    contexts == 1
        && !bound
        && ir
            .reference
            .has(krusty::kotlin_version::Quirk::ContextualFunctionReferenceUsesReceiverSlot)
}

/// Whether kotlinc 2.4's JVM lowering fails on a reference binding `contexts` context arguments and
/// a receiver when `bound`: its carrier has one object slot, which holds a single context or the
/// receiver, never both and never several contexts.
pub(crate) fn kotlinc_cannot_lower_bound_values(ir: &IrFile, contexts: usize, bound: bool) -> bool {
    contexts > 0
        && contexts + usize::from(bound) > 1
        && ir
            .reference
            .has(krusty::kotlin_version::Quirk::JvmContextualReferenceBindingSeveralValuesCrashes)
}

/// What instantiating a reference's carrier class takes.
struct CarrierShape {
    internal: krusty::types::TypeName,
    class: krusty::ir::ClassId,
    /// The captures' physical types, as the adapter declares them.
    capture_types: Vec<Ty>,
    bound: bool,
    bound_contexts: usize,
}

/// A reference's value: a new carrier holding its captures and bound receiver, or the class's
/// shared instance when it holds none.
fn carrier_expression(
    ir: &mut IrFile,
    shape: CarrierShape,
    captures: Vec<ExprId>,
    bound_receiver: Option<ExprId>,
) -> IrExpr {
    let CarrierShape {
        internal,
        class,
        mut capture_types,
        bound,
        bound_contexts,
    } = shape;
    let mut constructor_arguments = captures;
    if context_uses_receiver_slot(ir, bound_contexts, bound) {
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let capture = constructor_arguments.remove(0);
        constructor_arguments.push(ir.add_expr(IrExpr::type_op(
            krusty::ir::IrTypeOp::ImplicitCoercion,
            capture,
            any,
        )));
        capture_types.remove(0);
        capture_types.push(any);
    } else if bound_contexts > 0 {
        // The carrier takes the bound context values as one `Object[]`, each boxed as the array
        // holds it: `new Object[] { c0, c1 }`.
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let array_type = Ty::array(any);
        let elements = constructor_arguments
            .drain(..bound_contexts)
            .map(|value| {
                ir.add_expr(IrExpr::type_op(
                    krusty::ir::IrTypeOp::ImplicitCoercion,
                    value,
                    any,
                ))
            })
            .collect::<Vec<_>>();
        let array = ir.add_expr(IrExpr::Vararg {
            array_type,
            spreads: vec![false; elements.len()],
            elements,
            spreads_read_when_filled: Default::default(),
        });
        ir.set_logical_type(array, array_type);
        // kotlinc's constructor takes the field captures first, then the context array.
        constructor_arguments.push(array);
        capture_types.drain(..bound_contexts);
        capture_types.push(array_type);
    }
    // The runtime base class stores the bound receiver as an object, so the constructor takes it as
    // one: a value read at an erased type (a generic call's result) is handed on without a cast to
    // its own type, as kotlinc hands it, and a value-class receiver is bound as its box.
    constructor_arguments.extend(bound_receiver.map(|receiver| {
        ir.add_expr(IrExpr::type_op(
            krusty::ir::IrTypeOp::ImplicitCoercion,
            receiver,
            Ty::nullable(Ty::obj("kotlin/Any")),
        ))
    }));
    // The constructor's declared parameters say that a value-class receiver is bound as its box.
    match constructor_arguments.as_slice() {
        arguments if !arguments.is_empty() => {
            let mut constructor_parameters = capture_types;
            if bound {
                constructor_parameters.push(Ty::obj("kotlin/Any"));
            }
            IrExpr::New {
                internal,
                args: arguments.to_vec(),
                declared_params: Some(constructor_parameters.clone().into_boxed_slice()),
                ctor_params: Some(constructor_parameters),
                ctor_desc: None,
                external_target: None,
                defaults: Box::new([]),
                default_prefix_count: 0,
            }
        }
        [] => IrExpr::StaticInstance {
            owner: class,
            ty: class,
            field: "INSTANCE",
        },
        _ => unreachable!("empty and non-empty capture shapes are exhaustive"),
    }
}

/// Replace the reference expression with its carrier. kotlinc's `FunctionReferenceLowering` hands
/// the carrier to its use site through an implicit cast, which writes no instruction: the value
/// keeps its class's type, and a consumer that needs its `FunctionN`, `KFunction` or other function
/// type casts it there, as a lambda class's consumer does.
fn install_carrier(
    ir: &mut IrFile,
    expression: usize,
    carrier: IrExpr,
    class: krusty::types::TypeName,
) -> ExprId {
    ir.exprs[expression] = carrier;
    let carrier = ExprId::try_from(expression).expect("an expression id fits its index");
    ir.set_logical_type(carrier, Ty::obj_name(class));
    carrier
}

/// `parameters` of `function`, with each shared mutable capture realized as its JVM holder.
fn holder_parameters(ir: &IrFile, function: krusty::ir::FunId, parameters: &[Ty]) -> Vec<Ty> {
    parameters
        .iter()
        .enumerate()
        .map(|(parameter, &ty)| {
            let ordinal = u32::try_from(parameter).expect("a function has few parameters");
            ir.shared_capture_parameters
                .get(&(function, ordinal))
                .map_or(ty, super::shared_captures::holder_ty)
        })
        .collect()
}

/// kotlinc's fields for the values a local function's reference captures: each is named after the
/// captured value or implicit receiver, as the lifted function's own parameter is, whether it holds
/// the value or its shared mutable cell; a captured receiver's constructor parameter is named as
/// kotlinc names it. `None` for a capture that publishes no such name, which keeps the dispatching
/// `invoke`.
fn local_capture_fields(
    ir: &IrFile,
    reference: &krusty::ir::IrCallableReference,
) -> Option<Vec<(String, String)>> {
    // Bound context values live in the runtime base class, not in fields of the carrier.
    let skip = reference.bound_contexts as usize;
    if reference.captures.len() == skip {
        return Some(Vec::new());
    }
    let krusty::ir::IrCallableReferenceTarget::Local { function, .. } = reference.target else {
        return None;
    };
    let captures = lifted_capture_identities(ir, function)?;
    (skip..reference.captures.len())
        .map(|capture| {
            let identity = captures.get(capture - skip)?;
            match identity.role {
                krusty::ir::IrParameterRole::CapturedValue { .. } => {
                    super::parameter_names::local_variable(identity, "")
                        .map(|name| (name.clone(), name))
                }
                // kotlinc passes a captured receiver as `$receiver` to the field it names.
                krusty::ir::IrParameterRole::CapturedReceiver { ordinal } => {
                    super::capture_names::lifted_receiver(ir, function, ordinal as usize).map(
                        |(field, receiver)| {
                            let parameter = if receiver {
                                "$receiver".to_owned()
                            } else {
                                field.clone()
                            };
                            (field, parameter)
                        },
                    )
                }
                _ => None,
            }
        })
        .collect()
}

/// The capture parameters of the lifted local `function`, in the order a reference to it holds
/// them after its bound contexts. A local function takes them after its own context parameters
/// and extension receiver, so they are found by their role rather than at the front.
fn lifted_capture_identities(
    ir: &IrFile,
    function: krusty::ir::FunId,
) -> Option<Vec<&krusty::ir::IrParameterIdentity>> {
    Some(
        ir.function_parameter_identities(function)?
            .iter()
            .filter(|identity| {
                matches!(
                    identity.role,
                    krusty::ir::IrParameterRole::CapturedValue { .. }
                        | krusty::ir::IrParameterRole::CapturedReceiver { .. }
                )
            })
            .collect(),
    )
}

fn physical_array_type(array: Ty) -> String {
    krusty::jvm::names::type_descriptor(krusty::jvm::physical_type::ir_ty_to_jvm(&array))
}

/// Whether a structural reference's adapter can become the carrier's own `invoke`.
fn own_invoke_realizable(ir: &IrFile, reference: &krusty::ir::IrCallableReference) -> bool {
    local_capture_fields(ir, reference).is_some()
        && ir
            .functions
            .get(reference.adapter as usize)
            .is_some_and(|adapter| adapter.body.is_some())
}

/// Turn the reference's generated adapter into the carrier's specialized `invoke`, the method
/// kotlinc's `FunctionReferenceLowering` writes: an instance method over the function type's own
/// parameters that returns its result, boxed where it overrides the generic `R`. The adapter's
/// static layout (bound receiver, then parameters) becomes the instance layout: `this` takes value
/// 0, and the bound receiver is read from the inherited `receiver` field and cast to its type.
fn realize_own_invoke(
    ir: &mut IrFile,
    expression: usize,
    class: krusty::ir::ClassId,
    adapter: krusty::ir::FunId,
    function_type: &krusty::types::FnSig,
    parameters: OwnInvokeParameters,
) {
    let OwnInvokeParameters {
        bound,
        spill_outer_receiver,
        builds_array,
        has_omitted_defaults,
        checks,
    } = parameters;
    let internal = ir.classes[class as usize].fq_name;
    let Some(body) = ir.functions[adapter as usize].body else {
        return;
    };
    let expressions = krusty::ir::value_namespace_expressions(ir, body);
    // The body belongs to the carrier: what it reaches of the referring class's private members it
    // reaches from outside.
    for &moved in &expressions {
        ir.expression_owners.insert(moved, internal);
    }
    // The adapter takes its captured values first, then the bound receiver, then the function
    // type's parameters. The carrier keeps each captured value in a field of its own and the bound
    // receiver in the runtime base class's; its `invoke` takes `this` and the parameters.
    let capture_fields = ir.classes[class as usize]
        .func_ref
        .as_ref()
        .map(|reference| reference.capture_fields.clone())
        .unwrap_or_default();
    // The values bound for context parameters come first, read from the base class's array.
    let carrier = ir.classes[class as usize].func_ref.as_ref();
    let adapted_reference = carrier.is_some_and(|reference| reference.adapted);
    let fun_interface_constructor =
        carrier.is_some_and(|reference| reference.fun_interface_constructor);
    let bound_contexts = carrier.map_or(0, |reference| reference.bound_contexts as usize);
    // A dispatch receiver precedes the context arguments in the JVM call descriptor. Keep the
    // context array reads ahead of that receiver, as the reference adapter's declaration order
    // specifies, by saving them before the call evaluates its operands. kotlinc's
    // `FunctionReferenceLowering` also spills bound context arguments whenever more than one
    // context is bound or a bound extension receiver accompanies them, spilling that bound
    // extension receiver right after them as well.
    let reads_bound_context = |argument| {
        krusty::ir::value_namespace_expressions(ir, argument)
            .into_iter()
            .any(|value| {
                matches!(ir.expr(value), IrExpr::GetValue(slot) if (*slot as usize) < bound_contexts)
            })
    };
    let has_dispatch_receiver = bound_contexts != 0
        && expressions
            .iter()
            .any(|&expression| match ir.expr(expression) {
                IrExpr::MethodCall { args, .. } => {
                    args.iter().flatten().copied().any(reads_bound_context)
                }
                IrExpr::Call {
                    dispatch_receiver: Some(_),
                    args,
                    ..
                } => args.iter().copied().any(reads_bound_context),
                _ => false,
            });
    let spill_contexts = bound_contexts != 0
        && (has_dispatch_receiver || bound_contexts > 1 || (bound && !spill_outer_receiver));
    let spill_bound_extension_receiver =
        bound_contexts != 0 && bound && !has_dispatch_receiver && !spill_outer_receiver;
    let mut context_reads = vec![Vec::new(); bound_contexts];
    let mut bound_receiver_reads = Vec::new();
    let stored = bound_contexts + capture_fields.len() + usize::from(bound);
    for &current in &expressions {
        let IrExpr::TypeOp {
            op: krusty::ir::IrTypeOp::ImplicitCoercion,
            arg,
            type_operand,
            ..
        } = ir.exprs[current as usize]
        else {
            continue;
        };
        let IrExpr::GetValue(slot) = ir.exprs[arg as usize] else {
            continue;
        };
        let Some(input) = (slot as usize)
            .checked_sub(stored)
            .and_then(|ordinal| function_type.params.get(ordinal))
            .copied()
        else {
            continue;
        };
        let original = ir.functions[adapter as usize].params[slot as usize];
        if original.non_null().is_reference_array()
            && input.non_null().is_reference_array()
            && physical_array_type(original) != physical_array_type(input)
            && physical_array_type(type_operand) == physical_array_type(input)
        {
            // The carrier already accepts the declaration's array type. Treat its spread input
            // as a local read so JVM copyOf can load it twice without an artificial spill.
            ir.exprs[current as usize] = IrExpr::GetValue(slot);
            ir.set_logical_type(current, input);
        }
    }
    let stored_reads = expressions
        .iter()
        .filter_map(|&current| match ir.exprs[current as usize] {
            IrExpr::GetValue(value) if (value as usize) < stored => Some((current, value as usize)),
            _ => None,
        })
        .collect::<Vec<_>>();
    let outer_receiver = spill_outer_receiver.then(|| {
        let mut reads = stored_reads
            .iter()
            .filter(|(_, value)| *value == stored - 1);
        let &(receiver, slot) = reads
            .next()
            .expect("an inner constructor reads its outer receiver");
        assert!(
            reads.next().is_none(),
            "one outer receiver argument per construction"
        );
        (receiver, ir.functions[adapter as usize].params[slot])
    });
    match stored {
        0 => krusty::ir::shift_value_indices(ir, body, 0, 1),
        1 => {}
        _ => krusty::ir::lower_value_indices(ir, body, stored as u32, stored as u32 - 1),
    }
    let mut fields = Vec::with_capacity(stored);
    // The inherited `boundContextArguments` array holds the values bound for context parameters.
    let context_receiver = context_uses_receiver_slot(ir, bound_contexts, bound);
    let context_storage = (bound_contexts > 0).then(|| {
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let (name, storage_ty) = if context_receiver {
            ("receiver", any)
        } else {
            ("boundContextArguments", Ty::array(any))
        };
        let index = ir.classes[class as usize].fields.len();
        ir.classes[class as usize].fields.push(krusty::ir::IrField {
            name: name.to_string(),
            ty: storage_ty,
            constructor_store_line: 0,
            source_order: None,
            type_param: None,
            default: None,
            flags: krusty::ir::IrfFlags::default(),
        });
        (index, storage_ty)
    });
    let context_types = ir.functions[adapter as usize].params[..bound_contexts].to_vec();
    for (capture, name) in capture_fields.into_iter().enumerate() {
        // A shared mutable capture's field holds its cell, which the adapter no longer declares.
        // The adapter's captures follow its bound contexts, which the recording producer counts.
        let ordinal =
            u32::try_from(bound_contexts + capture).expect("a reference has few captures");
        let ty = match ir.shared_capture_parameters.remove(&(adapter, ordinal)) {
            Some(element) => super::shared_captures::holder_ty(&element),
            None => ir.functions[adapter as usize].params[bound_contexts + capture],
        };
        fields.push((ir.classes[class as usize].fields.len(), None));
        ir.classes[class as usize].fields.push(krusty::ir::IrField {
            name,
            ty,
            constructor_store_line: 0,
            source_order: None,
            type_param: None,
            default: None,
            flags: krusty::ir::IrfFlags::default(),
        });
    }
    let bound_receiver_ty = bound.then(|| ir.functions[adapter as usize].params[stored - 1]);
    if let Some(receiver_ty) = bound_receiver_ty {
        fields.push((ir.classes[class as usize].fields.len(), Some(receiver_ty)));
        ir.classes[class as usize].fields.push(krusty::ir::IrField {
            name: "receiver".to_string(),
            ty: Ty::nullable(Ty::obj("kotlin/Any")),
            constructor_store_line: 0,
            source_order: None,
            type_param: None,
            default: None,
            flags: krusty::ir::IrfFlags::default(),
        });
    }
    let mut captured_reads = Vec::new();
    for (current, value) in stored_reads {
        if let (Some((field, storage_ty)), true) = (context_storage, value < bound_contexts) {
            let this = ir.add_expr(IrExpr::GetValue(0));
            let storage = ir.add_expr(IrExpr::GetField {
                receiver: this,
                class,
                index: u32::try_from(field).expect("a reference carrier has few fields"),
            });
            ir.set_logical_type(storage, storage_ty);
            let element = if context_receiver {
                storage
            } else {
                let index = ir.add_expr(IrExpr::Const(krusty::ir::IrConst::Int(value as i32)));
                let any = Ty::nullable(Ty::obj("kotlin/Any"));
                let element = ir.add_expr(IrExpr::Call {
                    callee: Box::new(krusty::ir::Callee::Intrinsic {
                        operation: krusty::ir::IrIntrinsic::array_get(),
                        ret: any,
                    }),
                    dispatch_receiver: Some(storage),
                    args: vec![index],
                });
                ir.set_logical_type(element, any);
                element
            };
            ir.exprs[current as usize] = IrExpr::type_op(
                krusty::ir::IrTypeOp::ImplicitCoercion,
                element,
                context_types[value],
            );
            ir.jvm_storage_coercions.insert(current);
            if spill_contexts {
                context_reads[value].push(current);
            }
            continue;
        }
        let (field, coerced) = fields[value - bound_contexts];
        if coerced.is_none() {
            captured_reads.push(current);
        }
        let this = ir.add_expr(IrExpr::GetValue(0));
        let read = IrExpr::GetField {
            receiver: this,
            class,
            index: u32::try_from(field).expect("a reference carrier has few fields"),
        };
        ir.exprs[current as usize] = match coerced {
            // The runtime base class stores the bound receiver as an object. Reading it back is a
            // storage narrowing kotlinc writes as a `checkcast` whatever the callee's slot, which
            // a generic callee's `Object` slot would otherwise drop as it drops a smart cast. A
            // suspend reference's receiver is the function value it converts, in its own
            // representation.
            Some(receiver_ty) => {
                if receiver_ty.is_reference() && !function_type.suspend {
                    ir.jvm_storage_coercions.insert(current);
                }
                IrExpr::type_op(
                    krusty::ir::IrTypeOp::ImplicitCoercion,
                    ir.add_expr(read),
                    receiver_ty,
                )
            }
            None => read,
        };
        if coerced.is_some() {
            // The carrier stores its bound receiver as an object: the read narrows a storage
            // slot, which no consumer's own cast stands in for.
            ir.jvm_storage_coercions.insert(current);
        }
        if spill_bound_extension_receiver && value == stored - 1 {
            bound_receiver_reads.push(current);
        }
    }
    if let Some((receiver, ty)) = outer_receiver {
        spill_constructor_outer_receiver(ir, body, receiver, ty);
    }
    if spill_contexts {
        let mut bound_reads: Vec<(Vec<ExprId>, Ty)> =
            context_reads.into_iter().zip(context_types).collect();
        if spill_bound_extension_receiver {
            if let Some(receiver_ty) = bound_receiver_ty {
                bound_reads.push((bound_receiver_reads, receiver_ty));
            }
        }
        spill_reference_bound_arguments(ir, body, bound_reads);
    }
    // kotlinc attributes the whole body to the reference's line, entered where the call's own
    // operands begin: at each parameter, temporary or captured value read, or at a constructed
    // object's `new`. Every other node enters it only at its dispatch, so a bound receiver's read
    // stays ahead of the line.
    if let Some(line) = ir.source_line(expression as u32) {
        // The bridge maps its whole body to the same line.
        ir.function_position_mut(adapter).decl_line = Some(line);
        let positions_return = adapted_reference
            && ir
                .reference
                .has(krusty::kotlin_version::Quirk::JvmCallableReferenceAdapterReturnHasSourceLine);
        for &current in &expressions {
            // An inlined callee's own code keeps the callee's lines; only the adapter's own nodes
            // take the reference's line.
            if ir.inline_copy_provenance(current).is_some() {
                // The reference's line is the call line it was expanded under.
                ir.record_inline_copy_call_line(current, line);
                continue;
            }
            let marks = match &ir.exprs[current as usize] {
                // A parameter read, or a read of a temporary the adapter declares past them (the
                // safe call over a nullable converted value tests one).
                IrExpr::GetValue(value) => *value >= 1,
                IrExpr::GetField { .. } => captured_reads.contains(&current),
                IrExpr::New { .. } => true,
                // A call with no parameter among its operands has no read to enter the line at:
                // kotlinc marks it where the call itself starts, after its bound receiver. A
                // suspension point enters the line at its dispatch like any other member call.
                IrExpr::Call {
                    callee,
                    dispatch_receiver,
                    args,
                } if matches!(**callee, krusty::ir::Callee::External { .. })
                    && !function_type.suspend
                    && !dispatch_receiver
                        .iter()
                        .chain(args)
                        .any(|&operand| reads_adapter_parameter(ir, operand)) =>
                {
                    true
                }
                // An array factory's adapter builds the array itself: its first instruction.
                // An empty vararg passed alongside omitted defaults enters the line on the
                // `$default` arguments that follow instead; an empty vararg without omitted
                // defaults enters the line on the empty array creation itself.
                IrExpr::Vararg { elements, .. } => {
                    !elements.is_empty() || builds_array || !has_omitted_defaults
                }
                // The array constructor's loop starts at its zero index, the first instruction.
                IrExpr::Const(_) => builds_array,
                // Kotlin 2.4 restores the reference's line on an adapted reference's return;
                // `FunctionReferenceImpl` and Kotlin 2.5 rich-reference adapters keep undefined
                // source offsets there so the inlined callee's return line stands.
                IrExpr::Return(_) if !positions_return => {
                    ir.take_source_line(current);
                    continue;
                }
                // The older adapted reference restores its line after computing the result.
                IrExpr::Return(_) => true,
                _ => false,
            };
            if marks {
                ir.set_source_line(current, line);
            } else {
                ir.take_source_line(current);
                ir.mark_dispatch_line(current, line);
            }
        }
    }
    if fun_interface_constructor {
        if let Some(&param_ty) = function_type.params.first() {
            fun_interface_constructor::spill_function_argument(
                ir,
                body,
                param_ty,
                ir.source_line(expression as u32),
            );
        }
    }
    let parameters = function_type.params.clone();
    // A suspend `invoke` keeps its declared result: the suspend lowering that follows appends the
    // continuation and returns the result as an object, boxed as a coroutine boxes it. An unsigned
    // result stays its carrier, which the bridge boxes, as a value class does. Past the numbered
    // interfaces no generic `R` is overridden, so the result stays scalar too.
    let high_arity = parameters.len() > krusty::jvm::names::MAX_NUMBERED_FUNCTION_ARITY;
    let result = match function_type.ret {
        ret if ret.is_jvm_scalar()
            && !function_type.suspend
            && !ret.is_unsigned()
            && !high_arity =>
        {
            Ty::nullable(ret)
        }
        ret => ret,
    };
    // The adapter returns the `FunctionN` result value; the specialized `invoke` returns its own
    // declared result instead: nothing for `Unit` (a `void` method), and the boxed value where a
    // scalar result overrides the generic `R`.
    for &current in &expressions {
        let IrExpr::Return(Some(value)) = ir.exprs[current as usize] else {
            continue;
        };
        if result == Ty::Unit && matches!(ir.exprs[value as usize], IrExpr::UnitInstance) {
            ir.exprs[current as usize] = IrExpr::Return(None);
        } else if result != function_type.ret {
            let boxed = ir.add_expr(IrExpr::type_op(
                krusty::ir::IrTypeOp::ImplicitCoercion,
                value,
                result,
            ));
            ir.exprs[current as usize] = IrExpr::Return(Some(boxed));
        }
    }
    // kotlinc's reference lowering declares the `invoke` parameters itself.
    let identities = (0..parameters.len())
        .map(|ordinal| {
            let source_name = (fun_interface_constructor && ordinal == 0)
                .then(|| fun_interface_constructor::PARAMETER_NAME.to_string());
            krusty::ir::IrParameterIdentity::generated(
                krusty::ir::IrGeneratedParameterRole::ReferenceInvokeValue {
                    ordinal: u32::try_from(ordinal).expect("too many reference parameters"),
                },
                source_name,
            )
        })
        .collect();
    ir.facts_mut(adapter).params = Some(krusty::ir::FnParamInfo::identities(identities));
    // The reference's function type, not the erased target, is what the specialized `invoke` is
    // generic over: kotlinc signs it with the type parameters those types name.
    ir.signatures.insert(
        adapter,
        krusty::ir::IrGenericSig {
            type_params: Vec::new(),
            params: parameters.clone(),
            ret: Some(result),
            supers: Vec::new(),
        },
    );
    let function = &mut ir.functions[adapter as usize];
    function.name = "invoke".to_string();
    function.params = parameters;
    function.ret = result;
    function.is_static = false;
    function.dispatch_receiver = Some(internal);
    function.param_checks = checks;
    ir.set_method_visibility(adapter, krusty::types::Visibility::Public);
    ir.synthetic_methods.remove(&adapter);
    ir.class_static_local_functions.remove(&adapter);
    ir.lambda_own_params_from.remove(&adapter);
    ir.facts_mut(adapter).debug_locals = true;
    // kotlinc writes no nullability annotations on a reference carrier's `invoke`.
    ir.jvm_nullability_unannotated_methods.insert(adapter);
    ir.detach_class_method(adapter);
    let carrier = &mut ir.classes[class as usize];
    carrier.methods.push(adapter);
    let reference = carrier
        .func_ref
        .as_mut()
        .expect("the carrier was just built as a function reference");
    reference.local_target = None;
    reference.invoke = Some(adapter);
}

/// Evaluate captured context operands once, ahead of the member dispatch receiver.
fn spill_reference_bound_arguments(
    ir: &mut IrFile,
    body: ExprId,
    bound_reads: Vec<(Vec<ExprId>, Ty)>,
) {
    let mut declarations = Vec::new();
    for (reads, ty) in bound_reads {
        let Some(&read) = reads.first() else {
            continue;
        };
        let slot = ir.next_value_slot();
        let init = ir.add_expr(ir.expr(read).clone());
        ir.set_logical_type(init, ty);
        let mut had_storage_coercion = false;
        for &target in &reads {
            had_storage_coercion |= ir.jvm_storage_coercions.remove(&target);
        }
        if had_storage_coercion {
            ir.jvm_storage_coercions.insert(init);
        }
        declarations.push(ir.add_expr(IrExpr::Variable {
            index: slot,
            ty,
            init: Some(init),
            named: false,
        }));
        for read in reads {
            ir.exprs[read as usize] = IrExpr::GetValue(slot);
        }
    }
    if !declarations.is_empty() {
        let IrExpr::Block { stmts, .. } = &mut ir.exprs[body as usize] else {
            unreachable!("callable reference adapter has a block body");
        };
        stmts.splice(..0, declarations);
    }
}

/// A bound inner constructor reads and casts its captured outer instance before allocation. The
/// unnamed JVM temporary holds that value until the constructor consumes it.
fn spill_constructor_outer_receiver(ir: &mut IrFile, body: ExprId, receiver: ExprId, ty: Ty) {
    let slot = ir.next_value_slot();
    let value = ir.add_expr(ir.expr(receiver).clone());
    let declaration = ir.add_expr(IrExpr::Variable {
        index: slot,
        ty,
        init: Some(value),
        named: false,
    });
    ir.exprs[receiver as usize] = IrExpr::GetValue(slot);
    let IrExpr::Block { stmts, .. } = &mut ir.exprs[body as usize] else {
        unreachable!("constructor reference adapter has a block body");
    };
    stmts.insert(0, declaration);
}

pub(super) fn realize(
    ir: &mut IrFile,
    callables: &krusty::backend::CheckedBackendCallables,
    facades: Facades<'_>,
) -> Result<
    (
        super::property_references::SplicedGetters,
        FunInterfaceDelegates,
    ),
    FunctionReferenceRealizationTarget,
> {
    // Join each dependency inline call with the exact selected declaration while its argument
    // vector is still semantic. This publishes consumption once; carrier planning below does not
    // scan expression parents or infer inline-parameter roles from syntax.
    let mut consumed_references = Vec::new();
    for raw in 0..ir.exprs.len() {
        let call = raw as u32;
        let (inline_parameters, args) = match &ir.exprs[raw] {
            IrExpr::Call {
                callee: call_callee,
                dispatch_receiver,
                args,
            } if let krusty::ir::Callee::External { target, .. } = &**call_callee
                && ir.inline_call_sites.contains(&call) =>
            {
                let callable = callables
                    .callable(*target)
                    .ok_or(FunctionReferenceRealizationTarget::External(*target))?;
                if !callable.inline.can_inline() {
                    continue;
                }
                let mut arguments = args.clone();
                let mut inline_parameters = (0..arguments.len())
                    .map(|parameter| {
                        crate::inline_parameters::is_inline_parameter(ir, call, parameter)
                            == Some(true)
                    })
                    .collect::<Vec<_>>();
                if let Some(receiver) = *dispatch_receiver {
                    inline_parameters.push(crate::inline_parameters::is_inline_extension_receiver(
                        ir, call,
                    ));
                    arguments.push(receiver);
                }
                (inline_parameters, arguments)
            }
            // A same-module call the backend inlines from its callee's compiled body carries its
            // declaration's parameter types and modifiers on the call, whether it is a static or a
            // member call.
            _ => {
                let Some(operands) = ir.compiled_inline_operands(call) else {
                    continue;
                };
                let inline_parameters = operands
                    .parameters
                    .iter()
                    .map(|&parameter| {
                        crate::inline_parameters::is_inline_parameter(ir, call, parameter)
                            == Some(true)
                    })
                    .collect::<Vec<_>>();
                (inline_parameters, operands.arguments)
            }
        };
        for (&argument, inline) in args.iter().zip(inline_parameters) {
            if inline
                && matches!(ir.expr(argument), IrExpr::CallableReference(_))
                && ir.callable_reference_inline_template(argument).is_some()
            {
                consumed_references.push(argument);
            }
        }
    }
    ir.inline_callable_reference_arguments
        .extend(consumed_references);
    let adapter_owners = ir
        .classes
        .iter()
        .flat_map(|class| {
            class
                .methods
                .iter()
                .copied()
                .map(|function| (function, class.fq_name_id()))
        })
        .collect::<krusty::fx_hash::HashMap<_, _>>();
    // An adapter several references share stays one static method every carrier calls; only a
    // sole reference owns it. Nodes the source naming walk gave one name are one reference: an
    // inline splice copies the node and its adapter, and a lambda keeps a template beside its
    // implementation, yet kotlinc compiles the source reference to one class.
    let mut adapter_uses = krusty::fx_hash::HashMap::<
        krusty::ir::FunId,
        krusty::fx_hash::HashSet<Result<krusty::types::TypeName, usize>>,
    >::default();
    for (raw, expression) in ir.exprs.iter().enumerate() {
        if let IrExpr::CallableReference(reference) = expression {
            let identity = u32::try_from(raw)
                .ok()
                .and_then(|raw| crate::local_class_names::callable_reference_name(ir, raw))
                .ok_or(raw);
            adapter_uses
                .entry(reference.adapter)
                .or_default()
                .insert(identity);
        }
    }
    let expression_count = ir.exprs.len();
    let mut carrier_adapters = krusty::fx_hash::HashSet::default();
    for raw in 0..expression_count {
        let adapter = match &ir.exprs[raw] {
            // A property reference value is realized as the property reference, which calls the
            // getter rather than the adapter, unless the getter is spliced at each read.
            IrExpr::CallableReference(reference)
                if matches!(
                    &reference.target,
                    krusty::ir::IrCallableReferenceTarget::Property(property)
                        if !property.getter_is_spliced()
                ) =>
            {
                continue;
            }
            IrExpr::CallableReference(reference) => reference.adapter,
            _ => continue,
        };
        if !ir
            .inline_callable_reference_arguments
            .contains(&(raw as u32))
        {
            carrier_adapters.insert(adapter);
        }
    }
    let mut spliced_getters = super::property_references::SplicedGetters::default();
    let fused = fusable_conversions(ir);
    let projected = projected_sam::conversions(ir);
    let mut fused_delegates = FunInterfaceDelegates::default();
    let mut carriers = krusty::fx_hash::HashMap::default();
    for raw in 0..expression_count {
        let IrExpr::CallableReference(reference) = ir.exprs[raw].clone() else {
            continue;
        };
        // A callable reference the splice places has no carrier: kotlinc writes neither the
        // reference class nor the adapter, and names the inline marker after the class the
        // reference would have been. A use that still evaluates the reference keeps the carrier,
        // and with it the adapter.
        let sole = adapter_uses
            .get(&reference.adapter)
            .is_some_and(|uses| uses.len() == 1);
        if ir
            .inline_callable_reference_arguments
            .contains(&(raw as u32))
        {
            if !carrier_adapters.contains(&reference.adapter) {
                if let Some(name) =
                    crate::local_class_names::callable_reference_name(ir, raw as u32)
                {
                    ir.lambda_class_names.insert(reference.adapter, name);
                }
                ir.inline_only_fns.insert(reference.adapter);
            }
            continue;
        }
        // A property reference is the property reference value itself, which the
        // property-reference realization gives kotlinc's carrier.
        if let krusty::ir::IrCallableReferenceTarget::Property(property) = &reference.target {
            let operation = property.checked_operation(
                reference.bound_receiver,
                reference.captures.clone(),
                reference.adaptation.clone(),
                reference.function_type,
            );
            ir.exprs[raw] = IrExpr::Checked(Box::new(operation));
            // An inline getter has no accessor method the carrier could call: kotlinc splices it
            // into the carrier's own `get`, which takes the body of the adapter performing it.
            if property.getter_is_spliced() {
                if !sole {
                    return Err(FunctionReferenceRealizationTarget::Adapter(
                        reference.adapter,
                    ));
                }
                spliced_getters.record(raw as u32, reference.adapter);
            } else {
                ir.inline_only_fns.insert(reference.adapter);
            }
            continue;
        }
        let adapter_owner = adapter_owners.get(&reference.adapter).copied();
        if let Some(&conversion) = projected.get(&(raw as ExprId)).filter(|_| sole) {
            if projected_sam::realize(ir, callables, raw as ExprId, conversion, &reference) {
                continue;
            }
        }
        if let Some(&conversion) = fused.get(&raw).filter(|_| sole) {
            let binds_receiver = reference.bound_receiver.is_some();
            let contexts = reference.bound_contexts as usize;
            let template = ir.reference_as_lambda_implementation(raw as ExprId);
            let (internal, func_ref) = realize_adapter_reference(
                ir,
                callables,
                facades,
                AdapterSite {
                    expression: raw,
                    adapter_owner,
                    own_invoke: false,
                    fuse: true,
                },
                &mut carriers,
                *reference,
            )?
            .expect("a fused reference returns its identity");
            if let Some((implementation, mut captures, arity)) = template {
                // kotlinc's fused class stores the receiver ahead of the context values.
                if contexts > 0 && binds_receiver {
                    ir.bind_receiver_before_contexts(implementation, contexts, &mut captures);
                }
                let constructed = fuse_conversion(
                    ir,
                    conversion,
                    raw,
                    implementation,
                    captures,
                    arity,
                    binds_receiver,
                );
                // The class the source naming walk gave the reference is the conversion's.
                ir.callable_reference_names.insert(constructed, internal);
                if let Some(enclosure) =
                    ir.callable_reference_enclosures.get(&(raw as u32)).copied()
                {
                    ir.callable_reference_enclosures
                        .insert(constructed, enclosure);
                }
                fused_delegates.insert(implementation, func_ref);
                continue;
            }
            unreachable!("a fusable reference has an inline template");
        }
        let own_invoke = sole && own_invoke_realizable(ir, &reference);
        realize_adapter_reference(
            ir,
            callables,
            facades,
            AdapterSite {
                expression: raw,
                adapter_owner,
                own_invoke,
                fuse: false,
            },
            &mut carriers,
            *reference,
        )?;
    }
    Ok((spliced_getters, fused_delegates))
}

/// The runtime reference each fused fun interface conversion's class reflects as its
/// `FunctionAdapter` delegate, by the implementation that class realizes.
pub(super) type FunInterfaceDelegates = krusty::fx_hash::HashMap<krusty::ir::FunId, FuncRef>;

/// The callable references that are the whole of a Kotlin fun interface conversion, each with the
/// conversion's lambda: kotlinc writes one class for both, which implements the interface and
/// `FunctionAdapter` and calls the target itself. Only a reference that captures nothing and binds
/// no receiver qualifies, and a property or constructor reference is a different carrier.
fn fusable_conversions(ir: &IrFile) -> krusty::fx_hash::HashMap<usize, usize> {
    let mut fused = krusty::fx_hash::HashMap::default();
    for (conversion, expression) in ir.exprs.iter().enumerate() {
        let IrExpr::Lambda {
            captures,
            sam: Some(target),
            ..
        } = expression
        else {
            continue;
        };
        let [reference] = captures.as_slice() else {
            continue;
        };
        let IrExpr::CallableReference(candidate) = ir.expr(*reference) else {
            continue;
        };
        let function_target = matches!(
            candidate.target,
            krusty::ir::IrCallableReferenceTarget::Module(_)
                | krusty::ir::IrCallableReferenceTarget::Local { .. }
                | krusty::ir::IrCallableReferenceTarget::External { .. }
                | krusty::ir::IrCallableReferenceTarget::FunctionValueConversion { .. }
                | krusty::ir::IrCallableReferenceTarget::Classifier {
                    operation: krusty::ir::IrClassifierCallable::EnumValueOf,
                    ..
                }
        );
        if target.function_adapter
            && !(ir
                .reference
                .has(krusty::kotlin_version::Quirk::ProjectedFunInterfaceReferenceNotFused)
                && target.projects_unbounded_slot())
            && !target.nullable
            && function_target
            // The bound values a fused class stores are the contexts and the receiver.
            && candidate.captures.len() == candidate.bound_contexts as usize
            && ir.callable_reference_body_template(*reference).is_some()
        {
            fused.insert(*reference as usize, conversion);
        }
    }
    fused
}

/// Make the conversion at `conversion` the class of the reference it converts: the reference's
/// adapter is the interface method, and nothing is captured.
fn fuse_conversion(
    ir: &mut IrFile,
    conversion: usize,
    reference: usize,
    implementation: krusty::ir::FunId,
    mut captures: Vec<ExprId>,
    arity: usize,
    binds_receiver: bool,
) -> u32 {
    let IrExpr::Lambda {
        impl_fn: forwarder,
        sam,
        ..
    } = ir.exprs[conversion].clone()
    else {
        unreachable!("a fusable conversion is a lambda");
    };
    let mut target = sam.expect("a fusable conversion has its SAM target");
    target.wraps_function_value = false;
    let arity = u8::try_from(arity).expect("a fused reference has few parameters");
    ir.lambda_sam_signature.insert(
        implementation,
        (target.declared_parameters.clone(), target.declared_result),
    );
    // kotlinc's `FunctionReferenceLowering` evaluates a bound receiver that is not already a local
    // read or a constant into a local before it constructs the fused class. The receiver leads the
    // captures; the conversion's own expression becomes the block that stores it and constructs.
    let spilled = binds_receiver
        .then(|| captures.first().copied())
        .flatten()
        .filter(|&receiver| {
            !matches!(
                ir.exprs[receiver as usize],
                IrExpr::GetValue(_) | IrExpr::Const(_)
            )
        })
        .and_then(|receiver| ir.logical_type(receiver).map(|ty| (receiver, ty)));
    let declaration = spilled.map(|(receiver, ty)| {
        let slot = ir.next_value_slot();
        let declaration = ir.add_expr(IrExpr::Variable {
            index: slot,
            ty,
            init: Some(receiver),
            named: false,
        });
        let read = ir.add_expr(IrExpr::GetValue(slot));
        ir.copy_types(receiver, read);
        captures[0] = read;
        declaration
    });
    let construction = IrExpr::Lambda {
        impl_fn: implementation,
        arity,
        captures,
        sam: Some(target),
        inline_body: None,
    };
    let constructed = match declaration {
        None => {
            ir.exprs[conversion] = construction;
            conversion as u32
        }
        Some(declaration) => {
            let lambda = ir.add_expr(construction);
            ir.copy_types(conversion as u32, lambda);
            ir.exprs[conversion] = IrExpr::Block {
                stmts: vec![declaration],
                value: Some(lambda),
            };
            lambda
        }
    };
    // The reference is now part of the class, not a value of its own.
    ir.exprs[reference] = IrExpr::UnitInstance;
    // The reference's adapter took over from the method that forwarded to the reference's value.
    crate::sam_wrappers::drop_replaced_forwarders(ir, &[forwarder]);
    constructed
}

/// Whether `operand`, through its representation coercions, reads one of the adapter's parameters.
fn reads_adapter_parameter(ir: &IrFile, operand: ExprId) -> bool {
    match &ir.exprs[operand as usize] {
        IrExpr::GetValue(value) => *value >= 1,
        IrExpr::TypeOp { arg, .. } => reads_adapter_parameter(ir, *arg),
        _ => false,
    }
}

/// The name of the declaration `reference` denotes, `None` for a constructor: what kotlinc calls
/// the local function it makes of a reference it lowers to one.
pub(crate) fn referenced_declaration_name(
    ir: &IrFile,
    callables: &krusty::backend::CheckedBackendCallables,
    reference: &krusty::ir::IrCallableReference,
) -> Option<Box<str>> {
    use krusty::fir::FirPropertyReferenceTarget as Property;
    use krusty::ir::IrCallableReferenceTarget;
    match &reference.target {
        IrCallableReferenceTarget::Module(callable) => ir
            .referenced_module_callables
            .get(callable)
            .map(|declaration| declaration.name.clone()),
        IrCallableReferenceTarget::External { declaration, .. } => callables
            .callable(*declaration)
            .map(|callable| callable.name.as_str().into()),
        IrCallableReferenceTarget::Local { name, .. } => Some(name.clone()),
        IrCallableReferenceTarget::FunctionInvoke
        | IrCallableReferenceTarget::FunctionValueConversion { .. } => Some("invoke".into()),
        IrCallableReferenceTarget::Classifier {
            operation: krusty::ir::IrClassifierCallable::EnumValueOf,
            ..
        } => Some("valueOf".into()),
        IrCallableReferenceTarget::Classifier { .. }
        | IrCallableReferenceTarget::Constructor { .. } => None,
        IrCallableReferenceTarget::Property(property) => match &property.target {
            Property::Module(id) | Property::SpecializedModule { property: id, .. } => ir
                .referenced_module_properties
                .get(id)
                .map(|declaration| declaration.name.as_str().into()),
            Property::External { getter, .. } => match getter.as_ref() {
                krusty::fir::FirPropertyTarget::External { property, .. } => {
                    callables.property(*property).map(|fact| fact.name.clone())
                }
                _ => None,
            },
            Property::Classifier {
                property: krusty::fir::FirClassifierProperty::EnumEntries,
                ..
            } => Some("entries".into()),
            Property::Emitted { name, .. } => Some(name.clone()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a reference's single capture is, as the lifted local function declares it.
    #[derive(Clone, Copy)]
    enum Capture {
        None,
        /// A captured value the lifted function names after its source variable.
        Named,
        /// A capture the lifted function records no source identity for.
        Unnamed,
    }

    fn own_invoke_plan(function_type: Ty, declaration_suspend: bool, capture: Capture) -> bool {
        let mut ir = IrFile::default();
        let body = ir.add_expr(IrExpr::UnitInstance);
        let TyKind::Fun(signature) = function_type.non_null().kind() else {
            unreachable!("test function type")
        };
        let mut params = signature.params.clone();
        if !matches!(capture, Capture::None) {
            params.insert(0, Ty::String);
        }
        let adapter = ir.add_fun(krusty::ir::IrFunction {
            name: "selected".to_string(),
            params,
            ret: signature.ret,
            body: Some(body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        if matches!(capture, Capture::Named) {
            let mut identities = vec![krusty::ir::IrParameterIdentity::captured_value(
                Some("prefix".to_string()),
                0,
                krusty::ir::IrValueCapture {
                    declaration: krusty::ir::IrCapturedDeclaration::Parameter,
                    capturer: krusty::ir::IrCapturingCallable::LocalFunction,
                    crossinline_parameter: None,
                },
            )];
            identities.extend(
                (0..signature.params.len())
                    .map(|index| krusty::ir::IrParameterIdentity::source(format!("value{index}"))),
            );
            ir.facts_mut(adapter).params = Some(krusty::ir::FnParamInfo::identities(identities));
        }
        let captures = if matches!(capture, Capture::None) {
            Vec::new()
        } else {
            vec![ir.add_expr(IrExpr::UnitInstance)]
        };
        let reference = krusty::ir::IrCallableReference {
            lifting: None,
            target: krusty::ir::IrCallableReferenceTarget::Local {
                owner: None,
                name: "selected".into(),
                function: adapter,
            },
            adapter,
            captures,
            bound_receiver: None,
            bound_contexts: 0,
            function_type,
            declaration_parameters: signature.params.clone().into_boxed_slice(),
            declaration_result: signature.ret,
            declaration_suspend,
            adaptation: None,
            adapter_input_types: Box::default(),
            reflection_owner: None,
            reflective_classifiers: None,
        };
        own_invoke_realizable(&ir, &reference)
    }

    #[test]
    fn own_invoke_plan_excludes_only_unrealized_carrier_shapes() {
        let plans = [
            (
                "ordinary",
                own_invoke_plan(Ty::fun(vec![Ty::Int], Ty::Int), false, Capture::None),
            ),
            (
                "captured",
                own_invoke_plan(Ty::fun(vec![Ty::String], Ty::String), false, Capture::Named),
            ),
            (
                "unnamed capture",
                own_invoke_plan(
                    Ty::fun(vec![Ty::String], Ty::String),
                    false,
                    Capture::Unnamed,
                ),
            ),
            (
                "suspend",
                own_invoke_plan(Ty::fun_suspend(vec![Ty::Int], Ty::Int), true, Capture::None),
            ),
            (
                "high arity",
                own_invoke_plan(Ty::fun(vec![Ty::Int; 23], Ty::Int), false, Capture::None),
            ),
            (
                "value class",
                own_invoke_plan(Ty::fun(vec![Ty::UInt], Ty::String), false, Capture::None),
            ),
        ];

        assert_eq!(
            plans,
            [
                ("ordinary", true),
                ("captured", true),
                ("unnamed capture", false),
                ("suspend", true),
                ("high arity", true),
                ("value class", true),
            ]
        );
    }

    #[test]
    fn adapter_body_walk_keeps_nested_lambda_value_and_return_namespaces_separate() {
        let mut ir = IrFile::default();
        let capture = ir.add_expr(IrExpr::GetValue(2));
        let nested_value = ir.add_expr(IrExpr::GetValue(0));
        let nested_return = ir.add_expr(IrExpr::Return(Some(nested_value)));
        let nested_body = ir.add_expr(IrExpr::Block {
            stmts: vec![nested_return],
            value: None,
        });
        let lambda = ir.add_expr(IrExpr::Lambda {
            impl_fn: 0,
            arity: 1,
            captures: vec![capture],
            sam: None,
            inline_body: Some(nested_body),
        });
        let outer_value = ir.add_expr(IrExpr::GetValue(0));
        let outer_return = ir.add_expr(IrExpr::Return(Some(outer_value)));
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![lambda, outer_return],
            value: None,
        });

        let expressions = krusty::ir::value_namespace_expressions(&ir, body);

        for expected in [body, lambda, capture, outer_return, outer_value] {
            assert!(
                expressions.contains(&expected),
                "missing outer expression {expected}"
            );
        }
        for nested in [nested_body, nested_return, nested_value] {
            assert!(
                !expressions.contains(&nested),
                "nested lambda expression {nested} crossed its value namespace"
            );
        }
    }
}
