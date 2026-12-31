//! Slot numbers for the module's named classes, computed from their headers alone.
//!
//! A call through a class another file declares indexes that class's table by a number the
//! calling file cannot read off any IR. So for every named class of the module the numbering is
//! decided once, from [`ModuleClasses`], by rules every file applies alike; the declaring file
//! then FILLS those numbers from its IR ([`super::class_vtable`]), and a caller elsewhere reads
//! the same number from the same plan.
//!
//! The rules are the per-file ones of [`super::class_vtable`], applied to header members in source
//! order: a table starts as its superclass's (or `kotlin.Any`'s three slots); each member takes
//! the slot of the class member it overrides when both carry values alike, or a new slot with a
//! bridge left in the base's; an override of `kotlin.Any`'s members takes their fixed slots, and
//! `invoke` over a function type a new slot followed by the function type's bridge.
//! Interface members are numbered in [`super::module_interfaces`].

mod published_slots;

pub use super::module_classes::DelegatedForwarderKey;
pub use published_slots::PublishedClassSlots;

use crate::fx_hash::{HashMap, HashSet};

use super::forwarded_members::{
    replaced_accessor_forwarders, replaced_forwarders, replaced_slots, ForwardedSlot,
    ForwardedSlots, ImplementedAccessor,
};
use super::module_classes::{ForwardedMember, ModuleClass, ModuleClasses, ModuleMember};
use super::module_interfaces::ModuleInterfaces;
use crate::fir::{
    CallableId, ExternalCallableId, PropertyId, ResolvedFunctionOverrideTarget,
    ResolvedPropertyOverrideTarget,
};
use crate::ir::{FunId, IrSuperCallKind, IrVirtualTarget};
use crate::types::{SemanticCallRole, Ty, TypeName};

use super::{AnyMember, FunctionInvoke, Representation, ThrowableMember, Unsupported};

/// A member's identity in a planned table, the same in every file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlanKey {
    Callable(CallableId),
    Getter(PropertyId),
    Setter(PropertyId),
    /// The `ordinal`-th forwarder `class`'s interface delegations generate.
    Forwarder {
        class: TypeName,
        ordinal: u32,
    },
    /// A member of a dependency class a module class extends, by its provider identity. A
    /// dependency property is keyed by its getter's identity.
    DependencyCallable(ExternalCallableId),
    DependencyGetter(ExternalCallableId),
    DependencySetter(ExternalCallableId),
    /// An abstract function of an interface a KLIB lowering unit installed in one file. It has no
    /// declaration identity of its own, so it is named by the function the file's IR holds, and
    /// only that file numbers it ([`ModuleInterfaces::with_installed`]).
    Installed(FunId),
}

impl PlanKey {
    /// The key of the function `callable`.
    pub(crate) fn function(callable: ResolvedFunctionOverrideTarget) -> Self {
        match callable {
            ResolvedFunctionOverrideTarget::Module(callable) => Self::Callable(callable),
            ResolvedFunctionOverrideTarget::External(callable) => {
                Self::DependencyCallable(callable)
            }
        }
    }

    /// The key of the getter, or with `setter` the setter, of `property`.
    pub(crate) fn accessor(property: ResolvedPropertyOverrideTarget, setter: bool) -> Self {
        match (property, setter) {
            (ResolvedPropertyOverrideTarget::Module(property), false) => Self::Getter(property),
            (ResolvedPropertyOverrideTarget::Module(property), true) => Self::Setter(property),
            (ResolvedPropertyOverrideTarget::External(property), false) => {
                Self::DependencyGetter(property)
            }
            (ResolvedPropertyOverrideTarget::External(property), true) => {
                Self::DependencySetter(property)
            }
        }
    }
}

/// What a planned slot holds, by identity; the declaring file realizes each from its IR.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PlannedSlot {
    /// `kotlin.Any`'s own member, which no class of the hierarchy overrides.
    Any(AnyMember),
    /// `kotlin.Throwable`'s own member, which no class of the hierarchy overrides.
    ThrowableMember(ThrowableMember),
    /// A physical producer slot whose declaration is not visible in this consumer inventory.
    Inherited { slot: u32 },
    /// The member's implementation: its own, or the one it inherits.
    Member(PlanKey),
    /// See [`super::Slot::DeclaredBridge`]. The base's carriers are the plan's, so the bridge is
    /// the same whichever file declares the base.
    DeclaredBridge {
        parameters: Box<[Ty]>,
        result: Ty,
        target_slot: u32,
        /// The function of the class it forwards to: a declared one, or a delegation's forwarder.
        target: PlanKey,
    },
    /// See [`super::Slot::FunctionBridge`].
    FunctionBridge {
        arity: usize,
        target_slot: u32,
        target: CallableId,
    },
    /// See [`super::Slot::AccessorBridge`].
    AccessorBridge {
        declared: Ty,
        implemented: Ty,
        /// The context operands on each side, leading the value.
        operands: Vec<(Ty, Ty)>,
        /// What the declared accessor takes after its dispatch receiver: the operands, then the
        /// value for a setter.
        parameters: Box<[Ty]>,
        setter: bool,
        target_slot: u32,
    },
}

/// One class's planned table.
#[derive(Clone, Debug)]
pub struct PlannedTable {
    /// The superclass whose planned table this one extends; `None` for one extending
    /// `kotlin.Any` or a base no file declares.
    pub superclass: Option<TypeName>,
    /// How many of `entries` the superclass's planned table holds.
    pub(crate) inherited: u32,
    /// Whether the class is a dependency class, planned from its provider's declarations.
    pub(crate) dependency: bool,
    /// Whether the table begins with a runtime exception class's: `kotlin.Any`'s slots, then
    /// [`ThrowableMember`]'s.
    pub(crate) runtime_exception: bool,
    pub(crate) entries: Vec<PlannedSlot>,
    pub slots: HashMap<PlanKey, u32>,
    /// The interface members its interface delegations realize, inherited ones included.
    pub(crate) forwarded: ForwardedSlots,
    /// The function types its instances implement, inherited ones included.
    pub(crate) function_invokes: Vec<FunctionInvoke>,
}

/// Every named class's planned table, or why it has none. A class without one is numbered by its
/// declaring file alone, and no other file dispatches through it.
#[derive(Debug, Default)]
pub struct ModuleSlotPlan {
    tables: HashMap<TypeName, Result<PlannedTable, Unsupported>>,
    /// What each planned member takes after its dispatch receiver and answers.
    signatures: HashMap<PlanKey, (Box<[Ty]>, Ty)>,
    delegated_forwarders: HashMap<DelegatedForwarderKey, PlanKey>,
    interfaces: ModuleInterfaces,
}

/// What a planned slot's entry takes after the dispatch receiver and answers, as every file reads
/// it from the plan: the type a target gives the slot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlannedSignature<'p> {
    /// `kotlin.Any`'s own member at its fixed slot.
    Any(AnyMember),
    /// `kotlin.Throwable`'s `message` or `cause` at its fixed slot of a runtime exception table.
    ThrowableMember(ThrowableMember),
    /// A slot holding a function-type bridge: no file types it.
    Untyped,
    Member {
        parameters: &'p [Ty],
        result: Ty,
    },
}

/// A member of a class another file laid out, as the class's table holds it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlannedMember<'p> {
    /// The table holds the function that realizes the member.
    Slot {
        slot: u32,
        /// What the function takes after its receiver.
        parameters: &'p [Ty],
        result: Ty,
    },
    /// No slot holds the member: nothing overrides it, so every access of it is a direct one.
    Final,
}

impl ModuleSlotPlan {
    /// What the table of `owner`, a class another file laid out, holds for the member a `super`
    /// access selected: `owner`'s own member, one it inherits, or one it delegates. `None` where
    /// the plan has no table for `owner`, and for a member of `Any` or `Throwable`, which their
    /// runtime realizes.
    pub fn super_member(
        &self,
        owner: TypeName,
        kind: IrSuperCallKind,
        declaration: Option<ResolvedFunctionOverrideTarget>,
    ) -> Result<Option<PlannedMember<'_>>, Unsupported> {
        let member = match (kind, declaration) {
            (IrSuperCallKind::PropertyGetter(property), _) => {
                PlanKey::accessor(ResolvedPropertyOverrideTarget::Module(property), false)
            }
            (IrSuperCallKind::PropertySetter(property), _) => {
                PlanKey::accessor(ResolvedPropertyOverrideTarget::Module(property), true)
            }
            (IrSuperCallKind::Function, Some(callable)) => PlanKey::function(callable),
            (IrSuperCallKind::Function, None) => return Ok(None),
        };
        self.planned_member(owner, member)
    }

    /// What the table of `owner`, a class another file laid out, holds for the member a call
    /// dispatches to, as [`Self::super_member`] says it.
    pub fn dispatched_member(
        &self,
        owner: TypeName,
        target: &IrVirtualTarget,
    ) -> Result<Option<PlannedMember<'_>>, Unsupported> {
        let member = match target {
            IrVirtualTarget::Function(function)
            | IrVirtualTarget::DelegatedFunction {
                overridden: function,
                ..
            } => PlanKey::function(*function),
            IrVirtualTarget::PropertyGetter(property)
            | IrVirtualTarget::DelegatedPropertyGetter {
                overridden: property,
                ..
            } => PlanKey::accessor(*property, false),
            IrVirtualTarget::PropertySetter(property)
            | IrVirtualTarget::DelegatedPropertySetter {
                overridden: property,
                ..
            } => PlanKey::accessor(*property, true),
        };
        self.planned_member(owner, member)
    }

    fn planned_member(
        &self,
        owner: TypeName,
        member: PlanKey,
    ) -> Result<Option<PlannedMember<'_>>, Unsupported> {
        let Some(Ok(table)) = self.table(owner) else {
            return Ok(None);
        };
        let Some(slot) = table.member_slot(member) else {
            return Ok(Some(PlannedMember::Final));
        };
        match self.slot_signature(table, slot) {
            Some(PlannedSignature::Member { parameters, result }) => {
                Ok(Some(PlannedMember::Slot {
                    slot,
                    parameters,
                    result,
                }))
            }
            Some(PlannedSignature::Any(_) | PlannedSignature::ThrowableMember(_)) => Ok(None),
            Some(PlannedSignature::Untyped) | None => {
                Err("a call of a member planned without a signature".to_string())
            }
        }
    }

    /// A plan that numbers nothing: every class is numbered by its declaring file alone.
    #[cfg(any(test, feature = "test-support"))]
    pub fn empty() -> Self {
        Self::default()
    }

    /// A plan holding one class's table, as a file that declares nothing else would see it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_table(class: TypeName, table: PlannedTable) -> Self {
        let mut plan = Self::default();
        plan.tables.insert(class, Ok(table));
        plan
    }

    /// Plan every class of `classes`, superclasses first.
    pub fn build(classes: &ModuleClasses, representation: &dyn Representation) -> Self {
        Self::build_with_tables(classes, representation, HashMap::default())
    }

    /// Plan against already-emitted dependency layouts by their exact declaration bindings.
    pub fn build_with_published_slots(
        classes: &ModuleClasses,
        representation: &dyn Representation,
        declarations: &super::super::CheckedBackendCallables,
        published: &dyn Fn(TypeName) -> Result<Option<PublishedClassSlots>, Unsupported>,
    ) -> Self {
        let tables = published_slots::bind(classes, representation, declarations, published);
        Self::build_with_tables(classes, representation, tables)
    }

    fn build_with_tables(
        classes: &ModuleClasses,
        representation: &dyn Representation,
        tables: HashMap<TypeName, Result<PlannedTable, Unsupported>>,
    ) -> Self {
        let carriers: HashMap<PlanKey, (Box<[Ty]>, Ty)> = classes
            .iter()
            .flat_map(|(_, class)| class.members.iter())
            .flat_map(|member| match member {
                ModuleMember::Function {
                    callable,
                    parameters,
                    result,
                    suspend,
                } => vec![(
                    PlanKey::function(*callable),
                    carried(parameters, *result, *suspend),
                )],
                ModuleMember::Property {
                    property,
                    accessor_parameters,
                    value,
                    getter_value,
                    ..
                } => vec![
                    (
                        PlanKey::accessor(*property, false),
                        (accessor_parameters.clone(), *getter_value),
                    ),
                    (
                        PlanKey::accessor(*property, true),
                        (
                            accessor_parameters
                                .iter()
                                .copied()
                                .chain([*value])
                                .collect(),
                            Ty::Unit,
                        ),
                    ),
                ],
            })
            .collect();
        let mut planner = Planner {
            classes,
            representation,
            carriers,
            tables,
        };
        // Planning is a pure function of each class, so the order classes are visited in only
        // decides which table is computed first.
        for (name, class) in classes.iter() {
            if class.dependency && representation.owns_base(name) {
                continue;
            }
            let _ = planner.plan(name);
        }
        let mut signatures: HashMap<PlanKey, (Box<[Ty]>, Ty)> = HashMap::default();
        for (_, class) in classes.iter() {
            for member in class.members.iter() {
                match member {
                    ModuleMember::Function {
                        callable,
                        parameters,
                        result,
                        suspend,
                    } => {
                        signatures.insert(
                            PlanKey::function(*callable),
                            carried(parameters, *result, *suspend),
                        );
                    }
                    ModuleMember::Property {
                        property,
                        accessor_parameters: parameters,
                        value,
                        getter_value,
                        ..
                    } => {
                        signatures.insert(
                            PlanKey::accessor(*property, false),
                            (parameters.clone(), *getter_value),
                        );
                        let setter = parameters.iter().copied().chain([*value]).collect();
                        signatures.insert(PlanKey::accessor(*property, true), (setter, Ty::Unit));
                    }
                }
            }
        }
        let mut delegated_forwarders = HashMap::default();
        for (name, class) in classes.iter() {
            for (ordinal, forwarder) in class.forwarders.iter().enumerate() {
                let key = PlanKey::Forwarder {
                    class: name,
                    ordinal: u32::try_from(ordinal).expect("too many forwarders"),
                };
                if let Some(source) = forwarder.source {
                    delegated_forwarders.insert(source, key);
                }
                signatures.insert(
                    key,
                    carried(&forwarder.parameters, forwarder.result, forwarder.suspend),
                );
            }
        }
        Self {
            tables: planner.tables,
            signatures,
            delegated_forwarders,
            interfaces: ModuleInterfaces::build(classes, representation),
        }
    }

    /// The planned slot key for a checked interface-delegation forwarder.
    pub fn delegated_forwarder_key(&self, key: DelegatedForwarderKey) -> Option<PlanKey> {
        self.delegated_forwarders.get(&key).copied()
    }

    /// The signature of slot `slot` of `table`, one of this plan's tables; `None` when the slot is
    /// outside the table or names a member the plan has no signature for.
    pub fn slot_signature<'p>(
        &'p self,
        table: &'p PlannedTable,
        slot: u32,
    ) -> Option<PlannedSignature<'p>> {
        let member = |key: &PlanKey| {
            self.signatures
                .get(key)
                .map(|(parameters, result)| PlannedSignature::Member {
                    parameters,
                    result: *result,
                })
        };
        match table.entries.get(slot as usize)? {
            PlannedSlot::Any(any) => Some(PlannedSignature::Any(*any)),
            PlannedSlot::ThrowableMember(member) => {
                Some(PlannedSignature::ThrowableMember(*member))
            }
            PlannedSlot::Inherited { .. } | PlannedSlot::FunctionBridge { .. } => {
                Some(PlannedSignature::Untyped)
            }
            PlannedSlot::DeclaredBridge {
                parameters, result, ..
            } => Some(PlannedSignature::Member {
                parameters,
                result: *result,
            }),
            PlannedSlot::Member(key) => member(key),
            PlannedSlot::AccessorBridge {
                declared,
                parameters,
                setter,
                ..
            } => Some(PlannedSignature::Member {
                parameters,
                result: if *setter { Ty::Unit } else { *declared },
            }),
        }
    }

    /// The module-wide numbers of interface members.
    pub fn interfaces(&self) -> &ModuleInterfaces {
        &self.interfaces
    }

    /// The declaration keys that share one numbered interface slot: its introduced spelling and
    /// every inherited/redeclared alias. A target persisting physical interface entries uses
    /// these checked keys to record stable declaration identities instead of module-local numbers.
    pub fn interface_member_keys(&self, number: u32) -> Option<Vec<PlanKey>> {
        if number >= self.interfaces.count() {
            return None;
        }
        let member = self.interfaces.member(number);
        let mut keys = Vec::with_capacity(member.aliases.len() + 1);
        keys.push(member.key);
        keys.extend(member.aliases.iter().copied());
        Some(keys)
    }

    /// Every class the plan covers, with its planned table or why it has none.
    pub fn tables(&self) -> impl Iterator<Item = (TypeName, Result<&PlannedTable, &str>)> {
        self.tables
            .iter()
            .map(|(name, table)| (*name, table.as_ref().map_err(String::as_str)))
    }

    /// The planned table of `classifier`, `None` when the plan does not cover it at all.
    pub fn table(&self, classifier: TypeName) -> Option<Result<&PlannedTable, &str>> {
        self.tables
            .get(&classifier)
            .map(|table| table.as_ref().map_err(String::as_str))
    }
}

struct Planner<'c> {
    classes: &'c ModuleClasses,
    representation: &'c dyn Representation,
    carriers: HashMap<PlanKey, (Box<[Ty]>, Ty)>,
    tables: HashMap<TypeName, Result<PlannedTable, Unsupported>>,
}

impl Planner<'_> {
    fn plan(&mut self, name: TypeName) -> Result<PlannedTable, Unsupported> {
        if let Some(table) = self.tables.get(&name) {
            return table.clone();
        }
        let class = self
            .classes
            .class(name)
            .expect("only module classes are planned");
        let table = self.table(name, class);
        self.tables.insert(name, table.clone());
        table
    }

    fn table(&mut self, name: TypeName, class: &ModuleClass) -> Result<PlannedTable, Unsupported> {
        let qualified = || name.render().replace('/', ".");
        // A base the target's runtime owns is laid out by the runtime, even where the plan also
        // holds its dependency declaration.
        let planned_superclass = class.superclass.filter(|&superclass| {
            !self.representation.owns_base(superclass) && self.classes.class(superclass).is_some()
        });
        let parent = match class.superclass {
            Some(superclass) if self.representation.owns_base(superclass) => None,
            Some(superclass) if self.classes.class(superclass).is_some() => {
                Some(self.plan(superclass).map_err(|reason| {
                    format!(
                        "a class whose superclass has no module-wide layout (`{}`): {reason}",
                        qualified()
                    )
                })?)
            }
            Some(superclass) => {
                return Err(format!(
                    "a superclass declared outside this module (`{}` extends `{}`)",
                    qualified(),
                    superclass.render().replace('/', ".")
                ))
            }
            None => None,
        };
        // A call through a function type is keyed by its physical operand count, so a class
        // overriding the `invoke` of two function types, named directly or through interfaces, is
        // declined only where two of them carry the same count, as `class_vtable` does.
        let function_types = class
            .function_overrides
            .iter()
            .filter(|edge| {
                edge.overridden_role == Some(SemanticCallRole::KotlinFunctionInvoke)
                    && matches!(edge.overridden, ResolvedFunctionOverrideTarget::External(_))
            })
            .map(|edge| (edge.overridden_owner, edge.implementation))
            .collect::<HashSet<_>>();
        let operand_counts = function_types
            .iter()
            .map(|&(_, implementation)| {
                class.members.iter().find_map(|member| match member {
                    ModuleMember::Function {
                        callable,
                        parameters,
                        suspend,
                        ..
                    } if *callable == implementation => {
                        Some(parameters.len() + usize::from(*suspend))
                    }
                    _ => None,
                })
            })
            .collect::<Vec<_>>();
        let colliding = function_types.len() > 1
            && operand_counts.iter().collect::<HashSet<_>>().len() != operand_counts.len();
        if colliding || class.function_type_arities.iter().any(|&arity| arity > 22) {
            return Err(format!(
                "a class implementing more than one function type, or one of more than 22 \
                 parameters (`{}`)",
                qualified()
            ));
        }
        let inherited = parent
            .as_ref()
            .map_or(0, |parent| parent.entries.len() as u32);
        let mut function_invokes = parent
            .as_ref()
            .map(|parent| parent.function_invokes.clone())
            .unwrap_or_default();
        let runtime_exception = match &parent {
            Some(parent) => parent.runtime_exception,
            None => class
                .superclass
                .is_some_and(|superclass| self.representation.runtime_exception_base(superclass)),
        };
        let (mut entries, mut slots, mut forwarded) = match parent {
            Some(parent) => (parent.entries, parent.slots, parent.forwarded),
            None => {
                let mut entries: Vec<PlannedSlot> =
                    AnyMember::ALL.map(PlannedSlot::Any).into_iter().collect();
                if runtime_exception {
                    entries.extend(ThrowableMember::ALL.map(PlannedSlot::ThrowableMember));
                }
                (entries, HashMap::default(), ForwardedSlots::default())
            }
        };
        // A runtime exception's `message` and `cause` are numbered by role, so an override edge to
        // one finds its slot by the declaration's authenticated identity.
        for edge in &class.property_overrides {
            if let ResolvedPropertyOverrideTarget::External(getter) = edge.overridden {
                if let Some(member) = self
                    .representation
                    .dependency_callable(getter)
                    .and_then(ThrowableMember::of_declaration)
                {
                    if (member.slot() as usize) < entries.len() {
                        slots.insert(PlanKey::DependencyGetter(getter), member.slot());
                    }
                }
            }
        }
        for member in &class.members {
            match member {
                ModuleMember::Function {
                    callable,
                    parameters,
                    result,
                    suspend,
                } => {
                    // What the physical `invoke` takes, a `suspend` one's continuation included,
                    // which is the arity a function bridge must wear.
                    let (parameters, result) = carried(parameters, *result, *suspend);
                    self.function(
                        class,
                        *callable,
                        (&parameters, result),
                        &forwarded,
                        &mut entries,
                        &mut slots,
                    )?
                }
                ModuleMember::Property {
                    property,
                    getter,
                    setter,
                    ..
                } => {
                    for (is_setter, needed) in [(false, *getter), (true, *setter)] {
                        if needed {
                            self.accessor(
                                class,
                                (*property, is_setter),
                                &forwarded,
                                &mut entries,
                                &mut slots,
                            )
                            .map_err(|reason| format!("{reason} (`{}`)", qualified()))?;
                        }
                    }
                }
            }
        }
        for (ordinal, forwarder) in class.forwarders.iter().enumerate() {
            let key = PlanKey::Forwarder {
                class: name,
                ordinal: u32::try_from(ordinal).expect("too many forwarders"),
            };
            // A forwarder that also realizes a class member it inherits (`class E : B(), C by
            // D()` where both declare `x`), or what a forwarder of a class it extends realizes,
            // takes that member's number, as an override would; one realizing interface members
            // alone takes a new one.
            let realized = forwarder
                .realizes
                .iter()
                .map(|member| match *member {
                    ForwardedMember::Function(callable) => PlanKey::function(callable),
                    ForwardedMember::Getter(property) => PlanKey::accessor(property, false),
                    ForwardedMember::Setter(property) => PlanKey::accessor(property, true),
                })
                .collect::<Vec<_>>();
            let (own, own_result) =
                carried(&forwarder.parameters, forwarder.result, forwarder.suspend);
            let mut overridden = Vec::new();
            for member in &realized {
                match slots.get(member) {
                    Some(&slot) => {
                        let (parameters, result) = self
                            .carriers
                            .get(member)
                            .ok_or("a delegated class member with no module-wide signature")?;
                        overridden.push(ForwardedSlot {
                            slot,
                            parameters: parameters.clone(),
                            result: *result,
                        });
                    }
                    None => overridden.extend(forwarded.get(member).cloned()),
                }
            }
            // One realizing a redeclared `kotlin.Any` member answers at that member's fixed slot.
            let fixed = forwarder.any_member.map(AnyMember::slot);
            let replaced = replaced_slots(
                self.representation,
                overridden.iter(),
                (&own, own_result),
                fixed,
                &|_| false,
            );
            let slot = place(
                &mut entries,
                fixed.or(replaced.replaced),
                PlannedSlot::Member(key),
            );
            for bridge in replaced.bridged {
                entries[bridge.slot as usize] = PlannedSlot::DeclaredBridge {
                    parameters: bridge.parameters,
                    result: bridge.result,
                    target_slot: slot,
                    target: key,
                };
            }
            forwarded.extend(realized.into_iter().map(|member| {
                let at = ForwardedSlot {
                    slot,
                    parameters: own.clone(),
                    result: own_result,
                };
                (member, at)
            }));
            slots.insert(key, slot);
        }
        function_invokes.extend(
            entries
                .iter()
                .enumerate()
                .skip(inherited as usize)
                .filter_map(|(slot, entry)| match entry {
                    PlannedSlot::FunctionBridge { arity, .. } => Some(FunctionInvoke {
                        operands: *arity,
                        slot: slot as u32,
                    }),
                    _ => None,
                }),
        );
        Ok(PlannedTable {
            superclass: planned_superclass,
            inherited,
            dependency: class.dependency,
            runtime_exception,
            entries,
            slots,
            forwarded,
            function_invokes,
        })
    }

    fn function(
        &self,
        class: &ModuleClass,
        callable: ResolvedFunctionOverrideTarget,
        carriers: (&[Ty], Ty),
        forwarded: &ForwardedSlots,
        entries: &mut Vec<PlannedSlot>,
        slots: &mut HashMap<PlanKey, u32>,
    ) -> Result<(), Unsupported> {
        let edges = class
            .function_overrides
            .iter()
            .filter(|edge| edge.implementation == callable)
            .collect::<Vec<_>>();
        let any_replaces = edges
            .iter()
            .find_map(|edge| edge.any_member.map(AnyMember::slot));
        let invoke = edges.iter().any(|edge| {
            edge.overridden_role == Some(SemanticCallRole::KotlinFunctionInvoke)
                && matches!(edge.overridden, ResolvedFunctionOverrideTarget::External(_))
        });
        let mut class_replaces = None;
        let mut bridged: Vec<(_, Box<[Ty]>, Ty)> = Vec::new();
        for edge in &edges {
            if edge.overridden_is_interface {
                continue;
            }
            let overridden = edge.overridden;
            let slot = match (slots.get(&PlanKey::function(overridden)), overridden) {
                (Some(&slot), _) => slot,
                // A dependency member no planned class declares is a dependency class's member
                // that is no table's: one of `kotlin.Any`'s, numbered by its role above.
                (None, ResolvedFunctionOverrideTarget::External(_)) => continue,
                (None, ResolvedFunctionOverrideTarget::Module(_)) => {
                    return Err("an override with no slot to replace".into())
                }
            };
            let declared = self
                .carriers
                .get(&PlanKey::function(overridden))
                .map(|(parameters, result)| (&parameters[..], *result))
                .ok_or("an override of a member with no module-wide layout")?;
            if self.same(carriers, declared) {
                class_replaces = Some(slot);
            } else {
                bridged.push((slot, declared.0.into(), declared.1));
            }
        }
        let own = any_replaces.or(class_replaces);
        let forwarders = replaced_forwarders(
            self.representation,
            forwarded,
            edges
                .iter()
                .filter(|edge| edge.overridden_is_interface)
                .map(|edge| PlanKey::function(edge.overridden)),
            carriers,
            own,
            &|slot| bridged.iter().any(|&(bridged, ..)| bridged == slot),
        );
        bridged.extend(
            forwarders
                .bridged
                .into_iter()
                .map(|forwarder| (forwarder.slot, forwarder.parameters, forwarder.result)),
        );
        let slot = place(
            entries,
            own.or(forwarders.replaced),
            PlannedSlot::Member(PlanKey::function(callable)),
        );
        slots.insert(PlanKey::function(callable), slot);
        // The first class to implement a function type answers a call through it with a bridge of
        // its own; a subclass overriding that method reaches it by dispatch.
        let function_bridge = (invoke && class_replaces.is_none() && any_replaces.is_none())
            .then_some(carriers.0.len());
        if function_bridge.is_none() && bridged.is_empty() {
            return Ok(());
        }
        // A bridge is a function of the declaring file, converting to and forwarding from the
        // override it stands for, which is always a declaration of this module.
        let ResolvedFunctionOverrideTarget::Module(target) = callable else {
            return Err("a dependency member overridden by no declaration of this module".into());
        };
        if let Some(arity) = function_bridge {
            entries.push(PlannedSlot::FunctionBridge {
                arity,
                target_slot: slot,
                target,
            });
        }
        for (base_slot, parameters, result) in bridged {
            entries[base_slot as usize] = PlannedSlot::DeclaredBridge {
                parameters,
                result,
                target_slot: slot,
                target: PlanKey::Callable(target),
            };
        }
        Ok(())
    }

    fn accessor(
        &self,
        class: &ModuleClass,
        (property, setter): (ResolvedPropertyOverrideTarget, bool),
        forwarded: &ForwardedSlots,
        entries: &mut Vec<PlannedSlot>,
        slots: &mut HashMap<PlanKey, u32>,
    ) -> Result<(), Unsupported> {
        let key = |property| PlanKey::accessor(property, setter);
        // The direct base's edge is the one whose slot is replaced, so it is preferred. A
        // dependency property no planned class declares is not a table's.
        let mut edges = class
            .property_overrides
            .iter()
            .filter(|edge| {
                edge.implementation == property
                    && !edge.overridden_is_interface
                    && match edge.overridden {
                        ResolvedPropertyOverrideTarget::Module(_) => true,
                        ResolvedPropertyOverrideTarget::External(_) => {
                            slots.contains_key(&PlanKey::accessor(edge.overridden, false))
                        }
                    }
            })
            .collect::<Vec<_>>();
        edges.sort_by_key(|edge| edge.depth != 1);
        let replaced = match edges.first() {
            Some(edge) => match slots.get(&key(edge.overridden)) {
                Some(&slot) => Some((
                    slot,
                    edge.declared_type,
                    edge.implementation_type,
                    // A member extension's receiver is an operand like any other.
                    super::accessor_operands(
                        &edge.declared_contexts,
                        &edge.implementation_contexts,
                        edge.declared_receiver.zip(edge.implementation_receiver),
                    ),
                )),
                // A `val` overridden by a `var` adds a setter the base never had.
                None if setter => None,
                None => return Err("a property override with no slot to replace".into()),
            },
            None => None,
        };
        // An override of the interface's property also overrides a superclass's forwarder of it.
        let interface_edges = class
            .property_overrides
            .iter()
            .filter(|edge| edge.implementation == property && edge.overridden_is_interface);
        let (forwarder_slot, bridged_forwarders) = match interface_edges.clone().next() {
            Some(edge) => replaced_accessor_forwarders(
                self.representation,
                forwarded,
                interface_edges.map(|edge| key(edge.overridden)),
                &ImplementedAccessor {
                    operands: edge
                        .implementation_contexts
                        .iter()
                        .copied()
                        .chain(edge.implementation_receiver)
                        .collect(),
                    value: edge.implementation_type,
                    setter,
                },
                replaced.as_ref().map(|&(slot, ..)| slot),
            ),
            None => (None, Vec::new()),
        };
        let entry = PlannedSlot::Member(key(property));
        let slot = match replaced {
            Some((slot, declared, implemented, operands))
                if !self.representation.same(declared, implemented)
                    || operands.iter().any(|&(declared, implemented)| {
                        !self.representation.same(declared, implemented)
                    }) =>
            {
                let own = place(entries, None, entry);
                let parameters = operands
                    .iter()
                    .map(|&(declared, _)| declared)
                    .chain(setter.then_some(declared))
                    .collect();
                entries[slot as usize] = PlannedSlot::AccessorBridge {
                    declared,
                    implemented,
                    operands,
                    parameters,
                    setter,
                    target_slot: own,
                };
                own
            }
            Some((slot, ..)) => place(entries, Some(slot), entry),
            None => place(entries, forwarder_slot, entry),
        };
        for bridge in bridged_forwarders {
            let base_slot = bridge.slot as usize;
            entries[base_slot] = bridge.planned(slot);
        }
        slots.insert(key(property), slot);
        Ok(())
    }

    /// Whether an implementation carrying `implementation` can stand in a slot declared with
    /// `declared`.
    fn same(&self, implementation: (&[Ty], Ty), declared: (&[Ty], Ty)) -> bool {
        implementation.0.len() == declared.0.len()
            && implementation
                .0
                .iter()
                .zip(declared.0)
                .all(|(a, b)| self.representation.same(*a, *b))
            && self.representation.same(implementation.1, declared.1)
    }
}

impl PlannedTable {
    /// How many slots the table has.
    pub fn len(&self) -> u32 {
        u32::try_from(self.entries.len()).expect("too many slots")
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The slot an instance's `member` answers at: one the class or a class it extends declares, or
    /// an interface's that such a class delegates.
    fn member_slot(&self, member: PlanKey) -> Option<u32> {
        let forwarded = || self.forwarded.get(&member).map(|forwarder| forwarder.slot);
        self.slots.get(&member).copied().or_else(forwarded)
    }

    /// Whether the class is a dependency class, planned from its provider's declarations.
    pub fn is_dependency(&self) -> bool {
        self.dependency
    }

    /// Whether the table is a runtime exception class's table extended: it begins with
    /// `kotlin.Any`'s slots, then [`ThrowableMember`]'s.
    pub fn extends_runtime_exception(&self) -> bool {
        self.runtime_exception
    }
}

/// What a slot holding a function of `parameters` answering `result` is typed by: a `suspend`
/// one in the form every target that lowers coroutines on common IR gives it.
pub fn carried(parameters: &[Ty], result: Ty, suspend: bool) -> (Box<[Ty]>, Ty) {
    if suspend {
        let (continuation, completed) = crate::types::continuation_passing(result);
        (
            parameters.iter().copied().chain([continuation]).collect(),
            completed,
        )
    } else {
        (parameters.into(), result)
    }
}

/// Put `entry` in the slot it replaces, or in a new one at the end.
fn place(entries: &mut Vec<PlannedSlot>, replaces: Option<u32>, entry: PlannedSlot) -> u32 {
    match replaces {
        Some(slot) => {
            entries[slot as usize] = entry;
            slot
        }
        None => {
            entries.push(entry);
            (entries.len() - 1) as u32
        }
    }
}
