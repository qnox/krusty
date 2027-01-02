//! Compatibility forwarders an implementing class writes for the interface default members it
//! inherits and does not override, and the `-impl` static a value class realizes each one with.
//!
//! Override resolution selects the members and the direct superinterface each is inherited
//! through ([`krusty::fir::ResolvedInheritedDefault`]); this module maps one record to its JVM
//! name, descriptor, flags and instructions, written at the position its class kind gives it:
//! after declared and frontend-generated members (before `@JvmOverloads` and lifted callables)
//! for ordinary and enum classes, and beside its `-impl` static before the private primary
//! constructor for a value class.

use super::*;
use krusty::types::TyKind;

mod declaration_annotations;

/// How an implementing class's compatibility forwarder reaches the inherited interface body.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ForwarderDispatch {
    /// `invokestatic` on a `$DefaultImpls` holder (the `disable` realization, own module or
    /// dependency).
    HolderStatic,
    /// `invokespecial` on a direct superinterface's default method (the `enable` realization).
    InterfaceSpecial,
}

/// One inherited interface member the class realizes with a forwarder, with the parameter
/// identities its declaration publishes.
struct InheritedForwarder {
    /// The first declared direct superinterface whose hierarchy carries this override slot, or
    /// `None` when the superclass's member scope already carries it.
    first_superinterface: Option<TypeName>,
    /// The kotlinc profile the compilation reproduces.
    /// The interface the forwarder's target belongs to: the holder's interface, or the direct
    /// superinterface an `invokespecial` names.
    target_interface: TypeName,
    /// The member's name before value-class mangling: its declared or accessor name.
    declared_name: String,
    /// The property an accessor belongs to; a function has none.
    property_name: Option<String>,
    /// The forwarder's JVM name: the member's, or the name kotlinc gives the fake override a
    /// value-class substitution specializes.
    name: String,
    /// The inherited member's own JVM name, which every call to the declaration names.
    target_name: String,
    /// The forwarder's own parameters and result: the member as the class's applied supertype
    /// substitutes it.
    param_tys: Vec<Ty>,
    semantic_params: Vec<Ty>,
    parameter_identities: Vec<krusty::fir::ResolvedParameterIdentity>,
    ret: Ty,
    semantic_ret: Ty,
    /// The inherited declaration's own erased parameters and result, which every call to it names.
    /// They differ from the forwarder's only when the supertype specializes the member, and then
    /// an erased bridge also carries them.
    target_params: Vec<Ty>,
    target_ret: Ty,
    /// The value class a substitution carries unboxed in each forwarder parameter, boxed for the
    /// declaration's erased slot, and in its result, unboxed from the declaration's.
    value_class_params: Vec<Option<crate::bridge_adaptations::ValueClassAdapter>>,
    value_class_ret: Option<crate::bridge_adaptations::ValueClassAdapter>,
    /// The forwarder's generic `Signature`, when its substituted types have generic structure.
    signature: Option<ForwarderSignature>,
    annotations: krusty::ir::DeclarationAnnotations,
    target_owner: String,
    target_descriptor: String,
    dispatch: ForwarderDispatch,
    varargs: u16,
}

impl InheritedForwarder {
    fn descriptor(&self) -> String {
        method_descriptor(&self.param_tys, self.ret)
    }

    /// The inherited declaration's erased descriptor.
    fn target_member_descriptor(&self) -> String {
        method_descriptor(&self.target_params, self.target_ret)
    }

    /// The inherited declaration this forwarder calls, with the value classes its own parameters
    /// and result carry unboxed.
    fn target(&self) -> super::inherited_member_target::InheritedMemberTarget<'_> {
        super::inherited_member_target::InheritedMemberTarget {
            params: &self.target_params,
            ret: self.target_ret,
            value_class_params: &self.value_class_params,
            value_class_ret: self.value_class_ret,
        }
    }

    /// The name an extension receiver is labeled after (`$this$<label>`), which kotlinc derives from
    /// the IR function's name at each site. An ordinary class's forwarder keeps the fake override's
    /// name: an accessor's `<get-prop>` labels `$this$prop`, and a function renamed for its JVM
    /// signature labels its escaped JVM name (`$this$bar_u2d_u2dh0D71M`). A value class's members are
    /// renamed to their JVM names, so its forwarder is labeled after its escaped JVM name
    /// (`$this$getProp`), while the static stands for the declaration and keeps its declared name
    /// (`$this$bar`, `$this$prop`).
    fn receiver_label(&self, site: ForwarderSite) -> String {
        match (site, &self.property_name) {
            (ForwarderSite::Forwarder | ForwarderSite::ValueClassStatic, Some(property)) => {
                property.clone()
            }
            (ForwarderSite::Forwarder | ForwarderSite::ValueClassForwarder, _) => {
                crate::debug_local_names::escaped(&self.name)
            }
            (ForwarderSite::ValueClassStatic, None) => self.declared_name.clone(),
        }
    }

    /// The local-variable spelling of each declaration parameter at `site`; the static's parameter
    /// checks name a parameter this way too.
    fn local_variable_names(&self, site: ForwarderSite) -> Vec<Option<String>> {
        crate::parameter_names::resolved_local_variables(
            &self.parameter_identities,
            &self.semantic_params,
            &self.receiver_label(site),
        )
    }

    fn method_parameter_names(&self, site: ForwarderSite) -> Vec<Option<String>> {
        crate::parameter_names::resolved_method_parameters(
            &self.parameter_identities,
            &self.semantic_params,
            &self.receiver_label(site),
        )
    }

    fn result_annotation(&self, ir: &IrFile) -> Option<&'static str> {
        forwarder_nullability(ir, self.semantic_ret)
    }

    fn parameter_annotations(&self, ir: &IrFile) -> Vec<Option<&'static str>> {
        self.semantic_params
            .iter()
            .copied()
            .map(|ty| forwarder_nullability(ir, ty))
            .collect()
    }
}

/// Where an inherited member's parameters are written.
#[derive(Clone, Copy)]
enum ForwarderSite {
    /// The forwarder on an ordinary implementing class.
    Forwarder,
    /// The forwarder on a value class, beside its static.
    ValueClassForwarder,
    /// The static a value class realizes the forwarder with.
    ValueClassStatic,
}

/// `@NotNull`/`@Nullable` for one semantic type of a forwarder, as kotlinc annotates any declared
/// position: reference types only, and a bare type variable only when its bound excludes null.
fn forwarder_nullability(ir: &IrFile, ty: Ty) -> Option<&'static str> {
    crate::declared_type_nullability::declared_annotation(ir, ty, ir_ty_to_jvm(&ty))
}

/// Emit an ordinary class's forwarders. A value class writes its own, each beside its `-impl`
/// static, through [`emit_value_class_inherited_defaults`].
pub(super) fn emit_default_impls_forwarders(
    ir: &IrFile,
    c: &krusty::ir::IrClass,
    cw: &mut ClassWriter,
    env: &EmitEnv,
) {
    emit_default_impls_forwarders_matching(ir, c, cw, env, |_| true);
}

/// The position of the first declared direct superinterface whose hierarchy carries each
/// forwarder (`None` for superclass-scope defaults sorts at `0`, listed direct superinterfaces at
/// `index + 1`), which orders forwarders against interface-delegation members: kotlinc writes both
/// as the fake overrides of one supertype, in supertype order. An interface the class does not list
/// directly sorts last.
pub(super) fn forwarder_supertype_positions(
    ir: &IrFile,
    c: &krusty::ir::IrClass,
    env: &EmitEnv,
) -> Vec<usize> {
    let supertypes: Vec<TypeName> = c.interfaces.iter().collect();
    forwarders(ir, c, env)
        .iter()
        .map(|forwarder| match forwarder.first_superinterface {
            None => 0,
            Some(interface) => supertypes
                .iter()
                .position(|&supertype| supertype == interface)
                .map_or(usize::MAX, |index| index + 1),
        })
        .collect()
}

/// [`emit_default_impls_forwarders`] for the forwarders (by index into [`forwarders`]) `take`
/// accepts, in order.
pub(super) fn emit_default_impls_forwarders_matching(
    ir: &IrFile,
    c: &krusty::ir::IrClass,
    cw: &mut ClassWriter,
    env: &EmitEnv,
    mut take: impl FnMut(usize) -> bool,
) {
    if c.is_value {
        return;
    }
    for (index, forwarder) in forwarders(ir, c, env).iter().enumerate() {
        if take(index) {
            write_forwarder(ir, c, cw, forwarder, env.java_parameters);
        }
    }
}

/// Emit a value class's forwarders, each preceded by the static kotlinc's value-class lowering
/// gives every compatibility forwarder (the fake override it replaces): `name-impl(carrier, …)`
/// boxes the carrier and calls the forwarder. They follow the class's own members and precede its
/// private primary constructor.
pub(super) fn emit_value_class_inherited_defaults(
    ir: &IrFile,
    c: &krusty::ir::IrClass,
    cw: &mut ClassWriter,
    env: &EmitEnv,
) {
    debug_assert!(c.is_value);
    let formatter = JvmSignatureFormatter::new(ir, env);
    for forwarder in forwarders(ir, c, env) {
        write_value_class_static(ir, c, cw, &formatter, &forwarder, env.java_parameters);
        write_forwarder(ir, c, cw, &forwarder, env.java_parameters);
    }
}

/// The forwarders `c` realizes its inherited defaults with.
///
/// Under `-jvm-default=disable` kotlinc emits `public <ret> f(args) { return
/// I$DefaultImpls.f(this, args); }`; under `enable` the forwarder is an `invokespecial` of the
/// interface's default method, and `no-compatibility` emits none. A dependency's `disable`
/// realization is reached through its holder in every mode, and a Java default method never gets a
/// forwarder.
fn forwarders(ir: &IrFile, c: &krusty::ir::IrClass, env: &EmitEnv) -> Vec<InheritedForwarder> {
    if c.is_interface {
        return Vec::new();
    }
    let formatter = JvmSignatureFormatter::new(ir, env);
    // The type parameters in scope of the class's members, by semantic identity: its own, then
    // those it captures from an enclosing declaration.
    let class_type_params = ir
        .class_signature_name(c.fq_name)
        .into_iter()
        .flat_map(|signature| &signature.type_params)
        .map(|parameter| parameter.semantic_name.clone())
        .chain(c.captured_type_params.iter().cloned())
        .collect::<Vec<_>>();
    ir.inherited_defaults
        .get(&c.fq_name)
        .into_iter()
        .flatten()
        .filter_map(|default| {
            let realization = crate::inherited_default_realization::forwarder_realization(
                default,
                env.dependency_callables,
                crate::declared_jvm_default::of_class(c, env.jvm_default),
            )?;
            let mut forwarder = forwarder(
                ir,
                &formatter,
                &class_type_params,
                default,
                env.dependency_callables,
                realization,
                env.override_results,
            )?;
            forwarder.annotations = declaration_annotations::selected(default, env)?;
            Some(forwarder)
        })
        .collect()
}

fn forwarder(
    ir: &IrFile,
    formatter: &JvmSignatureFormatter<'_>,
    class_type_params: &[String],
    default: &krusty::fir::ResolvedInheritedDefault,
    callables: &krusty::backend::CheckedBackendCallables,
    realization: crate::inherited_default_realization::ForwarderRealization<'_>,
    override_results: &crate::override_results::OverrideResults,
) -> Option<InheritedForwarder> {
    use crate::inherited_default_realization::ForwarderRealization as Realization;
    let declared = crate::value_classes::forwarded_member_types(ir, callables, default);
    // A suspend member keeps its declared CPS shape.
    let types = if default.suspend {
        crate::value_classes::forwarded_member_types(ir, callables, default)
    } else {
        crate::value_classes::specialized_member_types(ir, callables, default)
    };
    let mut param_tys = jvm_tys(&types.physical_params);
    let mut ret = jvm_declared_ty(&types.physical_ret);
    let mut target_params = jvm_tys(&declared.physical_params);
    let mut target_ret = jvm_declared_ty(&declared.physical_ret);
    let mut semantic_params = types.semantic_params;
    let mut parameter_identities = default.parameter_identities.to_vec();
    let mut semantic_ret = types.semantic_ret;
    let mut value_class_params = types.value_class_params;
    let mut value_class_ret = types.value_class_ret;
    if let Some(semantic) = override_results
        .collection_boxed_parameters
        .boxed_override_semantic_parameter(
            ir,
            callables,
            default.function,
            &declared.semantic_params,
        )
    {
        if !param_tys.is_empty()
            && !target_params.is_empty()
            && !semantic_params.is_empty()
            && !value_class_params.is_empty()
        {
            let boxed_jvm = jvm_declared_ty(&Ty::nullable(semantic));
            param_tys[0] = boxed_jvm;
            target_params[0] = if matches!(
                realization,
                Realization::DispatchHolder | Realization::DependencyHolder { .. }
            ) {
                Ty::Int
            } else {
                boxed_jvm
            };
            semantic_params[0] = Ty::nullable(semantic);
            value_class_params[0] = None;
        }
    }
    // A holder of the interface the member is inherited through republishes it as that interface's
    // supertype substitutes it: the call names that shape, and a value class it already carries
    // unboxed crosses as it is.
    if let Some(republished) = matches!(realization, Realization::DispatchHolder)
        .then(|| {
            super::interface_compatibility::republished_member(
                ir,
                default.dispatch_interface,
                default,
            )
        })
        .flatten()
    {
        let surface =
            super::interface_compatibility::republished_member_types(ir, callables, republished);
        target_params = jvm_tys(&surface.physical_params);
        target_ret = jvm_declared_ty(&surface.physical_ret);
        for (own, carried) in value_class_params
            .iter_mut()
            .zip(&surface.value_class_params)
        {
            if carried.is_some() {
                *own = None;
            }
        }
        if surface.value_class_ret.is_some() {
            value_class_ret = None;
        }
    }
    // A suspend member's descriptor keeps its declared CPS shape, but its generic signature names
    // the member as the class's applied supertype substitutes it, as any other forwarder's does.
    let signed = default
        .suspend
        .then(|| crate::value_classes::specialized_member_types(ir, callables, default));
    let (params, result) = match &signed {
        Some(applied) => (&applied.semantic_params, applied.semantic_ret),
        None => (&semantic_params, semantic_ret),
    };
    // A value class carried unboxed is signed from the type the class applies, which the
    // formatter expands with its arguments: the carrier alone still names the value class's own
    // type parameters. One still typed as a value class (a boxed collection element) stays.
    let written = |applied: Option<&Ty>, carried: Ty| match applied {
        Some(applied) if is_value_class(ir, *applied) && !is_value_class(ir, carried) => *applied,
        _ => carried,
    };
    let params = params
        .iter()
        .enumerate()
        .map(|(index, carried)| written(default.applied_parameters.get(index), *carried))
        .collect::<Vec<_>>();
    let result = written(
        (!default.suspend).then_some(&default.applied_result),
        result,
    );
    // The forwarder overrides what the inherited member does, under the same signature policy.
    let mut params = params;
    let mut wildcards = Wildcards::Declared;
    if let Some(policy) = override_results
        .collection_signatures
        .inherited_policy(default)
    {
        policy.shape_parameters(&mut params, param_tys == jvm_tys(&default.parameters));
        if policy.writes_declaration_site_wildcards() {
            wildcards = Wildcards::Generic;
        }
    }
    let signature = forwarder_signature(
        formatter,
        class_type_params,
        &default.type_parameters,
        SignedShape {
            params: &params,
            result,
            wildcards,
        },
        (&param_tys, ret),
        default.suspend,
        default.vararg,
    );
    // A `suspend` member's PHYSICAL realization is its CPS shape — a trailing `Continuation` and an
    // `Object` return. kotlinc names the parameter `$completion`, annotates it `@NotNull`, and the
    // return `@Nullable`.
    if default.suspend {
        for params in [&mut param_tys, &mut target_params] {
            params.push(Ty::obj("kotlin/coroutines/Continuation"));
        }
        ret = Ty::obj("java/lang/Object");
        target_ret = ret;
        parameter_identities.push(krusty::fir::ResolvedParameterIdentity::SuspendCompletion);
        semantic_params.push(Ty::obj("kotlin/coroutines/Continuation"));
        semantic_ret = Ty::nullable(Ty::obj("java/lang/Object"));
    }
    let dispatch_interface = default.dispatch_interface;
    let (target_interface, target_owner, target_descriptor, dispatch) = match realization {
        Realization::DependencyHolder {
            holder,
            republished,
        } => (
            if republished {
                dispatch_interface
            } else {
                default.declaring_interface
            },
            holder.owner.render(),
            holder.descriptor.clone(),
            ForwarderDispatch::HolderStatic,
        ),
        Realization::DispatchHolder => {
            let mut with_receiver = vec![Ty::obj_name(dispatch_interface)];
            with_receiver.extend_from_slice(&target_params);
            (
                dispatch_interface,
                krusty::types::type_name_nested_child(dispatch_interface, "DefaultImpls").render(),
                method_descriptor(&with_receiver, target_ret),
                ForwarderDispatch::HolderStatic,
            )
        }
        Realization::InterfaceSpecial => (
            dispatch_interface,
            dispatch_interface.render(),
            method_descriptor(&target_params, target_ret),
            ForwarderDispatch::InterfaceSpecial,
        ),
    };
    let varargs = if default.vararg && !default.suspend {
        krusty::jvm::classfile::ACC_VARARGS
    } else {
        0
    };
    Some(InheritedForwarder {
        first_superinterface: default.first_superinterface,
        target_interface,
        property_name: match &default.name {
            krusty::fir::InheritedMemberName::Function(_) => None,
            krusty::fir::InheritedMemberName::PropertyGetter(name)
            | krusty::fir::InheritedMemberName::PropertySetter(name) => Some(name.to_string()),
        },
        declared_name: crate::inherited_default_realization::inherited_member_declared_name(
            default,
        ),
        name: crate::inherited_default_realization::inherited_realization_jvm_name(
            ir, callables, default,
        ),
        target_name: crate::inherited_default_realization::inherited_member_jvm_name(
            ir, callables, default,
        ),
        param_tys,
        semantic_params,
        parameter_identities,
        ret,
        semantic_ret,
        target_params,
        target_ret,
        value_class_params,
        value_class_ret,
        signature,
        annotations: Default::default(),
        target_owner,
        target_descriptor,
        dispatch,
        varargs,
    })
}

fn is_value_class(ir: &IrFile, ty: Ty) -> bool {
    ty.non_null().obj_internal().is_some_and(|classifier| {
        ir.is_value_class_name(classifier) || ir.external_value_class_name(classifier).is_some()
    })
}

/// The semantic types a forwarder's signature names, and how their variance is written.
pub(super) struct SignedShape<'a> {
    pub(super) params: &'a [Ty],
    pub(super) result: Ty,
    pub(super) wildcards: Wildcards,
}

/// The generic `Signature` of a forwarder whose types have generic structure (`List<String>`, a
/// class type parameter, a type parameter of its own), or `None` when it would only repeat the
/// descriptor. A `suspend` member signs its CPS shape, as the member itself does: the declared
/// result travels as the trailing `Continuation<? super R>` and the method returns `Object`.
///
/// The member's own type parameters are declared ahead of the parameter list with their bounds as
/// the class's applied supertype substitutes them (`<T::Ljava/lang/Comparable<-TT;>;>`).
pub(super) fn forwarder_signature(
    formatter: &JvmSignatureFormatter<'_>,
    class_type_params: &[String],
    type_parameters: &[krusty::fir::InheritedTypeParameter],
    signed: SignedShape<'_>,
    (param_tys, ret): (&[Ty], Ty),
    suspend: bool,
    vararg: bool,
) -> Option<ForwarderSignature> {
    let SignedShape {
        params: semantic_params,
        result: semantic_ret,
        wildcards,
    } = signed;
    let known = class_type_params
        .iter()
        .cloned()
        .chain(
            type_parameters
                .iter()
                .map(|parameter| parameter.semantic_name.to_string()),
        )
        .collect::<Vec<_>>();
    let bounds = type_parameters
        .iter()
        .map(|parameter| {
            parameter
                .bounds
                .iter()
                .map(|bound| (bound.ty.get(), bound.is_interface))
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    if semantic_params
        .iter()
        .chain(std::iter::once(&semantic_ret))
        .chain(bounds.iter().flatten().map(|(bound, _)| bound))
        .any(|ty| mentions_other_type_parameter(*ty, &known))
    {
        return None;
    }
    let declarations = super::type_parameter_signatures::jvm_type_parameter_declarations(
        formatter,
        type_parameters
            .iter()
            .zip(&bounds)
            .map(|(parameter, bounds)| {
                (
                    krusty::types::type_parameter_source_name(&parameter.semantic_name),
                    bounds.as_slice(),
                )
            }),
    )?;
    let vararg_index = vararg
        .then(|| semantic_params.len().checked_sub(1))
        .flatten();
    let mut parameters = String::new();
    for (index, parameter) in semantic_params.iter().enumerate() {
        let formatted = if vararg_index == Some(index) {
            formatter.vararg_element_ty(parameter, Wildcards::Declared)?
        } else {
            formatter.method_ty(parameter, wildcards)?
        };
        parameters.push_str(&formatted);
    }
    if suspend {
        parameters.push_str(&formatter.continuation(semantic_ret, Wildcards::Declared)?);
        return Some(ForwarderSignature {
            declarations,
            parameters,
            result: "Ljava/lang/Object;".to_string(),
        });
    }
    let signature = ForwarderSignature {
        declarations,
        parameters,
        result: formatter.method_ty(&semantic_ret, Wildcards::Suppressed)?,
    };
    (signature.render(None) != method_descriptor(param_tys, ret)).then_some(signature)
}

/// A forwarder's generic `Signature` in its grammar's parts: the type-parameter declaration
/// section, the parameter types and the result type, each already written.
pub(super) struct ForwarderSignature {
    declarations: String,
    parameters: String,
    result: String,
}

impl ForwarderSignature {
    /// The signature, with `leading` written ahead of the forwarder's parameters (a value class's
    /// static takes its carrier first).
    pub(super) fn render(&self, leading: Option<&str>) -> String {
        format!(
            "{}({}{}){}",
            self.declarations,
            leading.unwrap_or_default(),
            self.parameters,
            self.result
        )
    }
}

/// Whether `ty` mentions a type parameter not named in `known`.
fn mentions_other_type_parameter(ty: Ty, known: &[String]) -> bool {
    match ty.kind() {
        TyKind::TyParam(name, _) => !known.iter().any(|known| known == name),
        TyKind::DefinitelyNotNull(inner)
        | TyKind::Nullable(inner)
        | TyKind::PlatformNullable(inner)
        | TyKind::MutabilityFlexible(inner)
        | TyKind::InProjection(inner)
        | TyKind::OutProjection(inner)
        | TyKind::StarProjection(inner) => mentions_other_type_parameter(inner, known),
        TyKind::Intersection(parts) => parts
            .iter()
            .any(|part| mentions_other_type_parameter(*part, known)),
        TyKind::Obj(_, arguments) => arguments
            .iter()
            .any(|argument| mentions_other_type_parameter(*argument, known)),
        TyKind::Fun(signature) => {
            mentions_other_type_parameter(signature.ret, known)
                || signature
                    .params
                    .iter()
                    .any(|parameter| mentions_other_type_parameter(*parameter, known))
        }
        _ => false,
    }
}

/// The line kotlinc maps a generated member of `c` to: where the class declaration starts,
/// annotations included.
fn class_start_line(c: &krusty::ir::IrClass) -> u32 {
    if c.decl_start_line == 0 {
        c.decl_line
    } else {
        c.decl_start_line
    }
}

/// Write one forwarder: `ACC_PUBLIC | ACC_BRIDGE` (plus `ACC_VARARGS` when the inherited
/// default ends in a non-suspend `vararg`), its arguments passed through unchanged.
fn write_forwarder(
    ir: &IrFile,
    c: &krusty::ir::IrClass,
    cw: &mut ClassWriter,
    forwarder: &InheritedForwarder,
    java_parameters: bool,
) {
    let InheritedForwarder {
        target_interface,
        name,
        param_tys,
        parameter_identities,
        ret,
        target_owner,
        target_descriptor,
        dispatch,
        ..
    } = forwarder;
    let (name, ret, dispatch) = (name.as_str(), *ret, *dispatch);
    assert_eq!(
        parameter_identities.len(),
        param_tys.len(),
        "an inherited forwarder needs every declaration parameter identity"
    );
    let desc = forwarder.descriptor();
    let site = if c.is_value {
        ForwarderSite::ValueClassForwarder
    } else {
        ForwarderSite::Forwarder
    };
    let signature = forwarder
        .signature
        .as_ref()
        .map(|signature| signature.render(None));
    let parameter_annotations = forwarder.parameter_annotations(ir);
    // The forwarder is an instance method again, so an extension receiver is an ordinary,
    // unflagged parameter.
    let reflected = if java_parameters {
        crate::method_parameters::resolved_class_forwarder(
            parameter_identities,
            &forwarder.method_parameter_names(site),
            param_tys,
        )
    } else {
        Vec::new()
    };
    // The header — name, descriptor, the `MethodParameters` names, then the return's and
    // parameters' nullability types — interns before the body, as ASM's `visitMethod`,
    // `visitParameter` and annotation visits precede the code.
    let header_annotations = std::iter::once(forwarder.result_annotation(ir))
        .chain(parameter_annotations.iter().copied())
        .flatten()
        .collect::<Vec<_>>();
    cw.reserve_method_pool_with_annotations(
        name,
        &desc,
        signature.as_deref(),
        &header_annotations,
        &forwarder.annotations,
        &reflected,
    );
    let argument_words = 1 + param_tys.iter().map(|t| slot_words(*t)).sum::<u16>();
    let target_words = 1 + forwarder
        .target_params
        .iter()
        .map(|t| slot_words(*t) as i32)
        .sum::<i32>();
    let result_words = slot_words(forwarder.target_ret) as i32;
    let mut code = CodeBuilder::new(argument_words);
    code.aload(0);
    // A holder static takes the interface instance first. kotlinc reinterprets a value class's box
    // as that interface with a `checkcast`; an ordinary class passes `this` as it is.
    if c.is_value && dispatch == ForwarderDispatch::HolderStatic {
        let receiver = cw.class_ref(&target_interface.render());
        code.checkcast(receiver);
    }
    forwarder
        .target()
        .load_arguments(cw, &mut code, 1, &forwarder.param_tys);
    match dispatch {
        ForwarderDispatch::HolderStatic => {
            let target = cw.methodref(target_owner, &forwarder.target_name, target_descriptor);
            code.invokestatic(target, target_words, result_words);
        }
        // The interface publishes the body as a DEFAULT method: the forwarder is a Java-style
        // interface `super` call. The JVM requires the named interface to be a DIRECT
        // superinterface of this class — override resolution selects it.
        ForwarderDispatch::InterfaceSpecial => {
            let target =
                cw.interface_methodref(target_owner, &forwarder.target_name, target_descriptor);
            code.invokespecial(target, target_words, result_words);
        }
    }
    forwarder.target().cast_result(cw, &mut code, forwarder.ret);
    emit_return(ret, &mut code);
    code.ensure_locals(argument_words);
    code.link();
    cw.add_method_sig(
        0x0041 | forwarder.varargs,
        name,
        &desc,
        &code,
        signature.as_deref(),
    );
    cw.set_method_parameters(name, &desc, &reflected);
    function_annotations::emit_declared(cw, &forwarder.annotations, name, &desc);
    let mut locals = vec![("this".to_string(), format!("L{};", c.fq_name()), 0)];
    let mut slot = 1u16;
    for (parameter, parameter_name) in param_tys.iter().zip(forwarder.local_variable_names(site)) {
        if let Some(parameter_name) = parameter_name {
            locals.push((parameter_name, local_variable_desc(*parameter), slot));
        }
        slot += slot_words(*parameter);
    }
    let line = class_start_line(c);
    cw.set_method_debug(name, &desc, (line != 0).then_some((0, line)), &locals);
    cw.set_method_nullability(
        name,
        &desc,
        forwarder.result_annotation(ir),
        &parameter_annotations,
    );
    // Only a holder call makes the class REFERENCE the nested holder; an `invokespecial`
    // forwarder names the interface alone, and kotlinc records no `InnerClasses` entry for it.
    if dispatch == ForwarderDispatch::HolderStatic {
        cw.add_inner_class(krusty::jvm::classfile::InnerClassSpec {
            inner: target_owner.to_string(),
            outer: Some(target_interface.render()),
            name: Some("DefaultImpls".to_string()),
            access: 0x0019,
        });
    }
}

/// Write the static a value class keeps for one inherited forwarder: `public static`, the carrier
/// first, then the forwarder's parameters. It checks each `@NotNull` parameter, boxes the carrier
/// and calls the forwarder on the box. Like every generated static it maps no line; its locals and
/// `MethodParameters` name the carrier `arg0` (synthetic) and move an extension receiver into a
/// mandated parameter. It is signed when the forwarder is, or when the carrier's declared type is
/// generic: kotlinc writes the carrier ahead of the forwarder's parameters as the declared type it
/// represents, without declaring the class's type parameters.
fn write_value_class_static(
    ir: &IrFile,
    c: &krusty::ir::IrClass,
    cw: &mut ClassWriter,
    formatter: &JvmSignatureFormatter<'_>,
    forwarder: &InheritedForwarder,
    java_parameters: bool,
) {
    let carrier = jvm_declared_ty(
        &c.fields
            .first()
            .expect("a value class stores its carrier in its one field")
            .ty,
    );
    let name =
        crate::value_classes::inherited_member_impl_name(&forwarder.declared_name, &forwarder.name);
    let carrier_identity = krusty::ir::IrParameterIdentity::generated(
        krusty::ir::IrGeneratedParameterRole::ValueClassCarrier,
        None,
    );
    let carrier_name = crate::parameter_names::local_variable(&carrier_identity, &name)
        .expect("a value-class carrier has a JVM name");
    let mut params = vec![carrier];
    params.extend_from_slice(&forwarder.param_tys);
    let desc = method_descriptor(&params, forwarder.ret);
    // The static's leading parameter is the value class itself, which a signature expands to the
    // declared type it represents (`List<? extends Integer>`). That is what makes the static
    // generic even when the forwarder itself is not.
    let carrier_element = formatter
        .parameter_ty(&ir.class_type(c))
        .expect("a value class's own type has a signature form");
    let signature = match &forwarder.signature {
        Some(signature) => Some(signature.render(Some(&carrier_element))),
        None => {
            // An unsigned forwarder erases to what it declares, so its parameters and result stand
            // as their descriptors behind the carrier's signature element.
            let parameters: String = forwarder
                .param_tys
                .iter()
                .map(|ty| type_descriptor(*ty))
                .collect();
            let generic = format!(
                "({carrier_element}{parameters}){}",
                type_descriptor(forwarder.ret)
            );
            (generic != desc).then_some(generic)
        }
    };
    let local_variable_names = forwarder.local_variable_names(ForwarderSite::ValueClassStatic);
    assert_eq!(
        local_variable_names.len(),
        forwarder.param_tys.len(),
        "a value-class inherited static names every declaration parameter"
    );
    let reflected = if java_parameters {
        crate::method_parameters::value_class_inherited_static(
            &carrier_name,
            &forwarder.parameter_identities,
            &forwarder.method_parameter_names(ForwarderSite::ValueClassStatic),
            &forwarder.param_tys,
        )
    } else {
        Vec::new()
    };
    let mut parameter_annotations = vec![None];
    parameter_annotations.extend(forwarder.parameter_annotations(ir));
    let header_annotations = std::iter::once(forwarder.result_annotation(ir))
        .chain(parameter_annotations.iter().copied())
        .flatten()
        .collect::<Vec<_>>();
    cw.reserve_method_pool_with_annotations(
        &name,
        &desc,
        signature.as_deref(),
        &header_annotations,
        &krusty::ir::DeclarationAnnotations::default(),
        &reflected,
    );
    let argument_words = params.iter().map(|ty| slot_words(*ty)).sum::<u16>();
    let mut code = CodeBuilder::new(argument_words);
    let mut slot = slot_words(carrier);
    for (index, parameter) in forwarder.param_tys.iter().enumerate() {
        // The continuation is the compiler's own argument, never a checked declaration parameter.
        let checked = parameter_annotations[index + 1]
            == Some("Lorg/jetbrains/annotations/NotNull;")
            && !matches!(
                forwarder.parameter_identities[index],
                krusty::fir::ResolvedParameterIdentity::SuspendCompletion
            );
        if checked {
            let label = local_variable_names[index]
                .as_deref()
                .expect("a checked inherited parameter has a JVM name");
            code.aload(slot);
            code.push_string(label, cw);
            let check = cw.methodref(
                "kotlin/jvm/internal/Intrinsics",
                "checkNotNullParameter",
                "(Ljava/lang/Object;Ljava/lang/String;)V",
            );
            code.invokestatic(check, 2, 0);
        }
        slot += slot_words(*parameter);
    }
    load(carrier, 0, &mut code);
    let owner = c.fq_name();
    let box_impl = cw.methodref(
        &owner,
        "box-impl",
        &method_descriptor(&[carrier], Ty::obj_name(c.fq_name)),
    );
    code.invokestatic(box_impl, slot_words(carrier) as i32, 1);
    // kotlinc calls the box's entry for the inherited declaration itself — under a specializing
    // supertype that is the erased bridge — and casts its result back.
    forwarder
        .target()
        .load_arguments(cw, &mut code, slot_words(carrier), &forwarder.param_tys);
    let entry = cw.methodref(
        &owner,
        &forwarder.target_name,
        &forwarder.target_member_descriptor(),
    );
    let parameter_words = forwarder
        .target_params
        .iter()
        .map(|ty| slot_words(*ty) as i32)
        .sum::<i32>();
    code.invokevirtual(
        entry,
        parameter_words,
        slot_words(forwarder.target_ret) as i32,
    );
    forwarder.target().cast_result(cw, &mut code, forwarder.ret);
    emit_return(forwarder.ret, &mut code);
    code.ensure_locals(argument_words);
    code.link();
    cw.add_method_sig(
        0x0009 | forwarder.varargs,
        &name,
        &desc,
        &code,
        signature.as_deref(),
    );
    cw.set_method_parameters(&name, &desc, &reflected);
    let mut locals = vec![(carrier_name, local_variable_desc(carrier), 0)];
    let mut slot = slot_words(carrier);
    for (parameter, parameter_name) in forwarder.param_tys.iter().zip(local_variable_names) {
        if let Some(parameter_name) = parameter_name {
            locals.push((parameter_name, local_variable_desc(*parameter), slot));
        }
        slot += slot_words(*parameter);
    }
    cw.set_method_debug(&name, &desc, None, &locals);
    cw.set_method_nullability(
        &name,
        &desc,
        forwarder.result_annotation(ir),
        &parameter_annotations,
    );
}
