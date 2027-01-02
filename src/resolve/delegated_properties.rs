//! Delegated-property convention selection and checked semantic recording.
//!
//! This module owns the transition from one checked delegate expression to the exact
//! `provideDelegate`/`getValue`/`setValue` declarations consumed by FIR. It reuses ordinary
//! receiver callable collection, member-extension selection, applicability, and generic inference.

mod target_refinement;

use super::*;
use crate::fir::ResolvedDelegateDispatchName;
use crate::kotlin_version::{KotlinVersion, ReferenceProfile};
use crate::types::TyKind;

enum DelegateGetValueAttempt {
    Complete(Option<Ty>),
    RetryWithReceiver(Ty),
}

enum DelegateOperatorSelection {
    /// Boxed: `DelegateGetValueTarget` is the only large payload here, and this enum is returned
    /// through several convention rungs.
    Selected(Box<DelegateGetValueTarget>),
    None,
    Failure(DelegateOperatorFailure),
}

enum OrdinaryDelegateSelection {
    None(Vec<crate::libraries::FunctionInfo>),
    /// `FunctionInfo` alone is ~1.2 KiB and is what makes this variant large; the two `Ty`s are
    /// `Copy` and a couple of words each, so only the callable is boxed.
    Selected(
        Box<crate::libraries::FunctionInfo>,
        Ty,
        Ty,
        Box<crate::symbol_resolver::GSigBinds>,
    ),
    Ambiguous(Vec<crate::libraries::FunctionInfo>),
}

enum DelegateOperatorFailure {
    AmbiguousOrdinary(Vec<crate::libraries::FunctionInfo>),
    InapplicableCandidates(DelegateConventionFamilies),
    AmbiguousMemberExtensions(Vec<MemberExtensionFunctionCandidate>),
}

#[derive(Clone)]
struct DelegateGetValueSelection {
    provide_ref: Ty,
    this_ref: Ty,
    expected_property: Option<Ty>,
    site: DelegateConventionSite,
    /// Shared with the caller's site. A missing or ambiguous `getValue` on an unannotated
    /// property records the type kotlinc names in the following `setValue` demand.
    missing_getvalue_display: std::rc::Rc<std::cell::RefCell<Option<String>>>,
}

/// What kotlinc's delegate-convention diagnostics name beyond the types already in hand: where the
/// `by` keyword sits, which receivers the property has, and whether it is a `var`. The receivers are
/// listed dispatch first — the order `KProperty2<D, E, V>` spells them.
/// The operand facts one delegate-convention diagnostic is rendered from.
pub(crate) struct DelegateConventionQuery<'a> {
    pub(crate) site: DelegateConventionSite,
    pub(crate) delegate_ty: Ty,
    pub(crate) name: &'a str,
    pub(crate) this_ref: Ty,
    pub(crate) property: Option<Ty>,
    pub(crate) value: Option<Ty>,
}

impl<'a> DelegateConventionQuery<'a> {
    /// The convention question asked before a property type or written value exists.
    pub(crate) fn for_delegate(
        site: DelegateConventionSite,
        delegate_ty: Ty,
        name: &'a str,
        this_ref: Ty,
    ) -> Self {
        Self {
            site,
            delegate_ty,
            name,
            this_ref,
            property: None,
            value: None,
        }
    }
}

/// The declaration facts of a class or enum-entry body property that its delegate is checked
/// against.
pub(super) struct MemberDelegate {
    /// The type of the instance that holds the property.
    pub(super) owner: Ty,
    pub(super) dispatch_name: ResolvedDelegateDispatchName,
    pub(super) extension_receiver: Option<Ty>,
    /// The checked written type, when the delegate is to be checked against it.
    pub(super) expected: Option<Ty>,
    /// The property type the declaration's signature already carries.
    pub(super) signature: Option<Ty>,
}

#[derive(Clone)]
pub(crate) struct DelegateConventionSite {
    pub(crate) reference: ReferenceProfile,
    pub(crate) by_span: Span,
    pub(crate) dispatch_receiver: Option<Ty>,
    pub(crate) extension_receiver: Option<Ty>,
    pub(crate) dispatch_diagnostic_name: Option<ResolvedDelegateDispatchName>,
    pub(crate) is_var: bool,
    /// Written property type. An error-typed convention argument is rendered from this syntax,
    /// including type arguments a flat name cannot carry.
    pub(crate) written_property_type: Option<crate::ast::TypeRef>,
    /// Kotlinc spelling of `written_property_type` after its leaves have been classified.
    pub(crate) failed_property_display: Option<String>,
    /// Written extension receiver (`var Missing.name`). An error-typed `thisRef` is rendered from
    /// this syntax, the same way a failed property type is.
    pub(crate) written_extension_receiver: Option<crate::ast::TypeRef>,
    /// Kotlinc spelling of `written_extension_receiver` after its leaves have been classified.
    pub(crate) failed_extension_display: Option<String>,
}

pub(crate) fn written_property_type(
    headers: &crate::fir::StreamedHeaderModule,
    declaration: crate::fir::DeclarationId,
) -> Option<crate::ast::TypeRef> {
    let declaration = headers.syntax.declaration(declaration)?;
    let crate::fir::HeaderDeclarationKind::Property { declared_type, .. } = declaration.kind else {
        return None;
    };
    headers
        .syntax
        .transient_written_type_ref(declared_type?, &headers.lookup_names)
}

/// Diagnostic spelling of one written type leaf.
///
/// `resolved` is the classifier identity the name bound to, before type arguments are considered.
/// A type parameter or typealias is already a resolved name and keeps its source spelling. Anything
/// else that does not name a classifier is unresolved.
pub(crate) fn delegate_classifier_display(
    name: &str,
    type_parameter: bool,
    resolved: Option<crate::types::TypeName>,
    alias: bool,
) -> Option<String> {
    if type_parameter {
        return Some(crate::types::type_parameter_source_name(name).to_string());
    }
    if let Some(identity) =
        super::source_type_resolution::parameterized_classifier_identity(name, resolved)
    {
        return Some(identity.segment_ref().replace('$', "."));
    }
    alias.then(|| name.rsplit(['.', '/']).next().unwrap_or(name).to_string())
}

/// Kotlinc's spelling of a written type whose resolution failed. Unresolved leaves are named in
/// place; arguments, nullability, and function shape stay outside that marker.
///
/// `classifier` reports the diagnostic spelling of a leaf whose name resolves to a classifier
/// identity, a type parameter, or a typealias. `None` is an unresolved leaf.
pub(crate) fn diagnostic_type_syntax(
    ty: &crate::ast::TypeRef,
    mut classifier: impl FnMut(&str) -> Option<String>,
) -> String {
    use std::fmt::Write;
    let mut out = super::source_signature_display::BoundedSourceDisplay::new(usize::MAX);
    let mut write_leaf = |out: &mut super::source_signature_display::BoundedSourceDisplay,
                          leaf: &crate::ast::TypeRef| {
        if leaf.is_star_projection() {
            return out.write_str("*");
        }
        match classifier(&leaf.name) {
            Some(name) => out.write_str(&name)?,
            None => {
                out.write_str("??? (Unresolved qualified name: ")?;
                out.write_str(&leaf.name.replace('/', "."))?;
                out.write_str(")")?;
            }
        }
        Ok(())
    };
    super::source_signature_display::write_source_type_display_with(&mut out, ty, &mut write_leaf)
        .expect("unbounded delegate type display");
    out.finish()
}

impl DelegateConventionSite {
    /// A DECLARED property's site: the receivers it was resolved with, dispatch first.
    ///
    /// A companion-associated property (a `companion { }` block member or a `companion` extension)
    /// is reached through its classifier rather than a value, so its reference takes no receiver.
    pub(crate) fn of(
        property: &crate::ast::PropDecl,
        dispatch_receiver: Option<Ty>,
        extension_receiver: Option<Ty>,
        reference: ReferenceProfile,
    ) -> Self {
        Self {
            reference,
            by_span: property
                .delegate_by_span
                .expect("a delegated property was parsed from its `by` keyword"),
            dispatch_receiver: dispatch_receiver.filter(|_| !property.is_companion_block_member),
            extension_receiver: extension_receiver.filter(|_| !property.is_companion_extension),
            dispatch_diagnostic_name: None,
            is_var: property.is_var,
            written_property_type: property.ty.clone(),
            failed_property_display: None,
            written_extension_receiver: property.receiver.clone(),
            failed_extension_display: None,
        }
    }

    /// A LOCAL delegated property's site. It has no receiver of any kind: its accessors pass `null`
    /// as `thisRef` and a `KProperty0` reference.
    pub(crate) fn local(by_span: Span, is_var: bool, reference: ReferenceProfile) -> Self {
        Self {
            reference,
            by_span,
            dispatch_receiver: None,
            extension_receiver: None,
            dispatch_diagnostic_name: None,
            is_var,
            written_property_type: None,
            failed_property_display: None,
            written_extension_receiver: None,
            failed_extension_display: None,
        }
    }

    fn receivers(&self) -> Vec<Ty> {
        self.dispatch_receiver
            .into_iter()
            .chain(self.extension_receiver)
            .collect()
    }

    fn flavour(&self) -> String {
        format!(
            "{}{}",
            if self.is_var {
                "KMutableProperty"
            } else {
                "KProperty"
            },
            self.receivers().len(),
        )
    }

    /// `KMutableProperty1<*, *>` — every argument star-projected. This is the spelling kotlinc uses
    /// whenever it has no single candidate to blame: the property reference it would have passed was
    /// never built, so its arguments are unknown here too.
    fn star_projected_reference(&self) -> String {
        let arguments = vec!["*"; self.receivers().len() + 1].join(", ");
        format!("{}<{arguments}>", self.flavour())
    }

    /// `KMutableProperty1<Holder, Long>` — the reference the accessors would really pass: this
    /// property's receivers, then its type.
    fn applied_reference(&self, property: Ty) -> String {
        let mut arguments = Vec::new();
        if let Some(dispatch) = self.dispatch_receiver {
            arguments.push(self.property_reference_dispatch_ty(dispatch));
        }
        if let Some(extension) = self.extension_receiver {
            arguments.push(self.extension_diagnostic_ty(extension));
        }
        arguments.push(self.diagnostic_type(property));
        let arguments = arguments.join(", ");
        format!("{}<{arguments}>", self.flavour())
    }

    /// Kotlin 2.5 uses the source spelling of an anonymous receiver in the applied reference.
    /// Earlier releases use a star for that type argument.
    fn property_reference_dispatch_ty(&self, ty: Ty) -> String {
        debug_assert_eq!(self.dispatch_receiver, Some(ty));
        match &self.dispatch_diagnostic_name {
            Some(ResolvedDelegateDispatchName::Source(name)) => name.to_string(),
            Some(ResolvedDelegateDispatchName::Anonymous) => {
                if self.reference.at_least(KotlinVersion::V2_5_0) {
                    "<anonymous>".to_string()
                } else {
                    "*".to_string()
                }
            }
            None => panic!("a delegate dispatch diagnostic must retain its source kind"),
        }
    }

    fn diagnostic_type(&self, ty: Ty) -> String {
        if ty.mentions_error() {
            if let Some(display) = &self.failed_property_display {
                return display.clone();
            }
        }
        delegate_diagnostic_ty(ty)
    }

    fn extension_diagnostic_ty(&self, ty: Ty) -> String {
        match &self.failed_extension_display {
            Some(display) if ty.mentions_error() => display.clone(),
            _ => delegate_diagnostic_ty(ty),
        }
    }

    fn this_ref_diagnostic_ty(&self, ty: Ty) -> String {
        if let Some(extension) = self.extension_receiver {
            debug_assert_eq!(extension, ty);
            return self.extension_diagnostic_ty(extension);
        }
        if let Some(dispatch) = self.dispatch_receiver {
            debug_assert_eq!(dispatch, ty);
            match &self.dispatch_diagnostic_name {
                Some(ResolvedDelegateDispatchName::Source(name)) => return name.to_string(),
                Some(ResolvedDelegateDispatchName::Anonymous) => {
                    return "<anonymous>".to_string();
                }
                None => panic!("a delegate dispatch diagnostic must retain its source kind"),
            }
        }
        delegate_diagnostic_ty(ty)
    }
}

/// Why no convention was selected, in the three shapes kotlinc reports.
enum DelegateConventionFailure {
    /// Nothing of that name is visible on the delegate at all.
    Missing,
    /// Functions of that name exist and none is applicable. Carries them rendered as kotlinc lists
    /// them, in the order the delegate's scope offers them, and — when exactly one is to blame —
    /// the result type kotlinc then reports the property as having.
    NoneApplicable(Vec<String>, Option<Ty>),
    /// More than one convention is applicable and none is more specific.
    Ambiguous(Vec<String>),
}

/// One convention candidate in the shared diagnostic vocabulary. Member-extension lookup reaches
/// declarations through an implicit dispatch receiver, so those candidates are not present in
/// `receiver_callables(delegate, name)` and must cross that lookup boundary explicitly.
#[derive(Clone)]
pub(crate) struct DelegateConventionDiagnosticCandidate {
    rendered: String,
    result: Ty,
}

pub(crate) enum DelegateConventionSelection {
    None(Vec<crate::libraries::FunctionInfo>),
    /// See [`OrdinaryDelegateSelection::Selected`]: the callable is the large half.
    Selected(Box<crate::libraries::FunctionInfo>, Ty),
    Ambiguous(Vec<crate::libraries::FunctionInfo>),
}

/// Render a type the way a delegate diagnostic names it. The literal null type prints as `Nothing?`,
/// which is what kotlinc calls the `thisRef` a receiverless property passes.
fn delegate_diagnostic_ty(ty: Ty) -> String {
    if ty == Ty::Null {
        return "Nothing?".to_string();
    }
    ty.source_name()
}

/// Callable id kotlinc prints inside an ambiguous delegate type. A member keeps its owner
/// (`/Delegate.getValue`, `demo/Delegate.getValue`); a top-level extension keeps its package
/// (`/getValue`, `demo/getValue`).
fn delegate_callable_diagnostic_id(function: &crate::libraries::FunctionInfo) -> String {
    let name = function.callable.name.as_str();
    if function.kind != crate::libraries::FnKind::Member {
        let package = function.callable.owner.package();
        return if package.is_empty() {
            format!("/{name}")
        } else {
            format!("{package}/{name}")
        };
    }
    let owner = delegate_member_owner(function.callable.owner);
    format!("{owner}.{name}")
}

/// `package/Outer.Inner`, or `/Outer.$serializer` when the nested simple name itself contains `$`.
/// Nesting comes from the name tree, so a `$` that belongs to the class name stays a `$`.
fn delegate_member_owner(owner: TypeName) -> String {
    let mut parts = Vec::new();
    let mut current = owner;
    loop {
        match current.exact_nested_owner().and_then(|enclosing| {
            current
                .nested_segment_within(enclosing)
                .map(|segment| (enclosing, segment))
        }) {
            Some((enclosing, segment)) => {
                parts.push(segment);
                current = enclosing;
            }
            None => {
                parts.push(current.segment_ref());
                break;
            }
        }
    }
    parts.reverse();
    let class_name = parts.join(".");
    let package = owner.package();
    if package.is_empty() {
        format!("/{class_name}")
    } else {
        format!("{package}/{class_name}")
    }
}

/// The property type kotlinc uses when several `getValue` candidates exist and none applies.
/// Member-extension candidates do not carry a callable id on this path, so they stay unnamed.
fn ambiguous_delegate_property_display(
    name: &str,
    failure: &DelegateOperatorFailure,
) -> Option<String> {
    let functions: Vec<&crate::libraries::FunctionInfo> = match failure {
        DelegateOperatorFailure::InapplicableCandidates(families) => {
            if !families.member_extensions.is_empty() {
                return None;
            }
            families
                .members
                .iter()
                .chain(families.extensions.iter())
                .collect()
        }
        DelegateOperatorFailure::AmbiguousOrdinary(candidates) => candidates.iter().collect(),
        DelegateOperatorFailure::AmbiguousMemberExtensions(_) => return None,
    };
    if functions.len() < 2 {
        return None;
    }
    let ids = functions
        .iter()
        .copied()
        .map(delegate_callable_diagnostic_id)
        .collect::<Vec<_>>()
        .join(", ");
    Some(format!("??? (Ambiguity: {name}, [{ids}])"))
}

pub(crate) fn delegate_convention_diagnostic_candidate(
    name: &str,
    extension_receiver: Option<Ty>,
    context_parameters: &[Ty],
    value_parameters: &[Ty],
    parameter_names: &[String],
    result: Ty,
) -> DelegateConventionDiagnosticCandidate {
    let render_parameters = |parameters: &[Ty], offset: usize| {
        parameters
            .iter()
            .enumerate()
            .map(|(index, parameter)| {
                let ordinal = offset + index;
                let parameter_name = match parameter_names.get(ordinal) {
                    Some(name) => name.clone(),
                    None => format!("p{ordinal}"),
                };
                format!("{parameter_name}: {}", delegate_diagnostic_ty(*parameter))
            })
            .collect::<Vec<_>>()
    };
    let context = render_parameters(context_parameters, 0);
    let value = render_parameters(value_parameters, context_parameters.len());
    let context = if context.is_empty() {
        String::new()
    } else {
        format!("context({}) ", context.join(", "))
    };
    let callable_name = match extension_receiver {
        Some(receiver) => format!("{}.{}", delegate_diagnostic_ty(receiver), name),
        None => name.to_string(),
    };
    DelegateConventionDiagnosticCandidate {
        rendered: format!(
            "{context}fun {callable_name}({}): {}",
            value.join(", "),
            delegate_diagnostic_ty(result),
        ),
        result,
    }
}

pub(super) fn select_delegate_operator_return(
    resolver: &crate::symbol_resolver::SymbolResolver,
    receiver: Ty,
    name: &str,
    args: &[Ty],
) -> Option<Ty> {
    match select_delegate_operator(resolver, receiver, name, args) {
        DelegateConventionSelection::Selected(_, ret) => Some(ret),
        DelegateConventionSelection::None(_) | DelegateConventionSelection::Ambiguous(_) => None,
    }
}

/// The `KProperty` values a file's delegated properties hand their conventions.
#[derive(Clone, Debug, Default)]
pub struct DelegatedPropertyReferences {
    /// The `KProperty` classifier the conventions were selected against.
    pub classifier: Option<Ty>,
    /// Per delegate expression, what the property's metadata is a value of.
    metadata: HashMap<ExprId, DelegatedPropertyMetadata>,
}

/// What a delegated property's metadata is: kotlinc hands the delegate the reference a source
/// `::p` makes, unbound, so it takes the property's receivers in `KPropertyN` order (the class
/// instance before the extension receiver) and is the exact `KPropertyN`/`KMutablePropertyN`
/// they make. The conventions accept it as the `KProperty<*>` they were selected against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DelegatedPropertyMetadata {
    /// `(receivers) -> V`.
    pub function_type: Ty,
    /// The exact `KPropertyN`.
    pub ty: Ty,
}

impl super::TypeInfo {
    /// What the metadata of the delegated property whose delegate is `delegate` is.
    pub fn delegated_property_metadata(
        &self,
        delegate: ExprId,
    ) -> Option<DelegatedPropertyMetadata> {
        self.delegated_property_references
            .metadata
            .get(&delegate)
            .copied()
    }
}

#[derive(Clone, Debug)]
pub enum DelegateGetValueTarget {
    Member {
        applied_receiver: Ty,
        declared_receiver: Ty,
        /// The value parameters as the DECLARATION spells them — a type parameter stays a type
        /// parameter. Not [`Self::Member::physical_params`], which is the ABI slot list after
        /// erasure: a consumer that must know a value crosses into a `T` slot needs `T`, because
        /// what `T` costs physically is a target's answer and differs between targets.
        declared_params: Vec<Ty>,
        declared_ret: Ty,
        stable_declaration: Option<crate::fir::DeclarationId>,
        external_identity: Option<crate::fir::ExternalCallableId>,
        external_default_provider: Option<crate::fir::ExternalCallableId>,
        owner: TypeName,
        name: String,
        params: Vec<Ty>,
        ret: Ty,
        physical_params: Vec<Ty>,
        physical_ret: Ty,
        descriptor: String,
        interface: bool,
        /// The inference bindings recorded when selecting this member declaration.
        bindings: crate::symbol_resolver::GSigBinds,
        generic_sig: Option<Box<crate::libraries::GenericSig>>,
        reified_type_parameter_ordinals: Box<[u32]>,
        inline: InlineKind,
        inline_modifiers: Box<[crate::types::InlineParameterModifier]>,
        inline_body_plan: Option<Box<crate::libraries::InlineBodyPlan>>,
        suspend: bool,
        callable_declared_ret: Option<Ty>,
        overridden_declarations: Box<[crate::types::OverriddenDeclaration]>,
        overridden_results: Box<[Ty]>,
        platform_result_checked: bool,
    },
    Extension {
        callable: Box<crate::libraries::LibraryCallable>,
        stable_declaration: Option<crate::fir::DeclarationId>,
        /// The delegate type as the selected call applies it, like [`Self::Member::applied_receiver`].
        /// Not the callable's `source_receiver`: that is the declaration's own receiver, whose
        /// formals say nothing about the delegate expression's type arguments.
        applied_receiver: Ty,
        /// The bindings selection fixed for the declaration's own type parameters, by formal
        /// identity. Not re-derived from the applied shapes: a delegate that is a subtype of the
        /// declared receiver (`KMutableProperty1<A, B>` for `KProperty1<T, V>`) binds them
        /// through its supertype, which structural unification of the two shapes cannot see.
        bindings: crate::symbol_resolver::GSigBinds,
        platform_result_checked: bool,
    },
    MemberExtension {
        stable_declaration: Option<crate::fir::DeclarationId>,
        external_identity: Option<crate::fir::ExternalCallableId>,
        external_default_provider: Option<crate::fir::ExternalCallableId>,
        owner: TypeName,
        name: String,
        extension_receiver: Ty,
        dispatch_receiver: ImplicitReceiverSelection,
        /// Source role selected while the receiver declaration and lexical tower are live.
        dispatch_receiver_role: crate::fir::FirCapturedReceiver,
        /// Declaration identity of that receiver. A capture matches this, not the formatted role:
        /// the formatted role is rebuilt from whichever scope asks, and two scopes can spell one
        /// receiver differently.
        dispatch_declaration: Option<super::ReceiverDeclarationRole>,
        context_count: usize,
        params: Vec<Ty>,
        ret: Ty,
        physical_params: Vec<Ty>,
        physical_ret: Ty,
        inline: InlineKind,
        inline_modifiers: Box<[crate::types::InlineParameterModifier]>,
        inline_body_plan: Option<Box<crate::libraries::InlineBodyPlan>>,
        suspend: bool,
        generic_sig: Option<Box<crate::libraries::GenericSig>>,
        /// See [`Self::Member::declared_params`].
        declared_params: Vec<Ty>,
        declared_ret: Option<Ty>,
        interface: bool,
        platform_result_checked: bool,
    },
}

impl DelegateGetValueTarget {
    pub fn platform_result_checked(&self) -> bool {
        match self {
            Self::Member {
                platform_result_checked,
                ..
            }
            | Self::Extension {
                platform_result_checked,
                ..
            }
            | Self::MemberExtension {
                platform_result_checked,
                ..
            } => *platform_result_checked,
        }
    }

    fn mark_platform_result_checked(&mut self) {
        match self {
            Self::Member {
                platform_result_checked,
                ..
            }
            | Self::Extension {
                platform_result_checked,
                ..
            }
            | Self::MemberExtension {
                platform_result_checked,
                ..
            } => *platform_result_checked = true,
        }
    }
    pub fn ret(&self) -> Ty {
        match self {
            Self::Member { ret, .. } => *ret,
            Self::Extension { callable, .. } => callable.ret,
            Self::MemberExtension { ret, .. } => *ret,
        }
    }

    fn applied_receiver(&self) -> Option<Ty> {
        match self {
            Self::Member {
                applied_receiver, ..
            } => Some(*applied_receiver),
            Self::Extension {
                applied_receiver, ..
            } => Some(*applied_receiver),
            Self::MemberExtension {
                extension_receiver, ..
            } => Some(*extension_receiver),
        }
    }

    fn first_value_param(&self) -> Option<Ty> {
        match self {
            Self::Member { params, .. } | Self::MemberExtension { params, .. } => {
                params.first().copied()
            }
            Self::Extension { callable, .. } => callable.params.get(1).copied(),
        }
    }

    /// Refine `delegate_ty` when a convention target's first value parameter (`host` / `thisRef`)
    /// or specialized receiver fixes a type parameter still open on the delegate expression.
    fn refine_delegate_receiver(&self, delegate_ty: Ty, actual_first_arg: Ty) -> Option<Ty> {
        if !actual_first_arg.mentions_error() {
            if let Some(param0) = self.first_value_param() {
                if let Some(refined) =
                    refined_delegate_ty(param0, actual_first_arg, delegate_ty, None)
                        .filter(|refined| *refined != delegate_ty && !refined.mentions_error())
                {
                    return Some(refined);
                }
            }
        }
        refinable_applied_receiver(delegate_ty, self.applied_receiver())
    }

    fn receiver_constrained_by_result(&self, expected: Ty) -> Option<Ty> {
        let Self::Member {
            declared_receiver,
            declared_ret,
            ..
        } = self
        else {
            return None;
        };
        constrain_declared_receiver(*declared_receiver, *declared_ret, expected)
    }

    fn receiver_constrained_by_value(&self, value: Ty) -> Option<Ty> {
        if value.mentions_error() {
            return None;
        }
        let (declared_receiver, value_param) = match self {
            Self::Member {
                declared_receiver,
                declared_params,
                ..
            } => (*declared_receiver, *declared_params.get(2)?),
            Self::Extension { callable, .. } => {
                let generic = callable.generic_sig.as_deref()?;
                (generic.receiver?, *generic.params.get(2)?)
            }
            Self::MemberExtension { .. } => return None,
        };
        constrain_declared_receiver(declared_receiver, value_param, value)
    }
}

fn constrain_declared_receiver(declared_receiver: Ty, declared_slot: Ty, actual: Ty) -> Option<Ty> {
    let mut bindings = crate::symbol_resolver::GSigBinds::default();
    crate::symbol_resolver::unify_inferred_ty(declared_slot, actual, &mut bindings);
    (!bindings.is_empty())
        .then(|| crate::symbol_resolver::ty_subst_keep_unbound(declared_receiver, &bindings))
}

/// `target` with the type parameters fixed by unifying `pattern` with `actual`.
///
/// `signature` is the delegate expression's own generic call, when its result is still open. A
/// formal of that call which the unification does not fix, but whose bound names one that it does,
/// takes the instantiated bound: `<X : Delegate<Y>, Y> mat(): P<X, Delegate<Y>>` with `Y := String`
/// has `X := Delegate<String>`, as the bound `X` was declared under no longer holds otherwise.
fn refined_delegate_ty(
    pattern: Ty,
    actual: Ty,
    target: Ty,
    signature: Option<&crate::libraries::GenericSig>,
) -> Option<Ty> {
    let mut bindings = crate::symbol_resolver::GSigBinds::default();
    crate::symbol_resolver::unify_ty(pattern, actual, &mut bindings);
    if bindings.is_empty() {
        return None;
    }
    if let Some(signature) = signature {
        crate::symbol_resolver::complete_dependency_instantiated_bound_bindings(
            signature,
            &mut bindings,
            0,
        );
    }
    Some(crate::symbol_resolver::ty_subst_keep_unbound(
        target, &bindings,
    ))
}

fn refinable_applied_receiver(delegate_ty: Ty, receiver: Option<Ty>) -> Option<Ty> {
    let receiver = receiver?;
    if receiver == delegate_ty
        || receiver.mentions_error()
        || receiver.obj_internal() != delegate_ty.obj_internal()
    {
        return None;
    }
    if delegate_ty.type_args().is_empty() && !receiver.type_args().is_empty() {
        return Some(receiver);
    }
    refined_delegate_ty(delegate_ty, receiver, delegate_ty, None)
        .filter(|refined| *refined == receiver)
        .map(|_| receiver)
}

/// The names of the delegated-property conventions.
pub(crate) const DELEGATE_CONVENTION_NAMES: [&str; 3] = ["getValue", "setValue", "provideDelegate"];

/// Whether a declaration can serve as a delegated-property convention at all.
///
/// A convention is called from a GENERATED accessor, which has no scope to fill an implicit context
/// from, so a context parameter makes the declaration unusable as one. kotlinc says so on the
/// declaration itself and then reports the property as having no applicable `getValue`; this is the
/// one rule both of those answers are derived from, so candidate selection and the declaration
/// check cannot drift apart.
pub(crate) fn is_usable_delegate_convention(is_operator: bool, context_count: usize) -> bool {
    is_operator && context_count == 0
}

/// The `KProperty<*>` every delegated-property convention receives its second argument as, its
/// classifier RESOLVED through the symbol source that answers applicability. The argument is the
/// declaration's star projection, never a raw `KProperty`: Kotlin has no raw types, and an applied
/// subtype proof requires every argument.
///
/// ONE definition. It is the classifier applicability is decided against, the type of the value
/// lowering builds, and the type published on the checked plan — three places that must agree, and
/// did not while each spelled the name for itself. Interning the spelling gives a stable
/// [`TypeName`]; it does not mean the configured dependency set declares the classifier, so the
/// declaration is asked for here rather than assumed.
///
/// `None` when it does not. That is deliberately NOT an internal error: without
/// `kotlin.reflect.KProperty` no `getValue`/`setValue` declaration can apply to the delegate, so
/// the property takes the ordinary "no applicable convention" diagnostic — the same report a
/// missing operator gives — instead of a checked-FIR failure naming a classifier the source never
/// wrote.
pub(crate) fn delegate_property_reference_type(
    resolver: &crate::symbol_resolver::SymbolResolver,
) -> Option<Ty> {
    let classifier = crate::types::type_name("kotlin/reflect/KProperty");
    resolver.classifier(classifier).map(|declaration| {
        super::star_projected_classifier::star_projected_classifier(classifier, &declaration)
    })
}

/// Select one delegated-property convention from the normalized member/extension family. Operator
/// filtering precedes applicability, so a same-named ordinary function cannot displace the
/// convention declaration.
pub(super) fn select_delegate_operator(
    resolver: &crate::symbol_resolver::SymbolResolver,
    receiver: Ty,
    name: &str,
    args: &[Ty],
) -> DelegateConventionSelection {
    select_delegate_operator_in_kind(resolver, receiver, name, args, None, None)
}

pub(super) fn select_delegate_operator_kind(
    resolver: &crate::symbol_resolver::SymbolResolver,
    receiver: Ty,
    name: &str,
    args: &[Ty],
    kind: crate::libraries::FnKind,
    expected_result: Option<Ty>,
) -> DelegateConventionSelection {
    select_delegate_operator_in_kind(resolver, receiver, name, args, Some(kind), expected_result)
}

fn select_delegate_operator_in_kind(
    resolver: &crate::symbol_resolver::SymbolResolver,
    receiver: Ty,
    name: &str,
    args: &[Ty],
    kind: Option<crate::libraries::FnKind>,
    expected_result: Option<Ty>,
) -> DelegateConventionSelection {
    let callables = resolver.receiver_callables(receiver, name);
    crate::trace_compiler!(
        "resolve",
        "delegate operator candidates receiver={receiver:?} name={name} candidates={:?}",
        callables
            .functions()
            .iter()
            .map(|candidate| (
                candidate.kind,
                candidate.flags.operator,
                candidate.flags.inline,
                candidate.semantic_params(),
                candidate.callable.ret,
            ))
            .collect::<Vec<_>>(),
    );
    // A convention operator is called from a GENERATED accessor, which has no scope to fill an
    // implicit context from — so a context parameter makes the declaration unusable as a delegate
    // convention, and kotlinc says so twice: "context parameters on delegation operators are
    // unsupported" on the declaration, then reports the property's delegate as having no applicable
    // `getValue`. Dropping such a candidate here is the second of those: the property gets the
    // ordinary "no convention" diagnostic instead of a selected call whose argument list cannot be
    // mapped onto the declaration's slots.
    let diagnostic_candidates = callables
        .functions()
        .iter()
        .filter(|candidate| kind.is_none_or(|kind| candidate.kind == kind))
        .cloned()
        .collect::<Vec<_>>();
    let overloads = diagnostic_candidates
        .iter()
        .filter(|candidate| {
            is_usable_delegate_convention(candidate.flags.operator, candidate.context_count)
        })
        .cloned()
        .collect::<Vec<_>>();
    let callables =
        crate::libraries::Callables::Functions(crate::libraries::FunctionSet { overloads });
    let args = args
        .iter()
        .copied()
        .map(CallArgKind::Typed)
        .collect::<Vec<_>>();
    match resolver.select_receiver_function_with_applied_receiver_tracking(
        receiver,
        name,
        crate::symbol_resolver::FamilyArguments::Shared(&args),
        &[],
        &callables,
        expected_result,
    ) {
        crate::symbol_resolver::ReceiverFunctionSelection::Selected(selected) => {
            DelegateConventionSelection::Selected(selected.function, selected.ret)
        }
        crate::symbol_resolver::ReceiverFunctionSelection::None => {
            DelegateConventionSelection::None(diagnostic_candidates)
        }
        crate::symbol_resolver::ReceiverFunctionSelection::Ambiguous(candidates) => {
            DelegateConventionSelection::Ambiguous(candidates)
        }
    }
}

/// Classify a convention that was not selected, and render the candidates kotlinc would list.
///
/// The candidate set is every function of that name the delegate's scope offers, whatever
/// excluded it from selection — kotlinc lists an inapplicable overload, a missing `operator`
/// modifier and a context-prefixed declaration alike, because each one is a thing the author
/// plausibly meant to be the convention.
fn delegate_convention_candidates(
    resolver: &crate::symbol_resolver::SymbolResolver,
    delegate_ty: Ty,
    name: &str,
    candidate_result: &mut dyn FnMut(
        &crate::libraries::FunctionInfo,
    ) -> Result<Ty, crate::fir::DiagnosticId>,
) -> Result<Vec<DelegateConventionDiagnosticCandidate>, crate::fir::DiagnosticId> {
    let callables = resolver.receiver_callables(delegate_ty, name);
    delegate_convention_candidates_from_functions(callables.functions(), name, candidate_result)
}

pub(super) fn delegate_convention_candidates_from_functions(
    functions: &[crate::libraries::FunctionInfo],
    name: &str,
    candidate_result: &mut dyn FnMut(
        &crate::libraries::FunctionInfo,
    ) -> Result<Ty, crate::fir::DiagnosticId>,
) -> Result<Vec<DelegateConventionDiagnosticCandidate>, crate::fir::DiagnosticId> {
    functions
        .iter()
        .map(|candidate| {
            let parameters = candidate.semantic_params();
            let (context, value) = parameters.split_at(
                // A provider states its context count independently of its parameter list; a
                // disagreement must render a shorter prefix, never index past the list.
                candidate.context_count.min(parameters.len()),
            );
            let result = candidate_result(candidate)?;
            Ok(delegate_convention_diagnostic_candidate(
                name,
                candidate.is_extension().then(|| {
                    candidate
                        .semantic_receiver()
                        .expect("an extension convention candidate retains its receiver")
                }),
                context,
                value,
                &candidate.call_sig.param_names,
                result,
            ))
        })
        .collect::<Result<Vec<_>, crate::fir::DiagnosticId>>()
}

/// The same-name convention candidates each rung of the delegate tower offered when none of them
/// applied: members, member extensions reached through an implicit dispatch receiver, then
/// extensions. Selection may continue to a lower rung to find an applicable declaration, so the
/// rungs stay separate until a total failure decides which of them it names.
pub(crate) struct DelegateConventionFamilies {
    pub(crate) members: Vec<crate::libraries::FunctionInfo>,
    pub(crate) member_extensions:
        Vec<super::member_extension_selection::MemberExtensionConventionDiagnosticCandidate>,
    pub(crate) extensions: Vec<crate::libraries::FunctionInfo>,
}

/// A candidate whose result type a delegate diagnostic renders; the phase reporting the failure
/// knows how to read a result it has not finalized yet.
pub(crate) enum DelegateConventionCandidate<'a> {
    Function(&'a crate::libraries::FunctionInfo),
    MemberExtension(
        &'a super::member_extension_selection::MemberExtensionConventionDiagnosticCandidate,
    ),
}

impl DelegateConventionFamilies {
    pub(crate) fn is_empty(&self) -> bool {
        self.members.is_empty() && self.member_extensions.is_empty() && self.extensions.is_empty()
    }

    /// The candidates a total failure names: every rung's candidates, members first.
    pub(crate) fn diagnostic_candidates(
        &self,
        name: &str,
        result: &mut dyn FnMut(
            DelegateConventionCandidate<'_>,
        ) -> Result<Ty, crate::fir::DiagnosticId>,
    ) -> Result<Vec<DelegateConventionDiagnosticCandidate>, crate::fir::DiagnosticId> {
        let mut candidates =
            delegate_convention_candidates_from_functions(&self.members, name, &mut |candidate| {
                result(DelegateConventionCandidate::Function(candidate))
            })?;
        for candidate in &self.member_extensions {
            let context_count = candidate.context_count.min(candidate.params.len());
            let (context, value) = candidate.params.split_at(context_count);
            candidates.push(delegate_convention_diagnostic_candidate(
                name,
                Some(candidate.extension_receiver),
                context,
                value,
                &candidate.parameter_names,
                result(DelegateConventionCandidate::MemberExtension(candidate))?,
            ));
        }
        candidates.extend(delegate_convention_candidates_from_functions(
            &self.extensions,
            name,
            &mut |candidate| result(DelegateConventionCandidate::Function(candidate)),
        )?);
        Ok(candidates)
    }
}

fn delegate_convention_failure(
    resolver: &crate::symbol_resolver::SymbolResolver,
    delegate_ty: Ty,
    name: &str,
    candidate_result: &mut dyn FnMut(
        &crate::libraries::FunctionInfo,
    ) -> Result<Ty, crate::fir::DiagnosticId>,
) -> Result<DelegateConventionFailure, crate::fir::DiagnosticId> {
    let candidates = delegate_convention_candidates(resolver, delegate_ty, name, candidate_result)?;
    Ok(if candidates.is_empty() {
        DelegateConventionFailure::Missing
    } else {
        let sole_result = match candidates.as_slice() {
            [candidate] => Some(candidate.result),
            _ => None,
        };
        DelegateConventionFailure::NoneApplicable(
            candidates
                .into_iter()
                .map(|candidate| candidate.rendered)
                .collect(),
            sole_result,
        )
    })
}

fn delegate_convention_candidates_failure(
    candidates: &[DelegateConventionDiagnosticCandidate],
) -> DelegateConventionFailure {
    let sole_result = match candidates {
        [candidate] => Some(candidate.result),
        _ => None,
    };
    DelegateConventionFailure::NoneApplicable(
        candidates
            .iter()
            .map(|candidate| candidate.rendered.clone())
            .collect(),
        sole_result,
    )
}

fn delegate_convention_candidates_ambiguity(
    candidates: &[DelegateConventionDiagnosticCandidate],
) -> DelegateConventionFailure {
    DelegateConventionFailure::Ambiguous(
        candidates
            .iter()
            .map(|candidate| candidate.rendered.clone())
            .collect(),
    )
}

fn render_delegate_convention_failure(
    site: DelegateConventionSite,
    delegate_ty: Ty,
    name: &str,
    this_ref: Ty,
    property: Option<Ty>,
    value: Option<Ty>,
    failure: DelegateConventionFailure,
) -> Option<String> {
    let unresolved_value = value.is_some_and(|value| {
        value.mentions_pending()
            || (value.mentions_error() && site.failed_property_display.is_none())
    });
    // Retained candidates are named even when a receiver or type argument has already failed:
    // kotlinc prints both diagnostics. Silence only a missing convention whose delegate
    // expression did not resolve, or whose value type is still unknown.
    let names_candidates = matches!(
        &failure,
        DelegateConventionFailure::NoneApplicable(candidates, _) if !candidates.is_empty()
    ) || matches!(
        &failure,
        DelegateConventionFailure::Ambiguous(candidates) if !candidates.is_empty()
    );
    if !names_candidates
        && (delegate_ty == Ty::Error || delegate_ty.mentions_pending() || unresolved_value)
    {
        return None;
    }
    // kotlinc names the property reference exactly when one candidate is to blame; with several
    // it falls back to star projections, and with none it never built the reference at all.
    let blamed = match &failure {
        DelegateConventionFailure::NoneApplicable(candidates, _) => candidates.len() == 1,
        DelegateConventionFailure::Missing | DelegateConventionFailure::Ambiguous(_) => false,
    };
    // With no declared type of its own, the property's type is the one candidate's result — which
    // is what kotlinc then names in the reference it demands.
    let sole_result = match &failure {
        DelegateConventionFailure::NoneApplicable(_, result) => *result,
        DelegateConventionFailure::Missing | DelegateConventionFailure::Ambiguous(_) => None,
    };
    let named_error = site.failed_property_display.is_some();
    let applicable_property =
        |property: &Ty| !property.mentions_pending() && (named_error || !property.mentions_error());
    let declared_failed = named_error && property.is_none_or(|property| property.mentions_error());
    let applied_reference = if declared_failed {
        blamed.then(|| site.applied_reference(Ty::Error))
    } else {
        property
            .filter(applicable_property)
            .or(sole_result)
            .filter(|property| blamed && applicable_property(property))
            .map(|property| site.applied_reference(property))
    };
    let reference = match applied_reference {
        Some(reference) => reference,
        None => site.star_projected_reference(),
    };
    let mut signature = vec![site.this_ref_diagnostic_ty(this_ref), reference];
    signature.extend(value.map(|value| site.diagnostic_type(value)));
    let signature = format!("{name}({})", signature.join(", "));
    Some(match failure {
        DelegateConventionFailure::Missing => format!(
            "type '{}' has no method '{signature}', so it cannot serve as a delegate{}.",
            delegate_diagnostic_ty(delegate_ty),
            if value.is_some() {
                " for var (read-write property)"
            } else {
                ""
            },
        ),
        DelegateConventionFailure::NoneApplicable(candidates, _) => format!(
            "property delegate must have a '{signature}' method. None of the following \
             functions is applicable:\n{}",
            candidates.join("\n"),
        ),
        DelegateConventionFailure::Ambiguous(candidates) => format!(
            "overload resolution ambiguity on method '{signature}':\n{}",
            candidates.join("\n"),
        ),
    })
}

pub(crate) fn delegate_convention_message_with_candidates(
    site: DelegateConventionSite,
    delegate_ty: Ty,
    name: &str,
    this_ref: Ty,
    property: Option<Ty>,
    value: Option<Ty>,
    candidates: &[DelegateConventionDiagnosticCandidate],
) -> Option<String> {
    render_delegate_convention_failure(
        site,
        delegate_ty,
        name,
        this_ref,
        property,
        value,
        delegate_convention_candidates_failure(candidates),
    )
}

pub(crate) fn delegate_convention_ambiguity_message_with_candidates(
    site: DelegateConventionSite,
    delegate_ty: Ty,
    name: &str,
    this_ref: Ty,
    property: Option<Ty>,
    value: Option<Ty>,
    candidates: &[DelegateConventionDiagnosticCandidate],
) -> Option<String> {
    render_delegate_convention_failure(
        site,
        delegate_ty,
        name,
        this_ref,
        property,
        value,
        delegate_convention_candidates_ambiguity(candidates),
    )
}

pub(crate) fn delegate_convention_ambiguity_message_with_functions(
    query: &DelegateConventionQuery<'_>,
    candidates: &[crate::libraries::FunctionInfo],
    candidate_result: &mut dyn FnMut(
        &crate::libraries::FunctionInfo,
    ) -> Result<Ty, crate::fir::DiagnosticId>,
) -> Result<Option<String>, crate::fir::DiagnosticId> {
    let site = query.site.clone();
    let delegate_ty = query.delegate_ty;
    let name = query.name;
    let this_ref = query.this_ref;
    let property = query.property;
    let value = query.value;
    if delegate_ty.mentions_error()
        || delegate_ty.mentions_pending()
        || this_ref.mentions_error()
        || value.is_some_and(|value| value.mentions_error() || value.mentions_pending())
    {
        return Ok(None);
    }
    let candidates =
        delegate_convention_candidates_from_functions(candidates, name, candidate_result)?;
    Ok(delegate_convention_ambiguity_message_with_candidates(
        site,
        delegate_ty,
        name,
        this_ref,
        property,
        value,
        &candidates,
    ))
}

/// The exact wording kotlinc gives a convention the delegate does not supply, or `None` when the
/// failure must stay silent.
///
/// `value` is the written value's type, present exactly for `setValue`: it is the third slot of the
/// signature the message demands, and the reason the message ends differently.
///
/// This is a free function because the SIGNATURE phase needs the identical wording: a delegated
/// property with no declared type cannot finalize once `getValue` is missing, so the body check
/// that would otherwise report it never runs for that declaration. Both callers producing the same
/// string is what lets the duplicate collapse if they ever both reach the sink.
pub(crate) fn delegate_convention_message(
    resolver: &crate::symbol_resolver::SymbolResolver,
    query: &DelegateConventionQuery<'_>,
    candidate_result: &mut dyn FnMut(
        &crate::libraries::FunctionInfo,
    ) -> Result<Ty, crate::fir::DiagnosticId>,
) -> Result<Option<String>, crate::fir::DiagnosticId> {
    let site = query.site.clone();
    let delegate_ty = query.delegate_ty;
    let name = query.name;
    let this_ref = query.this_ref;
    let property = query.property;
    let value = query.value;
    // Do not demand or render candidates when the convention's own operand facts already failed.
    // Their source diagnostics are authoritative and this convention message would only cascade.
    if delegate_ty.mentions_error()
        || delegate_ty.mentions_pending()
        || this_ref.mentions_error()
        || value.is_some_and(|value| value.mentions_error() || value.mentions_pending())
    {
        return Ok(None);
    }
    let failure = delegate_convention_failure(resolver, delegate_ty, name, candidate_result)?;
    Ok(render_delegate_convention_failure(
        site,
        delegate_ty,
        name,
        this_ref,
        property,
        value,
        failure,
    ))
}

impl Checker<'_> {
    /// Report a convention the delegate does not supply, anchored on `by` as kotlinc anchors it.
    fn report_delegate_convention_failure(
        &mut self,
        site: DelegateConventionSite,
        delegate_ty: Ty,
        name: &str,
        this_ref: Ty,
        property: Option<Ty>,
        value: Option<Ty>,
    ) {
        // The checker renders a candidate from the type its own declaration already carries; the
        // signature phase, where one may still be undetermined, resolves it first.
        let message = match delegate_convention_message(
            &self.resolver(),
            &DelegateConventionQuery {
                site: site.clone(),
                delegate_ty,
                name,
                this_ref,
                property,
                value,
            },
            &mut |candidate| Ok(candidate.callable.ret),
        ) {
            Ok(message) => message,
            Err(_) => {
                panic!("a checked delegate convention candidate must have a finalized result")
            }
        };
        let Some(message) = message else {
            return;
        };
        self.diags.error(site.by_span, message);
    }

    fn report_delegate_convention_ambiguity(
        &mut self,
        query: &DelegateConventionQuery<'_>,
        candidates: &[crate::libraries::FunctionInfo],
    ) {
        let message = match delegate_convention_ambiguity_message_with_functions(
            query,
            candidates,
            &mut |candidate| Ok(candidate.callable.ret),
        ) {
            Ok(message) => message,
            Err(_) => panic!("a checked ambiguous convention candidate has a finalized result"),
        };
        if let Some(message) = message {
            self.diags.error(query.site.by_span, message);
        }
    }

    fn report_member_extension_delegate_convention_ambiguity(
        &mut self,
        query: &DelegateConventionQuery<'_>,
        candidates: &[MemberExtensionFunctionCandidate],
    ) {
        let site = query.site.clone();
        let delegate_ty = query.delegate_ty;
        let name = query.name;
        let this_ref = query.this_ref;
        let property = query.property;
        let value = query.value;
        let candidates = candidates
            .iter()
            .map(|candidate| {
                let result = if candidate.ret.mentions_pending() {
                    let declaration = candidate.stable_declaration.expect(
                        "an undetermined member-extension delegate candidate retains its declaration",
                    );
                    self.resolved_index
                        .and_then(|index| index.signature(declaration))
                        .map(|signature| signature.result.get())
                        .expect(
                            "a checked member-extension delegate candidate has a finalized result",
                        )
                } else {
                    candidate.ret
                };
                let context_count = candidate.context_count.min(candidate.params.len());
                let (context, parameters) = candidate.params.split_at(context_count);
                delegate_convention_diagnostic_candidate(
                    name,
                    Some(candidate.extension_receiver),
                    context,
                    parameters,
                    &candidate.diagnostic_param_names,
                    result,
                )
            })
            .collect::<Vec<_>>();
        let message = delegate_convention_ambiguity_message_with_candidates(
            site.clone(),
            delegate_ty,
            name,
            this_ref,
            property,
            value,
            &candidates,
        )
        .expect("ambiguous member-extension delegate candidates must produce a diagnostic");
        self.diags.error(site.by_span, message);
    }

    fn note_failed_property_syntax(
        &self,
        scope: &CheckerScope<'_>,
        site: &mut DelegateConventionSite,
        failed: bool,
    ) {
        if !failed || site.failed_property_display.is_some() {
            return;
        }
        let Some(written) = site.written_property_type.as_ref() else {
            return;
        };
        site.failed_property_display = Some(diagnostic_type_syntax(written, |name| {
            self.delegate_leaf_display(scope, name)
        }));
    }

    fn note_failed_extension_syntax(
        &self,
        scope: &CheckerScope<'_>,
        site: &mut DelegateConventionSite,
    ) {
        if site.failed_extension_display.is_some() {
            return;
        }
        if !site.extension_receiver.is_some_and(Ty::mentions_error) {
            return;
        }
        let Some(written) = site.written_extension_receiver.as_ref() else {
            return;
        };
        site.failed_extension_display = Some(diagnostic_type_syntax(written, |name| {
            self.delegate_leaf_display(scope, name)
        }));
    }

    fn delegate_leaf_display(&self, scope: &CheckerScope<'_>, name: &str) -> Option<String> {
        let (selection, _, alias, _) = self.select_classifier_binding(scope, name);
        delegate_classifier_display(
            name,
            scope.tparam_contains(name),
            selection.found(),
            alias.is_some() || scope.type_alias(name).is_some(),
        )
    }

    /// Report the inapplicable candidates. One candidate's result is the property type an
    /// unannotated delegate still has: kotlinc names that type in both conventions.
    fn report_inapplicable_delegate_convention_failure(
        &mut self,
        query: &DelegateConventionQuery<'_>,
        families: &DelegateConventionFamilies,
    ) -> Option<Ty> {
        let site = query.site.clone();
        let delegate_ty = query.delegate_ty;
        let name = query.name;
        let this_ref = query.this_ref;
        let property = query.property;
        let value = query.value;
        let candidates = families
            .diagnostic_candidates(name, &mut |candidate| {
                Ok(match candidate {
                    DelegateConventionCandidate::Function(function) => function.callable.ret,
                    DelegateConventionCandidate::MemberExtension(candidate)
                        if candidate.ret.mentions_pending() =>
                    {
                        let declaration = candidate.stable_declaration.expect(
                            "an undetermined excluded delegate candidate retains its declaration",
                        );
                        self.resolved_index
                            .and_then(|index| index.signature(declaration))
                            .map(|signature| signature.result.get())
                            .expect("an excluded delegate candidate has a finalized result")
                    }
                    DelegateConventionCandidate::MemberExtension(candidate) => candidate.ret,
                })
            })
            .expect("a checked delegate convention candidate has a finalized result");
        let property_type = match candidates.as_slice() {
            [candidate] => Some(candidate.result),
            _ => None,
        };
        let Some(message) = delegate_convention_message_with_candidates(
            site.clone(),
            delegate_ty,
            name,
            this_ref,
            property,
            value,
            &candidates,
        ) else {
            return property_type;
        };
        self.diags.error(site.by_span, message);
        property_type
    }

    fn report_delegate_operator_failure(
        &mut self,
        query: &DelegateConventionQuery<'_>,
        failure: DelegateOperatorFailure,
    ) -> Option<Ty> {
        match failure {
            DelegateOperatorFailure::AmbiguousOrdinary(candidates) => {
                self.report_delegate_convention_ambiguity(query, &candidates);
                None
            }
            DelegateOperatorFailure::InapplicableCandidates(families) => {
                self.report_inapplicable_delegate_convention_failure(query, &families)
            }
            DelegateOperatorFailure::AmbiguousMemberExtensions(candidates) => {
                self.report_member_extension_delegate_convention_ambiguity(query, &candidates);
                None
            }
        }
    }

    /// Check the delegate of a property declared in a class or enum-entry body: select its
    /// `getValue`/`setValue` conventions and record the facts its `$delegate` storage lowers from.
    /// Answers the property type the delegate infers when no checked type is `expected`.
    pub(super) fn check_member_property_delegate(
        &mut self,
        scope: &CheckerScope<'_>,
        property: &crate::ast::PropDecl,
        delegate: ExprId,
        member: MemberDelegate,
    ) -> Option<Ty> {
        // kotlinc gives a script's properties no dispatch receiver: their delegates
        // see `null` and a reference without the script, like a top-level property.
        let dispatch = (!self.is_script_receiver(member.owner)).then_some(member.owner);
        let owner_ref = dispatch.unwrap_or(Ty::Null);
        let this_ref = member.extension_receiver.unwrap_or(owner_ref);
        let expected_property = member
            .expected
            .filter(|ty| !ty.mentions_error() && !ty.mentions_pending());
        let mut site = DelegateConventionSite::of(
            property,
            dispatch,
            member.extension_receiver,
            self.file.language.reference,
        );
        site.dispatch_diagnostic_name = Some(member.dispatch_name);
        let (delegate_ty, delegate_ret) = self.check_delegate_getvalue(
            scope,
            delegate,
            owner_ref,
            this_ref,
            expected_property,
            &mut site,
        );
        let inferred = expected_property
            .is_none()
            .then(|| {
                delegate_ret
                    .filter(|ty| *ty != Ty::Error)
                    .map(inferred_declaration_ty)
            })
            .flatten();
        if property.is_var {
            let property_ty = expected_property
                .or(delegate_ret)
                .or_else(|| {
                    member
                        .signature
                        .filter(|ty| !ty.mentions_error() && !ty.mentions_pending())
                })
                .unwrap_or(Ty::Error);
            self.record_delegate_setvalue(
                scope,
                delegate,
                delegate_ty,
                this_ref,
                property_ty,
                site,
            );
        }
        self.finish_executable_root(delegate);
        inferred
    }

    /// Check a delegate expression and select its convention as one contextual operation.
    ///
    /// Generic delegate factories can receive their type argument only from `getValue`'s result.
    /// The expectation-free attempt is postponed: it may establish a constructor/call shape, but
    /// it does not own the final inference decision. Once `getValue` supplies a receiver
    /// expectation, the expression is checked authoritatively against that type.
    pub(super) fn check_delegate_getvalue(
        &mut self,
        scope: &CheckerScope<'_>,
        delegate: ExprId,
        provide_ref: Ty,
        this_ref: Ty,
        expected_property: Option<Ty>,
        site: &mut DelegateConventionSite,
    ) -> (Ty, Option<Ty>) {
        // Only the complete delegate expression is a migration position. Nested expressions keep
        // their ordinary declaration-use semantics, while a selected class companion is identified
        // later from the expression's retained singleton lowering.
        self.deprecation_use_sites.mark_companion_delegate(delegate);
        self.note_failed_property_syntax(
            scope,
            site,
            expected_property.is_none_or(Ty::mentions_error),
        );
        self.note_failed_extension_syntax(scope, site);
        let selection = DelegateGetValueSelection {
            provide_ref,
            this_ref,
            expected_property,
            site: site.clone(),
            missing_getvalue_display: std::rc::Rc::new(std::cell::RefCell::new(None)),
        };
        let mut receiver_expectation = None;
        loop {
            let delegate_ty = match (receiver_expectation, expected_property) {
                (Some(expected), _) => {
                    let enclosing = self.delegate_receiver_expectation.replace(delegate);
                    let checked = self.expr_expected(scope, delegate, expected);
                    self.delegate_receiver_expectation = enclosing;
                    checked
                }
                // With no declared property type there is no later result expectation to commit a
                // postponed delegate expression. Its own arguments must therefore finish its type:
                // `val p by ReadOnlyProperty { _, kProperty -> kProperty }` infers the SAM result
                // (and hence `p`) as `KProperty<*>` from the lambda body.
                (None, None) => self.expr(scope, delegate),
                (None, Some(_)) => self.check_postponed_argument(scope, delegate),
            };
            match self.select_delegate_getvalue_attempt(
                scope,
                delegate,
                delegate_ty,
                receiver_expectation,
                selection.clone(),
            ) {
                DelegateGetValueAttempt::Complete(result) => {
                    if site.failed_property_display.is_none() {
                        site.failed_property_display =
                            selection.missing_getvalue_display.borrow().clone();
                    }
                    self.record_delegated_property_metadata(
                        delegate,
                        site,
                        expected_property.or(result),
                    );
                    return (delegate_ty, result);
                }
                DelegateGetValueAttempt::RetryWithReceiver(expected) => {
                    receiver_expectation = Some(expected);
                }
            }
        }
    }

    /// Record the exact reference the property's metadata is, once its value type is known.
    fn record_delegated_property_metadata(
        &mut self,
        delegate: ExprId,
        site: &DelegateConventionSite,
        value: Option<Ty>,
    ) {
        let Some(value) = value.filter(|value| !value.mentions_error()) else {
            return;
        };
        let receivers = site.receivers();
        let arguments: Vec<Ty> = receivers.iter().copied().chain([value]).collect();
        let Some(ty) = self.property_ref_ty(receivers.len(), site.is_var, &arguments) else {
            return;
        };
        self.delegated_property_references.metadata.insert(
            delegate,
            DelegatedPropertyMetadata {
                function_type: Ty::fun(receivers, value),
                ty,
            },
        );
    }

    fn select_delegate_getvalue_attempt(
        &mut self,
        scope: &CheckerScope<'_>,
        delegate: ExprId,
        delegate_ty: Ty,
        receiver_expectation: Option<Ty>,
        selection: DelegateGetValueSelection,
    ) -> DelegateGetValueAttempt {
        let DelegateGetValueSelection {
            provide_ref,
            this_ref,
            expected_property,
            site,
            missing_getvalue_display,
        } = selection;
        crate::trace_compiler!(
            "fir",
            "resolve delegate convention delegate={delegate:?} receiver={delegate_ty:?} provide_ref={provide_ref:?} this_ref={this_ref:?}",
        );
        // Record the classifier the source answered with, so the checked plan and every value built
        // from it carry this exact resolution instead of re-spelling the name downstream. When the
        // configured dependency set does not declare it, no convention can apply, and the property
        // takes the ordinary "no applicable `getValue`" report rather than an internal failure.
        let Some(kproperty) = delegate_property_reference_type(&self.resolver()) else {
            self.report_delegate_convention_failure(
                site,
                delegate_ty,
                "getValue",
                this_ref,
                expected_property,
                None,
            );
            return DelegateGetValueAttempt::Complete(None);
        };
        self.delegated_property_references.classifier = Some(kproperty);
        let mut provide_target = match self.select_delegate_operator(
            scope,
            delegate,
            delegate_ty,
            "provideDelegate",
            &[provide_ref, kproperty],
            None,
        ) {
            DelegateOperatorSelection::Selected(target) => Some(target),
            DelegateOperatorSelection::None => None,
            DelegateOperatorSelection::Failure(failure) => {
                self.report_delegate_operator_failure(
                    &DelegateConventionQuery {
                        site,
                        delegate_ty,
                        name: "provideDelegate",
                        this_ref: provide_ref,
                        property: expected_property,
                        value: None,
                    },
                    failure,
                );
                return DelegateGetValueAttempt::Complete(None);
            }
        };
        let provide_unbound = match (&provide_target, expected_property) {
            (Some(provide), Some(expected)) if expected != Ty::Error => {
                let unbound = provide.unbound_own_type_parameters();
                (!unbound.is_empty()).then_some((unbound, expected))
            }
            _ => None,
        };
        let (get_value_receiver, get_value_expected) = match (&provide_target, &provide_unbound) {
            (Some(provide), Some(_)) => {
                let source = self.fed_source();
                (provide.preserved_unbound_ret(&source), None)
            }
            (Some(provide), None) => (provide.ret(), expected_property),
            (None, _) => (delegate_ty, expected_property),
        };
        // A formal the delegate call leaves open has nothing but its declared bound to offer the
        // convention lookup.
        let get_value_receiver = self
            .unbound_call_result_signature(delegate)
            .as_deref()
            .and_then(|signature| {
                target_refinement::open_formal_bound(signature, get_value_receiver)
            })
            .unwrap_or(get_value_receiver);
        let diagnostic_delegate_ty = provide_target
            .as_ref()
            .map_or(delegate_ty, |target| target.ret());
        let mut target = match self.select_delegate_operator(
            scope,
            delegate,
            get_value_receiver,
            "getValue",
            &[this_ref, kproperty],
            get_value_expected,
        ) {
            DelegateOperatorSelection::Selected(target) => target,
            DelegateOperatorSelection::None => {
                // No getValue candidate. An unannotated property's type is that missing name,
                // which setValue then demands.
                let unannotated = site.written_property_type.is_none();
                self.report_delegate_convention_failure(
                    site,
                    diagnostic_delegate_ty,
                    "getValue",
                    this_ref,
                    expected_property,
                    None,
                );
                if unannotated {
                    *missing_getvalue_display.borrow_mut() =
                        Some("??? (Unresolved name: getValue)".to_string());
                }
                return DelegateGetValueAttempt::Complete(None);
            }
            DelegateOperatorSelection::Failure(failure) => {
                // A written type, including an unresolved one, stays that type. An unannotated
                // property takes the single getValue candidate's result. Several candidates leave
                // the property as the ambiguity kotlinc names, which setValue then demands.
                let unannotated = site.written_property_type.is_none();
                if unannotated {
                    if let Some(display) = ambiguous_delegate_property_display("getValue", &failure)
                    {
                        *missing_getvalue_display.borrow_mut() = Some(display);
                    }
                }
                let property_type = self.report_delegate_operator_failure(
                    &DelegateConventionQuery {
                        site,
                        delegate_ty: diagnostic_delegate_ty,
                        name: "getValue",
                        this_ref,
                        property: expected_property,
                        value: None,
                    },
                    failure,
                );
                return DelegateGetValueAttempt::Complete(property_type.filter(|_| unannotated));
            }
        };
        // `setValue` fixes the delegate's type arguments through its value parameter, against the
        // property's type, as `getValue` does through its result. Both constrain the one delegate
        // type, so the refinement below reads both rather than `setValue` refining it again.
        let set_value = match (site.is_var, expected_property) {
            (true, Some(property)) if property != Ty::Error => {
                match self.select_delegate_operator(
                    scope,
                    delegate,
                    get_value_receiver,
                    "setValue",
                    &[this_ref, kproperty, property],
                    None,
                ) {
                    DelegateOperatorSelection::Selected(set_value) => Some((set_value, property)),
                    _ => None,
                }
            }
            _ => None,
        };
        let set_value_stored = set_value
            .as_ref()
            .and_then(|(set_value, property)| set_value.receiver_constrained_by_value(*property))
            .filter(|stored| !stored.mentions_error());
        if let Some((unbound, expected)) = provide_unbound {
            if let Some(provide) = provide_target.as_mut() {
                let source = self.fed_source();
                let mut inferred = provide.infer_unbound_against_expected(
                    &source,
                    &unbound,
                    target.ret(),
                    expected,
                );
                // A type parameter `getValue`'s result leaves open is fixed by `setValue`'s
                // stored type.
                if let Some(stored) = set_value_stored {
                    let preserved_ret = provide.preserved_unbound_ret(&source);
                    for (name, ty) in provide.infer_unbound_against_expected(
                        &source,
                        &unbound,
                        preserved_ret,
                        stored,
                    ) {
                        inferred.entry(name).or_insert(ty);
                    }
                }
                let resolved_unbound =
                    provide.resolved_unbound_bindings(&source, &unbound, &inferred);
                provide.apply_inferred_bindings(&source, &inferred);
                target.substitute_receiver_bindings(&source, &resolved_unbound);
                let target_unbound = target.unbound_own_type_parameters();
                if !target_unbound.is_empty() {
                    let preserved_ret = target.preserved_unbound_ret(&source);
                    let target_inferred = target.infer_unbound_against_expected(
                        &source,
                        &target_unbound,
                        preserved_ret,
                        expected,
                    );
                    target.apply_inferred_bindings(&source, &target_inferred);
                }
            }
        }
        let stored_ty = provide_target
            .as_ref()
            .map_or(delegate_ty, |target| target.ret());
        if let Some(refined) = provide_target
            .as_ref()
            .and_then(|provide| provide.refine_delegate_receiver(delegate_ty, provide_ref))
            .or_else(|| {
                (stored_ty.obj_internal() == delegate_ty.obj_internal())
                    .then(|| target.refine_delegate_receiver(delegate_ty, this_ref))
                    .flatten()
            })
        {
            if refined != delegate_ty && receiver_expectation != Some(refined) {
                return DelegateGetValueAttempt::RetryWithReceiver(refined);
            }
        }
        if provide_target.is_none() {
            let refined = set_value.as_ref().and_then(|(set_value, _)| {
                refinable_applied_receiver(delegate_ty, set_value.applied_receiver())
            });
            let refined = refined.or_else(|| {
                self.unbound_call_result_signature(delegate)
                    .is_some()
                    .then_some(set_value_stored)
                    .flatten()
                    .filter(|stored| *stored != delegate_ty)
            });
            if let Some(refined) = refined.filter(|refined| receiver_expectation != Some(*refined))
            {
                return DelegateGetValueAttempt::RetryWithReceiver(refined);
            }
        }
        let ret = target.ret();
        if let Some(expected) = expected_property.filter(|expected| *expected != Ty::Error) {
            let convention_receiver = target.receiver_constrained_by_result(expected);
            let delegate_receiver = match (&provide_target, convention_receiver) {
                (Some(provide), Some(stored)) => provide.receiver_constrained_by_result(stored),
                (None, constrained) => constrained,
                (Some(_), None) => None,
            };
            if let Some(refined) = delegate_receiver
                .and_then(|constraint| {
                    self.resolver()
                        .apply_raw_receiver_constraint(delegate_ty, constraint)
                })
                .map(|receiver| self.refine_delegate_receiver_to_bounds(receiver))
                .filter(|receiver| *receiver != delegate_ty)
            {
                if receiver_expectation != Some(refined) {
                    return DelegateGetValueAttempt::RetryWithReceiver(refined);
                }
            }
            let refined = refined_delegate_ty(
                ret,
                expected,
                delegate_ty,
                self.unbound_call_result_signature(delegate).as_deref(),
            )
            .unwrap_or(delegate_ty);
            let refined = match refined.kind() {
                TyKind::Obj(name, arguments) if arguments.contains(&ret) => Ty::obj_args_name(
                    name,
                    &arguments
                        .iter()
                        .map(|argument| {
                            if *argument == ret {
                                expected
                            } else {
                                *argument
                            }
                        })
                        .collect::<Vec<_>>(),
                ),
                _ => refined,
            };
            let refined = self.refine_delegate_receiver_to_bounds(refined);
            crate::trace_compiler!(
                "fir",
                "refine delegate from getValue result delegate={delegate:?} ret={ret:?} expected={expected:?} receiver={delegate_ty:?} refined={refined:?}",
            );
            // `getValue`'s result only has to be a subtype of the property's type. A read-only
            // delegate whose result already is one keeps the type its own call fixed (an argument
            // inferred only as `Nothing` is still open to the expectation): equating its
            // type arguments with the property type would contradict an invariant argument
            // (`val p: String? by argument().help("..")` over a `String` delegate).
            let result_is_subtype = !site.is_var
                && ret.non_null() != Ty::Nothing
                && self.receiver_is_assignable(ret, expected);
            if !result_is_subtype && refined != delegate_ty && receiver_expectation != Some(refined)
            {
                return DelegateGetValueAttempt::RetryWithReceiver(refined);
            }
        }
        crate::trace_compiler!(
            "fir",
            "selected delegate getValue delegate={delegate:?} receiver={stored_ty:?} target={target:?}",
        );
        if let Some(provide_target) = provide_target {
            self.mark_delegate_dispatch_used(scope, delegate, &provide_target);
            self.delegate_provide_targets
                .insert(delegate, *provide_target);
        }
        if ret.is_platform_nullable()
            && expected_property
                .is_some_and(super::platform_value_narrowing::expected_type_rejects_null)
        {
            target.mark_platform_result_checked();
        }
        self.mark_delegate_dispatch_used(scope, delegate, &target);
        self.delegate_getvalue_targets.insert(delegate, *target);
        DelegateGetValueAttempt::Complete(Some(ret))
    }

    /// A delegated-result constraint can expose a nullable result around a non-null classifier
    /// variable (`getValue(): T?`, `T : Any`). A provisional unconstrained constructor probe may
    /// have completed that variable as `Any?`; replacing it with the whole expected nullable result
    /// would preserve the same bound violation. Normalize only that nullable shell against the
    /// declaration's actual upper bound, then let the authoritative expected constructor check
    /// validate every source argument again.
    fn refine_delegate_receiver_to_bounds(&self, receiver: Ty) -> Ty {
        let TyKind::Obj(owner, arguments) = receiver.kind() else {
            return receiver;
        };
        let Some(class) = self.resolved_type_name(owner) else {
            return receiver;
        };
        let mut refined = arguments.to_vec();
        let mut bindings = HashMap::default();
        for (index, formal) in class.type_params().iter().enumerate() {
            let Some(argument) = refined.get(index).copied() else {
                break;
            };
            let bound = class
                .type_param_bounds()
                .get(index)
                .and_then(|bounds| bounds.first())
                .copied()
                .filter(|bound| *bound != Ty::Error)
                .map(|bound| crate::symbol_resolver::ty_subst_keep_unbound(bound, &bindings));
            let argument = match bound {
                Some(bound)
                    if argument.is_nullable()
                        && !self.receiver_is_assignable(argument, bound)
                        && self.receiver_is_assignable(argument.non_null(), bound) =>
                {
                    argument.non_null()
                }
                _ => argument,
            };
            refined[index] = argument;
            bindings.insert(formal.clone(), argument);
        }
        Ty::obj_args_name(owner, &refined)
    }

    pub(super) fn record_delegate_setvalue(
        &mut self,
        scope: &CheckerScope<'_>,
        delegate: ExprId,
        _delegate_ty: Ty,
        this_ref: Ty,
        property_ty: Ty,
        site: DelegateConventionSite,
    ) -> Option<()> {
        let mut site = site;
        self.note_failed_property_syntax(scope, &mut site, property_ty.mentions_error());
        let delegate_ty = self.expr_types[delegate.0 as usize];
        crate::trace_compiler!(
            "fir",
            "resolve delegate setValue delegate={delegate:?} receiver={delegate_ty:?} this_ref={this_ref:?} property={property_ty:?}",
        );
        let Some(kproperty) = delegate_property_reference_type(&self.resolver()) else {
            self.report_delegate_convention_failure(
                site,
                delegate_ty,
                "setValue",
                this_ref,
                Some(property_ty),
                Some(property_ty),
            );
            return None;
        };
        let stored_ty = match self.delegate_provide_targets.get(&delegate) {
            Some(target) => target.ret(),
            None => delegate_ty,
        };
        let target = match self.select_delegate_operator(
            scope,
            delegate,
            stored_ty,
            "setValue",
            &[this_ref, kproperty, property_ty],
            None,
        ) {
            DelegateOperatorSelection::Selected(target) => target,
            DelegateOperatorSelection::None => {
                self.report_delegate_convention_failure(
                    site,
                    stored_ty,
                    "setValue",
                    this_ref,
                    Some(property_ty),
                    Some(property_ty),
                );
                return None;
            }
            DelegateOperatorSelection::Failure(failure) => {
                self.report_delegate_operator_failure(
                    &DelegateConventionQuery {
                        site,
                        delegate_ty: stored_ty,
                        name: "setValue",
                        this_ref,
                        property: Some(property_ty),
                        value: Some(property_ty),
                    },
                    failure,
                );
                return None;
            }
        };
        crate::trace_compiler!("fir", "selected delegate setValue target={target:?}");
        self.mark_delegate_dispatch_used(scope, delegate, &target);
        self.delegate_setvalue_targets.insert(delegate, *target);
        Some(())
    }

    /// A committed convention reads its dispatch receiver even though the source has no
    /// receiver expression. Record the demand without replacing the delegate expression's own
    /// selected call. Provisional receiver-inference attempts do not publish a demand.
    fn mark_delegate_dispatch_used(
        &mut self,
        scope: &CheckerScope<'_>,
        delegate: ExprId,
        target: &DelegateGetValueTarget,
    ) {
        let DelegateGetValueTarget::MemberExtension {
            dispatch_receiver, ..
        } = target
        else {
            return;
        };
        if dispatch_receiver.singleton.is_some() {
            return;
        }
        if let Some(receiver) = self
            .implicit_receivers(scope)
            .into_iter()
            .find(|receiver| receiver.receiver_depth == dispatch_receiver.receiver_depth)
        {
            self.mark_extension_receiver_used(delegate, receiver);
        }
    }

    fn select_delegate_operator(
        &mut self,
        scope: &CheckerScope<'_>,
        delegate: ExprId,
        delegate_ty: Ty,
        name: &str,
        args: &[Ty],
        expected_result: Option<Ty>,
    ) -> DelegateOperatorSelection {
        let optional = name == DELEGATE_CONVENTION_NAMES[2];
        let callables = self.resolver().receiver_callables(delegate_ty, name);
        let call_args = args
            .iter()
            .copied()
            .map(CallArgKind::Typed)
            .collect::<Vec<_>>();
        let select_kind = |kind| {
            // Context parameters exclude a candidate here for the same reason as in
            // `select_delegate_operator`: the generated accessor has no scope to fill one from.
            let diagnostic_candidates = callables
                .functions()
                .iter()
                .filter(|candidate| candidate.kind == kind)
                .cloned()
                .collect::<Vec<_>>();
            let overloads = diagnostic_candidates
                .iter()
                .filter(|candidate| {
                    is_usable_delegate_convention(candidate.flags.operator, candidate.context_count)
                })
                .cloned()
                .collect::<Vec<_>>();
            let callables =
                crate::libraries::Callables::Functions(crate::libraries::FunctionSet { overloads });
            match self
                .resolver()
                .select_receiver_function_with_applied_receiver_tracking(
                    delegate_ty,
                    name,
                    crate::symbol_resolver::FamilyArguments::Shared(&call_args),
                    &[],
                    &callables,
                    expected_result,
                ) {
                crate::symbol_resolver::ReceiverFunctionSelection::Selected(selected) => {
                    OrdinaryDelegateSelection::Selected(
                        selected.function,
                        selected.ret,
                        selected.applied_receiver,
                        Box::new(selected.bindings),
                    )
                }
                crate::symbol_resolver::ReceiverFunctionSelection::None => {
                    OrdinaryDelegateSelection::None(diagnostic_candidates)
                }
                crate::symbol_resolver::ReceiverFunctionSelection::Ambiguous(candidates) => {
                    OrdinaryDelegateSelection::Ambiguous(candidates)
                }
            }
        };
        let selected = match select_kind(crate::libraries::FnKind::Member) {
            OrdinaryDelegateSelection::Selected(selected, ret, applied_receiver, bindings) => {
                (selected, ret, applied_receiver, bindings)
            }
            OrdinaryDelegateSelection::Ambiguous(candidates) => {
                return if optional {
                    DelegateOperatorSelection::None
                } else {
                    DelegateOperatorSelection::Failure(DelegateOperatorFailure::AmbiguousOrdinary(
                        candidates,
                    ))
                };
            }
            OrdinaryDelegateSelection::None(members) => {
                let syntax = vec![delegate; args.len()];
                let receivers = member_extension_selection::ordinary_dispatch_first(
                    scope,
                    self.implicit_receivers(scope),
                );
                let member_extension = member_extension_function_with(
                    &self.fed_source(),
                    self,
                    &receivers,
                    MemberExtensionProbes {
                        body_local: Some(&self.checked_local_methods),
                        explicit_context_arguments: self.file.language.explicit_context_arguments,
                        deferred_type_variables: &self.active_postponed_type_variables(),
                        select_context_arguments: &|parameters| {
                            self.select_context_arguments_with_types(scope, parameters)
                        },
                        is_spread_arg: &|_| false,
                        unit_coerced_lambda: &|_, _, _| None,
                        score_candidate: &|params, call_sig, slots| {
                            let mapped = call_argument_parameter_indices(
                                slots.args.len(),
                                params.len(),
                                slots.arg_names,
                                slots.trailing_lambda,
                                call_sig,
                            )?;
                            let mut score = 0;
                            for (source, parameter) in mapped.into_iter().enumerate() {
                                let expected = *params.get(parameter)?;
                                let actual = *args.get(source)?;
                                if !call_sig.parameter_admits(parameter, expected, actual) {
                                    return None;
                                }
                                score += self.member_argument_score(None, expected, actual)?;
                            }
                            Some(CallCandidateScore {
                                rank: (score, std::cmp::Reverse(0), !call_sig.vararg),
                                sam_signatures: vec![None; slots.args.len()],
                                lambda_result_fits: true,
                                unreachable_result: false,
                                context_name_unresolved: false,
                                discards_reference_result: false,
                            })
                        },
                    },
                    MemberExtensionFunctionCall {
                        extension_receiver: delegate_ty,
                        result_constraint: CallResultConstraint::direct(expected_result),
                        name,
                        args: &syntax,
                        arg_tys: args,
                        arg_names: None,
                        explicit_type_args: &[],
                        trailing_lambda: false,
                        inference_bindings: None,
                    },
                    MemberExtensionSelection::DelegateConventions,
                );
                let (member_extension, excluded) = match member_extension {
                    MemberExtensionFunctionSelection::Selected(selected) => {
                        (Some(selected), Vec::new())
                    }
                    MemberExtensionFunctionSelection::None(rejections) => {
                        (None, rejections.convention_candidates)
                    }
                    MemberExtensionFunctionSelection::Ambiguous(candidates) => {
                        return if optional {
                            DelegateOperatorSelection::None
                        } else {
                            DelegateOperatorSelection::Failure(
                                DelegateOperatorFailure::AmbiguousMemberExtensions(candidates),
                            )
                        };
                    }
                };
                if let Some(mut selected) = member_extension {
                    if !self.callable_accessible(
                        selected.visibility,
                        selected.owner,
                        selected.external_identity,
                    ) {
                        return DelegateOperatorSelection::None;
                    }
                    self.settle_member_extension_result(scope, &mut selected, self.span(delegate));
                    let interface = self
                        .resolver()
                        .classifier(selected.owner)
                        .is_some_and(|shape| shape.is_interface());
                    // The DECLARED value parameters, un-erased: the current-module declaration's own
                    // signature where there is one, otherwise the callable's generic signature. Never
                    // `physical_params`, which is already a target's erasure of this.
                    // Capture discovery rechecks the file with no resolved index. The declared
                    // shape lives on that index; the candidate's generic signature is what this
                    // pass can see. A missing shape while the index is present stays the invariant.
                    let declared_params = match selected.stable_declaration {
                        Some(declaration)
                            if self.resolved_index.is_some()
                                && !self.has_deferred_local_header(Some(declaration)) =>
                        {
                            self.stable_callable_declared_shape(declaration)
                                .map(|(_, parameters, _)| parameters)
                                .expect(
                                    "a selected source delegate convention must retain its shape",
                                )
                        }
                        _ => selected.declared_params.clone(),
                    };
                    let Some(dispatch_receiver_role) = self.captured_receiver(
                        scope,
                        selected.dispatch_receiver.identity,
                        selected.dispatch_receiver.extension_receiver,
                        selected
                            .dispatch_receiver
                            .class_receiver
                            .then_some(selected.dispatch_receiver.declared_ty),
                    ) else {
                        return DelegateOperatorSelection::None;
                    };
                    return DelegateOperatorSelection::Selected(Box::new(
                        DelegateGetValueTarget::MemberExtension {
                            stable_declaration: selected.stable_declaration,
                            external_identity: selected.external_identity,
                            external_default_provider: selected.external_default_provider,
                            owner: selected.owner,
                            name: selected.physical_name,
                            extension_receiver: selected.extension_receiver,
                            dispatch_receiver: self
                                .implicit_receiver_selection(selected.dispatch_receiver),
                            dispatch_receiver_role,
                            dispatch_declaration: scope
                                .implicit_receiver_role(selected.dispatch_receiver.identity),
                            context_count: selected.context_count,
                            params: selected.params,
                            ret: selected.ret,
                            physical_params: selected.physical_params,
                            physical_ret: selected.physical_ret,
                            inline: selected.inline,
                            inline_modifiers: selected.call_sig.inline_modifiers.into_boxed_slice(),
                            inline_body_plan: selected.inline_body_plan,
                            suspend: selected.suspend,
                            generic_sig: selected.generic_sig,
                            declared_params,
                            declared_ret: selected.declared_ret,
                            interface,
                            platform_result_checked: false,
                        },
                    ));
                }
                match select_kind(crate::libraries::FnKind::Extension) {
                    OrdinaryDelegateSelection::Selected(
                        selected,
                        ret,
                        applied_receiver,
                        bindings,
                    ) => (selected, ret, applied_receiver, bindings),
                    OrdinaryDelegateSelection::None(extensions) => {
                        let families = DelegateConventionFamilies {
                            members,
                            member_extensions: excluded,
                            extensions,
                        };
                        return if optional || families.is_empty() {
                            DelegateOperatorSelection::None
                        } else {
                            DelegateOperatorSelection::Failure(
                                DelegateOperatorFailure::InapplicableCandidates(families),
                            )
                        };
                    }
                    OrdinaryDelegateSelection::Ambiguous(candidates) => {
                        return if optional {
                            DelegateOperatorSelection::None
                        } else {
                            DelegateOperatorSelection::Failure(
                                DelegateOperatorFailure::AmbiguousOrdinary(candidates),
                            )
                        };
                    }
                }
            }
        };
        let (selected, ret, applied_receiver, bindings) = selected;
        // Same scratch-pass rule as the member-extension arm above: no resolved index means
        // the candidate's own signature, not a lookup that cannot succeed.
        let (declared_receiver, declared_params, declared_ret) = match selected.stable_declaration {
            Some(declaration)
                if self.resolved_index.is_some()
                    && !self.has_deferred_local_header(Some(declaration)) =>
            {
                self.stable_callable_declared_shape(declaration)
                    .expect("a selected source delegate convention must retain its shape")
            }
            _ => {
                let receiver = match selected.semantic_receiver() {
                    Some(receiver) => receiver,
                    None => delegate_ty,
                };
                (
                    receiver,
                    selected.semantic_signature().params.clone(),
                    selected.semantic_signature().ret,
                )
            }
        };
        if selected.is_extension() {
            let stable_declaration = selected.stable_declaration;
            let semantic = selected.semantic_signature();
            let has_return_only_formal = semantic.formals.iter().any(|formal| {
                let formal = std::slice::from_ref(formal);
                crate::types::ty_mentions_param(semantic.ret, formal)
                    && !semantic
                        .receiver
                        .is_some_and(|receiver| crate::types::ty_mentions_param(receiver, formal))
                    && !semantic
                        .params
                        .iter()
                        .any(|param| crate::types::ty_mentions_param(*param, formal))
            });
            return match self
                .resolver()
                .build_extension_callable(name, delegate_ty, args, &[], &selected)
                .map(Box::new)
                .map(|mut callable| {
                    if has_return_only_formal {
                        callable.ret = ret;
                    }
                    DelegateGetValueTarget::Extension {
                        callable,
                        stable_declaration,
                        applied_receiver,
                        bindings: *bindings,
                        platform_result_checked: false,
                    }
                }) {
                Some(target) => DelegateOperatorSelection::Selected(Box::new(target)),
                None => DelegateOperatorSelection::None,
            };
        }
        let Some(internal) = delegate_ty.obj_internal() else {
            return DelegateOperatorSelection::None;
        };
        let generic_sig = selected.generic_sig.clone().map(Box::new);
        let inline_modifiers = selected
            .call_sig
            .inline_modifiers
            .clone()
            .into_boxed_slice();
        let reified_type_parameter_ordinals = selected
            .call_sig
            .reified_type_parameter_ordinals
            .clone()
            .into_boxed_slice();
        let inline = selected.callable.inline;
        let inline_body_plan = selected.callable.inline_body_plan.clone();
        let suspend = selected.callable.suspend;
        let callable_declared_ret = selected.callable.declared_ret;
        let overridden_declarations = selected.callable.overridden_declarations.clone();
        let overridden_results = selected.callable.overridden_results.clone();
        let resolved =
            self.resolver()
                .materialize_member_function(delegate_ty, &call_args, &[], *selected);
        let owner = match resolved.member.owner {
            Some(owner) => owner,
            None => internal,
        };
        let interface = resolved.member.is_interface()
            || self
                .resolver()
                .classifier(owner)
                .is_some_and(|classifier| classifier.is_interface());
        DelegateOperatorSelection::Selected(Box::new(DelegateGetValueTarget::Member {
            applied_receiver,
            declared_receiver,
            declared_params,
            declared_ret,
            stable_declaration: resolved.member.stable_declaration,
            external_identity: resolved.member.external_identity,
            external_default_provider: resolved.member.external_default_provider,
            owner,
            name: match &resolved.member.physical_name {
                Some(name) => name.clone(),
                None => resolved.member.name.clone(),
            },
            params: resolved.member.params,
            ret,
            physical_params: resolved.physical_params,
            physical_ret: resolved.member.physical_ret,
            descriptor: resolved.member.descriptor,
            interface,
            bindings: *bindings,
            generic_sig,
            reified_type_parameter_ordinals,
            inline,
            inline_modifiers,
            inline_body_plan,
            suspend,
            callable_declared_ret,
            overridden_declarations,
            overridden_results,
            platform_result_checked: false,
        }))
    }

    /// The DECLARED shape of a current-module convention: its extension receiver or dispatch
    /// owner, value parameters, and result, all as declared — type parameters stay type parameters.
    ///
    /// This is deliberately not `physical_params`/`physical_ret`, which are the ABI slots after
    /// erasure. A consumer that needs to know a value crosses into a `T` slot must be told `T`;
    /// what `T` costs physically is the target's answer, and a different target gives a different
    /// one.
    fn stable_callable_declared_shape(
        &self,
        declaration: crate::fir::DeclarationId,
    ) -> Option<(Ty, Vec<Ty>, Ty)> {
        let index = self.resolved_index?;
        let callable = index.callable_for_declaration(declaration)?;
        let receiver = match callable.shape.extension_receiver {
            Some(receiver) => receiver.get(),
            None => {
                let owner = index.declaration_anchor(declaration)?.owner?;
                let classifier = index.classifier_header(owner)?.classifier;
                let arguments = index
                    .classifier_type_arguments(owner)?
                    .iter()
                    .map(|parameter| {
                        let header = index.type_parameter_header(*parameter)?;
                        let name = index.type_parameter_semantic_name(*parameter)?;
                        let bound = match header.bounds.first() {
                            Some(bound) => bound.ty.get(),
                            None => Ty::nullable(Ty::obj("kotlin/Any")),
                        };
                        Some(Ty::ty_param(name, bound))
                    })
                    .collect::<Option<Vec<_>>>()?;
                Ty::obj_args_name(classifier, &arguments)
            }
        };
        let signature = index.signature(declaration)?;
        let parameters = signature
            .parameters
            .iter()
            .map(|parameter| parameter.get())
            .collect::<Vec<_>>();
        let result = signature.result.get();
        Some((receiver, parameters, result))
    }
}

#[cfg(test)]
mod selection_sizes {
    use std::mem::size_of;

    /// Every delegate-convention rung returns one of these by value. Boxing the selected callable
    /// keeps each selection a few words.
    ///
    /// Exact sizes, not an upper bound: a regression here is a field silently moving back inline,
    /// and a loose bound would not catch it. Update the numbers deliberately if a payload changes.
    #[test]
    fn delegate_selections_carry_a_pointer_to_their_callable() {
        assert_eq!(size_of::<super::DelegateOperatorSelection>(), 72);
        assert_eq!(size_of::<super::OrdinaryDelegateSelection>(), 32);
        assert_eq!(size_of::<super::DelegateConventionSelection>(), 32);
    }
}

#[cfg(test)]
mod tests {
    use crate::ast::{Expr, ExprId};
    use crate::diag::DiagSink;
    use crate::frontend::PlatformProvider;
    use crate::libraries::EmptySymbolSource;
    use crate::types::Ty;

    #[test]
    fn setvalue_refines_return_only_provide_delegate_and_explicit_delegate_call() {
        let kproperty_stub = "\
package kotlin.reflect
interface KProperty<out V>
";
        let main = "\
import kotlin.reflect.KProperty
class Delegate<T>(val data: T)
operator fun Delegate<*>.getValue(receiver: Any?, p: KProperty<*>): String = \"OK\"
operator fun <T> Delegate<T>.setValue(receiver: Any?, p: KProperty<*>, value: T) {}
operator fun <T> String.provideDelegate(receiver: Any?, p: Any): Delegate<T> = Delegate(this as T)
var test3: String by \"OK3\"
var test4: String by \"OK4\".provideDelegate(null, \"\")
";
        let mut diagnostics = DiagSink::new();
        let analysis = crate::frontend::analyze_source_set(
            &[kproperty_stub, main],
            PlatformProvider::jvm(Box::new(EmptySymbolSource)),
            &mut diagnostics,
        );
        assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
        let file = &analysis.files[1];
        let info = analysis.types[1].as_ref().expect("checked main TypeInfo");

        let ok3 = file
            .expr_arena
            .iter()
            .enumerate()
            .find_map(|(index, expr)| {
                matches!(expr, Expr::StringLit(s) if s.as_str() == Some("OK3"))
                    .then_some(ExprId(index as u32))
            })
            .expect("OK3 delegate");
        let provide_target = info.delegate_provide(ok3).expect("provideDelegate target");
        assert!(
            provide_target.unbound_own_type_parameters().is_empty(),
            "expected all provideDelegate type parameters to be bound, got {provide_target:?}"
        );
        assert_eq!(
            provide_target.ret(),
            Ty::obj_args("Delegate", &[Ty::String])
        );

        let test4_call = file
            .expr_arena
            .iter()
            .enumerate()
            .find_map(|(index, expr)| {
                matches!(
                    expr,
                    Expr::Call { callee, .. }
                        if matches!(file.expr(*callee), Expr::Member { name, .. } if name == "provideDelegate")
                )
                .then_some(ExprId(index as u32))
            })
            .expect("explicit provideDelegate call");
        assert_eq!(
            info.selected_generic_calls
                .get(&test4_call)
                .map(|selected| selected.arguments()),
            Some([Some(Ty::String)].as_slice())
        );
    }
}
