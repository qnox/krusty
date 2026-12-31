//! The arguments a table entry has to test before the member it holds may take them.
//!
//! `class S : Sink<String> { override fun put(x: String) }` stands in the slot `Sink<T>.put` names.
//! Both take a reference, so the slot needs no conversion, but a caller holding the object as a
//! `Sink<Any>` (an unchecked cast) passes any object at all, and the body would read it as a
//! `String`. The entry therefore tests every argument the overridden member declares wider than the
//! override does. A call that names the override itself passes what it takes and needs no test.
//!
//! An argument the two carry differently is not listed: the bridge standing there converts it, and
//! tests it as it does.

use crate::fir::ResolvedFunctionOverrideTarget;
use crate::fx_hash::HashMap;
use crate::ir::function_bridge_parameters::OverrideOperandTests;
use crate::ir::{ClassId, FunId, IrFile, IrFunctionOverride, IrPropertyOverride};
use crate::types::{Ty, TypeName};

use super::members::function_key;
use super::module_interfaces::ModuleInterfaces;
use super::module_slots::{carried, PlanKey};
use super::{accessor_operands, AccessorRole, Representation, SlotKey};

/// What one table entry tests, and the signature it wears: the overridden member's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckedEntry {
    /// The operands after the receiver, as the overridden member declares them.
    pub parameters: Vec<Ty>,
    pub result: Ty,
    /// Parallel to [`Self::parameters`]: the type each argument is tested against, if any.
    pub tested: Vec<Option<Ty>>,
}

/// The entries of one type's tables that test their arguments.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CheckedEntries {
    /// By class slot.
    pub class: HashMap<u32, CheckedEntry>,
    /// By module-wide interface member number.
    pub interface: HashMap<u32, CheckedEntry>,
}

/// Where a type's tables hold each member.
pub struct TablePlaces<'a> {
    pub numbers: &'a ModuleInterfaces,
    /// The class table's slots, by this file's member keys.
    pub slots: Option<&'a HashMap<SlotKey, u32>>,
    /// The class table's slots of the members the module numbers.
    pub members: Option<&'a HashMap<PlanKey, u32>>,
}

/// The entries that test their arguments in the tables of a type whose members, and those of
/// every type it extends, override what the edges recorded under `types` say.
pub fn checked_entries(
    representation: &dyn Representation,
    operands: OverrideOperandTests<'_>,
    places: &TablePlaces<'_>,
    types: impl IntoIterator<Item = TypeName>,
) -> CheckedEntries {
    let ir = operands.ir;
    let mut found = CheckedEntries::default();
    let narrowed = |function: Option<FunId>, declared: Ty, implementation: Ty| {
        representation
            .same(declared, implementation)
            .then(|| operands.narrowed(function, declared, implementation))
            .flatten()
    };
    for name in types {
        for edge in ir.function_overrides.get(&name).into_iter().flatten() {
            if operands.special_collection_bridge(edge) {
                continue;
            }
            let function = implementation(ir, edge);
            let tested = edge
                .declared_parameters
                .iter()
                .zip(&edge.implementation_parameters)
                .map(|(&declared, &implementation)| narrowed(function, declared, implementation))
                .collect();
            let (parameters, result) = carried(
                &edge.declared_parameters,
                edge.declared_result,
                edge.suspend,
            );
            let place = places.function(ir, edge);
            found.record(
                edge.overridden_is_interface,
                place,
                parameters,
                result,
                tested,
            );
        }
        for edge in ir.property_overrides.get(&name).into_iter().flatten() {
            let operands = accessor_operands(
                &edge.declared_contexts,
                &edge.implementation_contexts,
                edge.declared_receiver.zip(edge.implementation_receiver),
            );
            for role in [AccessorRole::Getter, AccessorRole::Setter] {
                let setter = matches!(role, AccessorRole::Setter);
                let function = if setter {
                    edge.implementation_setter
                } else {
                    edge.implementation_getter
                };
                let operands = operands
                    .iter()
                    .copied()
                    .chain(setter.then_some((edge.declared_type, edge.implementation_type)));
                let (parameters, tested): (Vec<_>, Vec<_>) = operands
                    .map(|(declared, implementation)| {
                        (declared, narrowed(function, declared, implementation))
                    })
                    .unzip();
                let result = if setter { Ty::Unit } else { edge.declared_type };
                let place = places.accessor(edge, role);
                found.record(
                    edge.overridden_is_interface,
                    place,
                    parameters.into(),
                    result,
                    tested,
                );
            }
        }
    }
    found
}

/// The types whose edges say what the tables of `class` test, in the order [`checked_entries`]
/// reads them: a supertype comes before the types that extend it, so the narrowest override
/// decides. `interfaces` are those `class` implements, each before the interfaces it extends.
pub fn overriding_types(
    ir: &IrFile,
    interfaces: &[TypeName],
    class: ClassId,
    superclass: impl Fn(ClassId) -> Option<ClassId>,
) -> Vec<TypeName> {
    let mut types: Vec<TypeName> = interfaces.iter().rev().copied().collect();
    let mut current = Some(class);
    while let Some(owner) = current {
        types.insert(interfaces.len(), ir.classes[owner as usize].fq_name_id());
        current = superclass(owner);
    }
    types
}

/// Every type an argument can be tested against where a member `ir` records an override of is
/// entered: what the bridges and the entries of its tables ask for.
pub fn override_operand_tests(operands: OverrideOperandTests<'_>, mut tested: impl FnMut(Ty)) {
    let ir = operands.ir;
    let mut operand = |function, declared, implementation| {
        if let Some(ty) = operands.narrowed(function, declared, implementation) {
            tested(ty);
        }
    };
    for edge in ir.function_overrides.values().flatten() {
        let function = implementation(ir, edge);
        let taken = edge.implementation_parameters.iter();
        for (&declared, &implementation) in edge.declared_parameters.iter().zip(taken) {
            operand(function, declared, implementation);
        }
    }
    for edge in ir.property_overrides.values().flatten() {
        let accessor = edge.implementation_setter.or(edge.implementation_getter);
        for (declared, implementation) in accessor_operands(
            &edge.declared_contexts,
            &edge.implementation_contexts,
            edge.declared_receiver.zip(edge.implementation_receiver),
        )
        .into_iter()
        .chain([(edge.declared_type, edge.implementation_type)])
        {
            operand(accessor, declared, implementation);
        }
    }
}

/// The function of this file `edge` implements the member with.
fn implementation(ir: &IrFile, edge: &IrFunctionOverride) -> Option<FunId> {
    edge.implementation_function
        .or_else(|| match edge.implementation {
            ResolvedFunctionOverrideTarget::Module(callable) => {
                ir.checked_callable_functions.get(&callable).copied()
            }
            ResolvedFunctionOverrideTarget::External(_) => None,
        })
}

impl CheckedEntries {
    /// Note what the entry at `place` tests. A type inheriting an override and a type overriding it
    /// again both record the member, and a member numbered with another it redeclares is recorded
    /// for each: one object satisfies them all, so the entry makes every test.
    fn record(
        &mut self,
        interface: bool,
        place: Option<u32>,
        parameters: Box<[Ty]>,
        result: Ty,
        mut tested: Vec<Option<Ty>>,
    ) {
        let Some(place) = place.filter(|_| tested.iter().any(Option::is_some)) else {
            return;
        };
        tested.resize(parameters.len(), None);
        let entries = if interface {
            &mut self.interface
        } else {
            &mut self.class
        };
        let entry = entries.entry(place).or_insert_with(|| CheckedEntry {
            parameters: parameters.into_vec(),
            result,
            tested: vec![None; tested.len()],
        });
        for (known, tested) in entry.tested.iter_mut().zip(tested) {
            *known = tested.or(*known);
        }
    }
}

impl TablePlaces<'_> {
    /// Where the function `edge` overrides stands.
    fn function(&self, ir: &IrFile, edge: &IrFunctionOverride) -> Option<u32> {
        let key = PlanKey::function(edge.overridden);
        if edge.overridden_is_interface {
            return self.numbers.number(key);
        }
        self.members?.get(&key).copied().or_else(|| {
            let ResolvedFunctionOverrideTarget::Module(overridden) = edge.overridden else {
                return None;
            };
            let overridden = *ir.checked_callable_functions.get(&overridden)?;
            let owner = ir.class_id_by_name(edge.overridden_owner)?;
            self.slots?
                .get(&function_key(ir, owner, overridden))
                .copied()
        })
    }

    /// Where the accessor of the property `edge` overrides stands.
    fn accessor(&self, edge: &IrPropertyOverride, role: AccessorRole) -> Option<u32> {
        let key = PlanKey::accessor(edge.overridden, matches!(role, AccessorRole::Setter));
        if edge.overridden_is_interface {
            return self.numbers.number(key);
        }
        self.members?
            .get(&key)
            .or_else(|| self.slots?.get(&role.key(edge.overridden)))
            .copied()
    }
}
