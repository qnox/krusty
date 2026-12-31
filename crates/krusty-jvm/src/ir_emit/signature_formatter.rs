//! Semantic Kotlin types spelled as JVM generic-signature elements: declaration-site variance
//! realized as use-site wildcards, primitives boxed, and each classifier's outer chain written out.

use super::*;
use krusty::types::TyKind;

mod constructor_positions;
mod declaration_types;
mod declaration_wildcards;
mod type_arguments;
mod value_class_positions;

pub(super) use constructor_positions::ConstructorParameter;
pub(super) use declaration_types::JvmPropertySignatures;
pub(crate) use type_arguments::makes_raw;

/// Whether declaration-site variance becomes a JVM wildcard at the position being formatted.
///
/// kotlinc writes those wildcards in PARAMETER positions: a return type and a field type get the
/// invariant spelling, down to any contravariant argument (`fun <U> deep(a: Map<String, List<U>>): Map<String,
/// List<U>>` signs its parameter `Ljava/util/Map<Ljava/lang/String;+Ljava/util/List<+TU;>;>;` and its
/// return `Ljava/util/Map<Ljava/lang/String;Ljava/util/List<TU;>;>;`). An explicit `in`/`out`
/// projection the user wrote is not declaration-site variance and renders in either mode.
///
/// Each nested argument's mode follows kotlinc's `TypeMappingMode.toGenericArgumentMode` over its
/// effective variance. Below an INVARIANT argument of a parameter (or an array element) the position
/// is return-like: `Box<List<Any>>` signs `LBox<Ljava/util/List<Ljava/lang/Object;>;>;`, since `Box<T>`
/// would not accept a `Box<List<? extends Object>>` anyway. A CONTRAVARIANT argument of a return-like
/// position writes them again, for its whole subtree: a return `Inv<Sink<Source<Open>>>` signs
/// `LInv<LSink<LSource<+LOpen;>;>;>;`. A supertype writes none on its own arguments and all of them
/// below, even below an invariant one: `Marker<Inv<Source<Open>>>` signs
/// `LMarker<LInv<LSource<+LOpen;>;>;>;`. Below a supertype's arguments and throughout a type
/// parameter's bound kotlinc maps in its `GENERIC_ARGUMENT` mode, which writes every declaration-site
/// wildcard, even one a parameter position would drop as redundant: `class A : Inv<List<Int>>` signs
/// `LInv<Ljava/util/List<+Ljava/lang/Integer;>;>;` and `<T : Comparable<Any>>` signs
/// `T::Ljava/lang/Comparable<-Ljava/lang/Object;>;`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Wildcards {
    /// A parameter position: realize declaration-site variance as `+`/`-`.
    Declared,
    /// A parameter or `var` field of a generic value class that stays boxed: invariant
    /// arguments unbox inner value classes as in kotlinc's `getOptimalModeForSignaturePart`.
    DeclaredBoxedValueClass,
    /// A return or field position, or below an invariant argument of a parameter: declaration-site
    /// variance is not written.
    Suppressed,
    /// Below an invariant argument of a boxed generic value class parameter or `var` field:
    /// declaration-site variance is skipped and value-class arguments expand unboxed until a
    /// contravariant argument reopens wrapping or a value class is expanded.
    SuppressedUnboxed,
    /// Below a contravariant argument of a return-like position: declaration-site variance is
    /// written, however the arguments below nest, unless it is redundant.
    Reopened,
    /// A class header's supertype: its own arguments are spelled invariantly, everything below them
    /// in [`Self::Generic`] mode.
    Supertype,
    /// kotlinc's `GENERIC_ARGUMENT` mode, below a supertype's arguments and in a type parameter's
    /// bound: every declaration-site variance is written, redundant or not, at every depth.
    Generic,
    /// Every position of a declaration under `@JvmSuppressWildcards`: declaration-site variance is
    /// written nowhere, at any depth.
    Omitted,
}

impl Wildcards {
    /// Whether declaration-site variance is written as a wildcard at this position.
    pub(super) fn writes_declaration_site(self) -> bool {
        matches!(
            self,
            Self::Declared | Self::DeclaredBoxedValueClass | Self::Reopened | Self::Generic
        )
    }

    /// Whether declaration-site variance is suppressed at this return-like position.
    pub(super) fn is_suppressed(self) -> bool {
        matches!(self, Self::Suppressed | Self::SuppressedUnboxed)
    }

    /// Whether a value-class argument at this position expands to its unboxed representation.
    pub(super) fn unboxes_value_classes(self) -> bool {
        self == Self::SuppressedUnboxed
    }

    /// Re-enable value-class wrapping for the expansion of a value-class argument.
    pub(super) fn wrap_value_class(self) -> Self {
        match self {
            Self::SuppressedUnboxed => Self::Suppressed,
            other => other,
        }
    }

    /// Whether a wildcard that cannot change what the type admits (`out` over a final class, `in`
    /// over `Any`) is dropped at this position.
    pub(super) fn drops_redundant(self) -> bool {
        self != Self::Generic
    }

    /// The mode for an argument whose effective variance is `variance` (an array element is
    /// invariant): kotlinc's `TypeMappingMode.toGenericArgumentMode`.
    pub(super) fn for_argument(self, variance: TypeVariance) -> Self {
        match (self, variance) {
            (Self::Declared, TypeVariance::Invariant) => Self::Suppressed,
            (Self::DeclaredBoxedValueClass, TypeVariance::Invariant) => Self::SuppressedUnboxed,
            (Self::Suppressed | Self::SuppressedUnboxed, TypeVariance::In) => Self::Reopened,
            (Self::Supertype | Self::Generic, _) => Self::Generic,
            (Self::Omitted, _) => Self::Omitted,
            (mode, _) => mode,
        }
    }
}

/// A method's generic `Signature` in its grammar's parts: the type-parameter declaration section,
/// each parameter's element and the result's, as the formatter wrote them. A realization whose frame
/// leads with a parameter the declaration does not have (a value class's carrier) adds or drops that
/// element here, never by searching the rendered text.
pub(super) struct MethodSignatureParts {
    pub(super) type_parameters: String,
    pub(super) parameters: Vec<String>,
    pub(super) result: String,
}

impl MethodSignatureParts {
    pub(super) fn render(&self) -> String {
        let mut signature = self.type_parameters.clone();
        signature.push('(');
        self.parameters
            .iter()
            .for_each(|parameter| signature.push_str(parameter));
        signature.push(')');
        signature.push_str(&self.result);
        signature
    }
}

/// Format backend-agnostic semantic types into JVM generic-signature elements. The ordinary JVM
/// descriptor and the optional generic `Signature` attribute are separate classfile declarations: the
/// former supplies runtime calling types, while this formatter preserves type parameters, type
/// arguments, and declaration-site variance for classpath readers.
pub(super) struct JvmSignatureFormatter<'a> {
    ir: &'a IrFile,
    symbols: &'a dyn BackendClassifierSource,
    run: &'a EmitRun,
    /// `@JvmSuppressWildcards` as the declaration being signed reads it.
    suppress: Option<bool>,
}

/// One classifier's own parameters within the common own-first, then captured argument layout.
/// Rendering visits these segments in reverse order, retaining each segment's argument order.
struct ClassifierSignatureSegment {
    classifier: TypeName,
    variances: Vec<TypeVariance>,
    arguments: std::ops::Range<usize>,
}

impl<'a> JvmSignatureFormatter<'a> {
    /// A generic member's signature: its type parameters, then its parameters and result.
    pub(super) fn method_signature_parts(
        &self,
        generic: &krusty::ir::IrGenericSig,
        function: &krusty::ir::IrFunction,
        vararg_index: Option<usize>,
    ) -> Option<MethodSignatureParts> {
        let type_parameters = super::jvm_type_params(self, generic)?;
        Some(MethodSignatureParts {
            type_parameters,
            ..self.method_positions_parts(
                &generic.params,
                generic.ret.as_ref().unwrap_or(&function.ret),
                vararg_index,
            )?
        })
    }

    /// `(params)result` in a method's parameter and return modes, declaring no type parameter.
    pub(super) fn method_positions(&self, params: &[Ty], ret: &Ty) -> Option<String> {
        self.method_positions_with_vararg(params, ret, None)
    }

    /// [`Self::method_positions`] where the parameter at `vararg_index` is a `vararg`: its element
    /// is a value parameter, so it keeps its declaration-site wildcards, as in
    /// [`Self::method_signature`].
    pub(super) fn method_positions_with_vararg(
        &self,
        params: &[Ty],
        ret: &Ty,
        vararg_index: Option<usize>,
    ) -> Option<String> {
        self.method_positions_parts(params, ret, vararg_index)
            .map(|parts| parts.render())
    }

    /// [`Self::method_positions_with_vararg`] in its grammar's parts. A vararg element is a value
    /// parameter: `Array<In<E>>` suppresses the element's declaration-site wildcard, while
    /// `vararg x: In<E>` keeps `In<? super E>`.
    pub(super) fn method_positions_parts(
        &self,
        params: &[Ty],
        ret: &Ty,
        vararg_index: Option<usize>,
    ) -> Option<MethodSignatureParts> {
        Some(MethodSignatureParts {
            type_parameters: String::new(),
            parameters: self.parameter_parts(params, vararg_index)?,
            result: self.method_ty(ret, Wildcards::Suppressed)?,
        })
    }

    /// Each parameter's signature element, the vararg one (if any) as a vararg element.
    pub(super) fn parameter_parts(
        &self,
        params: &[Ty],
        vararg_index: Option<usize>,
    ) -> Option<Vec<String>> {
        params
            .iter()
            .enumerate()
            .map(|(index, parameter)| {
                if vararg_index == Some(index) {
                    self.vararg_element_ty(parameter, Wildcards::Declared)
                } else {
                    self.parameter_ty(parameter)
                }
            })
            .collect()
    }

    /// [`Self::method_positions`] with every declaration-site variance of the parameters written,
    /// redundant or not: kotlinc's `METHODS_WITH_DECLARATION_SITE_WILDCARDS` realizations, such as
    /// `addAll(Collection<? extends String>)`.
    pub(super) fn method_positions_with_declaration_site_wildcards(
        &self,
        params: &[Ty],
        ret: &Ty,
    ) -> Option<String> {
        let mut signature = String::from("(");
        for parameter in params {
            signature.push_str(&self.method_ty(parameter, Wildcards::Generic)?);
        }
        signature.push(')');
        signature.push_str(&self.method_ty(ret, Wildcards::Suppressed)?);
        Some(signature)
    }

    /// A parameter position. `Unit` is a value there, the `kotlin.Unit` object, not `void`.
    pub(super) fn parameter_ty(&self, parameter: &Ty) -> Option<String> {
        if *parameter == Ty::Unit {
            return self.ty_at(parameter, Wildcards::Declared);
        }
        self.method_ty(parameter, Wildcards::Declared)
    }

    pub(super) fn new(ir: &'a IrFile, env: &'a EmitEnv<'_>) -> Self {
        Self {
            ir,
            symbols: env.signature_symbols,
            run: env.run,
            suppress: None,
        }
    }

    /// A formatter over `symbols` where no [`EmitEnv`] is at hand.
    pub(super) fn with_symbols(
        ir: &'a IrFile,
        symbols: &'a dyn BackendClassifierSource,
        run: &'a EmitRun,
    ) -> Self {
        Self {
            ir,
            symbols,
            run,
            suppress: None,
        }
    }

    fn current_class(&self, classifier: TypeName) -> Option<&krusty::ir::IrClass> {
        self.ir
            .classes
            .iter()
            .find(|candidate| candidate.fq_name == classifier)
    }

    fn classifier_signature_chain(
        &self,
        owner: TypeName,
    ) -> Option<Vec<ClassifierSignatureSegment>> {
        let mut chain = Vec::new();
        let mut current = owner;
        let mut argument_start = 0;
        loop {
            let (variances, outer) = if let Some(classifier) = self.current_class(current) {
                let variances = if let Some(target) = classifier
                    .lambda
                    .as_ref()
                    .and_then(|lambda| lambda.sam.as_ref())
                    .filter(|target| !target.type_parameters.is_empty())
                {
                    // A lambda class declares the type parameters of the interface it implements,
                    // with the variance the interface declares them.
                    let interface = target.classifier;
                    let variances = match self.ir.class_signature_name(interface) {
                        Some(signature) => signature
                            .type_params
                            .iter()
                            .map(|parameter| parameter.variance)
                            .collect(),
                        None => self
                            .symbols
                            .classifier(interface)?
                            .type_param_variances
                            .to_vec(),
                    };
                    if variances.len() != target.type_parameters.len() {
                        self.run.set_emit_error(format!(
                            "internal: lambda class '{}' declares {} type parameters but its interface '{}' has {}",
                            current.render(),
                            target.type_parameters.len(),
                            interface.render(),
                            variances.len()
                        ));
                        return None;
                    }
                    variances
                } else if classifier.type_params.is_empty() {
                    Vec::new()
                } else {
                    let Some(signature) = self.ir.class_signature_name(current) else {
                        self.run.set_emit_error(format!(
                            "internal: current IR classifier '{}' has type arguments but no checked generic signature",
                            current.render()
                        ));
                        return None;
                    };
                    signature
                        .type_params
                        .iter()
                        .map(|parameter| parameter.variance)
                        .collect()
                };
                let outer = if classifier.is_inner_class {
                    let Some(outer) = current.nested_owner() else {
                        self.run.set_emit_error(format!(
                            "internal: inner classifier '{}' has no semantic enclosing classifier",
                            current.render()
                        ));
                        return None;
                    };
                    Some(outer)
                } else {
                    None
                };
                (variances, outer)
            } else if crate::shared_captures::is_object_cell(current) {
                (vec![TypeVariance::Invariant], None)
            } else {
                let Some(classifier) = self.symbols.classifier(current) else {
                    self.run.set_emit_error(format!(
                        "internal: JVM signature references classifier '{}' absent from checked symbols",
                        current.render()
                    ));
                    return None;
                };
                let own_count = classifier.own_type_parameter_count;
                if own_count > classifier.type_param_variances.len() {
                    self.run.set_emit_error(format!(
                        "internal: classifier '{}' publishes {} own type parameters but only {} semantic variances",
                        current.render(),
                        own_count,
                        classifier.type_param_variances.len()
                    ));
                    return None;
                }
                (
                    classifier.type_param_variances[..own_count].to_vec(),
                    classifier.outer_instance,
                )
            };
            let argument_end = argument_start + variances.len();
            chain.push(ClassifierSignatureSegment {
                classifier: current,
                variances,
                arguments: argument_start..argument_end,
            });
            argument_start = argument_end;
            let Some(outer) = outer else { break };
            current = outer;
        }
        Some(chain)
    }

    /// JVM generic applications contain parameters declared by the classifier and its non-static
    /// inner-class chain. A body-local classifier's semantic application additionally carries type
    /// parameters captured from its enclosing function so the frontend can check its members and
    /// supertypes. Those captures are not JVM class parameters (kotlinc uses the local/anonymous
    /// class raw at use sites), so remove exactly the explicitly published captured suffix.
    fn classifier_usage_arguments<'b>(
        &self,
        owner: TypeName,
        arguments: &'b [Ty],
        declared: usize,
    ) -> Option<&'b [Ty]> {
        if arguments.len() == declared {
            return Some(arguments);
        }
        let captured = if let Some(classifier) = self.current_class(owner) {
            classifier.captured_type_params.len()
        } else {
            let classifier = self.symbols.classifier(owner)?;
            classifier
                .type_param_variances
                .len()
                .checked_sub(classifier.own_type_parameter_count)
                .unwrap_or_else(|| {
                    self.run.set_emit_error(format!(
                        "internal: classifier '{}' has more own type parameters than semantic parameters",
                        owner.render()
                    ));
                    0
                })
        };
        if captured != 0 && arguments.len() == declared + captured {
            return Some(&arguments[..declared]);
        }
        self.run.set_emit_error(format!(
            "internal: JVM signature supplies {} type arguments to classifier '{}' with {} type parameters across its inner-class chain",
            arguments.len(),
            owner.render(),
            declared
        ));
        None
    }

    fn declaration_variance(&self, owner: TypeName, index: usize) -> Option<TypeVariance> {
        let chain = self.classifier_signature_chain(owner)?;
        let total: usize = chain.iter().map(|segment| segment.variances.len()).sum();
        let Some(variance) = chain
            .iter()
            .find(|segment| segment.arguments.contains(&index))
            .map(|segment| segment.variances[index - segment.arguments.start])
        else {
            self.run.set_emit_error(format!(
                "internal: JVM signature supplies type argument {} to classifier '{}' with {} type parameters across its inner-class chain",
                index + 1,
                owner.render(),
                total
            ));
            return None;
        };
        Some(variance)
    }

    pub fn declaration_approximation(&self, ty: Ty) -> Option<Ty> {
        krusty::types::declaration_approximation(ty, &mut |owner, index| {
            self.declaration_variance(owner, index)
        })
    }

    /// Checked declaration-owned application split consumed by Kotlin metadata emission.
    pub(super) fn classifier_application(
        &self,
        classifier: TypeName,
    ) -> Result<krusty::metadata::ClassifierApplication, TypeName> {
        krusty::metadata::classifier_applications::classifier_application(
            self.ir,
            self.symbols,
            classifier,
        )
    }

    /// kotlinc's `isFinalClass`: a final classifier that is not an enum class. An enum is never
    /// closed here, even one whose entries have no bodies, so `List<SomeEnum>` keeps its
    /// `? extends` wildcard.
    fn classifier_is_closed(&self, owner: TypeName) -> Option<bool> {
        if let Some(classifier) = self.current_class(owner) {
            return Some(
                classifier.is_object
                    || classifier.is_annotation
                    || (!classifier.is_enum
                        && !classifier.is_interface
                        && !classifier.is_abstract
                        && !classifier.is_open),
            );
        }
        if crate::shared_captures::is_object_cell(owner) {
            return Some(true);
        }
        let Some(classifier) = self.symbols.classifier(owner) else {
            self.run.set_emit_error(format!(
                "internal: JVM wildcard optimization references classifier '{}' absent from checked symbols and current IR",
                owner.render()
            ));
            return None;
        };
        Some(match classifier.kind {
            krusty::libraries::TypeKind::Object | krusty::libraries::TypeKind::Annotation => true,
            krusty::libraries::TypeKind::Class => {
                !classifier.is_abstract && !classifier.is_extensible
            }
            krusty::libraries::TypeKind::Enum | krusty::libraries::TypeKind::Interface => false,
        })
    }

    fn can_have_subtypes_ignoring_nullability(&self, ty: Ty) -> Option<bool> {
        let ty = match ty.non_null().kind() {
            TyKind::DefinitelyNotNull(inner) => inner,
            _ => ty.non_null(),
        };
        if ty == Ty::Nothing {
            return Some(false);
        }
        // `T & Any` may be any subtype of `T`'s bound, as `T` may.
        if ty.is_ty_param()
            || matches!(ty.kind(), TyKind::DefinitelyNotNull(inner) if inner.is_ty_param())
        {
            return Some(true);
        }
        // Core's COMPACT variants for final Kotlin classifiers (`Unit`, `String`, the scalars and
        // unsigned types) have no `kotlin_class_internal`, and the permissive fallback below would
        // hand them a spurious `? extends` (`Function1<…, +Lkotlin/Unit;>` where kotlinc writes the
        // invariant spelling) — they are final, so answer directly.
        if matches!(ty, Ty::Unit | Ty::String) || ty.is_jvm_scalar() || ty.is_unsigned() {
            return Some(false);
        }
        // Core has compact variants for common Kotlin classifiers, but that storage choice does not
        // change the JVM wildcard rule. Ask for their semantic classifier identity exactly as for an
        // `Obj`; otherwise final `String`/numeric arguments would incorrectly gain `? extends`.
        let Some(owner) = ty.kotlin_class_internal() else {
            return Some(true);
        };
        let arguments = ty.type_args();
        let chain = self.classifier_signature_chain(owner)?;
        let declared_arguments = chain.iter().map(|segment| segment.variances.len()).sum();
        let arguments = self.classifier_usage_arguments(owner, arguments, declared_arguments)?;
        let is_closed = self.classifier_is_closed(owner)?;
        if !is_closed {
            return Some(true);
        }
        for (index, argument) in arguments.iter().copied().enumerate() {
            let declaration = self.declaration_variance(owner, index)?;
            let (use_site, argument) = match argument.kind() {
                TyKind::InProjection(inner) => (TypeVariance::In, inner),
                TyKind::OutProjection(inner) => (TypeVariance::Out, inner),
                // A star is already the complete JVM wildcard. Its frontend read bound is not a
                // classfile type argument and must not participate in wildcard optimization.
                TyKind::StarProjection(_) => return Some(true),
                _ => (TypeVariance::Invariant, argument),
            };
            let effective = if use_site == TypeVariance::Invariant {
                declaration
            } else {
                use_site
            };
            if effective == TypeVariance::Out
                && self.can_have_subtypes_ignoring_nullability(argument)?
            {
                return Some(true);
            }
            if effective == TypeVariance::In && argument.non_null() != Ty::obj("kotlin/Any") {
                return Some(true);
            }
        }
        Some(false)
    }

    fn wildcard_is_redundant(&self, variance: TypeVariance, argument: Ty) -> Option<bool> {
        match variance {
            TypeVariance::Invariant => Some(true),
            TypeVariance::Out => self
                .can_have_subtypes_ignoring_nullability(argument)
                .map(|can_have_subtypes| !can_have_subtypes),
            TypeVariance::In => Some(argument.non_null() == Ty::obj("kotlin/Any")),
        }
    }

    /// `Continuation<in result>`, the continuation a suspend function takes. Its `in` projection is
    /// written unless it is redundant, as over `Any`: kotlinc signs `Continuation<Object>` there.
    /// A `Nothing` result is an argument like any other: the star `Continuation<*>`, since the
    /// parameter is `in`, and a `Nothing?` result leaves the continuation raw. Any other result's
    /// nullability is not written (`String?` signs as `-Ljava/lang/String;`).
    pub(super) fn continuation(&self, result: Ty, wildcards: Wildcards) -> Option<String> {
        let wildcards = self.position(wildcards);
        // A starred result is read as its bound, as the function type's own result is.
        let result = match result.kind() {
            TyKind::StarProjection(bound) => bound,
            _ => result,
        };
        if let Some(continuation) = Self::nothing_continuation(result) {
            return Some(continuation.to_string());
        }
        // Below a supertype's arguments every declaration-site variance is written, redundant or
        // not: `Function1<Continuation<-Object>;Object>`, the `in` over `Any` kept.
        let wildcard = if wildcards == Wildcards::Omitted
            || (wildcards != Wildcards::Generic
                && self.wildcard_is_redundant(TypeVariance::In, result)?)
        {
            ""
        } else {
            "-"
        };
        Some(format!(
            "Lkotlin/coroutines/Continuation<{wildcard}{}>;",
            self.ty_at(&result, wildcards)?
        ))
    }

    /// `Continuation<in result>` when `result` is `Nothing` (the star `Continuation<*>`) or
    /// `Nothing?` (the raw `Continuation`), as for any other type argument; `None` otherwise.
    pub(super) fn nothing_continuation(result: Ty) -> Option<&'static str> {
        if type_arguments::makes_raw(TypeVariance::In, result) {
            Some("Lkotlin/coroutines/Continuation;")
        } else if type_arguments::is_star(TypeVariance::In, result) {
            Some("Lkotlin/coroutines/Continuation<*>;")
        } else {
            None
        }
    }

    fn function_ty(
        &self,
        signature: &krusty::types::FnSig,
        wildcards: Wildcards,
    ) -> Option<String> {
        let arity = signature.params.len() + usize::from(signature.suspend);
        if arity > 22 {
            // `FunctionN` has only its covariant result parameter. Kotlin metadata carries the
            // complete parameter list; the Java generic Signature records only this JVM carrier.
            let result = signature.ret;
            if matches!(result.non_null(), Ty::Nothing | Ty::Null) {
                return Some("Lkotlin/jvm/functions/FunctionN;".to_string());
            }
            return Some(format!(
                "Lkotlin/jvm/functions/FunctionN<{}>;",
                self.type_argument(TypeVariance::Out, result, wildcards)?
            ));
        }
        // kotlinc's `hasNothingInNonContravariantPosition` writes the type raw when a value
        // parameter is `Nothing?` or the result is `Nothing`/`Nothing?`: the value parameters are
        // `in` (a non-null `Nothing` there is the star `type_argument` writes), the result is
        // `out`. The same rule the lambda-class supertype follows (`IrLambdaClass.raw_supertype`).
        // A suspend function type's result is `Any?`; its declared result is the continuation's
        // argument, where `Nothing` is a star and `Nothing?` leaves only the continuation raw.
        fn is_nothing(ty: Ty) -> bool {
            matches!(ty.non_null(), Ty::Nothing | Ty::Null)
        }
        if signature
            .params
            .iter()
            .copied()
            .any(|ty| is_nothing(ty) && ty.admits_null())
            || (!signature.suspend && is_nothing(signature.ret))
        {
            return Some(format!("Lkotlin/jvm/functions/Function{arity};"));
        }
        let mut rendered = format!("Lkotlin/jvm/functions/Function{arity}<");
        for parameter in &signature.params {
            rendered.push_str(&self.type_argument(TypeVariance::In, *parameter, wildcards)?);
        }
        if signature.suspend {
            // The continuation's own `in` projection is part of the type; the wildcards on the
            // `FunctionN` arguments follow the position, like every other argument's.
            if wildcards.writes_declaration_site() {
                rendered.push('-');
            }
            let continuation = wildcards.for_argument(TypeVariance::In);
            rendered.push_str(
                &self.continuation(signature.ret, continuation.for_argument(TypeVariance::In))?,
            );
            if wildcards.writes_declaration_site() {
                rendered.push('+');
            }
            rendered.push_str("Ljava/lang/Object;");
        } else {
            rendered.push_str(&self.type_argument(TypeVariance::Out, signature.ret, wildcards)?);
        }
        rendered.push_str(">;");
        Some(rendered)
    }

    /// A vararg parameter's generic `Signature` element.
    ///
    /// The parameter's JVM type is an array, but the element is a value parameter: declaration-site
    /// variance stays (`vararg x: In<E>` is `[LIn<-TE;>;`). A non-vararg `Array<In<E>>` parameter
    /// suppresses that wildcard and must keep going through [`Self::method_ty`].
    pub(super) fn vararg_element_ty(&self, ty: &Ty, wildcards: Wildcards) -> Option<String> {
        let semantic = ty.non_null();
        let TyKind::Obj(owner, arguments) = semantic.kind() else {
            return self.method_ty(ty, wildcards);
        };
        if !owner.matches("kotlin/Array") || arguments.len() != 1 {
            return self.method_ty(ty, wildcards);
        }
        let element = {
            let argument = arguments[0];
            match argument.kind() {
                TyKind::InProjection(_) => Ty::obj("kotlin/Any"),
                TyKind::OutProjection(inner) | TyKind::StarProjection(inner) => inner,
                _ => argument,
            }
        };
        Some(format!("[{}", self.ty_at(&element, wildcards)?))
    }

    /// One parameter or return position in a method `Signature`. Positions without generic structure
    /// use their exact JVM descriptor spelling; structured positions are rendered from the semantic
    /// type. This is a structural choice, not a recovery path after semantic formatting failed. A
    /// value class is spelled as the type it is carried as (see `value_class_positions`).
    pub(super) fn method_ty(&self, ty: &Ty, wildcards: Wildcards) -> Option<String> {
        let wildcards = self.position(wildcards);
        if let Some((expanded, wildcards)) = self.value_class_position(*ty, wildcards) {
            return self.method_ty(&expanded, wildcards);
        }
        let wildcards = self.boxed_generic_value_class_mode(*ty, wildcards);
        let semantic = ty.non_null();
        match semantic.kind() {
            TyKind::TyParam(..) | TyKind::Fun(_) | TyKind::DefinitelyNotNull(_) => {
                self.ty_at(ty, wildcards)
            }
            TyKind::Intersection(_) => {
                let approximated = self.declaration_approximation(semantic)?;
                self.method_ty(&approximated, wildcards)
            }
            TyKind::Obj(_, arguments) if !arguments.is_empty() => self.ty_at(ty, wildcards),
            TyKind::InProjection(_)
            | TyKind::OutProjection(_)
            | TyKind::StarProjection(_)
            | TyKind::Error => {
                self.run.set_emit_error(format!(
                    "internal: invalid semantic method-signature type {ty:?}"
                ));
                None
            }
            _ => Some(ir_type_desc(ty)),
        }
    }

    /// A class header's supertype. A function-type supertype is written as its runtime function
    /// interface (`FunctionN<R>` past 22 parameters, a continuation-taking `Function{N+1}` for a
    /// suspend one), exactly as the same function type is in any other position.
    pub(super) fn supertype(&self, ty: &Ty) -> Option<String> {
        if let TyKind::Fun(function) = ty.kind() {
            return self.function_ty(function, Wildcards::Supertype);
        }
        self.ty_at(ty, Wildcards::Supertype)
    }

    /// Translate one semantic Kotlin type into a JVM generic-signature element at a position whose
    /// `wildcards` mode decides how declaration-site variance is written: Kotlin's has no classfile
    /// equivalent, so the JVM backend realizes it as a wildcard on each otherwise-unprojected
    /// use-site argument. Explicit Kotlin `in`/`out` projections already carry their own direction
    /// and take precedence.
    pub(super) fn ty_at(&self, ty: &Ty, wildcards: Wildcards) -> Option<String> {
        let wildcards = self.position(wildcards);
        if wildcards.unboxes_value_classes() {
            if let Some(expanded) = self.unboxed_value_class_argument(*ty) {
                return self.ty_at(&expanded, wildcards.wrap_value_class());
            }
        }
        if let TyKind::Nullable(inner)
        | TyKind::PlatformNullable(inner)
        | TyKind::MutabilityFlexible(inner)
        | TyKind::DefinitelyNotNull(inner) = ty.kind()
        {
            return self.ty_at(&inner, wildcards);
        }
        if let TyKind::TyParam(name, _) = ty.kind() {
            return Some(format!(
                "T{};",
                krusty::types::type_parameter_source_name(&name)
            ));
        }
        if ty.non_null().is_jvm_scalar() {
            return Some(boxed_descriptor(ty.non_null()));
        }
        match ty.kind() {
            TyKind::STRING => Some("Ljava/lang/String;".to_string()),
            TyKind::Unit => Some("Lkotlin/Unit;".to_string()),
            TyKind::Nothing | TyKind::Null => Some(ir_type_desc(ty)),
            TyKind::InProjection(inner) => Some(format!("-{}", self.ty_at(&inner, wildcards)?)),
            TyKind::OutProjection(inner) => Some(format!("+{}", self.ty_at(&inner, wildcards)?)),
            TyKind::Fun(signature) => self.function_ty(signature, wildcards),
            TyKind::Intersection(_) => {
                let approximated = self.declaration_approximation(*ty)?;
                self.ty_at(&approximated, wildcards)
            }
            // A primitive specialized array is class-shaped in the semantic model but is a JVM
            // array in descriptors and generic signatures alike. It has no type arguments to
            // drive the general classifier path below. A value class over an array (`UIntArray`)
            // is a class: an element or type argument holds its box, so it takes the classifier
            // path below like any other value class (`Array<UIntArray>` is `[Lkotlin/UIntArray;`).
            TyKind::Obj(owner, _)
                if krusty::types::prim_array_element(owner).is_some()
                    && !self.ir.is_value_class_name(owner) =>
            {
                Some(ir_type_desc(ty))
            }
            // `kotlin.Array<E>` has no JVM class: its realization is the ARRAY type `[E`, and that is
            // how a signature must spell it. Writing `Lkotlin/Array<…>;` names a class no loader can
            // resolve, so any reader of the attribute (reflection, a Java consumer, a decompiler)
            // fails on it. kotlinc writes `[` + the element's signature — and, since a signature that
            // adds nothing over the descriptor is omitted entirely, `Array<String>` ends up with no
            // attribute at all while `Array<T>` keeps `[TT;`.
            TyKind::Obj(owner, arguments)
                if owner.matches("kotlin/Array") && arguments.len() == 1 =>
            {
                // The element's own variance is not written: a JVM array type has no argument list to
                // put it on. `Array<out String>` erases to `[Ljava/lang/String;`, as kotlinc emits.
                // Its projection still decides the element's mode: `Array<List<Any>>` is an
                // invariant argument, `Array<out List<Any>>` a covariant one.
                let (variance, element) = {
                    let argument = arguments[0];
                    match argument.kind() {
                        // A consumer's elements are read as `Any?`: `Array<in List<Any>>` is
                        // `[Ljava/lang/Object;`, whose signature adds nothing.
                        TyKind::InProjection(_) => (TypeVariance::In, Ty::obj("kotlin/Any")),
                        TyKind::OutProjection(inner) | TyKind::StarProjection(inner) => {
                            (TypeVariance::Out, inner)
                        }
                        _ => (TypeVariance::Invariant, argument),
                    }
                };
                Some(format!(
                    "[{}",
                    self.ty_at(&element, wildcards.for_argument(variance))?
                ))
            }
            // `KFunctionN` and `KSuspendFunctionN` have no JVM class of their own: they are carried
            // as `kotlin.reflect.KFunction<out R>`, whose one parameter is the result. kotlinc
            // writes that application, so the parameter types are not part of the signature.
            TyKind::Obj(owner, arguments)
                if krusty::libraries::function_classifiers::is_reflective_function_classifier(
                    owner,
                ) =>
            {
                let result = arguments.last()?;
                Some(format!(
                    "L{}<{}>;",
                    krusty::types::KFUNCTION_INTERNAL,
                    self.type_argument(TypeVariance::Out, *result, wildcards)?
                ))
            }
            TyKind::Obj(owner, arguments)
                if self.is_written_raw(owner, arguments.as_slice())? =>
            {
                Some(format!(
                    "L{};",
                    krusty::jvm::names::classfile_internal_name_of(owner)
                ))
            }
            TyKind::Obj(owner, arguments) => {
                let chain = self.classifier_signature_chain(owner)?;
                let declared_arguments: usize =
                    chain.iter().map(|segment| segment.variances.len()).sum();
                let arguments = self.classifier_usage_arguments(
                    owner,
                    arguments.as_slice(),
                    declared_arguments,
                )?;
                // The outer-class chain is written with `.` only below the first classifier that has
                // type arguments: an outer chain without any is part of the class's own binary name.
                let outermost_first: Vec<&ClassifierSignatureSegment> =
                    chain.iter().rev().collect();
                let named = outermost_first
                    .iter()
                    .position(|segment| !segment.variances.is_empty())
                    .unwrap_or(outermost_first.len() - 1);
                let jvm = krusty::jvm::names::classfile_internal_name_of(
                    outermost_first[named].classifier,
                );
                let mut signature = format!("L{jvm}");
                for (segment_index, segment) in outermost_first.iter().enumerate().skip(named) {
                    if segment_index != named {
                        signature.push('.');
                        signature.push_str(segment.classifier.nested_segment_ref());
                    }
                    if !segment.variances.is_empty() {
                        signature.push('<');
                        for (&variance, &argument) in segment
                            .variances
                            .iter()
                            .zip(&arguments[segment.arguments.clone()])
                        {
                            signature.push_str(&self.type_argument(variance, argument, wildcards)?);
                        }
                        signature.push('>');
                    }
                }
                signature.push(';');
                Some(signature)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoClassifiers;

    impl BackendClassifierSource for NoClassifiers {
        fn classifier(
            &self,
            _classifier: TypeName,
        ) -> Option<std::sync::Arc<krusty::backend::BackendClassifierFact>> {
            None
        }
    }

    #[test]
    fn null_type_formats_without_emit_error() {
        let ir = IrFile::default();
        let run = EmitRun::default();
        let formatter = JvmSignatureFormatter::with_symbols(&ir, &NoClassifiers, &run);
        let expected = ir_type_desc(&Ty::Null);

        assert_eq!(
            formatter.method_ty(&Ty::Null, Wildcards::Declared),
            Some(expected.clone())
        );
        assert_eq!(
            formatter.method_ty(&Ty::Null, Wildcards::Suppressed),
            Some(expected.clone())
        );
        assert_eq!(
            formatter.ty_at(&Ty::Null, Wildcards::Generic),
            Some(expected.clone())
        );
        assert_eq!(
            formatter.constructor_signature(&[
                ConstructorParameter::Regular {
                    ty: Ty::ty_param("T", Ty::obj("kotlin/Any")),
                    descriptor: "Ljava/lang/Object;".to_string(),
                },
                ConstructorParameter::Regular {
                    ty: Ty::Null,
                    descriptor: expected.clone(),
                },
            ]),
            Some(format!("(TT;{expected})V"))
        );
        assert_eq!(run.emit_error(), None);
    }
}
