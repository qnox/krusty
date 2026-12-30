//! Which constructor slots give a class kotlinc's hidden constructor.
//!
//! A class whose constructor takes a value class gets a private constructor over the carriers and a
//! public accessor taking a trailing `DefaultConstructorMarker`. kotlinc decides that from the
//! constructor's parameters when it lowers value classes: its declared parameters, an inner class's
//! outer instance, and a local class's captured values, which are already parameters by then. An
//! anonymous object's captures and a lambda class's are added after that lowering, as carriers, so
//! they never hide the constructor.

use krusty::fx_hash::{HashMap, HashSet};

use krusty::ir::{ClassId, ExprId, IrFile};
use krusty::types::{Ty, TypeName};

/// Per primary-constructor slot of `class`, whether a value class there selects the hidden
/// constructor. A captured `var` never does: the constructor takes its holder, not its value.
pub(super) fn selecting_slots(ir: &IrFile, class: ClassId) -> impl Iterator<Item = bool> + '_ {
    let declaration = &ir.classes[class as usize];
    let captures_count = !declaration.is_anonymous_object && declaration.lambda.is_none();
    declaration
        .ctor_args
        .iter()
        .enumerate()
        .map(move |(parameter, argument)| {
            (argument.declared_ty.is_some() || captures_count)
                && ir
                    .constructor_shared_cell_element(class, parameter)
                    .is_none()
        })
}

/// The classes whose constructors value-class parameters hide.
pub(super) struct HidingClasses {
    /// By any selecting slot of the primary constructor.
    pub(super) primary: HashSet<TypeName>,
    /// By a captured value, which every secondary constructor takes too.
    pub(super) captures: HashSet<TypeName>,
}

pub(super) fn hiding_classes(ir: &IrFile, is_value_class: impl Fn(&Ty) -> bool) -> HidingClasses {
    let mut hiding = HidingClasses {
        primary: HashSet::default(),
        captures: HashSet::default(),
    };
    for (class, declaration) in ir.classes.iter().enumerate() {
        let hidden_by = selecting_slots(ir, class as ClassId)
            .zip(&declaration.ctor_args)
            .enumerate()
            .filter(|(_, (selects, argument))| *selects && is_value_class(&argument.ty));
        for (parameter, _) in hidden_by {
            hiding.primary.insert(declaration.fq_name);
            if parameter < declaration.constructor_prefix_count as usize {
                hiding.captures.insert(declaration.fq_name);
            }
        }
    }
    hiding
}

/// The primary-constructor facts needed after expression erasure begins.
pub(super) struct PrimaryConstructorSelection {
    selecting_slots: HashMap<TypeName, Vec<bool>>,
    /// The leading slots of each class that take a captured `var`'s holder, in every constructor.
    holder_slots: HashSet<(TypeName, usize)>,
    constructions: HashSet<ExprId>,
}

impl PrimaryConstructorSelection {
    pub(super) fn record(ir: &IrFile) -> Self {
        let selecting_slots = ir
            .classes
            .iter()
            .enumerate()
            .map(|(class, declaration)| {
                let slots = selecting_slots(ir, class as ClassId).collect();
                (declaration.fq_name, slots)
            })
            .collect();
        let constructions = ir
            .exprs
            .iter()
            .enumerate()
            .filter_map(|(expression, _)| {
                let expression = expression as ExprId;
                ir.construction_targets
                    .get(&expression)
                    .is_none_or(|target| target.primary())
                    .then_some(expression)
            })
            .collect();
        let holder_slots = ir
            .classes
            .iter()
            .enumerate()
            .flat_map(|(class, declaration)| {
                (0..declaration.constructor_prefix_count as usize)
                    .filter(move |&parameter| {
                        ir.constructor_shared_cell_element(class as ClassId, parameter)
                            .is_some()
                    })
                    .map(move |parameter| (declaration.fq_name, parameter))
            })
            .collect();
        Self {
            holder_slots,
            selecting_slots,
            constructions,
        }
    }

    /// Whether this construction selects a hidden primary constructor. A call without a recorded
    /// local declaration keeps the existing parameter-type rule for external constructors.
    pub(super) fn hides_value_class(
        &self,
        expression: ExprId,
        owner: TypeName,
        parameters: &[Ty],
        is_value_class: impl Fn(&Ty) -> bool,
    ) -> bool {
        let declared = self.selecting_slots.get(&owner).filter(|slots| {
            slots.len() == parameters.len() && self.constructions.contains(&expression)
        });
        match declared {
            Some(slots) => parameters
                .iter()
                .zip(slots)
                .any(|(parameter, &selects)| selects && is_value_class(parameter)),
            None => parameters.iter().enumerate().any(|(slot, parameter)| {
                !self.holder_slots.contains(&(owner, slot)) && is_value_class(parameter)
            }),
        }
    }
}
