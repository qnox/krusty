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

use super::module_classes::{ForwardedMember, ModuleClass, ModuleClasses, ModuleMember};
use super::module_interfaces::ModuleInterfaces;
use crate::fir::{
    CallableId, ExternalCallableId, PropertyId, ResolvedFunctionOverrideTarget,
    ResolvedPropertyOverrideTarget,
};
use crate::ir::FunId;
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
    /// See [`super::Slot::Bridge`].
    Bridge {
        declared: CallableId,
        target_slot: u32,
        target: CallableId,
    },
    /// See [`super::Slot::DeclaredBridge`].
    DeclaredBridge {
        parameters: Box<[Ty]>,
        result: Ty,
        target_slot: u32,
        target: CallableId,
    },
    /// See [`super::Slot::FunctionBridge`].
    FunctionBridge {
        arity: usize,
        target_slot: u32,
        /// The `invoke` it forwards to: a declared override or a delegation's forwarder.
        target: PlanKey,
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
    /// Slots introduced by an interface-delegation forwarder on this class or a superclass, keyed
    /// by each interface member the forwarder realizes (`PlanKey::function` / `PlanKey::accessor`)
    /// together with the forwarder's own `PlanKey` so overrides compare against the forwarder's
    /// carried signature.
    pub(crate) forwarded_slots: ForwardedSlots,
    /// The function types its instances implement, inherited ones included.
    pub(crate) function_invokes: Vec<FunctionInvoke>,
}

/// Inherited interface-delegation forwarder slots: `(slot, forwarder_plan_key)` per interface
/// member key (`PlanKey::function` or `PlanKey::accessor`).
pub(crate) type ForwardedSlots = HashMap<PlanKey, (u32, PlanKey)>;

struct BridgedOverride {
    base_slot: u32,
    declared: Option<CallableId>,
    parameters: Box<[Ty]>,
    result: Ty,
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

impl ModuleSlotPlan {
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
        let mut carriers: HashMap<PlanKey, (Box<[Ty]>, Ty)> = classes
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
                carriers.insert(
                    key,
                    carried(&forwarder.parameters, forwarder.result, forwarder.suspend),
                );
            }
        }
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
        Self {
            tables: planner.tables,
            signatures: planner.carriers,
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
            PlannedSlot::Bridge { declared, .. } => member(&PlanKey::Callable(*declared)),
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
        let (mut entries, mut slots, mut forwarded_slots) = match parent {
            Some(parent) => (parent.entries, parent.slots, parent.forwarded_slots),
            None => {
                let mut entries: Vec<PlannedSlot> =
                    AnyMember::ALL.map(PlannedSlot::Any).into_iter().collect();
                if runtime_exception {
                    entries.extend(ThrowableMember::ALL.map(PlannedSlot::ThrowableMember));
                }
                (entries, HashMap::default(), HashMap::default())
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
                        &mut entries,
                        &mut slots,
                        &mut forwarded_slots,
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
                                *property,
                                is_setter,
                                &mut entries,
                                &mut slots,
                                &mut forwarded_slots,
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
            // A forwarder that also realizes a class member or inherited forwarder it overrides
            // takes that slot when both carry values alike; one realizing interface members alone
            // takes a new slot.
            let mut replaces = None;
            for member in forwarder.realizes.iter() {
                let member = forwarded_member_key(*member);
                let (slot, carrier_key) = if let Some(&slot) = slots.get(&member) {
                    (slot, member)
                } else if let Some(&(slot, forwarder_key)) = forwarded_slots.get(&member) {
                    (slot, forwarder_key)
                } else {
                    continue;
                };
                let (parameters, result) = self
                    .carriers
                    .get(&carrier_key)
                    .ok_or("a delegated class member with no module-wide signature")?;
                let (forwarded, forwarded_result) =
                    carried(&forwarder.parameters, forwarder.result, forwarder.suspend);
                if !self.same((&forwarded, forwarded_result), (parameters, *result)) {
                    return Err(format!(
                        "a delegated member carried differently from the class member it \
                         overrides (`{}`)",
                        qualified()
                    ));
                }
                if replaces
                    .replace(slot)
                    .is_some_and(|previous| previous != slot)
                {
                    return Err(format!(
                        "a delegated member overriding class members at different slots (`{}`)",
                        qualified()
                    ));
                }
            }
            // One realizing a redeclared `kotlin.Any` member answers at that member's fixed slot.
            let fixed = forwarder.any_member.map(AnyMember::slot);
            let slot = place(&mut entries, fixed.or(replaces), PlannedSlot::Member(key));
            slots.insert(key, slot);
            if fixed.is_none() {
                for member in forwarder.realizes.iter() {
                    let member_key = forwarded_member_key(*member);
                    if !slots.contains_key(&member_key) {
                        forwarded_slots.insert(member_key, (slot, key));
                    }
                }
            }
            // As for a declared override: the first member of the hierarchy to implement a
            // function type is what a call through that type reaches, through a bridge.
            if forwarder.invoke && fixed.is_none() && replaces.is_none() {
                let (parameters, _) =
                    carried(&forwarder.parameters, forwarder.result, forwarder.suspend);
                entries.push(PlannedSlot::FunctionBridge {
                    arity: parameters.len(),
                    target_slot: slot,
                    target: key,
                });
            }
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
            forwarded_slots,
            function_invokes,
        })
    }

    fn function(
        &self,
        class: &ModuleClass,
        callable: ResolvedFunctionOverrideTarget,
        carriers: (&[Ty], Ty),
        entries: &mut Vec<PlannedSlot>,
        slots: &mut HashMap<PlanKey, u32>,
        forwarded_slots: &mut ForwardedSlots,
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
        let mut extra_replaces = Vec::new();
        let mut bridged: Vec<BridgedOverride> = Vec::new();
        let mut matched_slots = HashSet::default();
        // Process concrete class overrides before delegated interface forwarders so a concrete
        // superclass slot remains the primary `class_replaces`.
        for interface_edge in [false, true] {
            for edge in &edges {
                if edge.overridden_is_interface != interface_edge {
                    continue;
                }
                let overridden = edge.overridden;
                let key = PlanKey::function(overridden);
                let (slot, declared) = if interface_edge {
                    let Some(&(slot, forwarder_key)) = forwarded_slots.get(&key) else {
                        continue;
                    };
                    let declared = self
                        .carriers
                        .get(&forwarder_key)
                        .map(|(parameters, result)| (&parameters[..], *result))
                        .ok_or("a delegated member with no module-wide layout")?;
                    forwarded_slots.remove(&key);
                    (slot, declared)
                } else {
                    let slot = match (slots.get(&key), overridden) {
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
                        .get(&key)
                        .map(|(parameters, result)| (&parameters[..], *result))
                        .ok_or("an override of a member with no module-wide layout")?;
                    (slot, declared)
                };
                if any_replaces == Some(slot) || !matched_slots.insert(slot) {
                    continue;
                }
                if self.same(carriers, declared) {
                    if class_replaces.is_none() {
                        class_replaces = Some(slot);
                    } else if class_replaces != Some(slot) {
                        extra_replaces.push(slot);
                    }
                } else {
                    let declared_module =
                        (!interface_edge)
                            .then_some(overridden)
                            .and_then(|target| match target {
                                ResolvedFunctionOverrideTarget::Module(callable) => Some(callable),
                                ResolvedFunctionOverrideTarget::External(_) => None,
                            });
                    bridged.push(BridgedOverride {
                        base_slot: slot,
                        declared: declared_module,
                        parameters: declared.0.into(),
                        result: declared.1,
                    });
                }
            }
        }
        let member_entry = PlannedSlot::Member(PlanKey::function(callable));
        let slot = place(
            entries,
            any_replaces.or(class_replaces),
            member_entry.clone(),
        );
        slots.insert(PlanKey::function(callable), slot);
        for extra in extra_replaces {
            entries[extra as usize] = member_entry.clone();
        }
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
                target: PlanKey::Callable(target),
            });
        }
        for BridgedOverride {
            base_slot,
            declared,
            parameters,
            result,
        } in bridged
        {
            entries[base_slot as usize] = match declared {
                Some(declared) => PlannedSlot::Bridge {
                    declared,
                    target_slot: slot,
                    target,
                },
                // A base no file of the module declares (or an inherited delegated forwarder) wears
                // the carriers the plan recorded.
                None => PlannedSlot::DeclaredBridge {
                    parameters,
                    result,
                    target_slot: slot,
                    target,
                },
            };
        }
        Ok(())
    }

    fn accessor(
        &self,
        class: &ModuleClass,
        property: ResolvedPropertyOverrideTarget,
        setter: bool,
        entries: &mut Vec<PlannedSlot>,
        slots: &mut HashMap<PlanKey, u32>,
        forwarded_slots: &mut ForwardedSlots,
    ) -> Result<(), Unsupported> {
        let key = |property| PlanKey::accessor(property, setter);
        // The direct base's edge is the one whose slot is replaced, so it is preferred. A
        // dependency property no planned class declares is not a table's.
        let mut class_edges = class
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
        class_edges.sort_by_key(|edge| edge.depth != 1);
        let replaced = match class_edges.first() {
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
            None => {
                let mut forwarded_edges = class
                    .property_overrides
                    .iter()
                    .filter(|edge| {
                        edge.implementation == property
                            && edge.overridden_is_interface
                            && forwarded_slots.contains_key(&key(edge.overridden))
                    })
                    .collect::<Vec<_>>();
                forwarded_edges.sort_by_key(|edge| edge.depth != 1);
                if let Some(edge) = forwarded_edges.first() {
                    let overridden_key = key(edge.overridden);
                    let (slot, forwarder_key) = forwarded_slots
                        .remove(&overridden_key)
                        .expect("matched key exists in forwarded_slots");
                    let (forwarder_params, forwarder_result) = self
                        .carriers
                        .get(&forwarder_key)
                        .ok_or("a delegated property with no module-wide layout")?;
                    let (declared, declared_operands) = if setter {
                        let (&declared, declared_operands) = forwarder_params
                            .split_last()
                            .ok_or("a delegated setter with no value parameter")?;
                        (declared, declared_operands)
                    } else {
                        (*forwarder_result, &forwarder_params[..])
                    };
                    let implemented_operands = edge
                        .implementation_contexts
                        .iter()
                        .copied()
                        .chain(edge.implementation_receiver)
                        .collect::<Vec<_>>();
                    if declared_operands.len() != implemented_operands.len() {
                        return Err("a delegated property override with mismatched operands".into());
                    }
                    let operands = declared_operands
                        .iter()
                        .copied()
                        .zip(implemented_operands)
                        .collect::<Vec<_>>();
                    Some((slot, declared, edge.implementation_type, operands))
                } else {
                    None
                }
            }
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
            None => place(entries, None, entry),
        };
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

/// The member slot key realized by `member`.
fn forwarded_member_key(member: ForwardedMember) -> PlanKey {
    match member {
        ForwardedMember::Function(callable) => PlanKey::function(callable),
        ForwardedMember::Getter(property) => PlanKey::accessor(property, false),
        ForwardedMember::Setter(property) => PlanKey::accessor(property, true),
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
