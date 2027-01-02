//! Which constructor slots give a class kotlinc's hidden constructor.
//!
//! A class whose constructor takes a value class gets a private constructor over the carriers and a
//! public accessor taking a trailing `DefaultConstructorMarker`. kotlinc decides that from the
//! constructor's parameters when it lowers value classes: its declared parameters, an inner class's
//! outer instance, and a local class's captured values, which are already parameters by then. An
//! anonymous object's captures and a lambda class's are added after that lowering, as carriers, so
//! they never hide the constructor.
//!
//! A `private` constructor is not hidden either: its own class calls the erased `<init>`, and
//! another class reaches it through the accessor any private constructor gets. An enum class's
//! constructors are private. A sealed class hides every constructor, whatever its modifier says.

use krusty::fx_hash::{HashMap, HashSet};

use krusty::ir::{
    ClassId, CtorDelegateTarget, ExprId, IrClass, IrConstructorAccess, IrFile, IrSecondaryCtor,
};
use krusty::types::{Ty, TypeName, Visibility};

/// Whether `class`'s primary constructor is `private` without its class hiding it.
pub(super) fn primary_is_merely_private(
    class: &IrClass,
    visibilities: &HashMap<TypeName, Visibility>,
) -> bool {
    class.is_enum
        || !class.is_sealed && visibilities.get(&class.fq_name) == Some(&Visibility::Private)
}

/// The same for the secondary `constructor` of a class of that kind.
pub(super) fn secondary_is_merely_private(
    class_is_enum: bool,
    class_is_sealed: bool,
    constructor: &IrSecondaryCtor,
) -> bool {
    class_is_enum
        || !class_is_sealed && constructor.metadata_visibility == Some(Visibility::Private)
}

/// The `private` constructors `ir` leaves unhidden, each as its class and declared parameters.
pub(super) fn merely_private_signatures(ir: &IrFile) -> HashSet<(TypeName, Vec<Ty>)> {
    let mut signatures = HashSet::default();
    for class in &ir.classes {
        if primary_is_merely_private(class, &ir.ctor_visibilities) {
            let parameters = class.ctor_args.iter().map(|argument| argument.ty).collect();
            signatures.insert((class.fq_name, parameters));
        }
        for constructor in &class.secondary_ctors {
            if secondary_is_merely_private(class.is_enum, class.is_sealed, constructor) {
                signatures.insert((class.fq_name, constructor.params.clone()));
            }
        }
    }
    signatures
}

/// A primary constructor over a value class: its class, whether it is hidden, and its declared
/// parameters, which name the value classes only until they are erased.
pub(super) type DeclaredPrimary = (TypeName, bool, Vec<Ty>);

pub(super) fn declared(
    class: &IrClass,
    visibilities: &HashMap<TypeName, Visibility>,
) -> DeclaredPrimary {
    let hidden = !primary_is_merely_private(class, visibilities);
    let declared = class.ctor_args.iter().map(|argument| argument.ty).collect();
    (class.fq_name, hidden, declared)
}

pub(super) fn record_declared(ir: &mut IrFile, constructors: Vec<DeclaredPrimary>) {
    for (class, hidden, declared) in constructors {
        if hidden {
            ir.mark_value_param_ctor_name(class);
        }
        ir.record_vc_ctor_declared_params(class, declared);
    }
}

/// Mark a secondary `constructor` hidden where a value-class parameter hides it. A synthetic
/// marker-disambiguated one keeps its own convention.
pub(super) fn mark_secondary(
    (class_is_enum, class_is_sealed): (bool, bool),
    constructor: &mut IrSecondaryCtor,
    captures_value_class: bool,
    is_value_class: impl Fn(&Ty) -> bool,
) {
    if !constructor.synthetic
        && !secondary_is_merely_private(class_is_enum, class_is_sealed, constructor)
        && (captures_value_class || constructor.params.iter().any(is_value_class))
    {
        constructor.vc_params = true;
    }
}

use super::member_names;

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
    private: HashSet<ExprId>,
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
        let private = ir
            .construction_targets
            .iter()
            .filter(|(_, target)| target.access == IrConstructorAccess::Private)
            .map(|(&expression, _)| expression)
            .collect();
        Self {
            holder_slots,
            selecting_slots,
            constructions,
            private,
        }
    }

    /// Whether this construction selects a hidden constructor. A call without a recorded
    /// local declaration keeps the existing parameter-type rule for external constructors.
    /// A private constructor is reached like any other private one, decided by its caller where
    /// the call is emitted.
    pub(super) fn hides_value_class(
        &self,
        expression: ExprId,
        owner: TypeName,
        parameters: &[Ty],
        is_value_class: impl Fn(&Ty) -> bool,
    ) -> bool {
        if self.private.contains(&expression) {
            return false;
        }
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

/// Record every constructor delegation that selects a constructor hidden by a value-class
/// parameter, while the selected parameters still have their declared types. The target may be
/// another file's or a dependency's, which only its selected parameters describe here.
pub(super) fn record_delegations(ir: &mut IrFile, callable_under: &super::Under) {
    let hides = |parameters: &[Ty]| {
        parameters
            .iter()
            .any(|parameter| member_names::requires_mangling(parameter, callable_under))
    };
    let target_hides = |owner: TypeName, ordinal: u32, parameters: &[Ty]| {
        let declared = ir
            .class_id_by_name(owner)
            .map(|class| &ir.classes[class as usize]);
        match (declared, ordinal.checked_sub(1)) {
            (Some(_), None) => ir.has_value_param_ctor_of(owner),
            (Some(class), Some(secondary)) => class
                .secondary_ctors
                .get(secondary as usize)
                .is_some_and(|constructor| constructor.vc_params),
            (None, _) => hides(parameters),
        }
    };
    let mut hidden = Vec::new();
    for class in ir.classes.iter().filter(|class| !class.is_value) {
        if target_hides(
            class.superclass,
            class.super_ctor.ordinal,
            &class.super_ctor_params,
        ) {
            hidden.push((class.fq_name, None));
        }
        for (ordinal, constructor) in (0..).zip(&class.secondary_ctors) {
            let (owner, target, parameters) = match &constructor.delegate {
                CtorDelegateTarget::This {
                    target,
                    target_params,
                    ..
                } => (class.fq_name, target, target_params),
                CtorDelegateTarget::Super {
                    owner,
                    target,
                    target_params,
                    ..
                } => (*owner, target, target_params),
                CtorDelegateTarget::ImplicitEnumBase => continue,
            };
            if target_hides(owner, target.ordinal, parameters) {
                hidden.push((class.fq_name, Some(ordinal)));
            }
        }
    }
    for (class, constructor) in hidden {
        ir.mark_value_class_parameter_delegation(class, constructor);
    }
}
