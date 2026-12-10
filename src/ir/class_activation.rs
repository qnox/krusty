//! What initializing a class initializes, for targets with no class initialization of their own.
//!
//! A `companion { … }` block property is stored with its class, and Kotlin runs its initializer
//! as part of initializing that class. A superclass, and its companion, is initialized before its
//! subclass, and so is each superinterface with statics and a non-abstract member (JLS 12.4.2).
//! Common lowering decides that sequence once, from the module's declarations, and also when each
//! use of the class runs which of its steps on each target without class initialization of its
//! own. A backend maps each step onto its own representation.

use super::TypeName;

/// One step of initializing a class, keyed by the resolved identity of the classifier it
/// initializes, which may be declared in another file of the module.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IrClassActivationStep {
    /// Reject further activation after this classifier has recorded an initialization failure.
    CheckFailure(TypeName),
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
    /// Every step on Kotlin/Native, whose releases before 2.5 store the statics written after the
    /// `companion object` with the others.
    pub native_steps: Box<[IrClassActivationStep]>,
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
    /// The first access to the class's companion object, before it is constructed: everything
    /// the class initializes ahead of that companion. Empty when the target initializes a
    /// companion object alone.
    pub before_companion: Box<[IrClassActivationStep]>,
}
