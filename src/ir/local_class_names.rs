//! Backend-neutral local-class naming contracts retained by common IR.

mod reachable;

use crate::fx_hash::{HashMap, HashSet};

use crate::types::{Ty, TyKind, TypeName};

/// A lambda implementation split from a shared source implementation while remapping one
/// reachable inline expansion. The lowering that owns that expansion attaches its call-site
/// specialization record before a backend assigns any class identity.
pub(crate) struct DetachedLambdaImplementation {
    pub(crate) source: FunId,
    pub(crate) target: FunId,
    pub(crate) parent: Option<FunId>,
    pub(crate) order: ExprId,
    /// Whether the detached edge is still a lambda value that may materialize as a class. A direct
    /// call to a consumed implementation is specialized for ownership/signature purposes but must
    /// not consume a class ordinal merely because it retains the source lambda identity.
    pub(crate) class_site: bool,
}

use super::{
    Callee, ClassId, EnclosingDeclaration, ExprId, FunId, IrCallableReferenceTarget,
    IrCheckedArgument, IrCheckedOperation, IrCheckedSubstitution, IrExpr,
};

/// The classifier that lexically owns a local classifier's executable context.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrLocalClassOwner {
    /// A classifier realized in this IR file.
    Class(ClassId),
    /// A classifier declared outside executable code in another source, reached when this file
    /// realizes an inline payload's local classifier. Its identity is already its physical name.
    External(TypeName),
}

/// A source classifier's original declaration context, retained when an inline copy changes its
/// current executable enclosure. Targets decide how these source roles affect representation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrClassDeclarationContext {
    TopLevel,
    Member,
    Executable,
    ClassInitializer { owner: TypeName },
}

/// What starts a local classifier's name when no classifier lexically owns it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrLocalClassNameRoot {
    /// A source file of this module: its facade on a target with facade classes, its package on
    /// one without. An inline payload classifier keeps its declaring source's root, not the file
    /// that realizes the payload.
    Source(super::IrModuleSource),
    /// A dependency's file in `package`, whose body a dependency lowering realizes. It is no
    /// source file of this module and has no facade here: the name starts in its package.
    Dependency { package: TypeName },
}

impl IrLocalClassNameRoot {
    /// The package the name is declared in.
    pub fn package(&self) -> TypeName {
        match self {
            Self::Source(source) => source.package,
            Self::Dependency { package } => *package,
        }
    }

    fn package_mut(&mut self) -> &mut TypeName {
        match self {
            Self::Source(source) => &mut source.package,
            Self::Dependency { package } => package,
        }
    }

    /// The classifier the name starts in on a target with facade classes: `facade` of a source
    /// file, and a dependency file's package, which has none.
    pub fn facade(&self, facade: impl Fn(super::IrModuleSource) -> TypeName) -> TypeName {
        match self {
            Self::Source(source) => facade(*source),
            Self::Dependency { package } => *package,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IrLocalClassNameProvenance {
    /// What roots the name when there is no lexical owner.
    pub source: IrLocalClassNameRoot,
    /// Exact source classifier that lexically owns this executable context, or the file facade.
    pub lexical_owner: Option<IrLocalClassOwner>,
    /// Source declaration identities below the owner (callable/property/local/class names).
    pub segments: Box<[String]>,
    /// Shared generated-artifact position for an unnamed classifier.
    pub ordinal: Option<u32>,
    /// The declarations the classifier is nested in below `lexical_owner`, outermost first.
    pub parents: Box<[EnclosingDeclaration]>,
}

impl IrLocalClassNameProvenance {
    /// The position a delegated member property reserves for the property reference its delegate
    /// is passed, the first of the property's chain. kotlinc names that reference in the member
    /// initializer.
    pub(crate) fn delegate_reference(
        source: super::IrModuleSource,
        class: super::ClassId,
        property: &str,
    ) -> Self {
        Self {
            source: IrLocalClassNameRoot::Source(source),
            lexical_owner: Some(IrLocalClassOwner::Class(class)),
            segments: Box::new([property.to_owned()]),
            ordinal: Some(1),
            parents: Box::new([EnclosingDeclaration::MemberInitializer]),
        }
    }
}

impl crate::ir::IrFile {
    /// Returns the next 1-based local-class-name ordinal for a generated local/lambda class under
    /// `source`, `lexical_owner`, and `segments`.
    pub(crate) fn next_local_class_name_ordinal(
        &self,
        source: IrLocalClassNameRoot,
        lexical_owner: Option<IrLocalClassOwner>,
        segments: &[String],
    ) -> u32 {
        self.lambda_origins
            .values()
            .filter_map(|origin| origin.class_provenance.as_ref())
            .chain(self.local_class_name_provenance.values())
            .chain(self.callable_reference_provenance.values())
            .filter(|provenance| {
                provenance.source == source
                    && provenance.lexical_owner == lexical_owner
                    && provenance.segments.as_ref() == segments
            })
            .filter_map(|provenance| provenance.ordinal)
            .max()
            .map_or(1, |max| max.saturating_add(1))
    }
}

/// Appends `.parent` segments and the class's own `.name` (or `.<no name provided>`)
/// to `path`.
pub fn push_declaration_tail(
    path: &mut String,
    provenance: &IrLocalClassNameProvenance,
    parents: &[EnclosingDeclaration],
) {
    for parent in parents {
        path.push('.');
        push_declaration_name(path, parent);
    }
    path.push('.');
    match provenance.ordinal {
        Some(_) => path.push_str("<no name provided>"),
        None => path.push_str(
            provenance
                .segments
                .last()
                .expect("a named local class carries its source name"),
        ),
    }
}

/// Resolves the dotted lexical-owner prefix of a local classifier, delegating same-file class
/// owners to `class_owner` so callers share the external-owner and package prefix rules while
/// keeping their own per-owner name representation.
pub fn local_class_owner_prefix(
    provenance: &IrLocalClassNameProvenance,
    class_owner: impl FnOnce(ClassId) -> Option<String>,
) -> Option<String> {
    match provenance.lexical_owner {
        Some(IrLocalClassOwner::Class(owner)) => class_owner(owner),
        Some(IrLocalClassOwner::External(owner)) => Some(member_type_names(owner).0),
        None => {
            let package = provenance.source.package();
            Some(if package == TypeName::ROOT {
                String::new()
            } else {
                member_type_names(package).0
            })
        }
    }
}

/// The name kotlinc's IR gives an enclosing declaration: the JVM method a role lowers into
/// (`<init>`, `<clinit>`, `<get-x>`), `<anonymous>` for a source lambda, or the source name.
pub fn push_declaration_name(path: &mut String, declaration: &EnclosingDeclaration) {
    match declaration {
        EnclosingDeclaration::Function(name) | EnclosingDeclaration::EnumEntry(name) => {
            path.push_str(name)
        }
        EnclosingDeclaration::Getter(property) => {
            path.push_str("<get-");
            path.push_str(property);
            path.push('>');
        }
        EnclosingDeclaration::Setter(property) => {
            path.push_str("<set-");
            path.push_str(property);
            path.push('>');
        }
        EnclosingDeclaration::Lambda => path.push_str("<anonymous>"),
        EnclosingDeclaration::InstanceInitializer | EnclosingDeclaration::MemberInitializer => {
            path.push_str("<init>")
        }
        EnclosingDeclaration::StaticInitializer => path.push_str("<clinit>"),
    }
}

/// Returns `(qualified, simple)` dotted names for a member classifier or package path (`name`),
/// preserving `$` or `.` inside nested segments.
pub fn member_type_names(name: TypeName) -> (String, String) {
    let mut nested = Vec::new();
    let mut outer = name;
    while let Some(owner) = outer.nested_owner() {
        nested.push(
            outer
                .nested_segment_within(owner)
                .unwrap_or_else(|| outer.nested_segment_ref()),
        );
        outer = owner;
    }
    let simple = nested
        .first()
        .copied()
        .unwrap_or_else(|| outer.segment_ref())
        .to_string();
    // Boundary conversion: the package path is spelled with `/` in the name tree.
    let mut qualified = outer.render().replace('/', ".");
    for segment in nested.iter().rev() {
        qualified.push('.');
        qualified.push_str(segment);
    }
    (qualified, simple)
}

/// What a target erases an intersection of the given components to, when it names one.
pub type IntersectionCarrier<'a> = dyn Fn(&[Ty]) -> Option<Ty> + 'a;

/// The identities a backend-boundary rewrite replaces throughout common IR: semantic classifier
/// identities become target physical ones, and a type-parameter occurrence takes the carrier bound
/// its target selected from the declaration. Both maps are exact and declaration-produced.
pub(crate) struct IdentityRemap<'a> {
    classifiers: &'a HashMap<TypeName, TypeName>,
    actualizing_expects: bool,
    /// Semantic type-parameter identity -> the bound its occurrences carry.
    carriers: &'a HashMap<String, Ty>,
    /// The carrier a target erases an intersection of these components to, when its own
    /// approximation does not already name one.
    intersections: Option<&'a IntersectionCarrier<'a>>,
}

impl<'a> IdentityRemap<'a> {
    pub(crate) fn classifiers(classifiers: &'a HashMap<TypeName, TypeName>) -> Self {
        static NO_CARRIERS: std::sync::OnceLock<HashMap<String, Ty>> = std::sync::OnceLock::new();
        Self {
            classifiers,
            actualizing_expects: false,
            carriers: NO_CARRIERS.get_or_init(HashMap::default),
            intersections: None,
        }
    }

    pub(crate) fn classifier(&self, classifier: TypeName) -> TypeName {
        remapped_name(classifier, self)
    }

    fn carriers(carriers: &'a HashMap<String, Ty>) -> Self {
        static NO_CLASSIFIERS: std::sync::OnceLock<HashMap<TypeName, TypeName>> =
            std::sync::OnceLock::new();
        Self {
            classifiers: NO_CLASSIFIERS.get_or_init(HashMap::default),
            actualizing_expects: false,
            carriers,
            intersections: None,
        }
    }

    fn intersection_carriers(carrier: &'a IntersectionCarrier<'a>) -> Self {
        static NO_CLASSIFIERS: std::sync::OnceLock<HashMap<TypeName, TypeName>> =
            std::sync::OnceLock::new();
        static NO_CARRIERS: std::sync::OnceLock<HashMap<String, Ty>> = std::sync::OnceLock::new();
        Self {
            classifiers: NO_CLASSIFIERS.get_or_init(HashMap::default),
            actualizing_expects: false,
            carriers: NO_CARRIERS.get_or_init(HashMap::default),
            intersections: Some(carrier),
        }
    }

    pub(crate) fn is_identity(&self) -> bool {
        self.classifiers.is_empty() && self.carriers.is_empty() && self.intersections.is_none()
    }
}

fn remapped_name(mut value: TypeName, names: &IdentityRemap<'_>) -> TypeName {
    let names = names.classifiers;
    for _ in 0..names.len() {
        let Some(next) = names.get(&value).copied() else {
            return value;
        };
        if next == value {
            return value;
        }
        value = next;
    }
    assert!(
        !names.contains_key(&value),
        "classifier identity remap contains a cycle"
    );
    value
}

fn name(name: &mut TypeName, names: &IdentityRemap<'_>) {
    *name = remapped_name(*name, names);
}

/// A captured enclosing instance names its class by identity, which follows the class's rename.
fn captured_receiver(receiver: &mut super::IrCapturedReceiver, names: &IdentityRemap<'_>) {
    match receiver {
        super::IrCapturedReceiver::Enclosing { classifier, .. } => name(classifier, names),
        super::IrCapturedReceiver::Context { types, .. } => tys(types, names),
        super::IrCapturedReceiver::Callable { .. }
        | super::IrCapturedReceiver::Lambda(_)
        | super::IrCapturedReceiver::SuspendLambda(_) => {}
    }
}

pub(crate) fn ty(value: Ty, names: &IdentityRemap<'_>) -> Ty {
    match value.kind() {
        TyKind::Obj(classifier, arguments) => Ty::obj_args_name(
            remapped_name(classifier, names),
            &arguments
                .iter()
                .map(|argument| ty(*argument, names))
                .collect::<Vec<_>>(),
        ),
        TyKind::Fun(signature) => signature.with_components(
            signature
                .params
                .iter()
                .map(|parameter| ty(*parameter, names))
                .collect(),
            ty(signature.ret, names),
        ),
        TyKind::Nullable(inner) => Ty::nullable(ty(inner, names)),
        TyKind::PlatformNullable(inner) => Ty::platform_nullable(ty(inner, names)),
        TyKind::MutabilityFlexible(inner) => Ty::mutability_flexible(ty(inner, names)),
        TyKind::InProjection(inner) => Ty::in_projection(ty(inner, names)),
        TyKind::OutProjection(inner) => Ty::out_projection(ty(inner, names)),
        TyKind::StarProjection(inner) => Ty::star_projection(ty(inner, names)),
        TyKind::RawProjection(inner) => Ty::raw_projection(ty(inner, names)),
        TyKind::TyParam(parameter, bound) => match names.carriers.get(parameter.as_str()) {
            // The occurrence keeps its own nullability on the selected carrier.
            Some(&carrier) if bound.non_null() != bound => {
                Ty::ty_param(parameter.as_str(), Ty::nullable(carrier))
            }
            Some(&carrier) => Ty::ty_param(parameter.as_str(), carrier),
            None => Ty::ty_param(parameter.as_str(), ty(bound, names)),
        },
        TyKind::DefinitelyNotNull(inner) => Ty::from(TyKind::DefinitelyNotNull(ty(inner, names))),
        TyKind::Intersection(parts) => {
            let components = parts
                .iter()
                .map(|part| ty(*part, names))
                .collect::<Vec<_>>();
            let approximation = match parts.approximation() {
                Some(approximation) => Some(ty(approximation, names)),
                None => names.intersections.and_then(|carrier| carrier(&components)),
            };
            Ty::intersection_approximated_to(&components, approximation)
        }
        TyKind::Captured(..) => value,
        TyKind::Unit
        | TyKind::Null
        | TyKind::Nothing
        | TyKind::Error
        | TyKind::Pending
        | TyKind::Var(..) => value,
    }
}

fn tys(values: &mut [Ty], names: &IdentityRemap<'_>) {
    values
        .iter_mut()
        .for_each(|value| *value = ty(*value, names));
}

fn resolved_ty(value: &mut crate::fir::ResolvedTy, names: &IdentityRemap<'_>) {
    *value = crate::fir::ResolvedTy::new(ty(value.get(), names))
        .expect("renaming a resolved classifier preserves a publishable type");
}

fn reference_adaptation(
    adaptation: &mut crate::fir::FirReferenceAdaptation,
    names: &IdentityRemap<'_>,
) {
    adaptation
        .parameter_types
        .iter_mut()
        .for_each(|value| resolved_ty(value, names));
    resolved_ty(&mut adaptation.result_type, names);
}

fn runtime_function(function: &mut super::IrRuntimeFunction, names: &IdentityRemap<'_>) {
    tys(&mut function.parameters, names);
    function.result = ty(function.result, names);
}

fn progression_source(source: &mut super::IrProgressionSource, names: &IdentityRemap<'_>) {
    match source {
        super::IrProgressionSource::Step {
            nested,
            last_element,
            ..
        } => {
            progression_source(nested, names);
            runtime_function(last_element, names);
        }
        super::IrProgressionSource::Reversed(nested) => progression_source(nested, names),
        super::IrProgressionSource::Value {
            stepped: Some(stepped),
            ..
        } => progression_source(stepped, names),
        super::IrProgressionSource::Literal { .. }
        | super::IrProgressionSource::Value { .. }
        | super::IrProgressionSource::Indices { .. } => {}
    }
}

fn checked_arguments(values: &mut [IrCheckedArgument], names: &IdentityRemap<'_>) {
    for argument in values {
        if let IrCheckedArgument::Vararg { array_type, .. } = argument {
            *array_type = ty(*array_type, names);
        }
    }
}

fn inline_accessor_splice(
    splice: &mut Option<Box<crate::fir::FirInlineAccessorSplice>>,
    names: &IdentityRemap<'_>,
) {
    if let Some(splice) = splice {
        for substitution in &mut splice.substitutions {
            resolved_ty(&mut substitution.value, names);
        }
    }
}

fn property_target(target: &mut crate::fir::FirPropertyTarget, names: &IdentityRemap<'_>) {
    match target {
        crate::fir::FirPropertyTarget::Module { inline_splice, .. } => {
            inline_accessor_splice(inline_splice, names);
        }
        crate::fir::FirPropertyTarget::External {
            receiver,
            parameters,
            result,
            dispatch,
            ..
        } => {
            if let Some(receiver) = receiver {
                resolved_ty(receiver, names);
            }
            for parameter in parameters {
                resolved_ty(parameter, names);
            }
            resolved_ty(result, names);
            if let crate::fir::FirPropertyDispatch::Super { owner, .. } = dispatch {
                name(owner, names);
            }
        }
    }
}

fn property_reference_target(
    target: &mut crate::fir::FirPropertyReferenceTarget,
    names: &IdentityRemap<'_>,
) {
    match target {
        crate::fir::FirPropertyReferenceTarget::Module(_) => {}
        crate::fir::FirPropertyReferenceTarget::SpecializedModule {
            reflection_owner,
            receiver,
            property_type,
            declared_receiver,
            declared_property_type,
            getter_inline_splice,
            ..
        } => {
            if let Some(owner) = reflection_owner {
                name(owner, names);
            }
            if let Some(receiver) = receiver {
                resolved_ty(receiver, names);
            }
            resolved_ty(property_type, names);
            if let Some(receiver) = declared_receiver {
                resolved_ty(receiver, names);
            }
            resolved_ty(declared_property_type, names);
            inline_accessor_splice(getter_inline_splice, names);
        }
        crate::fir::FirPropertyReferenceTarget::Classifier {
            owner,
            property_type,
            ..
        } => {
            name(owner, names);
            resolved_ty(property_type, names);
        }
        crate::fir::FirPropertyReferenceTarget::Emitted {
            reflection_owner,
            property_type,
            ..
        } => {
            if let Some(owner) = reflection_owner {
                resolved_ty(owner, names);
            }
            resolved_ty(property_type, names);
        }
        crate::fir::FirPropertyReferenceTarget::External {
            reflection_owner,
            getter,
            setter,
            property_type,
            setter_substitutions,
            ..
        } => {
            if let Some(owner) = reflection_owner {
                resolved_ty(owner, names);
            }
            property_target(getter, names);
            if let Some(setter) = setter {
                property_target(setter, names);
            }
            resolved_ty(property_type, names);
            for substitution in setter_substitutions.iter_mut() {
                resolved_ty(&mut substitution.value, names);
                resolved_ty(&mut substitution.reified_runtime, names);
                for bound in substitution.additional_bounds.iter_mut() {
                    resolved_ty(bound, names);
                }
            }
        }
    }
}

fn checked_operation(operation: &mut IrCheckedOperation, names: &IdentityRemap<'_>) {
    let substitutions = match operation {
        IrCheckedOperation::Call {
            arguments,
            substitutions,
            ..
        } => {
            checked_arguments(arguments, names);
            substitutions
        }
        IrCheckedOperation::PropertyRead { substitutions, .. }
        | IrCheckedOperation::PropertyWrite { substitutions, .. } => substitutions,
        IrCheckedOperation::ConstructorDelegation {
            target,
            outer_parameter,
            capture_arguments,
            arguments,
            substitutions,
            ..
        } => {
            if let super::IrCheckedConstructorTarget::External {
                classifier,
                parameters,
                declared_parameters,
                ..
            } = target
            {
                name(classifier, names);
                tys(parameters, names);
                tys(declared_parameters, names);
            }
            if let Some(outer) = outer_parameter {
                *outer = ty(*outer, names);
            }
            for (_, capture) in capture_arguments.iter_mut().flatten() {
                *capture = ty(*capture, names);
            }
            checked_arguments(arguments, names);
            substitutions
        }
        IrCheckedOperation::StaticCStructEntry {
            parameters,
            result,
            function_result,
            ..
        } => {
            tys(parameters, names);
            *result = ty(*result, names);
            *function_result = ty(*function_result, names);
            return;
        }
        IrCheckedOperation::ForeignStructCall {
            parameters, result, ..
        }
        | IrCheckedOperation::IndirectCCall {
            parameters, result, ..
        } => {
            tys(parameters, names);
            *result = ty(*result, names);
            return;
        }
        IrCheckedOperation::ExternalPropertyRead {
            dispatch,
            parameters,
            result,
            substitutions,
            source_receiver,
            ..
        }
        | IrCheckedOperation::ExternalPropertyWrite {
            dispatch,
            parameters,
            result,
            substitutions,
            source_receiver,
            ..
        } => {
            if let super::IrPropertyDispatch::Super { owner, .. } = dispatch {
                name(owner, names);
            }
            tys(parameters, names);
            *result = ty(*result, names);
            if let Some(receiver) = source_receiver {
                *receiver = ty(*receiver, names);
            }
            for substitution in substitutions {
                substitution.value = ty(substitution.value, names);
                substitution.reified_runtime = ty(substitution.reified_runtime, names);
                substitution.additional_bounds = substitution
                    .additional_bounds
                    .iter()
                    .copied()
                    .map(|bound| ty(bound, names))
                    .collect();
            }
            return;
        }
        IrCheckedOperation::RangeConstruction {
            start_type,
            end_type,
            result,
            ..
        } => {
            *start_type = ty(*start_type, names);
            *end_type = ty(*end_type, names);
            *result = ty(*result, names);
            return;
        }
        IrCheckedOperation::RangeLoop {
            variable_ty,
            counter,
            source,
            unsigned_compare,
            ..
        } => {
            *variable_ty = ty(*variable_ty, names);
            *counter = ty(*counter, names);
            progression_source(source, names);
            if let Some(compare) = unsigned_compare {
                runtime_function(compare, names);
            }
            return;
        }
        IrCheckedOperation::AtomicField { .. }
        | IrCheckedOperation::FieldDesignation { .. }
        | IrCheckedOperation::AtomicFieldThrough { .. }
        | IrCheckedOperation::AtomicArrayElement { .. } => return,
        IrCheckedOperation::PropertyReference {
            target,
            substitutions,
            adaptation,
            ..
        } => {
            property_reference_target(target, names);
            if let Some(adaptation) = adaptation {
                reference_adaptation(adaptation, names);
            }
            substitutions
        }
        IrCheckedOperation::LateinitFieldRead { .. }
        | IrCheckedOperation::BackingFieldRead { .. }
        | IrCheckedOperation::BackingFieldWrite { .. } => return,
    };
    checked_substitutions(substitutions, names);
}

fn intrinsic_suspension_point(
    point: &mut super::IrIntrinsicSuspensionPoint,
    names: &IdentityRemap<'_>,
) {
    point.result = ty(point.result, names);
    if let Some(kept) = point.kept_call.as_deref_mut() {
        kept.ret = ty(kept.ret, names);
        checked_substitutions(&mut kept.substitutions, names);
    }
}

fn checked_substitutions(substitutions: &mut [IrCheckedSubstitution], names: &IdentityRemap<'_>) {
    for substitution in substitutions {
        substitution.value = ty(substitution.value, names);
        substitution.reified_runtime = ty(substitution.reified_runtime, names);
        tys(&mut substitution.additional_bounds, names);
    }
}

fn callee(callee: &mut Callee, names: &IdentityRemap<'_>) {
    match callee {
        Callee::ClassStatic { owner, .. }
        | Callee::ClassStaticWithDefaults { owner, .. }
        | Callee::ClassStaticDefault { owner, .. }
        | Callee::Static { owner, .. }
        | Callee::ValueClassAdapter { owner, .. }
        | Callee::Special { owner, .. } => name(owner, names),
        Callee::Intrinsic { operation, ret } => {
            *ret = ty(*ret, names);
            match operation {
                super::IrIntrinsic::EnumValueOf { classifier }
                | super::IrIntrinsic::EnumValues { classifier }
                | super::IrIntrinsic::EnumEntries { classifier }
                | super::IrIntrinsic::PrimitiveCompare {
                    operand: classifier,
                    ..
                }
                | super::IrIntrinsic::UnsignedCompare {
                    operand: classifier,
                }
                | super::IrIntrinsic::UnsignedToString { source: classifier }
                | super::IrIntrinsic::PrimitiveArrayNew {
                    element: classifier,
                }
                | super::IrIntrinsic::GeneratedPropertyEquals { ty: classifier }
                | super::IrIntrinsic::GeneratedPropertyHash { ty: classifier }
                | super::IrIntrinsic::GeneratedPropertyArrayToString { ty: classifier }
                | super::IrIntrinsic::TypeOf { ty: classifier }
                | super::IrIntrinsic::Ieee754Equals {
                    operand: classifier,
                } => *classifier = ty(*classifier, names),
                super::IrIntrinsic::Assert { .. }
                | super::IrIntrinsic::ArrayGet { .. }
                | super::IrIntrinsic::ArraySet
                | super::IrIntrinsic::ArraySize
                | super::IrIntrinsic::StringGet
                | super::IrIntrinsic::StringLength
                | super::IrIntrinsic::EnumOrdinal
                | super::IrIntrinsic::EnumName
                | super::IrIntrinsic::NullableAnyToString { .. }
                | super::IrIntrinsic::CoroutineContext => {}
            }
        }
        Callee::CrossFile {
            facade,
            params,
            ret,
            ..
        } => {
            name(facade, names);
            tys(params, names);
            *ret = ty(*ret, names);
        }
        Callee::Module { params, ret, .. } | Callee::DependencySupportEntry { params, ret, .. } => {
            tys(params, names);
            *ret = ty(*ret, names);
        }
        Callee::ModuleConstructorDefaultEntry {
            outer, params, ret, ..
        } => {
            if let Some(outer) = outer {
                *outer = ty(*outer, names);
            }
            tys(params, names);
            *ret = ty(*ret, names);
        }
        Callee::External {
            params,
            ret,
            substitutions,
            ..
        } => {
            tys(params, names);
            *ret = ty(*ret, names);
            for substitution in substitutions {
                substitution.value = ty(substitution.value, names);
                substitution.reified_runtime = ty(substitution.reified_runtime, names);
                tys(&mut substitution.additional_bounds, names);
            }
        }
        Callee::ModuleWithDefaults {
            params,
            ret,
            dispatch_receiver_ty,
            ..
        }
        | Callee::ModuleDefaultEntry {
            params,
            ret,
            dispatch_receiver_ty,
            ..
        } => {
            tys(params, names);
            *ret = ty(*ret, names);
            if let Some(receiver) = dispatch_receiver_ty {
                *receiver = ty(*receiver, names);
            }
        }
        Callee::Virtual { owner, params, .. } => {
            name(owner, names);
            if let Some((parameters, result)) = params {
                tys(parameters, names);
                *result = ty(*result, names);
            }
        }
        Callee::Super {
            qualifier,
            owner,
            dispatch_owner,
            params,
            ret,
            ..
        } => {
            name(qualifier, names);
            name(owner, names);
            name(dispatch_owner, names);
            tys(params, names);
            *ret = ty(*ret, names);
        }
        Callee::Local { type_arguments, .. } | Callee::LocalWithDefaults { type_arguments, .. } => {
            tys(type_arguments, names);
        }
        Callee::LocalDefault(_) => {}
    }
}

/// The exact classifier remap, applied to a SAM conversion's checked target.
fn sam_target(sam: &mut crate::ir::IrSamTarget, names: &IdentityRemap<'_>) {
    name(&mut sam.classifier, names);
    tys(&mut sam.parameters, names);
    sam.result = ty(sam.result, names);
    tys(&mut sam.declared_parameters, names);
    sam.declared_result = ty(sam.declared_result, names);
    tys(&mut sam.interface_parameters, names);
    sam.interface_result = ty(sam.interface_result, names);
    tys(&mut sam.overridden_results, names);
    for frame in sam
        .dispatch_methods
        .iter_mut()
        .chain(&mut sam.default_methods)
    {
        tys(&mut frame.parameters, names);
        frame.result = ty(frame.result, names);
    }
    for parameter in &mut sam.type_parameters {
        for (bound, _) in &mut parameter.bounds {
            *bound = ty(*bound, names);
        }
    }
}

fn remap_expression(expression: &mut IrExpr, names: &IdentityRemap<'_>) {
    match expression {
        IrExpr::Checked(operation) => checked_operation(operation, names),
        IrExpr::CallableReference(reference) => {
            match &mut reference.target {
                IrCallableReferenceTarget::Constructor { classifier, .. }
                | IrCallableReferenceTarget::Classifier { classifier, .. } => {
                    name(classifier, names)
                }
                IrCallableReferenceTarget::Local {
                    owner: Some(owner), ..
                } => name(owner, names),
                IrCallableReferenceTarget::External {
                    receiver: Some(receiver),
                    ..
                } => *receiver = ty(*receiver, names),
                IrCallableReferenceTarget::Property(property) => {
                    property_reference_target(&mut property.target, names);
                    checked_substitutions(&mut property.substitutions, names);
                }
                IrCallableReferenceTarget::Module(_)
                | IrCallableReferenceTarget::Local { owner: None, .. }
                | IrCallableReferenceTarget::External { receiver: None, .. }
                | IrCallableReferenceTarget::FunctionValueConversion { .. }
                | IrCallableReferenceTarget::FunctionInvoke => {}
            }
            reference.function_type = ty(reference.function_type, names);
            tys(&mut reference.declaration_parameters, names);
            tys(&mut reference.adapter_input_types, names);
            reference.declaration_result = ty(reference.declaration_result, names);
            if let Some(adaptation) = &mut reference.adaptation {
                reference_adaptation(adaptation, names);
            }
            if let Some(owner) = &mut reference.reflection_owner {
                name(owner, names);
            }
        }
        IrExpr::ClassConst {
            internal: Some(classifier),
        }
        | IrExpr::SingletonValue { classifier }
        | IrExpr::EnumEntry { classifier, .. }
        | IrExpr::EnumValues { classifier }
        | IrExpr::EnumValueOf { classifier, .. }
        | IrExpr::EnumEntries { classifier }
        | IrExpr::EnumConstant { classifier, .. }
        | IrExpr::EnumEntriesList { classifier, .. }
        | IrExpr::NoSuchEnumConstant { classifier, .. }
        | IrExpr::EnumSwitchKey { classifier, .. } => name(classifier, names),
        IrExpr::RunClassActivation(steps) => {
            use super::IrClassActivationStep;
            for step in steps.iter_mut() {
                let classifier = match step {
                    IrClassActivationStep::OwnStatics(classifier)
                    | IrClassActivationStep::OwnStaticsAfterCompanion(classifier)
                    | IrClassActivationStep::Companion(classifier)
                    | IrClassActivationStep::Dependency(classifier)
                    | IrClassActivationStep::CheckFailure(classifier) => classifier,
                };
                name(classifier, names);
            }
        }
        IrExpr::EnumAllocation {
            classifier,
            instance,
        } => {
            name(classifier, names);
            name(instance, names);
        }
        IrExpr::EnumSwitchOrdinal {
            classifier,
            registrations,
            ..
        } => {
            name(classifier, names);
            for registration in registrations.iter_mut() {
                name(&mut registration.classifier, names);
            }
        }
        IrExpr::LocalPropertyReference(reference) => {
            name(&mut reference.source.package, names);
            if let Some(class) = &mut reference.class {
                name(class, names);
            }
            reference.property_type = ty(reference.property_type, names);
        }
        IrExpr::LocalDelegateAccess(_) => {}
        IrExpr::KClassLiteral {
            classifier: Some(classifier),
            ..
        }
        | IrExpr::Variable { ty: classifier, .. }
        | IrExpr::AbsentArgument { ty: classifier }
        | IrExpr::PrimitiveNeg { ty: classifier, .. }
        | IrExpr::RefNew {
            elem: classifier, ..
        }
        | IrExpr::RefGet {
            elem: classifier, ..
        }
        | IrExpr::RefSet {
            elem: classifier, ..
        }
        | IrExpr::Vararg {
            array_type: classifier,
            ..
        }
        | IrExpr::NewArray {
            array_type: classifier,
            ..
        } => *classifier = ty(*classifier, names),
        IrExpr::TypeOp {
            type_operand,
            erased,
            ..
        } => {
            *type_operand = ty(*type_operand, names);
            *erased = erased.map(|erasure| ty(erasure, names));
        }
        IrExpr::Call { callee: target, .. } => callee(target, names),
        IrExpr::PluginPlaceholder { data, types, .. } => {
            data.iter_mut().for_each(|value| name(value, names));
            tys(types, names);
        }
        IrExpr::PropertyRead {
            owner, ty: value, ..
        }
        | IrExpr::PropertyWrite {
            owner, ty: value, ..
        } => {
            name(owner, names);
            *value = ty(*value, names);
        }
        IrExpr::EnclosingInstance { inner, outer, .. } => {
            name(inner, names);
            name(outer, names);
        }
        IrExpr::New {
            internal,
            ctor_params,
            declared_params,
            ..
        } => {
            name(internal, names);
            if let Some(parameters) = ctor_params {
                tys(parameters, names);
            }
            if let Some(parameters) = declared_params {
                tys(parameters, names);
            }
        }
        IrExpr::ExternalStaticField { owner, .. }
        | IrExpr::ReifiedClassMarker { erased: owner, .. }
        | IrExpr::ReifiedTypeOp { erased: owner, .. } => name(owner, names),
        IrExpr::ExternalStaticInstance { owner, ty, .. } => {
            name(owner, names);
            name(ty, names);
        }
        IrExpr::InvokeFunction { params, ret, .. } => {
            tys(params, names);
            *ret = ty(*ret, names);
        }
        IrExpr::Lambda { sam: Some(sam), .. } => sam_target(sam, names),
        IrExpr::MethodCall { type_arguments, .. } => tys(type_arguments, names),
        IrExpr::Try {
            catches, result, ..
        } => {
            *result = ty(*result, names);
            for catch in catches {
                catch.ty = ty(catch.ty, names);
            }
        }
        IrExpr::ClassConst { internal: None }
        | IrExpr::KClassLiteral {
            classifier: None, ..
        }
        | IrExpr::Lambda { sam: None, .. }
        | IrExpr::Const(_)
        | IrExpr::BottomValue { .. }
        | IrExpr::GetValue(_)
        | IrExpr::SetValue { .. }
        | IrExpr::Return(_)
        | IrExpr::Block { .. }
        | IrExpr::When { .. }
        | IrExpr::While { .. }
        | IrExpr::SetFrameResult { .. }
        | IrExpr::Break { .. }
        | IrExpr::Continue { .. }
        | IrExpr::PrimitiveBinOp { .. }
        | IrExpr::Equality { .. }
        | IrExpr::StringConcat(..)
        | IrExpr::GetField { .. }
        | IrExpr::LateinitInitialized { .. }
        | IrExpr::SetField { .. }
        | IrExpr::GetStatic(_)
        | IrExpr::SetStatic { .. }
        | IrExpr::StaticInstance { .. }
        | IrExpr::UnitInstance
        | IrExpr::NoResult
        | IrExpr::CurrentContinuation
        | IrExpr::InlineFrameMarker
        | IrExpr::NotNullAssert { .. }
        | IrExpr::LateinitCheck { .. }
        | IrExpr::Throw { .. }
        | IrExpr::ForwardedSuperArgument { .. } => {}
    }
}

fn remap_expression_class_ids(expression: &mut IrExpr, classes: &HashMap<ClassId, ClassId>) {
    let remap = |class: &mut ClassId| {
        if let Some(mapped) = classes.get(class).copied() {
            *class = mapped;
        }
    };
    match expression {
        IrExpr::GetField { class, .. }
        | IrExpr::LateinitInitialized { class, .. }
        | IrExpr::SetField { class, .. }
        | IrExpr::MethodCall { class, .. } => remap(class),
        IrExpr::StaticInstance { owner, ty, .. } => {
            remap(owner);
            remap(ty);
        }
        _ => {}
    }
}

fn annotation_value(value: &mut super::AnnoValue, names: &IdentityRemap<'_>) {
    match value {
        super::AnnoValue::Enum {
            classifier,
            metadata_classifier,
            ..
        } => {
            let original = *classifier;
            name(classifier, names);
            if names.actualizing_expects && *classifier != original {
                metadata_classifier.get_or_insert(original);
            }
        }
        super::AnnoValue::Class(classifier) => *classifier = ty(*classifier, names),
        super::AnnoValue::Annotation(annotation) => annotation_application(annotation, names),
        super::AnnoValue::Array(values) => values
            .iter_mut()
            .for_each(|value| annotation_value(value, names)),
        super::AnnoValue::Const(_) => {}
    }
}

fn annotation_application(annotation: &mut super::AppliedAnnotation, names: &IdentityRemap<'_>) {
    name(&mut annotation.internal, names);
    for (_, value) in &mut annotation.values {
        annotation_value(value, names);
    }
}

fn annotations(annotations: &mut super::DeclarationAnnotations, names: &IdentityRemap<'_>) {
    for retained in annotations.iter_mut() {
        annotation_application(&mut retained.annotation, names);
    }
}

fn type_parameters(parameters: &mut [super::IrTypeParameter], names: &IdentityRemap<'_>) {
    for parameter in parameters {
        for (bound, _) in &mut parameter.bounds {
            *bound = ty(*bound, names);
        }
    }
}

fn package_type_parameters(
    parameters: &mut [super::IrPackageTypeParameter],
    names: &IdentityRemap<'_>,
) {
    for parameter in parameters {
        tys(&mut parameter.bounds, names);
    }
}

fn generic_signature(signature: &mut super::IrGenericSig, names: &IdentityRemap<'_>) {
    type_parameters(&mut signature.type_params, names);
    tys(&mut signature.params, names);
    signature.ret = signature.ret.map(|value| ty(value, names));
    tys(&mut signature.supers, names);
}

fn spelled(spelling: &mut crate::spelling::Spelled, names: &IdentityRemap<'_>) {
    // An alias is never a local class, and an actualized expect's abbreviation keeps naming the
    // expect class the target realizes, so only the classifiers below an abbreviation move.
    for (value, spelling) in &mut spelling.alias_args {
        *value = ty(*value, names);
        spelled(spelling, names);
    }
    spelling
        .args
        .iter_mut()
        .for_each(|value| spelled(value, names));
}

fn declared_spellings(
    spellings: &mut crate::spelling::DeclaredSpellings,
    names: &IdentityRemap<'_>,
) {
    spelled(&mut spellings.ret, names);
    spellings
        .params
        .iter_mut()
        .for_each(|value| spelled(value, names));
    spelled(&mut spellings.receiver, names);
    spellings
        .type_param_bounds
        .iter_mut()
        .flatten()
        .for_each(|value| spelled(value, names));
    spelled(&mut spellings.superclass, names);
    spellings
        .supertypes
        .iter_mut()
        .for_each(|value| spelled(value, names));
}

fn type_alias(alias: &mut super::IrTypeAlias, names: &IdentityRemap<'_>) {
    alias.expansion = ty(alias.expansion, names);
    spelled(&mut alias.expansion_spelling, names);
}

fn local_property_layout(layout: &mut super::IrLocalPropertyLayout, names: &IdentityRemap<'_>) {
    match layout {
        super::IrLocalPropertyLayout::TopLevelStorage { qualifier, .. } => {
            qualifier.iter_mut().for_each(|value| name(value, names));
        }
        super::IrLocalPropertyLayout::TopLevelAccessor {
            receiver,
            context_parameters,
            ..
        } => {
            *receiver = receiver.map(|value| ty(value, names));
            tys(context_parameters, names);
        }
        super::IrLocalPropertyLayout::Member {
            owner,
            ty: value,
            context_parameters,
            ..
        } => {
            name(owner, names);
            *value = ty(*value, names);
            tys(context_parameters, names);
        }
        super::IrLocalPropertyLayout::MemberExtension {
            owner,
            receiver,
            ty: value,
            context_parameters,
            ..
        } => {
            name(owner, names);
            *receiver = ty(*receiver, names);
            *value = ty(*value, names);
            tys(context_parameters, names);
        }
    }
}

fn value_class_suspend_result(
    result: &mut super::IrValueClassSuspendResult,
    names: &IdentityRemap<'_>,
) {
    match result {
        super::IrValueClassSuspendResult::Boxed {
            classifier,
            carrier,
        } => {
            name(classifier, names);
            *carrier = ty(*carrier, names);
        }
        super::IrValueClassSuspendResult::Carrier {
            classifier,
            carrier,
        } => {
            name(classifier, names);
            *carrier = ty(*carrier, names);
        }
    }
}

fn remap_keyed<V>(map: &mut HashMap<TypeName, V>, names: &IdentityRemap<'_>) {
    *map = std::mem::take(map)
        .into_iter()
        .map(|(key, value)| (remapped_name(key, names), value))
        .collect();
}

fn remap_first_key<K: Eq + std::hash::Hash, V>(
    map: &mut HashMap<(TypeName, K), V>,
    names: &IdentityRemap<'_>,
) {
    *map = std::mem::take(map)
        .into_iter()
        .map(|((owner, key), value)| ((remapped_name(owner, names), key), value))
        .collect();
}

fn local_class_name_provenance(
    provenance: &mut IrLocalClassNameProvenance,
    names: &IdentityRemap<'_>,
) {
    name(provenance.source.package_mut(), names);
    if let Some(IrLocalClassOwner::External(owner)) = &mut provenance.lexical_owner {
        name(owner, names);
    }
}

fn module_member_access(access: &mut super::IrModuleMemberAccess, names: &IdentityRemap<'_>) {
    match access {
        super::IrModuleMemberAccess::Callable {
            selected_parameters,
            ..
        }
        | super::IrModuleMemberAccess::Property {
            selected_parameters,
            ..
        } => tys(selected_parameters, names),
    }
}

fn declaration_argument_boundaries(
    boundaries: &mut [super::IrDeclarationArgumentBoundary],
    names: &IdentityRemap<'_>,
) {
    boundaries
        .iter_mut()
        .for_each(|boundary| boundary.declaration = ty(boundary.declaration, names));
}

fn remap_class(class: &mut super::IrClass, names: &IdentityRemap<'_>) {
    name(&mut class.fq_name, names);
    if let Some(IrClassDeclarationContext::ClassInitializer { owner }) =
        &mut class.declaration_context
    {
        name(owner, names);
    }
    for (_, bound) in &mut class.type_param_bounds {
        *bound = ty(*bound, names);
    }
    tys(&mut class.supertypes, names);
    for property in &mut class.properties {
        for (_, _, parameter) in &mut property.context_params {
            *parameter = ty(*parameter, names);
        }
        property.ty = ty(property.ty, names);
        property.storage_ty = property.storage_ty.map(|value| ty(value, names));
        type_parameters(&mut property.type_params, names);
        property
            .annotations
            .iter_mut()
            .for_each(|annotation| name(annotation, names));
    }
    annotations(&mut class.applied_annotations, names);
    annotations(&mut class.primary_ctor_annotations, names);
    for parameter_annotations in &mut class.ctor_param_annotations {
        annotations(parameter_annotations, names);
    }
    for field in &mut class.field_annotations {
        annotations(&mut field.annotations, names);
    }
    for property in &mut class.property_annotations {
        annotations(&mut property.annotations, names);
    }
    for field in &mut class.fields {
        field.ty = ty(field.ty, names);
    }
    for argument in &mut class.ctor_args {
        argument.ty = ty(argument.ty, names);
        argument.declared_ty = argument.declared_ty.map(|value| ty(value, names));
        if let Some(receiver) = argument
            .capture
            .as_mut()
            .and_then(|capture| capture.receiver.as_mut())
        {
            captured_receiver(receiver, names);
        }
    }
    class
        .annotation_impl_of
        .iter_mut()
        .for_each(|value| name(value, names));
    class
        .sealed_subclasses
        .remap(|value| remapped_name(value, names));
    name(&mut class.superclass, names);
    tys(&mut class.super_ctor_params, names);
    for entry in &mut class.enum_entries {
        tys(&mut entry.constructor_parameter_types, names);
        entry
            .subclass
            .iter_mut()
            .for_each(|value| name(value, names));
    }
    if let Some(reference) = &mut class.prop_ref {
        reference
            .owner_internal
            .iter_mut()
            .for_each(|value| name(value, names));
        reference
            .call_owner_internal
            .iter_mut()
            .for_each(|value| name(value, names));
        reference.prop_ty = ty(reference.prop_ty, names);
        if let Some(Some(owner)) = &mut reference.ext_facade {
            name(owner, names);
        }
    }
    if let Some(reference) = &mut class.func_ref {
        func_ref(reference, names);
    }
    for bridge in &mut class.bridges {
        bridge
            .overridden_owner
            .iter_mut()
            .for_each(|value| name(value, names));
        bridge
            .parameters
            .iter_mut()
            .for_each(|parameter| parameter.semantic = ty(parameter.semantic, names));
        tys(&mut bridge.erased_params, names);
        bridge.erased_ret = ty(bridge.erased_ret, names);
        tys(&mut bridge.concrete_params, names);
        bridge.concrete_ret = ty(bridge.concrete_ret, names);
        bridge.target_ret = bridge.target_ret.map(|value| ty(value, names));
    }
    class.interfaces.remap(|value| remapped_name(value, names));
    class
        .companion_class
        .iter_mut()
        .for_each(|value| name(value, names));
    for constructor in &mut class.secondary_ctors {
        annotations(&mut constructor.annotations, names);
        for parameter in &mut constructor.parameter_annotations {
            annotations(parameter, names);
        }
        tys(&mut constructor.prefix_params, names);
        tys(&mut constructor.params, names);
        for (_, parameter) in &mut constructor.named_params {
            *parameter = ty(*parameter, names);
        }
        match &mut constructor.delegate {
            super::CtorDelegateTarget::This { target_params, .. } => tys(target_params, names),
            super::CtorDelegateTarget::Super {
                owner,
                target_params,
                ..
            } => {
                name(owner, names);
                tys(target_params, names);
            }
            super::CtorDelegateTarget::ImplicitEnumBase => {}
        }
    }
    if let Some(lambda) = &mut class.lambda {
        for receiver in &mut lambda.captured_receivers {
            captured_receiver(receiver, names);
        }
        lambda
            .shared_capture_holders
            .iter_mut()
            .for_each(|(_, holder)| name(holder, names));
        lambda.function_type = ty(lambda.function_type, names);
        if let Some(sam) = &mut lambda.sam {
            sam_target(sam, names);
        }
        tys(&mut lambda.bridge.param_tys, names);
        lambda.bridge.ret_ty = ty(lambda.bridge.ret_ty, names);
        lambda
            .bridge
            .unbox_params
            .iter_mut()
            .flatten()
            .for_each(|value| name(value, names));
        lambda
            .bridge
            .box_ret
            .iter_mut()
            .for_each(|value| name(value, names));
        if let Some(delegate) = &mut lambda.function_delegate {
            func_ref(&mut delegate.reference, names);
            delegate
                .bound_field_boxes
                .iter_mut()
                .flatten()
                .for_each(|boxed| name(&mut boxed.value_class, names));
        }
    }
    if let Some(wrapper) = &mut class.sam_wrapper {
        name(&mut wrapper.interface, names);
    }
}

fn func_ref(reference: &mut super::FuncRef, names: &IdentityRemap<'_>) {
    reference
        .owner_class
        .iter_mut()
        .for_each(|value| name(value, names));
    reference
        .call_owner
        .iter_mut()
        .for_each(|value| name(value, names));
    reference.reflection_target_ret_ty = reference
        .reflection_target_ret_ty
        .map(|value| ty(value, names));
    if let Some(parameters) = &mut reference.reflection_target_param_tys {
        tys(parameters, names);
    }
    tys(&mut reference.param_tys, names);
    reference.ret_ty = ty(reference.ret_ty, names);
    tys(&mut reference.target_param_tys, names);
    reference.target_ret_ty = ty(reference.target_ret_ty, names);
    reference.function_type = ty(reference.function_type, names);
    reference
        .unbox_params
        .iter_mut()
        .flatten()
        .for_each(|value| name(value, names));
    reference
        .box_ret
        .iter_mut()
        .for_each(|value| name(value, names));
    reference
        .staticbound_recv_unbox
        .iter_mut()
        .for_each(|value| name(value, names));
    reference
        .bound_context_unbox
        .iter_mut()
        .flatten()
        .for_each(|value| name(&mut value.value_class, names));
}

/// The exact classifier remap, applied to a class's declaration record.
struct RecordRenaming<'a>(&'a IdentityRemap<'a>);

impl crate::metadata::class_declarations::ClassifierRenaming for RecordRenaming<'_> {
    fn name(&self, value: TypeName) -> TypeName {
        remapped_name(value, self.0)
    }

    fn ty(&self, value: Ty) -> Ty {
        ty(value, self.0)
    }

    fn spelled(&self, value: &mut crate::spelling::Spelled) {
        spelled(value, self.0);
    }

    fn spellings(&self, value: &mut crate::spelling::DeclaredSpellings) {
        declared_spellings(value, self.0);
    }

    fn annotation(&self, value: &mut super::AppliedAnnotation) {
        annotation_application(value, self.0);
    }

    fn annotation_value(&self, value: &mut super::AnnoValue) {
        annotation_value(value, self.0);
    }

    fn type_parameters(&self, value: &mut [super::IrTypeParameter]) {
        type_parameters(value, self.0);
    }
}

impl super::IrFile {
    /// Replace semantic classifier identities with target physical identities at a backend boundary.
    /// The map is exact and declaration-produced; this operation performs no spelling lookup.
    pub fn remap_classifier_identities(&mut self, names: &HashMap<TypeName, TypeName>) {
        self.remap_identities(&IdentityRemap::classifiers(names));
    }

    pub(super) fn actualize_classifier_identities(&mut self, names: &HashMap<TypeName, TypeName>) {
        let mut remap = IdentityRemap::classifiers(names);
        remap.actualizing_expects = true;
        self.remap_identities(&remap);
    }

    /// Give every occurrence of each type parameter in `carriers` the bound a target selected for
    /// its physical representation. The occurrence keeps its semantic identity, so generic
    /// signatures and metadata still name the parameter.
    pub fn rebind_type_parameter_carriers(&mut self, carriers: &HashMap<String, Ty>) {
        self.remap_identities(&IdentityRemap::carriers(carriers));
    }

    /// Give every intersection that publishes no approximation the carrier a target selects for
    /// its components. The components stay, so checking and metadata still see the intersection.
    pub fn approximate_intersection_carriers(&mut self, carrier: &IntersectionCarrier<'_>) {
        self.remap_identities(&IdentityRemap::intersection_carriers(carrier));
    }

    fn remap_identities(&mut self, names: &IdentityRemap<'_>) {
        if names.is_identity() {
            return;
        }

        annotations(&mut self.file_annotations, names);
        self.remap_inline_copy_owners(names.classifiers);
        for provenance in self.local_class_name_provenance.values_mut() {
            local_class_name_provenance(provenance, names);
        }
        for provenance in self.callable_reference_provenance.values_mut() {
            local_class_name_provenance(provenance, names);
        }
        for function in &mut self.functions {
            tys(&mut function.params, names);
            function.ret = ty(function.ret, names);
            if let Some(owner) = &mut function.dispatch_receiver {
                name(owner, names);
            }
        }
        for plan in &mut self.local_delegate_plans {
            name(&mut plan.reference.source.package, names);
            if let Some(class) = &mut plan.reference.class {
                name(class, names);
            }
            plan.reference.property_type = ty(plan.reference.property_type, names);
            for accessor in std::iter::once(&mut plan.getter).chain(plan.setter.iter_mut()) {
                for receiver in &mut accessor.captured_receivers {
                    captured_receiver(receiver, names);
                }
                tys(&mut accessor.parameters, names);
                type_parameters(&mut accessor.type_parameters, names);
                accessor.result = ty(accessor.result, names);
            }
        }
        for class in &mut self.classes {
            remap_class(class, names);
        }
        remap_keyed(&mut self.class_declarations, names);
        self.rename_declared_class_self_types(
            |class| remapped_name(class, names),
            |value| ty(value, names),
        );
        for record in self.class_declarations.values_mut().flatten() {
            record.rename_classifiers(&RecordRenaming(names));
        }
        for parameters in self
            .function_facts
            .iter_mut()
            .filter_map(|facts| facts.params.as_mut())
        {
            for receiver in &mut parameters.captured_receivers {
                captured_receiver(receiver, names);
            }
        }
        for annotations_by_function in self.function_annotations.values_mut() {
            annotations(annotations_by_function, names);
        }
        for parameters in self.all_declared_parameters_mut() {
            for parameter_annotations in &mut parameters.annotations {
                annotations(parameter_annotations, names);
            }
        }
        for property in &mut self.statics {
            property.ty = ty(property.ty, names);
            property
                .owner
                .iter_mut()
                .for_each(|value| name(value, names));
            property.erased_declared_ty = property.erased_declared_ty.map(|value| ty(value, names));
        }
        for expression_value in &mut self.exprs {
            remap_expression(expression_value, names);
        }

        for callable in self.referenced_module_callables.values_mut() {
            name(&mut callable.source.package, names);
            callable
                .owner
                .iter_mut()
                .for_each(|value| name(value, names));
            tys(&mut callable.parameters, names);
            for parameter in &mut callable.type_parameters {
                for (bound, _) in &mut parameter.bounds {
                    *bound = ty(*bound, names);
                }
            }
            callable.result = ty(callable.result, names);
            if let super::IrStaticPlacement::CompanionBlock { declaring_class } =
                &mut callable.placement
            {
                name(declaring_class, names);
            }
            for annotation in &mut callable.annotations {
                name(&mut annotation.identity, names);
            }
        }
        // A constructor entry and every calling file read the same declaration carriers.
        for constructor in self.module_constructions.records.values_mut() {
            name(&mut constructor.owner, names);
            constructor
                .outer
                .iter_mut()
                .for_each(|owner| name(owner, names));
            tys(&mut constructor.parameters, names);
            for parameter in &mut constructor.owner_type_parameters {
                for (bound, _) in &mut parameter.bounds {
                    *bound = ty(*bound, names);
                }
            }
        }
        for property in self.referenced_module_properties.values_mut() {
            name(&mut property.source.package, names);
            property.ty = ty(property.ty, names);
            tys(&mut property.context_parameters, names);
            property.extension_receiver = property.extension_receiver.map(|value| ty(value, names));
            property
                .owner
                .iter_mut()
                .for_each(|value| name(value, names));
            property
                .companion_owner
                .iter_mut()
                .for_each(|value| name(value, names));
            property
                .annotations
                .iter_mut()
                .for_each(|value| name(value, names));
        }
        for classifier in self.referenced_module_classifiers.values_mut() {
            classifier
                .companion_owner
                .iter_mut()
                .for_each(|value| name(value, names));
        }
        for hierarchy in self.classifier_hierarchies.values_mut() {
            for classifier in hierarchy {
                name(&mut classifier.classifier, names);
                classifier.applied = ty(classifier.applied, names);
            }
        }
        for chain in self.superclass_chains.values_mut() {
            for superclass in chain {
                name(superclass, names);
            }
        }
        for overrides in self.property_overrides.values_mut() {
            overrides
                .iter_mut()
                .for_each(|edge| property_override(edge, names));
        }
        for defaults in self.inherited_defaults.values_mut() {
            for default in defaults {
                name(&mut default.declaring_interface, names);
                name(&mut default.dispatch_interface, names);
                tys(&mut default.parameters, names);
                default.result = ty(default.result, names);
                tys(&mut default.applied_parameters, names);
                default.applied_result = ty(default.applied_result, names);
                for parameter in default.type_parameters.iter_mut() {
                    for bound in parameter.bounds.iter_mut() {
                        resolved_ty(&mut bound.ty, names);
                    }
                }
            }
        }
        for overrides in self.function_overrides.values_mut() {
            overrides
                .iter_mut()
                .for_each(|edge| function_override(edge, names));
        }
        for constructor in self.checked_constructor_bodies.values_mut() {
            annotations(&mut constructor.annotations, names);
            for parameter in &mut constructor.parameter_annotations {
                annotations(parameter, names);
            }
            for (_, parameter) in &mut constructor.parameters {
                *parameter = ty(*parameter, names);
            }
        }
        for property in self.checked_properties.values_mut() {
            property.ty = ty(property.ty, names);
            property.storage_ty = property.storage_ty.map(|value| ty(value, names));
        }
        for layout in self.local_property_layouts.values_mut() {
            local_property_layout(layout, names);
        }
        for construction in self.annotation_constructions.values_mut() {
            name(&mut construction.interface, names);
            for (_, member) in &mut construction.members {
                *member = ty(*member, names);
            }
            construction
                .scopes
                .iter_mut()
                .flatten()
                .for_each(|value| name(value, names));
        }
        for aliases in self.class_type_aliases.values_mut() {
            aliases
                .iter_mut()
                .for_each(|alias| type_alias(alias, names));
        }
        for function in &mut self.package_functions {
            for (_, parameter) in &mut function.params {
                *parameter = ty(*parameter, names);
            }
            function.ret = ty(function.ret, names);
            function.receiver = function.receiver.map(|value| ty(value, names));
            package_type_parameters(&mut function.type_params, names);
            declared_spellings(&mut function.spellings, names);
            if let Some(external) = &mut function.external {
                for annotation in &mut external.annotations {
                    name(&mut annotation.identity, names);
                }
                for annotation in &mut external.file_annotations {
                    name(annotation, names);
                }
            }
        }
        for property in &mut self.package_properties {
            property.ty = ty(property.ty, names);
            package_type_parameters(&mut property.type_params, names);
            property.receiver = property.receiver.map(|value| ty(value, names));
            tys(&mut property.context_parameters, names);
            property
                .annotations
                .iter_mut()
                .for_each(|value| name(value, names));
            declared_spellings(&mut property.spellings, names);
        }
        for alias in &mut self.package_type_aliases {
            type_alias(alias, names);
        }
        for applied in self.package_property_annotations.values_mut() {
            annotations(&mut applied.property, names);
            annotations(&mut applied.field, names);
        }
        for properties in self.member_ext_props.values_mut() {
            for property in properties {
                property.receiver = ty(property.receiver, names);
                property.ty = ty(property.ty, names);
                for (_, _, parameter) in &mut property.context_params {
                    *parameter = ty(*parameter, names);
                }
                type_parameters(&mut property.type_params, names);
            }
        }
        for signature in self.signatures.values_mut() {
            generic_signature(signature, names);
        }
        for parameters in self.callable_bound_type_parameters.values_mut() {
            type_parameters(parameters, names);
        }
        for (parameters, result) in self.member_semantic_sigs.values_mut() {
            tys(parameters, names);
            *result = ty(*result, names);
        }
        for signature in self.class_signatures.values_mut() {
            generic_signature(signature, names);
        }
        for signature in self.lowered_class_signatures.values_mut() {
            generic_signature(signature, names);
        }
        self.companion_blocks
            .remap_classifier_identities(names.classifiers, |value| ty(value, names));
        self.remap_type_reflection_classifier_identities(names.classifiers, |value| {
            ty(value, names)
        });
        for splice in self.inline_property_access.splices.values_mut() {
            for substitution in &mut splice.substitutions {
                substitution.value = ty(substitution.value, names);
            }
        }
        for specialized in self.specialized_anonymous_classes.values_mut() {
            specialized
                .bindings
                .values_mut()
                .for_each(|value| *value = ty(*value, names));
            specialized
                .reified_bindings
                .values_mut()
                .for_each(|value| *value = ty(*value, names));
        }
        for underlying in self.external_value_classes.values_mut() {
            *underlying = ty(*underlying, names);
        }
        for declaration in self.external_value_class_declarations.values_mut() {
            declaration.underlying = ty(declaration.underlying, names);
            tys(&mut declaration.type_parameters, names);
        }
        for substitutions in self.reified_call_subst.values_mut() {
            for (_, substitution) in substitutions {
                *substitution = ty(*substitution, names);
            }
        }
        for substitutions in self.inline_call_type_arguments.values_mut() {
            for (_, substitution) in substitutions {
                *substitution = ty(*substitution, names);
            }
        }
        for result in self.value_class_suspend_returns.values_mut() {
            value_class_suspend_result(result, names);
        }
        for result in self.value_class_suspend_calls.values_mut() {
            value_class_suspend_result(result, names);
        }
        for (parameters, result) in self.suspend_declared_sigs.values_mut() {
            tys(parameters, names);
            *result = ty(*result, names);
        }
        for (_, parameters, result) in self.vc_declared_sigs.values_mut() {
            tys(parameters, names);
            *result = ty(*result, names);
        }
        for parameters in self.default_stub_boxed_params.values_mut() {
            for (_, parameter) in parameters {
                *parameter = ty(*parameter, names);
            }
        }
        for point in self.intrinsic_suspension_points.values_mut() {
            intrinsic_suspension_point(point, names);
        }
        for (classifier, _) in self.jvm_suspend_impl_bodies.values_mut() {
            name(classifier, names);
        }
        for (classifier, underlying) in self.erased_value_constructions.values_mut() {
            name(classifier, names);
            *underlying = ty(*underlying, names);
        }
        for operation in self.value_class_type_operations.values_mut() {
            name(&mut operation.boxed_owner, names);
            operation.carrier = ty(operation.carrier, names);
        }
        for access in self.module_member_accesses.values_mut() {
            module_member_access(access, names);
        }
        for call in self.jvm_protected_dependency_calls.values_mut() {
            name(&mut call.owner, names);
            tys(&mut call.parameters, names);
            call.result = ty(call.result, names);
        }
        for realization in self.jvm_overridden_call_realizations.values_mut() {
            name(&mut realization.declaration_owner, names);
        }
        for boundaries in self.declaration_argument_boundaries.values_mut() {
            declaration_argument_boundaries(boundaries, names);
        }

        self.expression_owners
            .values_mut()
            .for_each(|owner| name(owner, names));
        self.shared_capture_parameters
            .values_mut()
            .for_each(|value| *value = ty(*value, names));
        self.shared_class_capture_fields
            .values_mut()
            .for_each(|value| *value = ty(*value, names));
        self.shared_super_capture_parameters
            .values_mut()
            .for_each(|value| *value = ty(*value, names));
        self.shared_secondary_super_capture_parameters
            .values_mut()
            .for_each(|value| *value = ty(*value, names));
        self.class_static_local_functions
            .values_mut()
            .for_each(|value| name(value, names));
        for parameters in self.physical_call_parameters.values_mut() {
            tys(parameters, names);
        }
        self.rewrite_types(|value| ty(value, names));
        self.deferred_local_types
            .values_mut()
            .for_each(|value| *value = ty(*value, names));
        self.inline_declared_types_mut()
            .for_each(|value| *value = ty(*value, names));
        self.whens
            .exhaustive
            .values_mut()
            .for_each(|value| *value = ty(*value, names));
        self.suspend_calls
            .values_mut()
            .for_each(|value| *value = ty(*value, names));
        self.suspend_call_overridden_results
            .values_mut()
            .flat_map(|results| results.iter_mut())
            .for_each(|value| *value = ty(*value, names));
        self.ext_call_source_receiver
            .values_mut()
            .for_each(|value| *value = ty(*value, names));
        self.dispatch_classes
            .values_mut()
            .for_each(|value| *value = remapped_name(*value, names));
        self.call_declared_ret
            .values_mut()
            .for_each(|value| *value = ty(*value, names));
        self.property_declaration_types
            .values_mut()
            .for_each(|value| *value = ty(*value, names));
        for values in self.call_declared_params.values_mut() {
            tys(values, names);
        }
        for (_, value) in self.property_selected_accessors.values_mut() {
            *value = ty(*value, names);
        }
        for (_, value) in self.property_accessor_jvm_realizations.values_mut() {
            *value = ty(*value, names);
        }
        for (parameters, result) in self.lambda_sam_signature.values_mut() {
            tys(parameters, names);
            *result = ty(*result, names);
        }
        for (parameters, result) in self.lambda_sam_jvm_signature.values_mut() {
            tys(parameters, names);
            *result = ty(*result, names);
        }
        for origin in self.lambda_origins.values_mut() {
            origin
                .lexical_owner
                .iter_mut()
                .for_each(|value| name(value, names));
            if let Some(provenance) = &mut origin.class_provenance {
                local_class_name_provenance(provenance, names);
            }
        }
        self.callable_reference_names
            .values_mut()
            .for_each(|value| name(value, names));
        self.lambda_class_names
            .values_mut()
            .for_each(|value| name(value, names));
        self.function_facts
            .iter_mut()
            .filter_map(|facts| facts.declared_spellings.as_mut())
            .for_each(|value| declared_spellings(value, names));
        self.class_declared_spellings
            .values_mut()
            .for_each(|value| declared_spellings(value, names));
        self.prop_declared_spellings
            .values_mut()
            .for_each(|value| declared_spellings(value, names));
        remap_keyed(&mut self.declaration_paths, names);

        remap_keyed(&mut self.referenced_module_classifiers, names);
        remap_keyed(&mut self.classifier_hierarchies, names);
        remap_keyed(&mut self.superclass_chains, names);
        remap_keyed(&mut self.property_overrides, names);
        remap_keyed(&mut self.function_overrides, names);
        remap_keyed(&mut self.inherited_defaults, names);
        remap_keyed(&mut self.function_slot_families, names);
        remap_keyed(&mut self.generated_member_publications, names);
        remap_keyed(&mut self.class_type_aliases, names);
        remap_keyed(&mut self.jvm_value_class_secondary_ctors, names);
        remap_keyed(&mut self.member_ext_props, names);
        remap_keyed(&mut self.class_visibilities, names);
        remap_keyed(&mut self.ctor_close_lines, names);
        remap_keyed(&mut self.ctor_open_lines, names);
        remap_keyed(&mut self.ctor_visibilities, names);
        remap_keyed(&mut self.ctor_return_value_statuses, names);
        remap_keyed(&mut self.declared_class_statics, names);
        remap_keyed(&mut self.super_constructor_default_arguments, names);
        remap_keyed(&mut self.external_super_constructors, names);
        remap_keyed(&mut self.class_declared_spellings, names);
        remap_keyed(&mut self.class_superclass_positions, names);
        remap_keyed(&mut self.class_ctor_defaults, names);
        remap_keyed(&mut self.class_signatures, names);
        remap_keyed(&mut self.lowered_class_signatures, names);
        remap_keyed(&mut self.field_signatures, names);
        remap_keyed(&mut self.external_value_classes, names);
        remap_keyed(&mut self.companion_clinit_bodies, names);
        remap_keyed(&mut self.classifier_roles, names);
        remap_keyed(&mut self.external_value_class_declarations, names);

        remap_first_key(&mut self.synthesized_data_class_members, names);
        remap_first_key(&mut self.generated_classes, names);
        remap_first_key(&mut self.generated_functions, names);
        remap_first_key(&mut self.generated_secondary_constructors, names);
        remap_first_key(&mut self.jvm_companion_property_statics, names);
        remap_first_key(&mut self.jvm_companion_delegate_statics, names);
        remap_first_key(&mut self.jvm_property_accessor_names, names);
        remap_first_key(&mut self.property_annotation_markers, names);
        remap_first_key(&mut self.external_secondary_super_constructors, names);
        remap_first_key(&mut self.prop_declared_spellings, names);
        remap_first_key(&mut self.prop_decl_lines, names);
        self.value_class_constructor_facts
            .remap_classifier_identities(names.classifiers, |value| ty(value, names));

        self.synthetic_classes = std::mem::take(&mut self.synthetic_classes)
            .into_iter()
            .map(|value| remapped_name(value, names))
            .collect();
        self.deprecated_classes = std::mem::take(&mut self.deprecated_classes)
            .into_iter()
            .map(|value| remapped_name(value, names))
            .collect();
        self.module_source_value_classes = std::mem::take(&mut self.module_source_value_classes)
            .into_iter()
            .map(|value| remapped_name(value, names))
            .collect();
        self.module_readable_value_classes =
            std::mem::take(&mut self.module_readable_value_classes)
                .into_iter()
                .map(|value| remapped_name(value, names))
                .collect();
    }
}

fn remap_expression_facts(ir: &mut super::IrFile, expression: ExprId, names: &IdentityRemap<'_>) {
    if let Some(value) = ir.logical_type_mut(expression) {
        *value = ty(*value, names);
    }
    if let Some(value) = ir.deferred_local_types.get_mut(&expression) {
        *value = ty(*value, names);
    }
    if let Some(value) = ir.physical_type_mut(expression) {
        *value = ty(*value, names);
    }
    if let Some(value) = ir.call_declared_ret.get_mut(&expression) {
        *value = ty(*value, names);
    }
    if let Some(parameters) = ir.call_declared_params.get_mut(&expression) {
        tys(parameters, names);
    }
    if let Some(parameters) = ir.physical_call_parameters.get_mut(&expression) {
        tys(parameters, names);
    }
    if let Some(source_callee) = ir.suspend_call_declarations.get_mut(&expression) {
        callee(source_callee, names);
    }
    if let Some(access) = ir.module_member_accesses.get_mut(&expression) {
        module_member_access(access, names);
    }
    if let Some(call) = ir.jvm_protected_dependency_calls.get_mut(&expression) {
        name(&mut call.owner, names);
        tys(&mut call.parameters, names);
        call.result = ty(call.result, names);
    }
    if let Some(realization) = ir.jvm_overridden_call_realizations.get_mut(&expression) {
        name(&mut realization.declaration_owner, names);
    }
    if let Some(boundaries) = ir.declaration_argument_boundaries.get_mut(&expression) {
        declaration_argument_boundaries(boundaries, names);
    }
    if let Some(operation) = ir.value_class_type_operations.get_mut(&expression) {
        name(&mut operation.boxed_owner, names);
        operation.carrier = ty(operation.carrier, names);
    }
    if let Some(point) = ir.intrinsic_suspension_points.get_mut(&expression) {
        intrinsic_suspension_point(point, names);
    }
    if let Some(splice) = ir.inline_property_access.splices.get_mut(&expression) {
        for substitution in &mut splice.substitutions {
            substitution.value = ty(substitution.value, names);
        }
    }
    if let Some(substitutions) = ir.reified_call_subst.get_mut(&expression) {
        for (_, value) in substitutions {
            *value = ty(*value, names);
        }
    }
    if let Some(substitutions) = ir.inline_call_type_arguments.get_mut(&expression) {
        for (_, value) in substitutions {
            *value = ty(*value, names);
        }
    }
    if let Some(value) = ir.inline_declared_type_mut(expression) {
        *value = ty(*value, names);
    }
    if let Some(owner) = ir.expression_owners.get_mut(&expression) {
        name(owner, names);
    }
    if let Some(owner) = ir.dispatch_classes.get_mut(&expression) {
        name(owner, names);
    }
    if let Some(value) = ir.suspend_calls.get_mut(&expression) {
        *value = ty(*value, names);
    }
    if let Some(results) = ir.suspend_call_overridden_results.get_mut(&expression) {
        for value in results.iter_mut() {
            *value = ty(*value, names);
        }
    }
    if let Some(value) = ir.ext_call_source_receiver.get_mut(&expression) {
        *value = ty(*value, names);
    }
    if let Some(value) = ir.whens.exhaustive.get_mut(&expression) {
        *value = ty(*value, names);
    }
    if let Some(result) = ir.value_class_suspend_calls.get_mut(&expression) {
        value_class_suspend_result(result, names);
    }
    if let Some((classifier, underlying)) = ir.erased_value_constructions.get_mut(&expression) {
        name(classifier, names);
        *underlying = ty(*underlying, names);
    }
    if let Some(construction) = ir.annotation_constructions.get_mut(&expression) {
        name(&mut construction.interface, names);
        for (_, member) in &mut construction.members {
            *member = ty(*member, names);
        }
        construction
            .scopes
            .iter_mut()
            .flatten()
            .for_each(|value| name(value, names));
    }
    if let Some(classifier) = ir.callable_reference_names.get_mut(&expression) {
        name(classifier, names);
    }
    if let Some(provenance) = ir.callable_reference_provenance.get_mut(&expression) {
        local_class_name_provenance(provenance, names);
    }
}

impl super::IrFile {
    /// Rename every local classifier to the physical name a target gives it, from its provenance.
    ///
    /// A name is its lexical owner's physical name followed by its source segments and then its
    /// ordinal, each a nested component. A classifier with no lexical owner starts from
    /// `root(source, first)` instead, which names its FIRST component. That start is the only
    /// thing targets disagree on: the JVM nests the whole path in the declaring file's facade
    /// (`AKt$box$Local`), and a target without facade classes starts it in the package
    /// (`box$Local`).
    pub(crate) fn realize_local_class_names(
        &mut self,
        root: impl Fn(IrLocalClassNameRoot, &str) -> TypeName,
    ) {
        let classes = self
            .local_class_name_provenance
            .keys()
            .copied()
            .collect::<Vec<_>>();
        let mut physical = HashMap::default();
        for class in classes {
            physical_name(class, &root, self, &mut physical);
        }
        let identities = physical
            .into_iter()
            .map(|(class, physical)| (self.classes[class as usize].fq_name, physical))
            .collect();
        self.remap_classifier_identities(&identities);
    }

    /// [`Self::realize_local_class_names`] for a target without facade classes: a local
    /// classifier that no classifier owns starts in its declaring source's package, so the one
    /// local to a top-level `box` is `box$Local` and its first anonymous object `box$1`.
    pub fn realize_local_class_names_in_packages(&mut self) {
        self.realize_local_class_names(|source, first| {
            crate::types::type_name_child(source.package(), first)
        });
    }
}

fn physical_name(
    class: ClassId,
    root: &impl Fn(IrLocalClassNameRoot, &str) -> TypeName,
    ir: &super::IrFile,
    cache: &mut HashMap<ClassId, TypeName>,
) -> TypeName {
    if let Some(name) = cache.get(&class) {
        return *name;
    }
    // An owner declared outside executable code (a top-level or member classifier) already has its
    // physical identity; only local and anonymous classifiers are named from provenance.
    let Some(provenance) = ir.local_class_name_provenance.get(&class) else {
        return ir.classes[class as usize].fq_name;
    };
    let ordinal = provenance.ordinal.map(|ordinal| ordinal.to_string());
    let mut components = provenance
        .segments
        .iter()
        .map(String::as_str)
        .chain(ordinal.as_deref());
    let mut name = match provenance.lexical_owner {
        Some(IrLocalClassOwner::Class(owner)) => physical_name(owner, root, ir, cache),
        Some(IrLocalClassOwner::External(owner)) => owner,
        None => {
            let first = components
                .next()
                .expect("a local classifier's provenance names at least one component");
            root(provenance.source, first)
        }
    };
    for component in components {
        name = crate::types::type_name_nested_child(name, component);
    }
    cache.insert(class, name);
    name
}

fn property_override(edge: &mut super::IrPropertyOverride, names: &IdentityRemap<'_>) {
    if let super::IrPropertyImplementation::Lexical { owner, .. } = &mut edge.implementation {
        name(owner, names);
    }
    name(&mut edge.implementation_owner, names);
    name(&mut edge.overridden_owner, names);
    edge.declared_type = ty(edge.declared_type, names);
    edge.applied_type = ty(edge.applied_type, names);
    edge.implementation_type = ty(edge.implementation_type, names);
    edge.declared_receiver = edge.declared_receiver.map(|value| ty(value, names));
    edge.implementation_receiver = edge.implementation_receiver.map(|value| ty(value, names));
    for context in edge
        .declared_contexts
        .iter_mut()
        .chain(&mut edge.implementation_contexts)
    {
        *context = ty(*context, names);
    }
}

fn function_override(edge: &mut super::IrFunctionOverride, names: &IdentityRemap<'_>) {
    name(&mut edge.implementation_owner, names);
    name(&mut edge.overridden_owner, names);
    tys(&mut edge.declared_parameters, names);
    edge.declared_result = ty(edge.declared_result, names);
    tys(&mut edge.applied_parameters, names);
    edge.applied_result = ty(edge.applied_result, names);
    tys(&mut edge.implementation_parameters, names);
    edge.implementation_result = ty(edge.implementation_result, names);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{
        IrCallableReference, IrConst, IrDeclarationArgumentBoundary, IrFunction,
        IrModuleMemberAccess, IrProgressionSource, IrRuntimeFunction, IrSamMethod, IrSamTarget,
        IrValueClassTypeOperation, IrValueClassTypeRole,
    };

    fn resolved(value: Ty) -> crate::fir::ResolvedTy {
        crate::fir::ResolvedTy::new(value).expect("test type is publishable")
    }

    #[test]
    fn classifier_remap_follows_a_specialization_chain_to_its_terminal_identity() {
        let declaration = crate::types::type_name("sample/Declaration");
        let intermediate = crate::types::type_name("sample/Intermediate");
        let terminal = crate::types::type_name("sample/Terminal");
        let names = HashMap::from_iter([(declaration, intermediate), (intermediate, terminal)]);

        assert_eq!(
            remapped_name(declaration, &IdentityRemap::classifiers(&names)),
            terminal
        );
        assert_eq!(
            ty(
                Ty::obj_name(declaration),
                &IdentityRemap::classifiers(&names)
            ),
            Ty::obj_name(terminal)
        );
    }

    #[test]
    fn a_cast_erasure_follows_the_classifier_remap_with_its_operand() {
        let mut ir = crate::ir::IrFile::default();
        let before = crate::types::type_name("sample/Local");
        let after = crate::types::type_name("sample/Renamed");
        let value = ir.add_expr(IrExpr::Const(IrConst::Null));
        let cast = ir.add_expr(
            IrExpr::type_op(
                crate::ir::IrTypeOp::Cast,
                value,
                Ty::ty_param("T", Ty::obj_name(before)),
            )
            .with_erased(Some(Ty::obj_name(before))),
        );

        ir.remap_classifier_identities(&HashMap::from_iter([(before, after)]));

        let IrExpr::TypeOp { erased, .. } = ir.expr(cast) else {
            panic!("a cast stays a type operation");
        };
        assert_eq!(*erased, Some(Ty::obj_name(after)));
    }

    #[test]
    fn class_copy_retains_original_context_when_its_current_enclosure_changes() {
        let mut ir = crate::ir::IrFile::default();
        let source_owner = crate::types::type_name("sample/SourceOwner");
        let target_owner = crate::types::type_name("sample/TargetOwner");
        let owner = ir.add_class(crate::ir::IrClass::synthetic(source_owner));
        let mut original = crate::ir::IrClass::synthetic(source_owner.nested_child("Original"));
        original.declaration_context = Some(IrClassDeclarationContext::ClassInitializer {
            owner: source_owner,
        });
        original.enclosure = Some(crate::ir::IrEnclosure::ClassInitializer(owner));
        let mut copy = original.clone();
        copy.enclosure = Some(crate::ir::IrEnclosure::File);
        copy.fq_name = source_owner.nested_child("Copy");
        let original = ir.add_class(original);
        let copy = ir.add_class(copy);

        ir.remap_classifier_identities(&HashMap::from_iter([(source_owner, target_owner)]));

        for class in [original, copy] {
            assert_eq!(
                ir.classes[class as usize].declaration_context,
                Some(IrClassDeclarationContext::ClassInitializer {
                    owner: target_owner
                })
            );
        }
        assert_eq!(
            ir.classes[original as usize].enclosure,
            Some(crate::ir::IrEnclosure::ClassInitializer(owner))
        );
        assert_eq!(
            ir.classes[copy as usize].enclosure,
            Some(crate::ir::IrEnclosure::File)
        );
        assert_eq!(ir.classes[owner as usize].fq_name, target_owner);
    }

    #[test]
    fn remaps_every_type_carrier_inside_expressions() {
        let source = crate::types::type_name("sample/Source");
        let target = crate::types::type_name("sample/Target");
        let source_ty = Ty::obj_name(source);
        let target_ty = Ty::obj_name(target);
        let names = HashMap::from_iter([(source, target)]);

        let mut callable = IrExpr::CallableReference(Box::new(IrCallableReference {
            target: IrCallableReferenceTarget::FunctionValueConversion { ordinal: 0 },
            adapter: 0,
            captures: Vec::new(),
            bound_receiver: None,
            bound_contexts: 0,
            function_type: source_ty,
            declaration_parameters: vec![source_ty].into_boxed_slice(),
            declaration_result: source_ty,
            declaration_suspend: false,
            adaptation: Some(Box::new(crate::fir::FirReferenceAdaptation {
                arguments: Vec::new().into_boxed_slice(),
                parameter_types: vec![resolved(source_ty)].into_boxed_slice(),
                result_type: resolved(source_ty),
                suspend_conversion: false,
            })),
            adapter_input_types: Box::default(),
            reflection_owner: Some(source),
            reflective_classifiers: None,
        }));
        remap_expression(&mut callable, &IdentityRemap::classifiers(&names));
        let IrExpr::CallableReference(callable) = callable else {
            unreachable!()
        };
        assert_eq!(callable.function_type, target_ty);
        assert_eq!(callable.declaration_parameters.as_ref(), &[target_ty]);
        assert_eq!(callable.declaration_result, target_ty);
        assert_eq!(callable.reflection_owner, Some(target));
        let adaptation = callable.adaptation.expect("adaptation retained");
        assert_eq!(adaptation.parameter_types[0].get(), target_ty);
        assert_eq!(adaptation.result_type.get(), target_ty);

        let mut lambda = IrExpr::Lambda {
            impl_fn: 0,
            arity: 0,
            captures: Vec::new(),
            sam: Some(Box::new(IrSamTarget {
                classifier: source,
                method: "apply".to_string(),
                method_target: IrSamMethod::FunctionTypeInvoke,
                parameters: vec![source_ty],
                contravariant_parameters: vec![false],
                result: source_ty,
                declared_parameters: vec![source_ty],
                declared_result: source_ty,
                interface_parameters: vec![source_ty],
                interface_result: source_ty,
                context_count: 0,
                has_receiver: false,
                suspend: false,
                source_suspend: false,
                requires_object_dispatch: true,
                class_realization: false,
                overridden_results: vec![source_ty],
                dispatch_methods: vec![crate::ir::IrSamMethodFrame {
                    method: Some(IrSamMethod::External(
                        crate::fir::ExternalCallableId::from_raw(71),
                    )),
                    parameters: vec![source_ty],
                    result: source_ty,
                }],
                default_methods: vec![crate::ir::IrSamMethodFrame {
                    method: None,
                    parameters: vec![source_ty],
                    result: source_ty,
                }],
                function_adapter: false,
                wraps_function_value: false,
                nullable: false,
                kotlin_interface: true,
                parameter_identities: Vec::new(),
                type_parameters: Vec::new(),
                placement: crate::ir::IrSamPlacement::ThisFile,
            })),
            inline_body: None,
        };
        remap_expression(&mut lambda, &IdentityRemap::classifiers(&names));
        let IrExpr::Lambda { sam: Some(sam), .. } = lambda else {
            unreachable!()
        };
        assert_eq!(sam.classifier, target);
        assert!(sam.requires_object_dispatch);
        assert_eq!(sam.overridden_results, vec![target_ty]);
        assert_eq!(
            sam.dispatch_methods[0].method,
            Some(IrSamMethod::External(
                crate::fir::ExternalCallableId::from_raw(71)
            ))
        );
        for frame in sam.dispatch_methods.iter().chain(&sam.default_methods) {
            assert_eq!(frame.parameters, vec![target_ty]);
            assert_eq!(frame.result, target_ty);
        }

        let runtime = || IrRuntimeFunction {
            function: crate::fir::ExternalCallableId::from_raw(1),
            parameters: vec![source_ty],
            result: source_ty,
        };
        let mut range = IrCheckedOperation::RangeLoop {
            variable: 0,
            variable_name: None,
            destructuring_container: false,
            variable_ty: source_ty,
            counter: source_ty,
            source: IrProgressionSource::Step {
                nested: Box::new(IrProgressionSource::Literal {
                    operation: crate::fir::FirRangeOperation::Through,
                    start: 0,
                    end: 1,
                }),
                step: 2,
                last_element: runtime(),
                failure: crate::ir::IrRuntimeConstruction {
                    classifier: crate::libraries::RuntimeExceptionKind::IllegalArgument
                        .classifier(),
                    constructor: crate::fir::ExternalCallableId::from_raw(2),
                    parameters: vec![Ty::String],
                },
            },
            unsigned_compare: Some(runtime()),
            body: 3,
            label: String::new(),
            with_index: None,
        };
        checked_operation(&mut range, &IdentityRemap::classifiers(&names));
        let IrCheckedOperation::RangeLoop {
            counter,
            source: IrProgressionSource::Step { last_element, .. },
            unsigned_compare: Some(unsigned_compare),
            ..
        } = range
        else {
            unreachable!()
        };
        assert_eq!(counter, target_ty);
        assert_eq!(last_element.parameters, vec![target_ty]);
        assert_eq!(last_element.result, target_ty);
        assert_eq!(unsigned_compare.parameters, vec![target_ty]);
        assert_eq!(unsigned_compare.result, target_ty);
    }

    #[test]
    fn remaps_expression_side_tables_and_file_classifier_keys() {
        let source = crate::types::type_name("sample/Source");
        let target = crate::types::type_name("sample/Target");
        let source_ty = Ty::obj_name(source);
        let target_ty = Ty::obj_name(target);
        let names = HashMap::from_iter([(source, target)]);
        let mut ir = super::super::IrFile::default();
        let expression = ir.add_expr(IrExpr::Const(IrConst::Int(0)));

        ir.deferred_local_types.insert(expression, source_ty);
        ir.module_member_accesses.insert(
            expression,
            IrModuleMemberAccess::Callable {
                target: crate::fir::CallableId::from_raw(1),
                selected_parameters: vec![source_ty].into_boxed_slice(),
            },
        );
        ir.declaration_argument_boundaries.insert(
            expression,
            vec![IrDeclarationArgumentBoundary {
                argument: expression,
                parameter: 0,
                declaration: source_ty,
                retarget_coercion: false,
            }]
            .into_boxed_slice(),
        );
        ir.value_class_type_operations.insert(
            expression,
            IrValueClassTypeOperation {
                boxed_owner: source,
                carrier: source_ty,
                role: IrValueClassTypeRole::Box,
            },
        );
        remap_expression_facts(&mut ir, expression, &IdentityRemap::classifiers(&names));

        assert_eq!(ir.deferred_local_types[&expression], target_ty);
        let IrModuleMemberAccess::Callable {
            selected_parameters,
            ..
        } = &ir.module_member_accesses[&expression]
        else {
            unreachable!()
        };
        assert_eq!(selected_parameters.as_ref(), &[target_ty]);
        assert_eq!(
            ir.declaration_argument_boundaries[&expression][0].declaration,
            target_ty
        );
        assert_eq!(
            ir.value_class_type_operations[&expression],
            IrValueClassTypeOperation {
                boxed_owner: target,
                carrier: target_ty,
                role: IrValueClassTypeRole::Box,
            }
        );

        ir.classifier_roles
            .insert(source, crate::types::ClassifierRole::FunctionOfArity(0));
        ir.companion_clinit_bodies.insert(source, expression);
        ir.class_static_local_functions.insert(0, source);
        ir.remap_classifier_identities(&names);
        assert!(ir.classifier_roles.contains_key(&target));
        assert_eq!(ir.companion_clinit_bodies[&target], expression);
        assert_eq!(ir.class_static_local_functions[&0], target);
    }

    #[test]
    fn reachable_remap_reports_a_lambda_implementation_detached_from_another_site() {
        let source = crate::types::type_name("sample/Source");
        let target = crate::types::type_name("sample/Target");
        let names = HashMap::from_iter([(source, target)]);
        let mut ir = super::super::IrFile::default();
        let returned = ir.add_expr(IrExpr::UnitInstance);
        let implementation = ir.add_fun(IrFunction {
            name: "invoke".to_string(),
            params: vec![Ty::obj_name(source)],
            ret: Ty::obj_name(source),
            body: Some(returned),
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        let reachable_inline_body = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::local(implementation)),
            dispatch_receiver: None,
            args: Vec::new(),
        });
        let reachable = ir.add_expr(IrExpr::Lambda {
            impl_fn: implementation,
            arity: 0,
            captures: Vec::new(),
            sam: None,
            inline_body: Some(reachable_inline_body),
        });
        let other_inline_body = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::local(implementation)),
            dispatch_receiver: None,
            args: Vec::new(),
        });
        let other = ir.add_expr(IrExpr::Lambda {
            impl_fn: implementation,
            arity: 0,
            captures: Vec::new(),
            sam: None,
            inline_body: Some(other_inline_body),
        });
        ir.inline_only_fns.insert(implementation);
        ir.must_inline_lambdas.insert(implementation);

        let detached = ir.remap_reachable_classifier_identities(
            &names,
            [reachable],
            &HashSet::from_iter([reachable, reachable_inline_body]),
            &mut HashSet::default(),
        );

        assert_eq!(detached.len(), 1);
        assert_eq!(detached[0].source, implementation);
        assert_eq!(detached[0].parent, None);
        assert_eq!(detached[0].order, reachable);
        assert!(detached[0].class_site);
        assert!(matches!(
            ir.expr(reachable),
            IrExpr::Lambda { impl_fn, .. } if *impl_fn == detached[0].target
        ));
        assert!(matches!(
            ir.expr(other),
            IrExpr::Lambda { impl_fn, .. } if *impl_fn == implementation
        ));
        assert!(matches!(
            ir.expr(reachable_inline_body),
            IrExpr::Call { callee: call_callee, .. }
                if matches!(&**call_callee, Callee::Local { function, .. } if *function == detached[0].target)));
        assert!(matches!(
            ir.expr(other_inline_body),
            IrExpr::Call { callee: call_callee, .. }
                if matches!(&**call_callee, Callee::Local { function, .. } if *function == implementation)));
        assert!(ir.inline_only_fns.contains(&implementation));
        assert!(ir.must_inline_lambdas.contains(&implementation));
        assert!(!ir.inline_only_fns.contains(&detached[0].target));
        assert!(!ir.must_inline_lambdas.contains(&detached[0].target));
        assert_eq!(
            ir.functions[detached[0].target as usize].params,
            vec![Ty::obj_name(target)]
        );
        assert_eq!(
            ir.functions[detached[0].target as usize].ret,
            Ty::obj_name(target)
        );
    }

    #[test]
    fn reachable_remap_keeps_a_consumed_lambda_implementation_consumed_on_its_copy() {
        let source = crate::types::type_name("sample/Source");
        let target = crate::types::type_name("sample/Target");
        let names = HashMap::from_iter([(source, target)]);
        let mut ir = super::super::IrFile::default();
        let implementation = ir.add_fun(IrFunction {
            name: "invoke".to_string(),
            params: vec![Ty::obj_name(source)],
            ret: Ty::obj_name(source),
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        let reachable_inline_body = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::local(implementation)),
            dispatch_receiver: None,
            args: Vec::new(),
        });
        let reachable = ir.add_expr(IrExpr::Lambda {
            impl_fn: implementation,
            arity: 0,
            captures: Vec::new(),
            sam: None,
            inline_body: Some(reachable_inline_body),
        });
        let other_inline_body = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::local(implementation)),
            dispatch_receiver: None,
            args: Vec::new(),
        });
        let other = ir.add_expr(IrExpr::Lambda {
            impl_fn: implementation,
            arity: 0,
            captures: Vec::new(),
            sam: None,
            inline_body: Some(other_inline_body),
        });
        ir.inline_only_fns.insert(implementation);
        ir.must_inline_lambdas.insert(implementation);

        let detached = ir.remap_reachable_classifier_identities(
            &names,
            [reachable],
            &HashSet::from_iter([reachable, reachable_inline_body]),
            &mut HashSet::default(),
        );

        assert_eq!(detached.len(), 1);
        assert_eq!(detached[0].source, implementation);
        assert_eq!(detached[0].parent, None);
        assert_eq!(detached[0].order, reachable);
        assert!(detached[0].class_site);
        assert!(matches!(
            ir.expr(reachable),
            IrExpr::Lambda { impl_fn, .. } if *impl_fn == detached[0].target
        ));
        assert!(matches!(
            ir.expr(other),
            IrExpr::Lambda { impl_fn, .. } if *impl_fn == implementation
        ));
        assert!(matches!(
            ir.expr(reachable_inline_body),
            IrExpr::Call { callee: call_callee, .. }
                if matches!(&**call_callee, Callee::Local { function, .. } if *function == detached[0].target)));
        assert!(matches!(
            ir.expr(other_inline_body),
            IrExpr::Call { callee: call_callee, .. }
                if matches!(&**call_callee, Callee::Local { function, .. } if *function == implementation)));
        assert!(ir.inline_only_fns.contains(&implementation));
        assert!(ir.must_inline_lambdas.contains(&implementation));
        // A splice consumed the source's body, so the copy is that consumed implementation too.
        assert!(ir.functions[detached[0].target as usize].body.is_none());
        assert!(ir.inline_only_fns.contains(&detached[0].target));
        assert!(ir.must_inline_lambdas.contains(&detached[0].target));
        assert_eq!(
            ir.functions[detached[0].target as usize].params,
            vec![Ty::obj_name(target)]
        );
        assert_eq!(
            ir.functions[detached[0].target as usize].ret,
            Ty::obj_name(target)
        );
    }

    #[test]
    fn reachable_remap_detaches_an_implementation_owned_by_the_remapped_class() {
        let source = crate::types::type_name("sample/Source");
        let target = crate::types::type_name("sample/Target");
        let names = HashMap::from_iter([(source, target)]);
        let mut ir = super::super::IrFile::default();
        let implementation = ir.add_fun(IrFunction {
            name: "invoke".to_string(),
            params: vec![Ty::obj_name(source)],
            ret: Ty::obj_name(source),
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        let mut declaration = crate::plugins::synthetic_class("sample/Source");
        declaration.methods.push(implementation);
        let declaration = ir.add_class(declaration);
        ir.note_class_method(declaration, implementation);
        ir.add_class(crate::plugins::synthetic_class("sample/Target"));
        let reachable = ir.add_expr(IrExpr::Lambda {
            impl_fn: implementation,
            arity: 0,
            captures: Vec::new(),
            sam: None,
            inline_body: None,
        });

        let detached = ir.remap_reachable_classifier_identities(
            &names,
            [reachable],
            &HashSet::from_iter([reachable]),
            &mut HashSet::default(),
        );

        assert_eq!(detached.len(), 1);
        assert_eq!(detached[0].source, implementation);
        assert!(matches!(
            ir.expr(reachable),
            IrExpr::Lambda { impl_fn, .. } if *impl_fn == detached[0].target
        ));
        assert!(!ir.class_method_owners.contains_key(&detached[0].target));
        assert_eq!(
            ir.functions[detached[0].target as usize].params,
            vec![Ty::obj_name(target)]
        );
    }

    #[test]
    fn reachable_remap_detaches_a_consumed_lambda_direct_call() {
        let source = crate::types::type_name("sample/Source");
        let target = crate::types::type_name("sample/Target");
        let names = HashMap::from_iter([(source, target)]);
        let mut ir = super::super::IrFile::default();
        let implementation = ir.add_fun(IrFunction {
            name: "invoke".to_string(),
            params: vec![Ty::obj_name(source)],
            ret: Ty::obj_name(source),
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        ir.lambda_origins.insert(
            implementation,
            crate::ir::IrLambdaOrigin {
                identity: 0,
                lexical_owner: None,
                enclosing_name: "box".to_string(),
                binding_name: None,
                ordinal: 0,
                implementation_name: "box".to_string(),
                implementation_ordinal: 0,
                receiver_parameter: None,
                label: None,
                form: crate::ir::IrLambdaForm::Literal,
                explicit_suspend: false,
                restricted_receiver: false,
                result_spelling: Default::default(),
                class_provenance: None,
                deep_copy: false,
            },
        );
        let reachable = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::local(implementation)),
            dispatch_receiver: None,
            args: Vec::new(),
        });
        let other = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::local(implementation)),
            dispatch_receiver: None,
            args: Vec::new(),
        });

        let detached = ir.remap_reachable_classifier_identities(
            &names,
            [reachable],
            &HashSet::from_iter([reachable]),
            &mut HashSet::default(),
        );

        assert_eq!(detached.len(), 1);
        assert_eq!(detached[0].source, implementation);
        assert_eq!(detached[0].order, reachable);
        assert!(!detached[0].class_site);
        assert!(matches!(
            ir.expr(reachable),
            IrExpr::Call { callee: call_callee, .. }
                if matches!(&**call_callee, Callee::Local { function, .. } if *function == detached[0].target)));
        assert!(matches!(
            ir.expr(other),
            IrExpr::Call { callee: call_callee, .. }
                if matches!(&**call_callee, Callee::Local { function, .. } if *function == implementation)));
        assert_eq!(
            ir.functions[detached[0].target as usize].params,
            vec![Ty::obj_name(target)]
        );
        assert_eq!(
            ir.functions[detached[0].target as usize].ret,
            Ty::obj_name(target)
        );
    }

    #[test]
    fn reachable_remap_specializes_a_consumed_lambda_with_no_other_site() {
        let source = crate::types::type_name("sample/Source");
        let target = crate::types::type_name("sample/Target");
        let names = HashMap::from_iter([(source, target)]);
        let mut ir = super::super::IrFile::default();
        let implementation = ir.add_fun(IrFunction {
            name: "invoke".to_string(),
            params: vec![Ty::obj_name(source)],
            ret: Ty::obj_name(source),
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        ir.lambda_origins.insert(
            implementation,
            crate::ir::IrLambdaOrigin {
                identity: 0,
                lexical_owner: None,
                enclosing_name: "box".to_string(),
                binding_name: None,
                ordinal: 0,
                implementation_name: "box".to_string(),
                implementation_ordinal: 0,
                receiver_parameter: None,
                label: None,
                form: crate::ir::IrLambdaForm::Literal,
                explicit_suspend: false,
                restricted_receiver: false,
                result_spelling: Default::default(),
                class_provenance: None,
                deep_copy: false,
            },
        );
        let reachable = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::local(implementation)),
            dispatch_receiver: None,
            args: Vec::new(),
        });

        let detached = ir.remap_reachable_classifier_identities(
            &names,
            [reachable],
            &HashSet::from_iter([reachable]),
            &mut HashSet::default(),
        );

        assert_eq!(detached.len(), 1);
        assert_eq!(detached[0].source, implementation);
        assert!(!detached[0].class_site);
        assert!(matches!(
            ir.expr(reachable),
            IrExpr::Call { callee: call_callee, .. }
                if matches!(&**call_callee, Callee::Local { function, .. } if *function == detached[0].target)));
        assert_eq!(
            ir.functions[detached[0].target as usize].params,
            vec![Ty::obj_name(target)]
        );
        assert_eq!(
            ir.functions[detached[0].target as usize].ret,
            Ty::obj_name(target)
        );
    }

    #[test]
    fn reachable_remap_does_not_take_ownership_of_a_substituted_caller_lambda() {
        let source = crate::types::type_name("sample/Source");
        let target = crate::types::type_name("sample/Target");
        let names = HashMap::from_iter([(source, target)]);
        let mut ir = super::super::IrFile::default();
        let implementation = ir.add_fun(IrFunction {
            name: "invoke".to_string(),
            params: vec![Ty::obj_name(source)],
            ret: Ty::obj_name(source),
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        let caller_lambda = ir.add_expr(IrExpr::Lambda {
            impl_fn: implementation,
            arity: 0,
            captures: Vec::new(),
            sam: None,
            inline_body: None,
        });
        let copied_root = ir.add_expr(IrExpr::Block {
            stmts: vec![caller_lambda],
            value: None,
        });
        ir.inline_only_fns.insert(implementation);
        ir.must_inline_lambdas.insert(implementation);

        let detached = ir.remap_reachable_classifier_identities(
            &names,
            [copied_root],
            &HashSet::from_iter([copied_root]),
            &mut HashSet::default(),
        );

        assert!(detached.is_empty());
        assert!(matches!(
            ir.expr(caller_lambda),
            IrExpr::Lambda { impl_fn, .. } if *impl_fn == implementation
        ));
        assert_eq!(
            ir.functions[implementation as usize].params,
            vec![Ty::obj_name(source)]
        );
        assert_eq!(
            ir.functions[implementation as usize].ret,
            Ty::obj_name(source)
        );
        assert!(ir.inline_only_fns.contains(&implementation));
        assert!(ir.must_inline_lambdas.contains(&implementation));
    }
}
