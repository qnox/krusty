//! The dispatch shape of every named class of the module, read from its declaration headers.
//!
//! A target that numbers vtable slots itself has to give a class the same numbers in every file
//! that dispatches through it, and only the declaring file has the class's IR. So the numbering is
//! computed from what every file can see alike: the stable headers of the module, frozen here
//! before Pass 2 starts. Each class records its superclass, its instance members in source order
//! with the carriers common lowering gives them ([`ResolvedModuleIndex::callable_carriers`]), and
//! the override edges the frontend selected for them. Every named interface records the same, plus
//! the interfaces it extends, so its members can be numbered once for the module. Nothing here is a
//! target decision.

use crate::fx_hash::{HashMap, HashSet};

use crate::fir::{
    CallableId, DeclarationFlags, DeclarationId, DeclarationKind, PropertyId,
    ResolvedDelegatedMember, ResolvedDelegatedMemberId, ResolvedFunctionOverrideTarget,
    ResolvedInterfaceDelegation, ResolvedModuleIndex, ResolvedPropertyOverrideTarget,
};
use crate::types::{any_member::AnyMember, SemanticCallRole, Ty, TypeName};

#[cfg(test)]
#[path = "module_classes/forwarder_tests.rs"]
mod forwarder_tests;

#[cfg(test)]
#[path = "module_classes/transformed_signature_tests.rs"]
mod transformed_signature_tests;

/// The named classes of one module, by identity.
#[derive(Debug, Default)]
pub struct ModuleClasses {
    classes: HashMap<TypeName, ModuleClass>,
    /// In declaration order, so numbering them visits them the same way in every process.
    interfaces: Vec<(TypeName, ModuleInterface)>,
    /// The dependency classes among `classes` that a local class of a dependency inline template
    /// extends ([`crate::fir::ResolvedDependencySuperclass::extended_by_inline_template`]).
    inline_template_superclasses: HashSet<TypeName>,
}

/// One named class: what its dispatch table is built from.
#[derive(Debug)]
pub struct ModuleClass {
    /// The declared superclass, or `None` for `kotlin.Any`.
    pub(crate) superclass: Option<TypeName>,
    /// A dependency class a module class extends, whose members are its provider's
    /// ([`crate::fir::ResolvedDependencySuperclass`]).
    pub(crate) dependency: bool,
    /// Function types among the declared supertypes, by arity.
    pub(crate) function_type_arities: Box<[usize]>,
    /// Instance members in source order.
    pub(crate) members: Box<[ModuleMember]>,
    pub(crate) function_overrides: Box<[ModuleFunctionOverride]>,
    pub(crate) property_overrides: Box<[ModulePropertyOverride]>,
    /// The forwarders its interface delegations (`I by d`) generate, in the order the declaring
    /// file creates them: delegation by delegation, each member's function, or getter then
    /// setter.
    pub(crate) forwarders: Box<[ModuleForwarder]>,
}

/// Which checked interface-delegation forwarder produced a [`ModuleForwarder`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DelegatedForwarderKey {
    Function(ResolvedDelegatedMemberId),
    PropertyGetter(ResolvedDelegatedMemberId),
    PropertySetter(ResolvedDelegatedMemberId),
}

/// One forwarder an interface delegation generates.
#[derive(Debug)]
pub(crate) struct ModuleForwarder {
    /// The checked interface-delegation member this forwarder realizes, when it comes from
    /// interface delegation rather than superclass inheritance.
    pub(crate) source: Option<DelegatedForwarderKey>,
    /// What it takes after the dispatch receiver and answers.
    pub(crate) parameters: Box<[Ty]>,
    pub(crate) result: Ty,
    /// A `suspend` function, which takes its caller's continuation after `parameters`.
    pub(crate) suspend: bool,
    /// The declarations it realizes, the delegated interface member first. A class member among
    /// them gives up its slot to the forwarder.
    pub(crate) realizes: Box<[ForwardedMember]>,
    /// The `kotlin.Any` member it realizes: an interface's redeclared `equals`, `hashCode` or
    /// `toString` keeps `kotlin.Any`'s, so its forwarder answers at that fixed slot.
    pub(crate) any_member: Option<AnyMember>,
    /// Whether it realizes a function type's `invoke`, which a call through the function type
    /// reaches by its operand count.
    pub(crate) invoke: bool,
}

/// A declaration a forwarder realizes.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ForwardedMember {
    Function(ResolvedFunctionOverrideTarget),
    Getter(ResolvedPropertyOverrideTarget),
    Setter(ResolvedPropertyOverrideTarget),
}

/// One named interface: what its member numbers are computed from.
#[derive(Debug)]
pub(crate) struct ModuleInterface {
    /// The interfaces it extends, in source order.
    pub(crate) interfaces: Box<[TypeName]>,
    /// Its members in source order.
    pub(crate) members: Box<[ModuleInterfaceMember]>,
    pub(crate) function_overrides: Box<[ModuleFunctionOverride]>,
    pub(crate) property_overrides: Box<[ModulePropertyOverride]>,
}

/// A member an interface declares or redeclares.
#[derive(Debug)]
pub(crate) enum ModuleInterfaceMember {
    Function {
        callable: CallableId,
        parameters: Box<[Ty]>,
        result: Ty,
        /// A `suspend` function, which takes its caller's continuation after `parameters`.
        suspend: bool,
    },
    Property {
        property: PropertyId,
        mutable: bool,
        /// What its accessors take after the dispatch receiver: its context parameters, then a
        /// member extension's receiver. A setter takes `value` after them.
        accessor_parameters: Box<[Ty]>,
        value: Ty,
    },
}

/// An instance member a table can hold: a declaration of the module, or of a dependency class a
/// module class extends ([`crate::fir::ResolvedDependencySuperclass`]).
#[derive(Debug)]
pub(crate) enum ModuleMember {
    Function {
        callable: ResolvedFunctionOverrideTarget,
        parameters: Box<[Ty]>,
        result: Ty,
        /// A `suspend` function, which takes its caller's continuation after `parameters`.
        suspend: bool,
    },
    Property {
        property: ResolvedPropertyOverrideTarget,
        /// What its accessors take after the dispatch receiver: its context parameters, then a
        /// member extension's receiver. A setter takes `value` after them.
        accessor_parameters: Box<[Ty]>,
        value: Ty,
        /// What its getter answers: `value`, or the field's type when the getter reads an
        /// explicit backing field.
        getter_value: Ty,
        /// Whether the member is reached through its getter (and setter) rather than its field
        /// alone: it is open, abstract or an override, an interface member is implemented by it,
        /// or the declaration has an accessor body of its own.
        getter: bool,
        setter: bool,
    },
}

/// A function override edge of a class's own member.
#[derive(Debug)]
pub(crate) struct ModuleFunctionOverride {
    pub(crate) implementation: ResolvedFunctionOverrideTarget,
    pub(crate) overridden_owner: TypeName,
    pub(crate) overridden: ResolvedFunctionOverrideTarget,
    pub(crate) overridden_is_interface: bool,
    pub(crate) overridden_role: Option<SemanticCallRole>,
    /// The `kotlin.Any` member the overridden declaration is, from its declared signature.
    pub(crate) any_member: Option<AnyMember>,
}

/// A property override edge of a class's own member.
#[derive(Debug)]
pub(crate) struct ModulePropertyOverride {
    pub(crate) implementation: ResolvedPropertyOverrideTarget,
    pub(crate) overridden: ResolvedPropertyOverrideTarget,
    pub(crate) overridden_is_interface: bool,
    pub(crate) declared_type: Ty,
    pub(crate) implementation_type: Ty,
    /// A member extension's receiver on each side (`val T.v` over `val Int.v`), `None` for a
    /// member property. It crosses an accessor like the value does, so it decides a bridge too.
    pub(crate) declared_receiver: Option<Ty>,
    pub(crate) implementation_receiver: Option<Ty>,
    /// The context parameters on each side, which lead the accessors' operands.
    pub(crate) declared_contexts: Vec<Ty>,
    pub(crate) implementation_contexts: Vec<Ty>,
    pub(crate) depth: u32,
}

impl ModulePropertyOverride {
    /// The value and receiver types either side of the edge carries.
    fn carried_types(&self) -> impl Iterator<Item = Ty> + '_ {
        [self.declared_type, self.implementation_type]
            .into_iter()
            .chain(self.declared_receiver)
            .chain(self.implementation_receiver)
            .chain(self.declared_contexts.iter().copied())
            .chain(self.implementation_contexts.iter().copied())
    }
}

impl ModuleClass {
    /// Every type a member of this class carries, as a target asks how it represents them.
    pub(crate) fn carried_types(&self) -> impl Iterator<Item = Ty> + '_ {
        self.members
            .iter()
            .flat_map(|member| match member {
                ModuleMember::Function {
                    parameters, result, ..
                } => parameters
                    .iter()
                    .copied()
                    .chain([*result])
                    .collect::<Vec<_>>(),
                ModuleMember::Property { .. } => Vec::new(),
            })
            .chain(
                self.property_overrides
                    .iter()
                    .flat_map(ModulePropertyOverride::carried_types),
            )
    }
}

impl ModuleInterface {
    /// Every type a member of this interface carries, as a target asks how it represents them.
    pub(crate) fn carried_types(&self) -> impl Iterator<Item = Ty> + '_ {
        self.members
            .iter()
            .flat_map(|member| match member {
                ModuleInterfaceMember::Function {
                    parameters, result, ..
                } => parameters
                    .iter()
                    .copied()
                    .chain([*result])
                    .collect::<Vec<_>>(),
                ModuleInterfaceMember::Property { .. } => Vec::new(),
            })
            .chain(
                self.property_overrides
                    .iter()
                    .flat_map(ModulePropertyOverride::carried_types),
            )
    }
}

impl ModuleClasses {
    /// The dependency classes `superclasses` alone, for numbering the ones body-local classes
    /// extend without a module-wide plan.
    pub fn of_dependency_superclasses(
        superclasses: &[crate::fir::ResolvedDependencySuperclass],
    ) -> Self {
        Self {
            classes: superclasses
                .iter()
                .map(|superclass| (superclass.classifier, dependency_class(superclass)))
                .collect(),
            interfaces: Vec::new(),
            inline_template_superclasses: HashSet::default(),
        }
    }

    /// Give the member `callable` the parameters and result a compiler plugin's transform left its
    /// function with, so a slot is typed by what the emitted body takes: a plugin appends
    /// parameters the declaration's header never listed.
    pub(crate) fn set_transformed_signature(
        &mut self,
        callable: CallableId,
        parameters: &[Ty],
        result: Ty,
    ) {
        let members = self
            .classes
            .values_mut()
            .filter(|class| !class.dependency)
            .flat_map(|class| class.members.iter_mut());
        for member in members {
            if let ModuleMember::Function {
                callable: ResolvedFunctionOverrideTarget::Module(own),
                parameters: carried,
                result: answered,
                ..
            } = member
            {
                if *own == callable {
                    *carried = parameters.into();
                    *answered = result;
                }
            }
        }
        let members = self
            .interfaces
            .iter_mut()
            .flat_map(|(_, interface)| interface.members.iter_mut());
        for member in members {
            if let ModuleInterfaceMember::Function {
                callable: own,
                parameters: carried,
                result: answered,
                ..
            } = member
            {
                if *own == callable {
                    *carried = parameters.into();
                    *answered = result;
                }
            }
        }
    }

    /// Give dispatch the same physical carriers as the emitted bodies and per-file tables.
    fn realize_carriers(&mut self, remap: &crate::ir::IdentityRemap<'_>) {
        let ty = |carrier: &mut Ty| *carrier = crate::ir::remap_type(*carrier, remap);
        let operands = |parameters: &mut [Ty]| parameters.iter_mut().for_each(ty);
        let property_overrides = |overrides: &mut [ModulePropertyOverride]| {
            for edge in overrides {
                ty(&mut edge.declared_type);
                ty(&mut edge.implementation_type);
                edge.declared_receiver.iter_mut().for_each(ty);
                edge.implementation_receiver.iter_mut().for_each(ty);
                operands(&mut edge.declared_contexts);
                operands(&mut edge.implementation_contexts);
            }
        };
        for class in self.classes.values_mut().filter(|class| !class.dependency) {
            for member in &mut class.members {
                match member {
                    ModuleMember::Function {
                        parameters, result, ..
                    } => {
                        operands(parameters);
                        ty(result);
                    }
                    ModuleMember::Property {
                        accessor_parameters,
                        value,
                        getter_value,
                        ..
                    } => {
                        operands(accessor_parameters);
                        ty(value);
                        ty(getter_value);
                    }
                }
            }
            for forwarder in &mut class.forwarders {
                operands(&mut forwarder.parameters);
                ty(&mut forwarder.result);
            }
            property_overrides(&mut class.property_overrides);
        }
        for (_, interface) in &mut self.interfaces {
            for member in &mut interface.members {
                match member {
                    ModuleInterfaceMember::Function {
                        parameters, result, ..
                    } => {
                        operands(parameters);
                        ty(result);
                    }
                    ModuleInterfaceMember::Property {
                        accessor_parameters,
                        value,
                        ..
                    } => {
                        operands(accessor_parameters);
                        ty(value);
                    }
                }
            }
            property_overrides(&mut interface.property_overrides);
        }
    }

    pub(crate) fn class(&self, classifier: TypeName) -> Option<&ModuleClass> {
        self.classes.get(&classifier)
    }

    /// Whether `classifier` is a dependency class a module class extends, which the support unit
    /// materializing it lays out for that subclass ([`crate::fir::ResolvedDependencySuperclass`]).
    pub fn is_dependency_class(&self, classifier: TypeName) -> bool {
        self.classes
            .get(&classifier)
            .is_some_and(|class| class.dependency)
    }

    /// Whether a local class of a dependency inline template extends the dependency class
    /// `classifier`: wherever a call expands that template, a file other than the one
    /// materializing the class extends it, though [`Self::subclasses_of`] names no class for it.
    pub fn is_inline_template_superclass(&self, classifier: TypeName) -> bool {
        self.inline_template_superclasses.contains(&classifier)
    }

    pub fn iter(&self) -> impl Iterator<Item = (TypeName, &ModuleClass)> {
        self.classes.iter().map(|(name, class)| (*name, class))
    }

    /// The named class and interface classifier identities this module's plan covers.
    pub fn classifier_names(&self) -> impl Iterator<Item = TypeName> + '_ {
        self.classes
            .keys()
            .copied()
            .chain(self.interfaces.iter().map(|(name, _)| *name))
    }

    /// The member of `class`, or of the nearest superclass of the module that has one, that
    /// realizes the dependency property getter `getter`: the class's own override, or the
    /// forwarder an interface delegation generates for it. The key is the one the module plan
    /// numbers that member under, so every file reaches it at the same slot.
    pub fn dependency_getter_implementation(
        &self,
        class: TypeName,
        getter: crate::fir::ExternalCallableId,
    ) -> Option<super::module_slots::PlanKey> {
        let target = ResolvedPropertyOverrideTarget::External(getter);
        let mut at = Some(class);
        while let Some(name) = at {
            let declared = self.classes.get(&name)?;
            if let Some(edge) = declared
                .property_overrides
                .iter()
                .find(|edge| edge.overridden == target)
            {
                return Some(super::module_slots::PlanKey::accessor(
                    edge.implementation,
                    false,
                ));
            }
            if let Some(ordinal) = declared.forwarders.iter().position(|forwarder| {
                forwarder
                    .realizes
                    .iter()
                    .any(|member| matches!(member, ForwardedMember::Getter(property) if *property == target))
            }) {
                return Some(super::module_slots::PlanKey::Forwarder {
                    class: name,
                    ordinal: u32::try_from(ordinal).expect("too many forwarders"),
                });
            }
            at = declared.superclass;
        }
        None
    }

    /// The named classes of the module whose declared superclass is `superclass`.
    pub fn subclasses_of(&self, superclass: TypeName) -> impl Iterator<Item = TypeName> + '_ {
        self.classes
            .iter()
            .filter(move |(_, class)| class.superclass == Some(superclass))
            .map(|(name, _)| *name)
    }

    /// The named interfaces, in declaration order.
    pub(crate) fn interfaces(&self) -> impl Iterator<Item = (TypeName, &ModuleInterface)> {
        self.interfaces
            .iter()
            .map(|(name, interface)| (*name, interface))
    }

    #[cfg(test)]
    pub(super) fn insert_interface_for_test(&mut self, name: TypeName, interface: ModuleInterface) {
        self.interfaces.push((name, interface));
    }

    /// Every type a class or interface member carries.
    pub fn carried_types(&self) -> impl Iterator<Item = Ty> + '_ {
        self.classes
            .values()
            .flat_map(ModuleClass::carried_types)
            .chain(
                self.interfaces
                    .iter()
                    .flat_map(|(_, interface)| interface.carried_types()),
            )
    }

    /// Every named, non-local class of `index` that has an instance table (not an annotation or
    /// an `object` expression), and every named interface.
    pub(crate) fn from_resolved_index(
        index: &ResolvedModuleIndex,
        represents: &dyn Fn(TypeName) -> bool,
        realizes: &crate::ir::IdentityRemap<'_>,
    ) -> Self {
        let realized_classifier = |name| realizes.classifier(name);
        let implements_an_interface = interface_implementations(index);
        let mut classes = HashMap::default();
        let mut interfaces = Vec::new();
        for raw in 0..index.declaration_count() {
            let declaration = DeclarationId::from_raw(
                u32::try_from(raw).expect("too many stable declarations for a packed id"),
            );
            let Some(classifier) = index.classifier_header(declaration) else {
                continue;
            };
            let Some(header) = index.declaration_header(declaration) else {
                continue;
            };
            let flags = header.flags;
            if index.source_fragments().is_replaced_expect(declaration)
                || index.is_body_local_declaration(declaration)
                || flags.has(DeclarationFlags::ANNOTATION_CLASS)
                || flags.has(DeclarationFlags::ANONYMOUS_OBJECT)
                || flags.has(DeclarationFlags::LOCAL_CLASS)
                || realized_classifier(classifier.classifier) != classifier.classifier
            {
                continue;
            }
            let declared_interfaces = classifier
                .interfaces
                .iter()
                .filter_map(|supertype| supertype.get().non_null().obj_internal())
                .map(realized_classifier)
                .collect::<Box<[_]>>();
            let function_overrides = || {
                index
                    .function_overrides(declaration)
                    .iter()
                    .filter(|edge| {
                        matches!(
                            edge.implementation,
                            ResolvedFunctionOverrideTarget::Module(_)
                        )
                    })
                    .map(|edge| {
                        let mut edge = function_override(edge);
                        edge.overridden_owner = realized_classifier(edge.overridden_owner);
                        edge
                    })
                    .collect::<Box<[_]>>()
            };
            let property_overrides = || {
                index
                    .property_overrides(declaration)
                    .iter()
                    .filter(|edge| {
                        matches!(
                            edge.implementation,
                            ResolvedPropertyOverrideTarget::Module(_)
                        )
                    })
                    .map(property_override)
                    .collect::<Box<[_]>>()
            };
            if flags.has(DeclarationFlags::INTERFACE) {
                let Some(members) = interface_members(index, declaration) else {
                    continue;
                };
                interfaces.push((
                    classifier.classifier,
                    ModuleInterface {
                        interfaces: declared_interfaces,
                        members,
                        function_overrides: function_overrides(),
                        property_overrides: property_overrides(),
                    },
                ));
                continue;
            }
            let Some(members) = members(index, declaration, &implements_an_interface) else {
                continue;
            };
            let function_type_arities = classifier
                .declared_supertypes()
                .filter_map(|supertype| match supertype.get().non_null().kind() {
                    crate::types::TyKind::Fun(signature) => Some(signature.params.len()),
                    _ => None,
                })
                .collect();
            classes.insert(
                classifier.classifier,
                ModuleClass {
                    dependency: false,
                    superclass: classifier
                        .superclass
                        .and_then(|superclass| superclass.get().non_null().obj_internal())
                        .map(realized_classifier)
                        .filter(|&superclass| superclass != crate::types::wk::any()),
                    function_type_arities,
                    members,
                    function_overrides: function_overrides(),
                    property_overrides: property_overrides(),
                    forwarders: forwarders(
                        declaration,
                        &classifier.interface_delegations,
                        index.inherited_superclass_members(declaration),
                        represents,
                    ),
                },
            );
        }
        let mut inline_template_superclasses = HashSet::default();
        for superclass in index.dependency_superclasses() {
            classes.insert(superclass.classifier, dependency_class(superclass));
            if superclass.extended_by_inline_template {
                inline_template_superclasses.insert(superclass.classifier);
            }
        }
        let mut module = Self {
            classes,
            interfaces,
            inline_template_superclasses,
        };
        if !realizes.is_identity() {
            module.realize_carriers(realizes);
        }
        module
    }
}

/// A dependency class a module class extends, as Pass 1 froze its dispatch shape.
fn dependency_class(superclass: &crate::fir::ResolvedDependencySuperclass) -> ModuleClass {
    let members = superclass
        .members
        .iter()
        .map(|member| match member {
            crate::fir::ResolvedDependencyMember::Function {
                callable,
                parameters,
                result,
                suspend,
            } => ModuleMember::Function {
                callable: ResolvedFunctionOverrideTarget::External(*callable),
                parameters: parameters.iter().map(|parameter| parameter.get()).collect(),
                result: result.get(),
                suspend: *suspend,
            },
            crate::fir::ResolvedDependencyMember::Property {
                getter,
                setter,
                accessor_parameters,
                value,
            } => {
                ModuleMember::Property {
                    property: ResolvedPropertyOverrideTarget::External(*getter),
                    accessor_parameters: accessor_parameters
                        .iter()
                        .map(|parameter| parameter.get())
                        .collect(),
                    value: value.get(),
                    // Its accessors dispatch, so its getter answers the declared value.
                    getter_value: value.get(),
                    getter: true,
                    setter: *setter,
                }
            }
        })
        .collect();
    ModuleClass {
        dependency: true,
        superclass: superclass.superclass,
        function_type_arities: Box::default(),
        members,
        function_overrides: superclass
            .function_overrides
            .iter()
            .map(function_override)
            .collect(),
        property_overrides: superclass
            .property_overrides
            .iter()
            .map(property_override)
            .collect(),
        // A dependency class's delegations are realized where it is declared.
        forwarders: Box::default(),
    }
}

fn function_override(edge: &crate::fir::ResolvedFunctionOverride) -> ModuleFunctionOverride {
    ModuleFunctionOverride {
        implementation: edge.implementation,
        overridden_owner: edge.overridden_owner,
        overridden: edge.overridden,
        overridden_is_interface: edge.overridden_is_interface,
        overridden_role: edge.overridden_semantic_role,
        any_member: AnyMember::declared_by_any(
            &edge.name,
            None,
            &edge
                .declared_parameters
                .iter()
                .map(|ty| ty.get())
                .collect::<Vec<_>>(),
            edge.declared_result.get(),
        ),
    }
}

fn property_override(edge: &crate::fir::ResolvedPropertyOverride) -> ModulePropertyOverride {
    ModulePropertyOverride {
        implementation: edge.implementation,
        overridden: edge.overridden,
        overridden_is_interface: edge.overridden_is_interface,
        declared_type: edge.declared_type.get(),
        implementation_type: edge.implementation_type.get(),
        declared_receiver: edge.declared_receiver.map(|ty| ty.get()),
        implementation_receiver: edge.implementation_receiver.map(|ty| ty.get()),
        declared_contexts: edge.declared_contexts.iter().map(|ty| ty.get()).collect(),
        implementation_contexts: edge
            .implementation_contexts
            .iter()
            .map(|ty| ty.get())
            .collect(),
        depth: edge.depth,
    }
}

/// The members `interface` declares, in source order, or `None` when one of them has no complete
/// header.
fn interface_members(
    index: &ResolvedModuleIndex,
    interface: DeclarationId,
) -> Option<Box<[ModuleInterfaceMember]>> {
    let mut owned = index
        .owned_declarations(interface)
        .iter()
        .copied()
        .filter_map(|declaration| {
            let header = index.declaration_header(declaration)?;
            matches!(
                header.kind,
                DeclarationKind::Function | DeclarationKind::Property
            )
            .then_some((declaration, header.kind, header.flags))
        })
        .collect::<Vec<_>>();
    owned.sort_by_key(|(declaration, ..)| index.source_order(*declaration));
    let mut members = Vec::with_capacity(owned.len());
    for (declaration, kind, flags) in owned {
        // A `companion { … }` member is static, and a `const` has no instance storage.
        if flags.has(DeclarationFlags::COMPANION) || flags.has(DeclarationFlags::CONST) {
            continue;
        }
        match kind {
            DeclarationKind::Function => {
                if index.is_suppressed_generated_callable(declaration) {
                    continue;
                }
                let callable = index.callable_for_declaration(declaration)?;
                let (parameters, result) = index.callable_carriers(callable.id)?;
                members.push(ModuleInterfaceMember::Function {
                    callable: callable.id,
                    parameters: parameters.into_boxed_slice(),
                    result,
                    suspend: flags.has(DeclarationFlags::SUSPEND),
                });
            }
            DeclarationKind::Property => {
                let property = index.property_for_declaration(declaration)?;
                let shape = index.property(property)?;
                let signature = index.signature(declaration)?;
                let mut parameters = signature
                    .parameters
                    .iter()
                    .map(|parameter| parameter.get())
                    .collect::<Vec<_>>();
                if let Some(receiver) = shape.extension_receiver {
                    let position = shape.context_parameter_count as usize;
                    if position > parameters.len() {
                        return None;
                    }
                    parameters.insert(position, receiver.get());
                }
                members.push(ModuleInterfaceMember::Property {
                    property,
                    mutable: flags.has(DeclarationFlags::MUTABLE),
                    accessor_parameters: parameters.into_boxed_slice(),
                    value: signature.result.get(),
                });
            }
            _ => unreachable!("filtered to functions and properties above"),
        }
    }
    Some(members.into_boxed_slice())
}

/// The instance members `class` declares, in source order, or `None` when one of them has no
/// complete header (a module that recovered from a frontend error).
fn members(
    index: &ResolvedModuleIndex,
    class: DeclarationId,
    implements_an_interface: &HashSet<PropertyId>,
) -> Option<Box<[ModuleMember]>> {
    let mut owned = index
        .owned_declarations(class)
        .iter()
        .copied()
        .filter_map(|declaration| {
            let header = index.declaration_header(declaration)?;
            matches!(
                header.kind,
                DeclarationKind::Function | DeclarationKind::Property
            )
            .then_some((declaration, header.kind, header.flags))
        })
        .collect::<Vec<_>>();
    owned.sort_by_key(|(declaration, ..)| index.source_order(*declaration));
    let mut members = Vec::with_capacity(owned.len());
    for (declaration, kind, flags) in owned {
        // A `companion { … }` member is static, and a `const` has no instance storage.
        if flags.has(DeclarationFlags::COMPANION) || flags.has(DeclarationFlags::CONST) {
            continue;
        }
        match kind {
            DeclarationKind::Function => {
                if index.is_suppressed_generated_callable(declaration) {
                    continue;
                }
                let callable = index.callable_for_declaration(declaration)?;
                let (parameters, result) = index.callable_carriers(callable.id)?;
                members.push(ModuleMember::Function {
                    callable: ResolvedFunctionOverrideTarget::Module(callable.id),
                    parameters: parameters.into_boxed_slice(),
                    result,
                    suspend: flags.has(DeclarationFlags::SUSPEND),
                });
            }
            DeclarationKind::Property => {
                let property = index.property_for_declaration(declaration)?;
                let shape = index.property(property)?;
                let dispatched = flags.has(DeclarationFlags::OPEN)
                    || flags.has(DeclarationFlags::ABSTRACT)
                    || flags.has(DeclarationFlags::OVERRIDE)
                    || implements_an_interface.contains(&property);
                // Delegated and member-extension properties are always reached through accessor
                // functions, as is a declaration that writes an accessor body.
                let accessors =
                    flags.has(DeclarationFlags::DELEGATED) || shape.extension_receiver.is_some();
                let mutable = flags.has(DeclarationFlags::MUTABLE);
                let signature = index.signature(declaration)?;
                let value = signature.result.get();
                // An accessor takes the property's context parameters, then a member extension's
                // receiver, as a callable does.
                let mut parameters = signature
                    .parameters
                    .iter()
                    .map(|parameter| parameter.get())
                    .collect::<Vec<_>>();
                if let Some(receiver) = shape.extension_receiver {
                    let position = shape.context_parameter_count as usize;
                    if position > parameters.len() {
                        return None;
                    }
                    parameters.insert(position, receiver.get());
                }
                // A getter with no function of its own reads the field, so it answers what an
                // explicit backing field stores.
                let reads_field = !accessors && !flags.has(DeclarationFlags::CUSTOM_GETTER);
                let getter_value = match shape.storage_type {
                    Some(storage) if reads_field => storage.get(),
                    _ => value,
                };
                members.push(ModuleMember::Property {
                    property: ResolvedPropertyOverrideTarget::Module(property),
                    accessor_parameters: parameters.into_boxed_slice(),
                    value,
                    getter_value,
                    getter: dispatched || accessors || flags.has(DeclarationFlags::CUSTOM_GETTER),
                    setter: mutable
                        && (dispatched
                            || accessors
                            || flags.has(DeclarationFlags::SETTER_HAS_BODY)),
                });
            }
            _ => unreachable!("filtered to functions and properties above"),
        }
    }
    Some(members.into_boxed_slice())
}

/// Every module property some class of the module hands to an interface it implements: such a
/// property is reached through the interface's number, so it dispatches even where its own
/// declaration is neither open nor an override.
fn interface_implementations(index: &ResolvedModuleIndex) -> HashSet<PropertyId> {
    let mut properties = HashSet::default();
    for raw in 0..index.declaration_count() {
        let declaration = DeclarationId::from_raw(raw as u32);
        if index.classifier_header(declaration).is_none() {
            continue;
        }
        for edge in index.property_overrides(declaration) {
            if let (true, ResolvedPropertyOverrideTarget::Module(property)) =
                (edge.overridden_is_interface, edge.implementation)
            {
                properties.insert(property);
            }
        }
    }
    properties
}

/// The forwarders `delegations` generate, in the order the declaring file creates them, then the
/// ones forwarding a member inherited from a superclass the target lays out itself.
fn forwarders(
    classifier: DeclarationId,
    delegations: &[ResolvedInterfaceDelegation],
    inherited: &[crate::fir::ResolvedInheritedSuperclassMember],
    represents: &dyn Fn(TypeName) -> bool,
) -> Box<[ModuleForwarder]> {
    let mut forwarders = Vec::new();
    for (delegation_index, delegation) in delegations.iter().enumerate() {
        let delegation_ordinal =
            u32::try_from(delegation_index).expect("too many interface delegations");
        for (member_index, member) in delegation.members.iter().enumerate() {
            let member_id = ResolvedDelegatedMemberId {
                classifier,
                delegation: delegation_ordinal,
                member: u32::try_from(member_index).expect("too many delegated members"),
            };
            match member {
                ResolvedDelegatedMember::Function(function) => {
                    forwarders.push(function_forwarder(
                        function,
                        Some(DelegatedForwarderKey::Function(member_id)),
                    ));
                }
                ResolvedDelegatedMember::Property(property) => {
                    // An accessor takes the context parameters, then a member extension's
                    // receiver; the setter takes the value after them.
                    let mut parameters = property
                        .context_parameters
                        .iter()
                        .map(|parameter| parameter.ty.get())
                        .collect::<Vec<_>>();
                    if let Some(position) = property.getter.extension_receiver_parameter {
                        if let Some(receiver) = property.getter.parameters.get(position as usize) {
                            parameters.push(receiver.get());
                        }
                    }
                    let realized = property
                        .overridden
                        .iter()
                        .map(|declaration| declaration.target)
                        .collect::<Vec<_>>();
                    let ty = property.ty.get();
                    forwarders.push(ModuleForwarder {
                        source: Some(DelegatedForwarderKey::PropertyGetter(member_id)),
                        parameters: parameters.clone().into_boxed_slice(),
                        result: ty,
                        suspend: false,
                        realizes: realized
                            .iter()
                            .map(|&p| ForwardedMember::Getter(p))
                            .collect(),
                        any_member: None,
                        invoke: false,
                    });
                    if property.setter.is_some() {
                        parameters.push(ty);
                        forwarders.push(ModuleForwarder {
                            source: Some(DelegatedForwarderKey::PropertySetter(member_id)),
                            parameters: parameters.into_boxed_slice(),
                            result: Ty::Unit,
                            suspend: false,
                            realizes: realized
                                .iter()
                                .map(|&p| ForwardedMember::Setter(p))
                                .collect(),
                            any_member: None,
                            invoke: false,
                        });
                    }
                }
            }
        }
    }
    forwarders.extend(
        inherited
            .iter()
            .filter(|member| represents(member.superclass))
            .map(|member| function_forwarder(&member.forwarder, None)),
    );
    forwarders.into_boxed_slice()
}

/// The forwarder a delegated or inherited function generates.
fn function_forwarder(
    function: &crate::fir::ResolvedDelegatedFunction,
    source: Option<DelegatedForwarderKey>,
) -> ModuleForwarder {
    ModuleForwarder {
        source,
        parameters: function.call.parameters.iter().map(|ty| ty.get()).collect(),
        result: function.call.result.get(),
        suspend: function.call.suspend,
        realizes: function
            .overridden
            .iter()
            .map(|declaration| ForwardedMember::Function(declaration.target))
            .collect(),
        invoke: function.overridden.iter().any(|declaration| {
            declaration.semantic_role == Some(SemanticCallRole::KotlinFunctionInvoke)
                && matches!(
                    declaration.target,
                    ResolvedFunctionOverrideTarget::External(_)
                )
        }),
        any_member: function.overridden.iter().find_map(|declaration| {
            AnyMember::declared_by_any(
                &function.name,
                None,
                &declaration
                    .parameters
                    .iter()
                    .map(|ty| ty.get())
                    .collect::<Vec<_>>(),
                declaration.result.get(),
            )
        }),
    }
}
