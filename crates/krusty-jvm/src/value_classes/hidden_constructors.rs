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

use krusty::ir::{ExprId, IrClass, IrFile, IrSecondaryCtor};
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

/// Per primary-constructor slot of `class`, whether a value class there selects the hidden
/// constructor.
pub(super) fn selecting_slots(class: &IrClass) -> impl Iterator<Item = bool> + '_ {
    let captures_count = !class.is_anonymous_object && class.lambda.is_none();
    class
        .ctor_args
        .iter()
        .map(move |argument| argument.declared_ty.is_some() || captures_count)
}

/// Whether a value-class parameter in a selecting primary-constructor slot hides `class`'s
/// constructor.
pub(super) fn primary_has_value_class(
    class: &IrClass,
    is_value_class: impl Fn(&Ty) -> bool,
) -> bool {
    selecting_slots(class)
        .zip(&class.ctor_args)
        .any(|(selects, argument)| selects && is_value_class(&argument.ty))
}

/// The primary-constructor facts needed after expression erasure begins.
pub(super) struct PrimaryConstructorSelection {
    selecting_slots: HashMap<TypeName, Vec<bool>>,
    constructions: HashSet<ExprId>,
}

impl PrimaryConstructorSelection {
    pub(super) fn record(ir: &IrFile) -> Self {
        let selecting_slots = ir
            .classes
            .iter()
            .map(|class| (class.fq_name, selecting_slots(class).collect()))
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
        Self {
            selecting_slots,
            constructions,
        }
    }

    /// Whether this construction selects a hidden constructor. A call without a recorded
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
            None => parameters.iter().any(is_value_class),
        }
    }
}
