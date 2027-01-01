//! The interface default bodies a classifier inherits without overriding, as override resolution
//! selected them.
//!
//! Pass 1 (or the checked publication of a body-local classifier) walks the classifier's interface
//! closure while the declaration providers are live, keeps the nearest declaration of every
//! override slot, and records each selected non-abstract member here with the direct
//! superinterface it is inherited through. A target backend maps one record to its own
//! realization (a compatibility forwarder, a holder republication, a value-class static); it never
//! walks the interface hierarchy or compares members again.

use super::layered_tables::LayeredMap;
use super::{DeclarationId, ExternalCallableId, ResolvedModuleIndex, ResolvedParameterIdentity};
use crate::types::{Ty, TypeName};

/// The members each source classifier inherits rather than declares, published by Pass 1: the
/// interface defaults it inherits without overriding and the dependency superclass members that
/// implement an interface member it does not override.
#[derive(Debug, Default, PartialEq)]
pub(super) struct InheritedMembers {
    pub(super) defaults: LayeredMap<DeclarationId, Box<[ResolvedInheritedDefault]>>,
    pub(super) superclass_members:
        LayeredMap<DeclarationId, Box<[super::ResolvedInheritedSuperclassMember]>>,
}

impl InheritedMembers {
    pub(super) fn freeze(&mut self) {
        self.defaults.freeze();
        self.superclass_members.freeze();
    }

    pub(super) fn fork(&self) -> Self {
        Self {
            defaults: self.defaults.fork(),
            superclass_members: self.superclass_members.fork(),
        }
    }

    pub(super) fn storage_bytes(&self) -> usize {
        let entry = std::mem::size_of::<DeclarationId>();
        self.defaults
            .values()
            .map(|defaults| {
                entry + defaults.len() * std::mem::size_of::<ResolvedInheritedDefault>()
            })
            .chain(self.superclass_members.values().map(|members| {
                entry
                    + members.len()
                        * std::mem::size_of::<super::ResolvedInheritedSuperclassMember>()
            }))
            .sum()
    }
}

/// The semantic name of an inherited member: a function's declared name, or the property an
/// accessor belongs to.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum InheritedMemberName {
    Function(Box<str>),
    PropertyGetter(Box<str>),
    PropertySetter(Box<str>),
}

/// The exact declaration whose annotations a compatibility override inherits. This can differ
/// from the interface body it calls when the superclass already carries the same member.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum InheritedDefaultAnnotationOrigin {
    Function(super::ResolvedFunctionOverrideTarget),
    Getter(super::ResolvedPropertyOverrideTarget),
    Setter(super::ResolvedPropertyOverrideTarget),
}

/// Where the selected declaration's body lives.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum InheritedDefaultBody {
    /// A body this module compiles.
    Module,
    /// A Kotlin dependency interface that publishes the body as its own interface method.
    DependencyInterfaceMethod(ExternalCallableId),
    /// A Kotlin dependency compiled with a receiver-first compatibility holder as the only body.
    DependencyHolder(ExternalCallableId),
    /// A Java interface's default method.
    JavaDefaultMethod,
}

/// One type parameter an inherited member declares: its semantic name (the identity its
/// occurrences in the member's types carry) and its declared bounds as the classifier's applied
/// supertype substitutes them.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InheritedTypeParameter {
    pub semantic_name: Box<str>,
    pub bounds: Box<[crate::fir::ResolvedTypeParameterBound]>,
}

/// One interface member a classifier inherits with a body and does not override.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedInheritedDefault {
    pub name: InheritedMemberName,
    /// The selected function declaration, which a `super` call through the classifier names; an
    /// accessor leaves it unset.
    pub function: Option<super::ResolvedFunctionOverrideTarget>,
    /// The exact selected property-accessor target; a function leaves it unset. A module getter and
    /// setter share their property's stable identity, while a dependency accessor retains the
    /// provider identity of that exact getter or setter.
    pub accessor: Option<super::ResolvedPropertyOverrideTarget>,
    /// Selected while the superclass's semantic member scope is live. Missing means that scope
    /// had no unique, identified annotation declaration; a target must refuse that record.
    pub annotation_origin: Option<InheritedDefaultAnnotationOrigin>,
    /// The interface that declares the selected member.
    pub declaring_interface: TypeName,
    /// The first declared direct superinterface of the classifier whose hierarchy carries this
    /// override slot, or `None` when the superclass's member scope already carries it. Forwarder
    /// ordering uses this supertype position while dispatch continues to name `dispatch_interface`.
    pub first_superinterface: Option<TypeName>,
    /// The first declared direct superinterface of the classifier through which the member is
    /// inherited (the declaring interface itself when the classifier lists it).
    pub dispatch_interface: TypeName,
    /// The declaration's own parameters (context parameters, then an extension receiver, then the
    /// value parameters or a setter's value), before any substitution.
    pub parameters: Box<[Ty]>,
    pub parameter_identities: Box<[ResolvedParameterIdentity]>,
    pub result: Ty,
    /// The results the module declarations' overridden members declare, before any substitution:
    /// what a function or a getter overrides. A target whose representation of the result depends
    /// on them (a scalar over a type parameter) reads them here. A setter and a dependency
    /// declaration, whose provider publishes its physical shape, leave them empty.
    pub overridden_results: Box<[Ty]>,
    /// The type-safe role of the collection declaration a function overrides (`contains` below
    /// `Collection`), as override selection found it in the declaring interface's closure. A
    /// realization that republishes the member checks the argument the way that declaration does.
    pub collection_barrier: Option<crate::libraries::CollectionBarrier>,
    /// The same parameters and result as the classifier sees them through its applied supertype
    /// (`f(value: String): String` for `I<String>`). A realization that specializes the inherited
    /// member declares these; a call to the inherited declaration still uses the declared shape.
    pub applied_parameters: Box<[Ty]>,
    pub applied_result: Ty,
    /// The declaration's own type parameters with their bounds as the classifier's applied
    /// supertype substitutes them, in declaration order. A realization that republishes the member
    /// declares them in its generic signature.
    pub type_parameters: Box<[InheritedTypeParameter]>,
    pub suspend: bool,
    /// The declaration's last physical parameter is its declared `vararg` (kotlinc's
    /// `ACC_VARARGS` condition for the compatibility surface that republishes it).
    pub vararg: bool,
    pub body: InheritedDefaultBody,
}

impl ResolvedModuleIndex {
    /// The interface defaults `classifier` inherits without overriding, in the order its interface
    /// closure reaches them. Absence means the classifier's override plan has not been finalized.
    pub fn inherited_defaults(
        &self,
        classifier: DeclarationId,
    ) -> Option<&[ResolvedInheritedDefault]> {
        self.inherited.defaults.get(&classifier).map(Box::as_ref)
    }

    pub(crate) fn publish_inherited_defaults(
        &mut self,
        classifier: DeclarationId,
        defaults: Vec<ResolvedInheritedDefault>,
    ) {
        assert!(
            self.classifier_header(classifier).is_some(),
            "inherited defaults require a published classifier"
        );
        for default in &defaults {
            assert!(
                matches!(
                    (&default.name, default.annotation_origin),
                    (_, None)
                        | (
                            InheritedMemberName::Function(_),
                            Some(InheritedDefaultAnnotationOrigin::Function(_))
                        )
                        | (
                            InheritedMemberName::PropertyGetter(_),
                            Some(InheritedDefaultAnnotationOrigin::Getter(_))
                        )
                        | (
                            InheritedMemberName::PropertySetter(_),
                            Some(InheritedDefaultAnnotationOrigin::Setter(_))
                        )
                ),
                "an inherited default keeps the annotation declaration's exact member role"
            );
            assert!(
                matches!(
                    (&default.name, default.function, default.accessor),
                    (InheritedMemberName::Function(_), Some(_), None)
                        | (InheritedMemberName::PropertyGetter(_), None, Some(_))
                        | (InheritedMemberName::PropertySetter(_), None, Some(_))
                ),
                "an inherited default publishes exactly its selected function or accessor target"
            );
            for ty in default
                .parameters
                .iter()
                .chain(default.applied_parameters.iter())
                .chain([&default.result, &default.applied_result])
            {
                assert!(
                    !ty.mentions_pending() && !ty.mentions_error(),
                    "an inherited default publishes only finalized types"
                );
            }
            assert_eq!(
                default.parameters.len(),
                default.parameter_identities.len(),
                "an inherited default publishes every parameter identity"
            );
            assert_eq!(
                default.parameters.len(),
                default.applied_parameters.len(),
                "an inherited default applies every declared parameter"
            );
        }
        assert!(
            self.inherited
                .defaults
                .insert(classifier, defaults.into_boxed_slice())
                .is_none(),
            "a source classifier may publish inherited defaults only once"
        );
    }
}
