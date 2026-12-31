//! The classifier facts a representation backend may inspect after semantic checking.
//!
//! The record and the interface that answers it live below the backends, so common IR and metadata
//! code can ask for a classifier without depending on the stage that freezes the records.

use std::sync::Arc;

use crate::libraries::LibraryType;
use crate::types::{type_parameter_source_name, Ty, TypeName, TypeVariance};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BackendFactError {
    UnpublishableClassifier(TypeName, UndeterminedType),
    IncompleteClassifier(TypeName),
    IncompleteAnnotation(TypeName),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UndeterminedType {
    Pending,
    Error,
}

/// What a C call needs of an interop struct class to pass it by value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CStructValueLayout {
    pub size: u32,
    pub align: u32,
    pub scalars: Box<[crate::libraries::CStructScalar]>,
}

/// Frozen classifier and declaration-name facts a backend may inspect after common lowering.
///
/// Callable/property lookup, overload sets, and source names are absent deliberately: checked IR
/// already owns every selected declaration identity and realization. A finalized module contract
/// may retain those opaque identities, but exposes no way to reopen their declarations. The
/// returned classifier is guaranteed not to contain `Ty::Pending`, `Ty::Error`, source type
/// references, or ordinary source-body payloads.
pub trait BackendClassifierSource {
    fn classifier(&self, classifier: TypeName) -> Option<Arc<BackendClassifierFact>>;

    /// The size, alignment and scalar leaves of an interop struct class, which a C call passes it
    /// by value by. Absent for any class that is not a plain interop struct.
    fn c_struct_layout(&self, _classifier: TypeName) -> Option<CStructValueLayout> {
        None
    }

    /// Own name evidence for an already-bound classifier or alias declaration. An outer `Some`
    /// preserves selected unknown evidence, rather than consulting another declaration.
    fn classifier_declaration_name(
        &self,
        declaration: crate::libraries::ClassifierDeclarationKey,
    ) -> Option<Option<crate::types::ClassifierDeclarationName>> {
        match declaration {
            crate::libraries::ClassifierDeclarationKey::Ordinary(identity) => self
                .classifier(identity)
                .map(|record| record.declaration_name.clone()),
            crate::libraries::ClassifierDeclarationKey::TypeAlias(_) => None,
        }
    }

    /// The dependency module whose declaration of `classifier` the module's own declaration
    /// redeclares, the way a platform module's class replaces a common module's on its classpath:
    /// the KLIB module the dependency's classifier record names, when the module declares
    /// `classifier` too. Only a view that federates the module with its dependencies can tell.
    fn redeclared_dependency_module(&self, _classifier: TypeName) -> Option<String> {
        None
    }

    /// Whether `ancestor` is `classifier` or one of the supertypes its facts publish, transitively.
    fn is_subclassifier(&self, classifier: TypeName, ancestor: TypeName) -> bool {
        is_subclassifier(self, classifier, ancestor)
    }

    /// The one most specific classifier, other than `Any`, that every one of `classifiers` is or
    /// inherits from: the common supertype kotlinc maps an intersection of them to. Several
    /// incomparable shared supertypes, or none, name no classifier.
    fn single_common_supertype(&self, classifiers: &[TypeName]) -> Option<TypeName> {
        let mut common: Option<Vec<TypeName>> = None;
        for &classifier in classifiers {
            let mut ancestors = vec![classifier];
            let mut seen = crate::fx_hash::HashSet::default();
            let mut pending = vec![classifier];
            while let Some(next) = pending.pop() {
                if !seen.insert(next) {
                    continue;
                }
                if let Some(fact) = self.classifier(next) {
                    for &supertype in fact.supertypes.iter() {
                        ancestors.push(supertype);
                        pending.push(supertype);
                    }
                }
            }
            common = Some(match common {
                None => ancestors,
                Some(shared) => shared
                    .into_iter()
                    .filter(|candidate| ancestors.contains(candidate))
                    .collect(),
            });
        }
        let shared = common?;
        let mut distinct = Vec::new();
        for candidate in shared {
            if candidate != crate::types::wk::any() && !distinct.contains(&candidate) {
                distinct.push(candidate);
            }
        }
        let shared = distinct;
        let most_specific = shared
            .iter()
            .copied()
            .filter(|candidate| {
                !shared
                    .iter()
                    .any(|other| other != candidate && self.is_subclassifier(*other, *candidate))
            })
            .collect::<Vec<_>>();
        match most_specific.as_slice() {
            [only] => Some(*only),
            _ => None,
        }
    }

    /// Every interface `classifier` is a proper subclassifier of, through the supertypes its facts
    /// publish, transitively: the interfaces an instance of `classifier` is an instance of.
    fn inherited_interfaces(&self, classifier: TypeName) -> Vec<TypeName> {
        let mut interfaces = Vec::new();
        let mut pending = self
            .classifier(classifier)
            .map(|fact| fact.supertypes.to_vec())
            .unwrap_or_default();
        let mut seen = crate::fx_hash::HashSet::default();
        while let Some(next) = pending.pop() {
            if !seen.insert(next) {
                continue;
            }
            if let Some(fact) = self.classifier(next) {
                if fact.is_interface() {
                    interfaces.push(next);
                }
                pending.extend(fact.supertypes.iter().copied());
            }
        }
        interfaces
    }

    /// Every builtin class (`String`, a primitive, an unsigned integer) whose classifier is a
    /// proper subtype of `classifier`, through the supertypes the classifier facts publish: the
    /// builtin values a target carrying them in representations of its own must count as
    /// instances of `classifier`.
    fn builtin_subtypes(&self, classifier: TypeName) -> Vec<crate::types::Ty> {
        crate::types::REPRESENTED_BUILTINS
            .into_iter()
            .filter(|builtin| {
                builtin
                    .kotlin_class_internal()
                    .is_some_and(|own| own != classifier && is_subclassifier(self, own, classifier))
            })
            .collect()
    }
}

/// Whether `ancestor` is `classifier` or one of the supertypes its facts publish, transitively.
fn is_subclassifier(
    source: &(impl BackendClassifierSource + ?Sized),
    classifier: TypeName,
    ancestor: TypeName,
) -> bool {
    let mut pending = vec![classifier];
    let mut seen = crate::fx_hash::HashSet::default();
    while let Some(next) = pending.pop() {
        if next == ancestor {
            return true;
        }
        if seen.insert(next) {
            if let Some(fact) = source.classifier(next) {
                pending.extend(fact.supertypes.iter().copied());
            }
        }
    }
    false
}

/// The exact classifier information representation backends may inspect after semantic checking.
/// Resolver candidate maps, constructors, constants, source keys, inline plans, contracts, and
/// parser-backed member identities cannot be represented here.
#[derive(Clone, Debug, PartialEq)]
pub struct BackendClassifierFact {
    /// Exact selected-provider classifier identity, independent of constructor selections.
    pub klib_identity: Option<crate::libraries::KlibClassIdentity>,
    pub runtime_exception: Option<crate::libraries::RuntimeExceptionLayout>,
    pub declaration_name: Option<crate::types::ClassifierDeclarationName>,
    pub access: crate::libraries::ClassifierAccess,
    pub is_kotlin: bool,
    /// A Kotlin builtin the platform realizes by a distinct class, as its provider published it
    /// ([`crate::libraries::LibraryType::mapped_builtin`]).
    pub mapped_builtin: bool,
    pub source: bool,
    pub outer_instance: Option<TypeName>,
    pub kind: crate::libraries::TypeKind,
    pub is_abstract: bool,
    pub is_extensible: bool,
    pub supertypes: Box<[TypeName]>,
    /// Resolved declaration annotations. A backend reads these to answer questions a plugin cannot
    /// answer for itself — whether ANOTHER file of this module carries an annotation whose generated
    /// declarations this file's emission must name.
    pub annotations: Box<[crate::types::ResolvedAnnotation]>,
    /// Number of leading semantic type parameters declared by this classifier itself. Remaining
    /// parameters are lexical captures used by common checking, not parameters of its backend
    /// declaration.
    pub own_type_parameter_count: usize,
    pub type_param_variances: Box<[TypeVariance]>,
    /// The names of those own parameters, in declaration order, as a generic signature spells them.
    pub own_type_parameter_names: Box<[String]>,
    /// The same parameters as [`Self::supertype_templates`] and the types of this classifier's
    /// members name them.
    pub own_type_parameter_keys: Box<[Box<str>]>,
    /// The direct supertypes as the declaration applies them, in terms of its own parameters:
    /// `Base<T?>` for `class Derived<T> : Base<T?>()`.
    pub supertype_templates: Box<[Ty]>,
    pub value_underlying: Option<Ty>,
    pub value_declaration: Option<crate::types::DeclaredValueClass>,
    /// The role its provider published for the declaration in type checks and casts.
    pub role: Option<crate::types::ClassifierRole>,
    /// The declared companion object: the name of the static field holding it and its classifier.
    /// Kotlin metadata publishes it for a dependency and the source declaration for this module.
    pub companion: Option<(Box<str>, TypeName)>,
    /// The static accessor realizing an enum's synthetic `entries` property, as its provider
    /// published it: present for an enum of this module and for a dependency enum that declares
    /// one, absent for an enum without (a Java enum, or a Kotlin enum compiled before `entries`).
    pub enum_entries_accessor: Option<EnumEntriesAccessor>,
    /// The classifier a source class's static `CREATOR` field is declared as: a `@JvmField`
    /// property named `CREATOR` of its companion. Dependencies publish none.
    pub creator_field_type: Option<TypeName>,
    /// For an annotation class, the elements its constructor declares: published by its provider
    /// for a dependency and read from the primary constructor for a source declaration.
    pub annotation_constructor: Option<AnnotationConstructorFact>,
}

/// The constructor of an annotation class: its elements in declaration order, which are the
/// constructor's parameters, and the one that is a `vararg`.
#[derive(Clone, Debug, PartialEq)]
pub struct AnnotationConstructorFact {
    pub elements: Box<[(Box<str>, Ty)]>,
    pub vararg: Option<usize>,
}

/// The exact static call target of an enum's `entries` accessor: its owner, physical name and
/// descriptor, carried from the provider's [`LibraryMember`](crate::libraries::LibraryMember).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnumEntriesAccessor {
    pub owner: TypeName,
    pub name: Box<str>,
    pub descriptor: Box<str>,
}

impl EnumEntriesAccessor {
    pub(crate) fn from_member(owner: TypeName, member: &crate::libraries::LibraryMember) -> Self {
        Self {
            owner: member.owner.unwrap_or(owner),
            name: member
                .physical_name
                .as_deref()
                .unwrap_or(&member.name)
                .into(),
            descriptor: member.descriptor.as_str().into(),
        }
    }
}

impl BackendClassifierFact {
    /// The header of a non-public class a library declares: a final class with the direct
    /// supertypes its declaration lists, which is all a backend asks of a class it never lowers.
    pub fn library_local_class(supertypes: Vec<TypeName>) -> Self {
        Self {
            klib_identity: None,
            runtime_exception: None,
            declaration_name: None,
            access: crate::libraries::ClassifierAccess::Private,
            is_kotlin: true,
            mapped_builtin: false,
            source: false,
            outer_instance: None,
            kind: crate::libraries::TypeKind::Class,
            is_abstract: false,
            is_extensible: false,
            supertypes: supertypes.into_boxed_slice(),
            annotations: Box::default(),
            own_type_parameter_count: 0,
            type_param_variances: Box::default(),
            own_type_parameter_names: Box::default(),
            own_type_parameter_keys: Box::default(),
            supertype_templates: Box::default(),
            value_underlying: None,
            value_declaration: None,
            role: None,
            companion: None,
            enum_entries_accessor: None,
            creator_field_type: None,
            annotation_constructor: None,
        }
    }

    pub(crate) fn from_library(classifier: TypeName, shape: &LibraryType) -> Self {
        Self {
            klib_identity: shape.klib_identity.clone(),
            runtime_exception: shape.runtime_exception,
            declaration_name: shape.declaration_name.clone(),
            access: shape.access,
            is_kotlin: shape.is_kotlin,
            mapped_builtin: shape.mapped_builtin,
            source: shape.source_file.is_some(),
            outer_instance: shape.outer_instance,
            kind: shape.kind,
            is_abstract: shape.inheritance.is_abstract,
            is_extensible: shape.inheritance.is_extensible,
            supertypes: shape
                .supertypes
                .iter_ids()
                .collect::<Vec<_>>()
                .into_boxed_slice(),
            annotations: shape.annotations.clone().into_boxed_slice(),
            own_type_parameter_count: shape.own_type_parameter_count,
            type_param_variances: shape.type_param_variances().to_vec().into_boxed_slice(),
            // A module provider keys its parameters by declaration; a signature spells them as
            // the source does.
            own_type_parameter_names: shape
                .type_params()
                .iter()
                .take(shape.own_type_parameter_count)
                .map(|name| type_parameter_source_name(name).to_owned())
                .collect(),
            own_type_parameter_keys: shape
                .type_params()
                .iter()
                .take(shape.own_type_parameter_count)
                .map(|name| Box::from(name.as_str()))
                .collect(),
            supertype_templates: shape.supertype_templates.clone().into_boxed_slice(),
            value_underlying: shape.value_underlying,
            value_declaration: shape.value_declaration.clone(),
            role: shape.classifier_role(),
            companion: shape
                .companion_object
                .as_ref()
                .map(|(field, companion)| (Box::from(field.as_str()), *companion)),
            enum_entries_accessor: shape
                .enum_entries_accessor
                .as_ref()
                .map(|accessor| EnumEntriesAccessor::from_member(classifier, accessor)),
            creator_field_type: None,
            annotation_constructor: shape.annotation_application().map(|application| {
                AnnotationConstructorFact {
                    elements: application
                        .parameters
                        .names
                        .iter()
                        .map(|name| Box::from(name.as_str()))
                        .zip(application.parameters.types.iter().copied())
                        .collect(),
                    vararg: application.parameters.vararg,
                }
            }),
        }
    }

    pub fn is_interface(&self) -> bool {
        matches!(
            self.kind,
            crate::libraries::TypeKind::Interface | crate::libraries::TypeKind::Annotation
        )
    }

    pub fn is_annotation(&self) -> bool {
        self.kind == crate::libraries::TypeKind::Annotation
    }

    pub fn is_enum(&self) -> bool {
        self.kind == crate::libraries::TypeKind::Enum
    }
}
