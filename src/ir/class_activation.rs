//! What initializing a class initializes, for targets with no class initialization of their own.
//!
//! A `companion { … }` block property is stored with its class, and Kotlin runs its initializer
//! as part of initializing that class. A superclass, and its companion, is initialized before its
//! subclass, and so is each superinterface with statics and a non-abstract member (JLS 12.4.2).
//! Common lowering decides that sequence once, from the module's declarations, and also when each
//! use of the class runs which of its steps on each target without class initialization of its
//! own. A backend maps each step onto its own representation.

use super::{IrFile, TypeName};

/// One step of initializing a class, keyed by the resolved identity of the classifier it
/// initializes, which may be declared in another file of the module.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IrClassActivationStep {
    /// Run the classifier's own deferred statics, in declaration order, at most once. From Kotlin
    /// 2.5 that is the ones written before its `companion object`; earlier releases run them all
    /// here.
    OwnStatics(TypeName),
    /// Initialize the classifier's companion object.
    Companion(TypeName),
    /// Run the classifier's own deferred statics written after its `companion object`, which
    /// Kotlin 2.5 initializes in program order. Earlier releases never record this step.
    OwnStaticsAfterCompanion(TypeName),
    /// Initialize a superclass declared in another module, through the activation entry that
    /// module publishes for it. It comes first: the module chain extends it.
    Dependency(TypeName),
}

/// What initializing a class initializes, and which steps each use of the class runs on Kotlin/
/// Native and on Kotlin/Wasm. Each step is idempotent, so a use may repeat one another use ran.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IrClassActivation {
    /// Every step, in the language rule's order. Kotlin/Wasm runs them all for a reference to the
    /// class's companion object and for a subclass in another module.
    pub steps: Box<[IrClassActivationStep]>,
    /// When Kotlin/Native runs which steps.
    pub native: IrActivationTriggers,
    /// When Kotlin/Wasm runs which steps.
    pub wasm: IrActivationTriggers,
}

impl IrClassActivation {
    /// Whether initializing the class initializes anything.
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }
}

/// The steps of a class's activation that each kind of use runs on one target.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IrActivationTriggers {
    /// A construction, before it evaluates the arguments.
    pub before_arguments: Box<[IrClassActivationStep]>,
    /// Entering one of the class's constructors, after the arguments, including through a
    /// subclass's `super(…)`.
    pub on_constructor_entry: Box<[IrClassActivationStep]>,
    /// A use of the class's statics: a block property's storage, or a block function or accessor.
    pub on_static_use: Box<[IrClassActivationStep]>,
}

impl IrFile {
    /// Whether the class-owned static `index` is written after its class's `companion object`
    /// and so initializes after the companion, as Kotlin 2.5 orders a class's static state in
    /// program order. Earlier releases initialize every class-owned static before the
    /// companion's initializer body. A static with no source position, one a plugin generates,
    /// is written last.
    pub fn static_follows_companion(&self, index: u32) -> bool {
        if self
            .reference
            .has(crate::kotlin_version::Quirk::ClassStaticsInitializeBeforeCompanionBody)
        {
            return false;
        }
        let declaration = &self.statics[index as usize];
        let Some(owner) = declaration
            .owner
            .and_then(|owner| self.class_id_by_name(owner))
        else {
            return false;
        };
        self.classes[owner as usize]
            .companion_class
            .and_then(|companion| self.class_id_by_name(companion))
            .and_then(|companion| self.class_source_order(companion))
            .is_some_and(|companion| declaration.source_order >= companion)
    }
}
