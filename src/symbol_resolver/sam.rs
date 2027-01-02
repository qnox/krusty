//! Functional-interface shape discovery.
//!
//! Providers publish declarations and classifier callable shapes. This module performs the common
//! inheritance walk, specialization, and single-abstract-method selection for every declaration
//! origin.

use crate::libraries::{
    classifier_type_parameter_bounds, sam_application_bindings, sam_substitute, LibraryMember,
};
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TyKind, TypeName, Visibility};

use super::{receiver_hierarchy, GSigBinds};

/// The abstract method a functional-interface conversion implements, as the declaration identity
/// its provider published: a current-module declaration or a dependency callable, or the `invoke`
/// the interface inherits from a function-type supertype (`fun interface F : () -> Unit`), which is
/// a semantic callable shape with no declaration of its own.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SamMethodDeclaration {
    Module(crate::fir::DeclarationId),
    External(crate::fir::ExternalCallableId),
    FunctionTypeInvoke,
}

/// The specialized callable shape of a functional-interface target.
#[derive(Clone, Debug)]
pub struct SamSignature {
    pub(crate) internal: TypeName,
    pub(crate) method: String,
    /// The selected abstract method itself. `None` only for a provider member published without a
    /// declaration identity, which a consumer that needs the identity must reject.
    pub(crate) declaration: Option<SamMethodDeclaration>,
    /// Call-site-specialized logical method shape used to type the converted function.
    pub(crate) params: Vec<Ty>,
    /// Per parameter, whether it is an enhanced input the target's own type arguments wrote
    /// (`Consumer<@NonNull String>`): a lambda binds that argument rigidly. An enhanced input that
    /// only the method's own occurrence of a type variable made flexible stays flexible.
    pub(crate) rigid_inputs: Vec<bool>,
    /// Parameters whose specialization came through a contravariant use-site capture. This is a
    /// source-type fact: targets decide whether and how that capture changes a physical adapter.
    pub(crate) contravariant_params: Vec<bool>,
    pub(crate) ret: Ty,
    /// Declaration shape used by backend realization. Class parameters remain open here.
    pub(crate) declared_params: Vec<Ty>,
    pub(crate) declared_ret: Ty,
    /// The method as a member of the interface itself: every supertype argument applied, the
    /// interface's own type parameters open. It is the shape a class implementing the interface
    /// writes its method with, whatever instantiation a call site names. `Child` over
    /// `Parent<Int>` implements `apply(Int): Int` even though `Parent` declares `apply(T): T`.
    pub(crate) interface_params: Vec<Ty>,
    pub(crate) interface_ret: Ty,
    pub(crate) context_count: usize,
    pub(crate) has_receiver: bool,
    pub(crate) suspend: bool,
    pub(crate) requires_object_dispatch: bool,
    /// The distinct own results of the declarations the method overrides, at any depth, before the
    /// call specializes them: a type parameter the call binds to `Int` stays that type parameter.
    /// A target realizes its result and bridge descriptors from these.
    pub(crate) overridden_results: Vec<Ty>,
    pub(crate) dispatch_methods: Vec<SamMethodFrame>,
    pub(crate) default_methods: Vec<SamMethodFrame>,
    /// The interface is a Kotlin declaration, not a Java one.
    pub(crate) kotlin_interface: bool,
    /// The converted type applies an intersection type as an argument. Recorded when the call
    /// containing the conversion completes, once its type variables are solved.
    pub(crate) intersection_argument: bool,
    /// The specializable Java result was a flexible variable before method enhancement.
    pub(crate) java_result_variable_enhanced: bool,
    /// Provider-normalized semantic identities parallel to `declared_params`.
    pub(crate) parameter_identities: Box<[crate::fir::ResolvedParameterIdentity]>,
    /// The interface's own type parameters, in declaration order, with every declared upper bound
    /// and whether that bound is an interface type. `declared_params` and `declared_ret` name them.
    pub(crate) type_parameters: Vec<SamTypeParameter>,
}

/// One checked declaration in a SAM dispatch family or an effective default slot.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SamMethodFrame {
    pub(crate) declaration: Option<SamMethodDeclaration>,
    pub(crate) parameters: Vec<Ty>,
    pub(crate) result: Ty,
    pub(crate) answers_function_invoke: bool,
}

impl SamMethodFrame {
    fn of(declaration: &CollectedDeclaration) -> Self {
        Self {
            declaration: declaration.declaration,
            parameters: declaration.member.params.clone(),
            result: declaration.member.ret,
            answers_function_invoke: false,
        }
    }
}

/// One type parameter the functional interface declares.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SamTypeParameter {
    pub(crate) name: String,
    /// Each declared upper bound, and whether it is an interface type.
    pub(crate) bounds: Vec<(Ty, bool)>,
}

/// One inherited declaration of an abstract-method candidate.
struct CollectedDeclaration {
    /// The interface declaring it.
    owner: TypeName,
    /// The declaring interface carries a sam-with-receiver annotation.
    receiver_convention: bool,
    requires_object_dispatch: bool,
    member: LibraryMember,
    params: Vec<Ty>,
    contravariant_params: Vec<bool>,
    ret: Ty,
    declaration: Option<SamMethodDeclaration>,
}
/// Every declaration of one override slot, keyed by its name and specialized parameters.
type OverrideSlot = ((String, Vec<Ty>), Vec<CollectedDeclaration>);

/// The logical specialization of one classifier application and its capture-read view. The latter
/// is used only to retain which method parameters came through `in`; it is never published as the
/// callable's parameter type.
struct SamCaptureSpecialization<'a> {
    logical: &'a GSigBinds,
    capture_read: &'a GSigBinds,
    occurrence_bounds: &'a crate::types::TyParamBindings,
}

impl SamSignature {
    /// The synthetic Java SAM constructor's explicit type arguments substitute its own
    /// variables through their flexible result occurrence. A contextual application checks the
    /// inferred result constraint from the functional interface's enhanced signature instead.
    pub(crate) fn for_constructor_application(mut self, explicitly_typed: bool) -> Self {
        if explicitly_typed && self.java_result_variable_enhanced {
            self.ret = Ty::platform_nullable(self.ret);
        }
        self
    }

    /// This signature with each enhanced input also rigid where `declaration`, the callee's own
    /// Java parameter type, wrote a non-null type argument in that SAM parameter's position.
    pub(crate) fn with_rigid_inputs(
        mut self,
        source: &dyn SymbolSource,
        declaration: Ty,
        enhanced_declaration: bool,
    ) -> Self {
        if !declaration.is_platform_nullable() && !enhanced_declaration {
            return self;
        }
        let Some(declared_sam) = specialized_sam_signature(source, declaration) else {
            return self;
        };
        if declared_sam.params.len() != self.params.len() {
            return self;
        }
        self.rigid_inputs = self
            .params
            .iter()
            .zip(declared_sam.params.iter())
            .enumerate()
            .map(|(index, (&parameter, &declared_parameter))| {
                self.rigid_inputs.get(index).copied().unwrap_or(false)
                    || (parameter.spells_enhanced_flexible()
                        && declared_parameter.spells_enhanced_flexible())
            })
            .collect();
        self
    }

    /// The inputs a lambda body binds at an ordinary argument boundary: an enhanced input the
    /// target's type arguments wrote is its rigid lower bound, as kotlinc binds it.
    pub(crate) fn argument_parameters(&self) -> Vec<Ty> {
        self.params
            .iter()
            .enumerate()
            .map(|(index, &parameter)| {
                if self.rigid_inputs.get(index).copied().unwrap_or(false) {
                    parameter.platform_lower_bound()
                } else {
                    parameter
                }
            })
            .collect()
    }

    /// The function type a lambda converted to this functional interface has: the abstract
    /// method's specialized parameters and result, with its receiver, context and suspend shape.
    pub(crate) fn function_shape(self) -> Ty {
        Ty::fun_with_shape(
            self.params,
            self.ret,
            self.context_count,
            self.has_receiver,
            self.suspend,
        )
    }

    /// The rigid function shape a lambda body checks against: [`Self::argument_parameters`]
    /// with the interface's receiver, context, and suspend shape.
    pub(crate) fn argument_function_shape(&self) -> Ty {
        Ty::fun_with_shape(
            self.argument_parameters(),
            self.ret,
            self.context_count,
            self.has_receiver,
            self.suspend,
        )
    }
}

/// The function type a lambda has against `target`: `target` itself when it is a function type,
/// its normalized function shape when it is a `FunctionN` classifier, otherwise the function shape
/// of the functional interface's abstract method.
pub(crate) fn function_shape(source: &dyn SymbolSource, target: Ty) -> Option<Ty> {
    let target = target.non_null();
    if target.is_fun() {
        return Some(target);
    }
    if let Some(function) = super::declared_function_type(source, target) {
        return Some(function);
    }
    Some(semantic_sam_signature(source, target)?.function_shape())
}

pub(crate) fn semantic_sam_signature(
    source: &dyn SymbolSource,
    target: Ty,
) -> Option<SamSignature> {
    let mut signature = specialized_sam_signature(source, target)?;
    signature.rigid_inputs = vec![false; signature.params.len()];
    let classifier = source.classifier(signature.internal)?;
    if !classifier.type_params().is_empty() {
        let open = Ty::obj_args_name(
            signature.internal,
            &classifier
                .type_params()
                .iter()
                .enumerate()
                .map(|(ordinal, name)| {
                    let bound = classifier
                        .type_param_bounds()
                        .get(ordinal)
                        .and_then(|bounds| bounds.first().copied())
                        .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any")));
                    Ty::ty_param(name, bound)
                })
                .collect::<Vec<_>>(),
        );
        let interface = specialized_sam_signature(source, open)?;
        signature.interface_params = interface.params;
        signature.interface_ret = interface.ret;
    }
    Some(signature)
}

/// The signature of `target`'s abstract method with the type arguments `target` applies; its
/// interface view is that same specialization.
fn specialized_sam_signature(source: &dyn SymbolSource, target: Ty) -> Option<SamSignature> {
    let target = target.non_null();
    let internal = target.obj_internal()?;
    let target_classifier = source.classifier(internal)?;
    if !target_classifier.sam_eligible {
        return None;
    }
    let kotlin_interface = target_classifier.is_kotlin;
    let receiver_annotations = &source.annotation_conventions().sam_with_receiver;

    let mut declarations: Vec<OverrideSlot> = Vec::new();
    // Every member property of the hierarchy by its declaring interface and name, with the
    // accessor frames a target can name (none for an abstract or this module's property).
    let mut property_declarations: Vec<(TypeName, String, Vec<SamMethodFrame>)> = Vec::new();
    // Each interface of the hierarchy with every interface it extends, for the override rule.
    let mut ancestors: crate::fx_hash::HashMap<TypeName, crate::fx_hash::HashSet<TypeName>> =
        crate::fx_hash::HashMap::default();
    for (applied, depth) in receiver_hierarchy(source, target) {
        let Some(owner) = applied.obj_internal() else {
            continue;
        };
        ancestors.insert(
            owner,
            receiver_hierarchy(source, applied)
                .into_iter()
                .filter_map(|(supertype, _)| supertype.obj_internal())
                .filter(|&supertype| supertype != owner)
                .collect(),
        );
        let Some(classifier) = source.classifier(owner) else {
            continue;
        };
        let (logical_bindings, capture_read_bindings) =
            sam_application_bindings(&classifier, applied);
        let occurrence_bounds = classifier_type_parameter_bounds(&classifier);
        let specialization = SamCaptureSpecialization {
            logical: &logical_bindings,
            capture_read: &capture_read_bindings,
            occurrence_bounds: &occurrence_bounds,
        };
        // A function-type classifier (`FunctionN`, `SuspendFunctionN`) declares only the function
        // type's own `invoke`, whichever provider published it: the same normalized method as the
        // `invoke` a functional supertype contributes below.
        let function_type = classifier.represents_function_type();
        // kotlinc's sam-with-receiver plugin reads the annotations the interface DECLARING the
        // abstract method carries itself: neither a meta-annotation nor one on a subinterface.
        let receiver_convention = !function_type
            && classifier
                .annotations
                .iter()
                .any(|annotation| receiver_annotations.contains(&annotation.annotation));
        for member in classifier.member_records() {
            let member = member.as_ref();
            collect_member(
                member,
                if function_type {
                    Some(SamMethodDeclaration::FunctionTypeInvoke)
                } else {
                    member_declaration(member)
                },
                owner,
                MemberRole {
                    retain_direct_kotlin_object_method: depth == 0 && classifier.is_kotlin,
                    receiver_convention,
                    java_declaration: !classifier.is_kotlin,
                },
                &specialization,
                &mut declarations,
            );
        }

        // A concrete property of the interface is an effective default too: its accessors are
        // members an implementor inherits, though they are not among the flat member records.
        if !function_type {
            for name in &classifier.declared_callable_order {
                let (_, properties) =
                    super::declared_member_declarations(source, applied, name).into_parts();
                for property in properties.overloads {
                    if property.kind == crate::libraries::PropKind::Member {
                        property_declarations.push((
                            owner,
                            name.clone(),
                            property_default_frames(&property),
                        ));
                    }
                }
            }
        }

        // Arrow-function supertypes are semantic callable shapes, not nominal classifier edges.
        // Their inherited abstract `invoke` must nevertheless participate in the same SAM member
        // set. Materialize one short-lived normalized candidate here; no spelling or backend owner
        // is reconstructed.
        if let Some(TyKind::Fun(callable)) = classifier
            .callable_signature
            .filter(|_| function_type)
            .map(Ty::non_null)
            .map(Ty::kind)
        {
            let mut invoke = LibraryMember::new(
                "invoke".to_string(),
                callable.params.clone(),
                callable.ret,
                String::new(),
            );
            invoke.context_count = callable.context_count;
            invoke.set_is_member_extension(callable.has_receiver);
            invoke.set_suspend(callable.suspend);
            invoke.set_is_abstract(true);
            collect_member(
                &invoke,
                Some(SamMethodDeclaration::FunctionTypeInvoke),
                owner,
                MemberRole {
                    retain_direct_kotlin_object_method: false,
                    receiver_convention: false,
                    java_declaration: false,
                },
                &specialization,
                &mut declarations,
            );
        }
    }

    let mut abstract_method = None;
    // A property is overridden where another declaration of its name belongs to an interface
    // extending its own; the interface inherits the ones nothing overrides.
    let mut default_methods = property_declarations
        .iter()
        .filter(|(owner, name, _)| {
            !property_declarations.iter().any(|(other, other_name, _)| {
                other_name == name
                    && ancestors
                        .get(other)
                        .is_some_and(|extended| extended.contains(owner))
            })
        })
        .flat_map(|(_, _, frames)| frames.iter().cloned())
        .collect::<Vec<_>>();
    for (_, declarations) in declarations {
        // A declaration is overridden where another declaration of the same member belongs to an
        // interface extending its own; the interface inherits the ones nothing overrides.
        let is_overridden = declarations
            .iter()
            .map(|declaration| {
                declarations.iter().any(|other| {
                    ancestors
                        .get(&other.owner)
                        .is_some_and(|extended| extended.contains(&declaration.owner))
                })
            })
            .collect::<Vec<_>>();
        let dispatch_methods = declarations
            .iter()
            .map(SamMethodFrame::of)
            .collect::<Vec<_>>();
        let (nearest, overridden): (Vec<_>, Vec<_>) = declarations
            .into_iter()
            .zip(is_overridden)
            .partition(|(_, overridden)| !overridden);
        let nearest = nearest
            .into_iter()
            .map(|(declaration, _)| declaration)
            .collect::<Vec<_>>();
        let overridden = overridden
            .into_iter()
            .map(|(declaration, _)| declaration)
            .collect::<Vec<_>>();
        let mut overridden_results = Vec::new();
        for declaration in &overridden {
            let result = declared_result(&declaration.member);
            if !overridden_results.contains(&result) {
                overridden_results.push(result);
            }
        }
        if nearest
            .iter()
            .any(|declaration| !declaration.member.is_abstract())
        {
            let answers_function_invoke = overridden.iter().any(|declaration| {
                declaration.declaration == Some(SamMethodDeclaration::FunctionTypeInvoke)
            });
            default_methods.extend(
                nearest
                    .iter()
                    .filter(|declaration| !declaration.member.is_abstract())
                    .map(|declaration| SamMethodFrame {
                        answers_function_invoke,
                        ..SamMethodFrame::of(declaration)
                    }),
            );
            continue;
        }
        let CollectedDeclaration {
            member,
            params,
            contravariant_params,
            ret,
            declaration,
            receiver_convention,
            requires_object_dispatch,
            ..
        } = nearest.into_iter().next()?;
        if abstract_method
            .replace((
                member,
                params,
                contravariant_params,
                ret,
                declaration,
                overridden_results,
                receiver_convention,
                requires_object_dispatch,
                dispatch_methods,
            ))
            .is_some()
        {
            return None;
        }
    }
    let (
        sam,
        params,
        contravariant_params,
        ret,
        declaration,
        overridden_results,
        convention,
        requires_object_dispatch,
        dispatch_methods,
    ) = abstract_method?;
    let parameter_identities = sam_parameter_identities(&sam)?;
    let type_parameters = target_classifier
        .type_params()
        .iter()
        .enumerate()
        .map(|(ordinal, name)| SamTypeParameter {
            name: name.clone(),
            bounds: target_classifier
                .type_param_bounds()
                .get(ordinal)
                .into_iter()
                .flatten()
                .map(|&bound| {
                    let interface =
                        crate::fir::ResolvedTypeParameterBound::is_interface_type(bound, |owner| {
                            source
                                .classifier(owner)
                                .is_some_and(|classifier| classifier.is_interface())
                        });
                    (bound, interface)
                })
                .collect(),
        })
        .collect();
    // Under the convention the first value parameter (after any context parameters) is the
    // converted function's receiver: the slot an extension method's receiver takes. An abstract
    // method that already declares a receiver keeps its own shape.
    let has_receiver =
        sam.is_member_extension() || (convention && params.len() > sam.context_count);
    let interface_params = params.clone();
    Some(SamSignature {
        internal,
        method: sam.name.clone(),
        declaration,
        rigid_inputs: Vec::new(),
        params,
        contravariant_params,
        ret,
        declared_params: sam.params.clone(),
        declared_ret: sam.ret,
        interface_params,
        interface_ret: ret,
        context_count: sam.context_count,
        has_receiver,
        suspend: sam.suspend(),
        requires_object_dispatch,
        overridden_results,
        dispatch_methods,
        default_methods,
        kotlin_interface,
        intersection_argument: false,
        java_result_variable_enhanced: !kotlin_interface
            && matches!(declared_result(&sam).kind(), TyKind::TyParam(_, bound) if bound.is_platform_nullable())
            && !ret.admits_null(),
        parameter_identities,
        type_parameters,
    })
}

/// One identity per physical parameter of the selected abstract method.
///
/// Provider normalization inserts a typed extension receiver and publishes context slots with
/// their semantic roles. An unaligned list is an invalid declaration contract, not a reason to
/// manufacture identities after selection.
fn sam_parameter_identities(
    sam: &LibraryMember,
) -> Option<Box<[crate::fir::ResolvedParameterIdentity]>> {
    let extension_position = (sam.is_member_extension()
        && sam.params.len() == sam.call_sig.parameter_identities.len() + 1)
        .then_some(sam.context_count);
    sam.call_sig.physical_parameter_identities(
        sam.params.len(),
        sam.context_count,
        extension_position,
    )
}

/// The result a member is declared with, before any substitution.
fn declared_result(member: &LibraryMember) -> Ty {
    member
        .generic_sig
        .as_ref()
        .map_or(member.ret, |signature| signature.ret)
}

/// The accessors of a concrete member property an interface declares, each as a default frame: a
/// getter taking nothing, and a setter taking the value. Only a dependency's accessors carry an
/// identity a target can name.
fn property_default_frames(property: &crate::libraries::PropertyInfo) -> Vec<SamMethodFrame> {
    if property.visibility != Visibility::Public || property.getter.is_abstract {
        return Vec::new();
    }
    let frame = |accessor: &crate::libraries::LibraryCallable| {
        accessor.external_identity.map(|identity| SamMethodFrame {
            declaration: Some(SamMethodDeclaration::External(identity)),
            parameters: accessor.params.to_vec(),
            result: accessor.ret,
            answers_function_invoke: false,
        })
    };
    frame(&property.getter)
        .into_iter()
        .chain(
            property
                .setter
                .as_deref()
                .filter(|_| property.setter_visibility == Visibility::Public)
                .and_then(frame),
        )
        .collect()
}

/// The declaration identity a provider published for a classifier member.
fn member_declaration(member: &LibraryMember) -> Option<SamMethodDeclaration> {
    match (member.stable_declaration, member.external_identity) {
        (Some(declaration), None) => Some(SamMethodDeclaration::Module(declaration)),
        (None, Some(callable)) => Some(SamMethodDeclaration::External(callable)),
        (None, None) | (Some(_), Some(_)) => None,
    }
}

/// How an abstract-method candidate's declaring classifier shapes it.
#[derive(Clone, Copy)]
struct MemberRole {
    /// The member is the Kotlin fun interface's own redeclaration of an `Any` member.
    retain_direct_kotlin_object_method: bool,
    /// The declaring interface is a Java one, so its bare type variables are flexible however a
    /// predefined enhancement bounded them for a call.
    java_declaration: bool,
    /// The declaring interface carries a sam-with-receiver annotation.
    receiver_convention: bool,
}

/// A Java SAM parameter whose declaration is a type variable (`T` or `T!`). The converted lambda
/// still checks a rigid argument as flexible, while a direct call of the method expects the rigid
/// argument an enhancement published. Diagnostics spell that enhancement (`String`, `Int`). An
/// argument that is already flexible keeps `String!`.
fn flexible_java_sam_parameter(
    declared: Ty,
    specialized: Ty,
    bindings: &GSigBinds,
    enhanced: EnhancedVariable,
) -> Ty {
    if let Some(argument) = java_sam_type_argument(declared, bindings) {
        if rigid_sam_argument(argument) {
            return Ty::enhanced_flexible(argument);
        }
    }
    let bare_variable = matches!(
        declared.kind(),
        TyKind::TyParam(_, bound) if bound.is_platform_nullable()
    );
    if bare_variable && rigid_sam_argument(specialized) {
        return Ty::enhanced_flexible(specialized);
    }
    // A Java declaration's variable that a predefined enhancement of a call bounded by `Any?`.
    // Written for an explicit `Consumer<String>` it stays flexible. Handed over by a call's
    // projected parameter (`in V`) a reference keeps its rigid argument, so the lambda guards its
    // parameter as kotlinc does, while a scalar arrives boxed through the erased interface slot
    // and is read through the flexible slot.
    let enhanced_variable = matches!(
        declared.kind(),
        TyKind::TyParam(_, bound) if bound == Ty::nullable(Ty::obj("kotlin/Any"))
    );
    if enhanced.java_declaration && enhanced_variable && rigid_sam_argument(specialized) {
        if !enhanced.projected {
            return Ty::enhanced_flexible(specialized);
        }
        if specialized.scalar_value_repr().is_some() {
            return Ty::platform_nullable(specialized);
        }
    }
    specialized
}

/// What a Java SAM parameter's type variable was made by the call that converts to it.
#[derive(Clone, Copy)]
struct EnhancedVariable {
    /// The declaring interface is a Java one.
    java_declaration: bool,
    /// The slot is projected (`in V`): its logical and capture-read arguments differ.
    projected: bool,
}

/// The classifier argument a Java SAM parameter's type variable was applied to.
fn java_sam_type_argument(declared: Ty, bindings: &GSigBinds) -> Option<Ty> {
    let name = match declared.kind() {
        TyKind::TyParam(name, bound) if bound.is_platform_nullable() => name.as_str(),
        TyKind::PlatformNullable(inner) => inner.ty_param_name()?,
        _ => return None,
    };
    bindings
        .get(&crate::types::TyParamName::from(name))
        .copied()
}

/// A not-null argument an enhanced SAM parameter spells without `!`.
fn rigid_sam_argument(argument: Ty) -> bool {
    !argument.is_nullable()
        && !argument.is_platform_nullable()
        && !argument.is_ty_param()
        && !matches!(
            argument.kind(),
            TyKind::DefinitelyNotNull(_) | TyKind::Var(..)
        )
        && (argument.is_reference() || argument.scalar_value_repr().is_some())
}

fn collect_member(
    member: &LibraryMember,
    declaration: Option<SamMethodDeclaration>,
    owner: TypeName,
    role: MemberRole,
    specialization: &SamCaptureSpecialization<'_>,
    declarations: &mut Vec<OverrideSlot>,
) {
    let MemberRole {
        retain_direct_kotlin_object_method,
        receiver_convention,
        java_declaration,
    } = role;
    // A public `Any`-shaped member inherited by the interface does not create a SAM method.
    // Kotlin does, however, allow the fun interface itself to redeclare that shape abstractly
    // (`fun interface F { override fun toString(): String }`).  The declaration at depth zero is
    // then the interface's functional method and must not be erased merely because its signature
    // resembles `Any`.
    let object_method = is_public_object_method(member);
    if member.visibility != Visibility::Public
        || member.is_classifier_static()
        || (!retain_direct_kotlin_object_method && object_method)
    {
        return;
    }
    let mut logical = specialization.logical.clone();
    let mut capture_read = specialization.capture_read.clone();
    let mut occurrence_bounds = specialization.occurrence_bounds.clone();
    if let Some(signature) = &member.generic_sig {
        for formal in &signature.formals {
            logical.remove(formal.as_str());
            capture_read.remove(formal.as_str());
            occurrence_bounds.remove(formal.as_str());
        }
    }
    // A provider's generic signature lists the value parameters only; the extension receiver of a
    // member extension is published beside them and takes its slot after the context parameters.
    let declared_params = member.generic_sig.as_ref().map_or_else(
        || member.params.clone(),
        |signature| match signature.receiver {
            Some(receiver)
                if member.is_member_extension()
                    && signature.params.len() + 1 == member.params.len() =>
            {
                let mut declared = signature.params.clone();
                declared.insert(member.context_count.min(declared.len()), receiver);
                declared
            }
            _ => signature.params.clone(),
        },
    );
    let declared_ret = declared_result(member);
    let substitute = |bindings: &GSigBinds| {
        declared_params
            .iter()
            .map(|parameter| sam_substitute(*parameter, &occurrence_bounds, bindings))
            .collect::<Vec<_>>()
    };
    let logical_specialized = substitute(&logical);
    let capture_read_specialized = substitute(&capture_read);
    let params = declared_params
        .iter()
        .zip(&logical_specialized)
        .zip(&capture_read_specialized)
        .map(|((declared, &specialized), &read)| {
            let enhanced = EnhancedVariable {
                java_declaration,
                projected: !crate::assignable::same_flexible_type(specialized, read),
            };
            flexible_java_sam_parameter(*declared, specialized, &logical, enhanced)
        })
        .collect::<Vec<_>>();
    let capture_read_params = declared_params
        .iter()
        .zip(&capture_read_specialized)
        .zip(&logical_specialized)
        .map(|((declared, &specialized), &logical_type)| {
            let enhanced = EnhancedVariable {
                java_declaration,
                projected: !crate::assignable::same_flexible_type(logical_type, specialized),
            };
            flexible_java_sam_parameter(*declared, specialized, &capture_read, enhanced)
        })
        .collect::<Vec<_>>();
    let contravariant_params = params
        .iter()
        .zip(&capture_read_params)
        .map(|(&logical, &read)| !crate::assignable::same_flexible_type(logical, read))
        .collect();
    let ret = sam_substitute(declared_ret, &occurrence_bounds, &logical);
    let slot = declarations.iter_mut().find(|((name, inputs), _)| {
        name == &member.name
            && inputs.len() == params.len()
            && inputs
                .iter()
                .zip(&params)
                .all(|(&left, &right)| crate::assignable::same_flexible_type(left, right))
    });
    let collected = CollectedDeclaration {
        owner,
        receiver_convention,
        requires_object_dispatch: retain_direct_kotlin_object_method && object_method,
        member: member.clone(),
        params: params.clone(),
        contravariant_params,
        ret,
        declaration,
    };
    if let Some((_, declarations)) = slot {
        declarations.push(collected);
    } else {
        declarations.push(((member.name.clone(), params), vec![collected]));
    }
}

fn is_public_object_method(member: &LibraryMember) -> bool {
    match (member.name.as_str(), member.params.as_slice()) {
        ("hashCode" | "toString", []) => true,
        ("equals", [parameter]) => parameter.non_null().obj_internal().is_some_and(|internal| {
            internal == crate::types::type_name("kotlin/Any")
                || internal == crate::types::type_name("java/lang/Object")
        }),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sam_parameter_identities_reject_an_untyped_provider_context_slot() {
        let mut member = LibraryMember::new(
            "accept".to_string(),
            vec![Ty::obj("sample/Context")],
            Ty::Unit,
            String::new(),
        );
        member.context_count = 1;
        assert_eq!(sam_parameter_identities(&member), None);

        member.call_sig.parameter_identities =
            vec![crate::fir::ResolvedParameterIdentity::ContextValue {
                ordinal: 0,
                source_name: "context".into(),
            }]
            .into();
        assert!(sam_parameter_identities(&member).is_some());
    }
}
