//! What initializing each class of a file initializes, and which statics wait for their class.
//!
//! Kotlin initializes a class's `companion { … }` block statics with the class. A superclass, and
//! its companion, is initialized before its subclass, and so is each superinterface that has
//! statics of its own and declares a non-abstract member, in JLS 12.4.2's order: an interface's
//! own superinterfaces first. The sequence is read from the module's declaration headers, so a
//! superclass or superinterface declared in another file of the module takes part exactly as a
//! same-file one does. A superclass of another module ends the chain with one step: its module
//! publishes the entry that initializes it and its own superclasses.
//!
//! When each use runs which steps is decided here too, for the targets that initialize classes
//! themselves. Under the language rule, the JVM's, a construction initializes the whole class
//! before its arguments. kotlinc-native and kotlinc-wasm do not follow it yet, and krusty
//! reproduces their orders while the reference profile has those quirks:
//!
//! * [`Quirk::NativeClassInitializesAlone`]: each class initializes alone, on entry to its own
//!   constructor, and a static use initializes only that class.
//! * [`Quirk::WasmClassInitializesInItsConstructor`]: a class initializes on entry to its
//!   constructor, after the arguments. Kotlin/Wasm 2.4 defers companion objects whose classifiers
//!   have no statics of their own and skips them on static use. Kotlin/Wasm 2.5 follows the
//!   hierarchy sequence for both triggers.

use crate::fir::{DeclarationFlags, DeclarationId, DeclarationKind, ResolvedModuleIndex};
use crate::ir::{
    IrActivationTriggers, IrCheckedOperation, IrClassActivation, IrClassActivationStep, IrExpr,
    IrFile, IrStatic, IrStaticPhase, IrStaticPhases,
};
use crate::kotlin_version::{KotlinVersion, KotlincPlatform, Quirk, ReferenceProfile};
use crate::types::{wk, TypeName};

/// Record [`crate::ir::IrClass::activation`] on every class of `ir`, and
/// [`IrStatic::deferred`] and [`IrStatic::phase`] on every static.
pub(super) fn record(index: &ResolvedModuleIndex, ir: &mut IrFile) {
    let profile = ir.reference;
    let program_order =
        |platform| !profile.has_on(Quirk::ClassStaticsInitializeBeforeCompanionBody, platform);
    let (jvm, native, wasm) = (
        program_order(KotlincPlatform::Jvm),
        program_order(KotlincPlatform::Native),
        program_order(KotlincPlatform::WasmJs),
    );
    for position in 0..ir.statics.len() {
        let deferred = waits_for_its_class(index, ir, position);
        let after = writes_after_companion(index, &ir.statics[position]);
        let phase = |program_order| match (program_order, after) {
            (false, _) => IrStaticPhase::WithCompanion,
            (true, true) => IrStaticPhase::AfterCompanion,
            (true, false) => IrStaticPhase::BeforeCompanion,
        };
        ir.statics[position].deferred = deferred;
        ir.statics[position].phase = IrStaticPhases {
            jvm: phase(jvm),
            native: phase(native),
            wasm: phase(wasm),
        };
    }
    let ir_companion_blocks = ir.companion_blocks_enabled;
    let wasm_sequence = SequenceRule {
        program_order: wasm,
        interface_companions: !profile.has_on(
            Quirk::WasmSkipsSuperinterfaceCompanionsWithoutBlockStatics,
            KotlincPlatform::WasmJs,
        ),
    };
    for class in &mut ir.classes {
        let native_steps = activation(
            index,
            class.fq_name,
            SequenceRule {
                program_order: native,
                interface_companions: true,
            },
        );
        let steps = activation(index, class.fq_name, wasm_sequence);
        class.activation = IrClassActivation {
            native: native_triggers(
                profile,
                ir_companion_blocks,
                class.is_enum,
                class.fq_name,
                &native_steps,
            ),
            wasm: wasm_triggers(
                profile,
                class.fq_name,
                &steps,
                |owner| has_class_static_initializers(index, owner),
                is_value_class(index, class.fq_name),
            ),
            native_steps: native_steps.into_boxed_slice(),
            steps: steps.into_boxed_slice(),
        };
    }
}

/// The language rule's triggers: a construction initializes the whole class before its
/// arguments, and so does a static use. Entering a constructor runs the class's own statics,
/// which a subclass's `super(…)` reaches in the order its own construction already ran.
fn language_triggers(class: TypeName, steps: &[IrClassActivationStep]) -> IrActivationTriggers {
    IrActivationTriggers {
        before_arguments: steps.into(),
        on_constructor_entry: own_statics(class, steps),
        on_static_use: steps.into(),
        before_companion: steps
            .iter()
            .copied()
            .take_while(|&step| step != IrClassActivationStep::Companion(class))
            .collect(),
    }
}

/// Initialize the hierarchy on constructor entry, after its arguments have been evaluated.
fn hierarchy_on_constructor_entry(
    class: TypeName,
    steps: &[IrClassActivationStep],
) -> IrActivationTriggers {
    IrActivationTriggers {
        before_arguments: Box::default(),
        on_constructor_entry: steps.into(),
        ..language_triggers(class, steps)
    }
}

fn native_triggers(
    profile: ReferenceProfile,
    companion_blocks: bool,
    enum_class: bool,
    class: TypeName,
    steps: &[IrClassActivationStep],
) -> IrActivationTriggers {
    if !profile.has(Quirk::NativeClassInitializesAlone) {
        return language_triggers(class, steps);
    }
    if companion_blocks && (!enum_class || profile.at_least(KotlinVersion::V2_5_0)) {
        // With `CompanionBlocks` kotlinc-native initializes supertypes before the class,
        // on constructor entry after arguments. The enum initializer gains this rule in 2.5.
        return hierarchy_on_constructor_entry(class, steps);
    }
    // The constructor initializes the class's companion object itself, so entering it runs only
    // the class's own statics, as under the language rule.
    let alone: Box<[_]> = steps
        .iter()
        .copied()
        .filter(|&step| {
            matches!(
                step,
                IrClassActivationStep::OwnStatics(owner)
                    | IrClassActivationStep::Companion(owner)
                    | IrClassActivationStep::OwnStaticsAfterCompanion(owner)
                    if owner == class
            )
        })
        .collect();
    IrActivationTriggers {
        before_arguments: Box::default(),
        on_constructor_entry: own_statics(class, steps),
        on_static_use: alone,
        before_companion: Box::default(),
    }
}

fn wasm_triggers(
    profile: ReferenceProfile,
    class: TypeName,
    steps: &[IrClassActivationStep],
    has_initializers: impl Fn(TypeName) -> bool,
    value_class: bool,
) -> IrActivationTriggers {
    if !profile.has(Quirk::WasmClassInitializesInItsConstructor) {
        return language_triggers(class, steps);
    }
    if profile.at_least(KotlinVersion::V2_5_0) {
        return hierarchy_on_constructor_entry(class, steps);
    }
    // No constructor runs for a value class, so its construction initializes nothing.
    let constructs_initialize =
        !(value_class && profile.has(Quirk::WasmValueClassConstructionSkipsItsCompanion));
    let (with_statics, companions): (Vec<_>, Vec<_>) =
        steps.iter().copied().partition(|&step| match step {
            IrClassActivationStep::Companion(owner) => has_initializers(owner),
            IrClassActivationStep::OwnStatics(_)
            | IrClassActivationStep::OwnStaticsAfterCompanion(_)
            | IrClassActivationStep::Dependency(_)
            | IrClassActivationStep::CheckFailure(_) => true,
        });
    IrActivationTriggers {
        before_arguments: Box::default(),
        on_constructor_entry: if constructs_initialize {
            with_statics.iter().chain(&companions).copied().collect()
        } else {
            Box::default()
        },
        on_static_use: with_statics.into_boxed_slice(),
        before_companion: Box::default(),
    }
}

/// `class`'s own statics, when its activation runs any: the ones written before its companion
/// object and the ones written after it.
fn own_statics(class: TypeName, steps: &[IrClassActivationStep]) -> Box<[IrClassActivationStep]> {
    let own = [
        IrClassActivationStep::OwnStatics(class),
        IrClassActivationStep::OwnStaticsAfterCompanion(class),
    ];
    steps
        .iter()
        .copied()
        .filter(|step| own.contains(step))
        .collect()
}

/// Whether storage and its initializer belong to the owning class's static phase.
fn waits_for_its_class(index: &ResolvedModuleIndex, ir: &IrFile, position: usize) -> bool {
    let declaration = &ir.statics[position];
    let Some(owner) = declaration.owner else {
        return false;
    };
    if declaration.is_const {
        return false;
    }
    // A delegate's KProperty object has no state of its own and remains file-owned.
    match declaration.init {
        Some(init) => !matches!(
            ir.expr(init),
            IrExpr::Checked(checked)
                if matches!(&**checked, IrCheckedOperation::PropertyReference { .. })
        ),
        // Storage without an initializer still triggers the class on access. Keeping the slot
        // in that phase also registers it as a Native GC root before the first assignment.
        None => {
            ir.companion_blocks.is_storage(position as u32)
                && records_default_block_storage(index, owner)
        }
    }
}

/// Whether `class` is a value class.
fn is_value_class(index: &ResolvedModuleIndex, class: TypeName) -> bool {
    index
        .classifier_declaration(class)
        .is_some_and(|declaration| {
            flags(index, declaration).has(DeclarationFlags::VALUE | DeclarationFlags::VALUE_KEYWORD)
        })
}

/// Classes, interfaces, and enums have a static phase. Object and value-class storage participates
/// in those declarations' separate initialization.
fn records_default_block_storage(index: &ResolvedModuleIndex, classifier: TypeName) -> bool {
    index
        .classifier_declaration(classifier)
        .is_some_and(|class| {
            !flags(index, class).has(
                DeclarationFlags::SINGLETON
                    | DeclarationFlags::VALUE
                    | DeclarationFlags::VALUE_KEYWORD,
            )
        })
}

/// How a target orders the steps of initializing a class.
#[derive(Clone, Copy)]
struct SequenceRule {
    /// Block properties and the companion object run in program order ([`Quirk::ClassStaticsInitializeBeforeCompanionBody`]).
    program_order: bool,
    /// A superinterface with a default member and a companion object is initialized with its
    /// subclass even when it has no block property. Kotlin/Wasm 2.4 requires a stored property.
    interface_companions: bool,
}

/// The steps that initializing `class` takes: its superclass chain root first, and for each
/// class of it the superinterfaces it initializes, its own statics, then its companion.
fn activation(
    index: &ResolvedModuleIndex,
    class: TypeName,
    rule: SequenceRule,
) -> Vec<IrClassActivationStep> {
    let mut chain = Vec::new();
    let mut steps = Vec::new();
    let mut current = index.classifier_declaration(class);
    while let Some(declaration) = current {
        if chain.contains(&declaration) {
            break;
        }
        chain.push(declaration);
        current = match superclass(index, declaration) {
            Some(Superclass::Module(superclass)) => Some(superclass),
            Some(Superclass::Dependency(superclass)) => {
                steps.push(IrClassActivationStep::Dependency(superclass));
                None
            }
            None => None,
        };
    }
    for &declaration in chain.iter().rev() {
        if !is_interface(index, declaration) {
            let mut interfaces = Vec::new();
            for interface in direct_superinterfaces(index, declaration) {
                enumerate_superinterface(index, interface, rule, &mut interfaces);
            }
            for interface in interfaces {
                own_steps(index, interface, rule.program_order, &mut steps);
            }
        }
        own_steps(index, declaration, rule.program_order, &mut steps);
    }
    steps
}

/// A classifier's own statics, then its companion object. An enum's companion is initialized by
/// the enum's own initialization, not by this sequence. In program order, the statics written
/// after the companion object follow it.
fn own_steps(
    index: &ResolvedModuleIndex,
    declaration: DeclarationId,
    program_order: bool,
    steps: &mut Vec<IrClassActivationStep>,
) {
    let Some(classifier) = index.classifier_identity(declaration) else {
        return;
    };
    if has_class_statics(index, classifier) {
        steps.push(IrClassActivationStep::OwnStatics(classifier));
    }
    let companion = index.companion_declaration(declaration);
    if companion_of(index, declaration).is_some() {
        steps.push(IrClassActivationStep::Companion(classifier));
    }
    if let (true, Some(companion)) = (program_order, companion) {
        if writes_statics_after(index, classifier, companion) {
            steps.push(IrClassActivationStep::OwnStaticsAfterCompanion(classifier));
        }
    }
}

/// The `companion object` whose initialization `declaration`'s own initialization runs. An enum's
/// companion is initialized by the enum's own initialization instead.
fn companion_of(index: &ResolvedModuleIndex, declaration: DeclarationId) -> Option<DeclarationId> {
    let is_enum = flags(index, declaration).has(DeclarationFlags::ENUM);
    index
        .companion_declaration(declaration)
        .filter(|_| !is_enum)
}

/// Whether `declaration` is written after its owner's `companion object`. A static with no
/// source position, one a plugin generates, is written last.
fn writes_after_companion(index: &ResolvedModuleIndex, declaration: &IrStatic) -> bool {
    declaration
        .owner
        .and_then(|owner| index.classifier_declaration(owner))
        .and_then(|owner| index.companion_declaration(owner))
        .and_then(|companion| source_order(index, companion))
        .is_some_and(|order| declaration.source_order > order)
}

/// Whether `classifier` declares a block property whose initializer runs with the class and is
/// written after `companion`, the class's `companion object`.
fn writes_statics_after(
    index: &ResolvedModuleIndex,
    classifier: TypeName,
    companion: DeclarationId,
) -> bool {
    let Some(companion_order) = source_order(index, companion) else {
        return false;
    };
    index
        .companion_block_properties(classifier)
        .iter()
        .filter(|&&property| runs_with_class(index, classifier, property))
        .filter_map(|&property| source_order(index, property))
        .any(|order| order > companion_order)
}

fn source_order(index: &ResolvedModuleIndex, declaration: DeclarationId) -> Option<u32> {
    index.source_order(declaration)
}

/// JLS 12.4.2's recursive enumeration: `interface`'s own superinterfaces first, then `interface`
/// itself when it has statics of its own (or, under `rule`, a companion object) and declares a
/// non-abstract member.
fn enumerate_superinterface(
    index: &ResolvedModuleIndex,
    interface: DeclarationId,
    rule: SequenceRule,
    order: &mut Vec<DeclarationId>,
) {
    if order.contains(&interface) {
        return;
    }
    for parent in direct_superinterfaces(index, interface) {
        enumerate_superinterface(index, parent, rule, order);
    }
    let initializes = index
        .classifier_identity(interface)
        .is_some_and(|classifier| {
            has_class_static_initializers(index, classifier)
                || (rule.interface_companions
                    && (has_class_statics(index, classifier)
                        || companion_of(index, interface).is_some()))
        })
        && declares_non_abstract_member(index, interface);
    if initializes && !order.contains(&interface) {
        order.push(interface);
    }
}

/// Whether `classifier` declares a block property whose initializer runs with the class: one with
/// an initializer or a delegate that is not a compile-time constant.
fn has_class_statics(index: &ResolvedModuleIndex, classifier: TypeName) -> bool {
    index
        .companion_block_properties(classifier)
        .iter()
        .any(|&property| runs_with_class(index, classifier, property))
}

/// Whether a block property owns storage in the class's static phase.
fn runs_with_class(
    index: &ResolvedModuleIndex,
    classifier: TypeName,
    property: DeclarationId,
) -> bool {
    let flags = flags(index, property);
    initializes_with_class(flags)
        || (flags.has(DeclarationFlags::LATEINIT)
            && records_default_block_storage(index, classifier))
}

/// In Kotlin/Wasm 2.4, storage at its default value does not make the companion eager.
fn has_class_static_initializers(index: &ResolvedModuleIndex, classifier: TypeName) -> bool {
    index
        .companion_block_properties(classifier)
        .iter()
        .any(|&property| initializes_with_class(flags(index, property)))
}

fn initializes_with_class(flags: DeclarationFlags) -> bool {
    !flags.has(DeclarationFlags::CONST)
        && flags.has(DeclarationFlags::HAS_INITIALIZER | DeclarationFlags::DELEGATED)
}

/// Whether `interface` declares a member function or property that is not abstract.
fn declares_non_abstract_member(index: &ResolvedModuleIndex, interface: DeclarationId) -> bool {
    index
        .owned_declarations(interface)
        .iter()
        .filter_map(|&member| index.declaration_header(member))
        .any(|header| {
            matches!(
                header.kind,
                DeclarationKind::Function | DeclarationKind::Property
            ) && !header.flags.has(DeclarationFlags::ABSTRACT)
        })
}

/// The superclass a class extends, other than `Any`.
enum Superclass {
    /// Declared in this module.
    Module(DeclarationId),
    /// Declared in another module.
    Dependency(TypeName),
}

fn superclass(index: &ResolvedModuleIndex, declaration: DeclarationId) -> Option<Superclass> {
    let superclass = index.classifier_header(declaration)?.superclass?;
    let classifier = superclass.get().non_null().obj_internal()?;
    if classifier == wk::any() {
        return None;
    }
    Some(match index.classifier_declaration(classifier) {
        Some(declaration) => Superclass::Module(declaration),
        None => Superclass::Dependency(classifier),
    })
}

/// The module interfaces `declaration` names as direct supertypes, in declaration order.
fn direct_superinterfaces(
    index: &ResolvedModuleIndex,
    declaration: DeclarationId,
) -> Vec<DeclarationId> {
    let Some(header) = index.classifier_header(declaration) else {
        return Vec::new();
    };
    header
        .interfaces
        .iter()
        .filter_map(|interface| interface.get().non_null().obj_internal())
        .filter_map(|classifier| index.classifier_declaration(classifier))
        .filter(|&interface| is_interface(index, interface))
        .collect()
}

fn is_interface(index: &ResolvedModuleIndex, declaration: DeclarationId) -> bool {
    flags(index, declaration).has(DeclarationFlags::INTERFACE)
}

fn flags(index: &ResolvedModuleIndex, declaration: DeclarationId) -> DeclarationFlags {
    index
        .declaration_header(declaration)
        .map(|header| header.flags)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kotlin_version::KotlinVersion;
    use crate::types::type_name;
    use IrClassActivationStep::{Companion, Dependency, OwnStatics};

    /// `p/Leaf` over a superclass of another module, `p/Base` with statics and a companion
    /// object, and `p/Middle` with only a companion object.
    fn leaf() -> (TypeName, Vec<IrClassActivationStep>) {
        let [base, middle, leaf] = ["p/Base", "p/Middle", "p/Leaf"].map(type_name);
        let steps = vec![
            Dependency(type_name("q/Root")),
            OwnStatics(base),
            Companion(base),
            Companion(middle),
            OwnStatics(leaf),
            Companion(leaf),
        ];
        (leaf, steps)
    }

    fn wasm_fixture_triggers(
        profile: ReferenceProfile,
        class: TypeName,
        steps: &[IrClassActivationStep],
    ) -> IrActivationTriggers {
        wasm_triggers(
            profile,
            class,
            steps,
            |owner| steps.contains(&OwnStatics(owner)),
            false,
        )
    }

    #[test]
    fn the_language_rule_initializes_the_whole_class_before_the_arguments() {
        let (class, steps) = leaf();
        let triggers = language_triggers(class, &steps);
        assert_eq!(&*triggers.before_arguments, steps.as_slice());
        assert_eq!(&*triggers.on_constructor_entry, [OwnStatics(class)]);
        assert_eq!(&*triggers.on_static_use, steps.as_slice());
        let fixed = ReferenceProfile::of_release(KotlinVersion::newest())
            .with_quirk(Quirk::NativeClassInitializesAlone, false)
            .with_quirk(Quirk::WasmClassInitializesInItsConstructor, false);
        assert_eq!(
            native_triggers(fixed, false, false, class, &steps),
            triggers
        );
        assert_eq!(wasm_fixture_triggers(fixed, class, &steps), triggers);
    }

    #[test]
    fn kotlin_native_initializes_each_class_alone() {
        let (class, steps) = leaf();
        let profile = ReferenceProfile::of_release(KotlinVersion::newest())
            .with_quirk(Quirk::NativeClassInitializesAlone, true)
            .with_quirk(Quirk::WasmClassInitializesInItsConstructor, false);
        let triggers = native_triggers(profile, false, false, class, &steps);
        assert!(triggers.before_arguments.is_empty());
        assert_eq!(&*triggers.on_constructor_entry, [OwnStatics(class)]);
        assert_eq!(
            &*triggers.on_static_use,
            [OwnStatics(class), Companion(class)]
        );
        assert_eq!(
            wasm_fixture_triggers(profile, class, &steps),
            language_triggers(class, &steps)
        );
    }

    #[test]
    fn kotlin_native_initializes_supertypes_first_on_constructor_entry_under_companion_blocks() {
        let (class, steps) = leaf();
        let profile = ReferenceProfile::of_release(KotlinVersion::newest())
            .with_quirk(Quirk::NativeClassInitializesAlone, true);
        let triggers = native_triggers(profile, true, false, class, &steps);
        assert!(triggers.before_arguments.is_empty());
        assert_eq!(&*triggers.on_constructor_entry, steps.as_slice());
        assert_eq!(
            triggers.on_static_use,
            language_triggers(class, &steps).on_static_use
        );
        assert_eq!(
            triggers.before_companion,
            language_triggers(class, &steps).before_companion
        );
    }

    #[test]
    fn native_enum_hierarchy_activation_follows_the_reference_release() {
        let enum_class = type_name("p/Choice");
        let base = type_name("p/Base");
        let steps = [OwnStatics(base), OwnStatics(enum_class)];
        let old = ReferenceProfile::of_release(KotlinVersion::V2_4_21);
        let stable = ReferenceProfile::of_release(KotlinVersion::V2_5_0);
        assert_eq!(
            &*native_triggers(old, true, true, enum_class, &steps).on_static_use,
            [OwnStatics(enum_class)]
        );
        assert_eq!(
            &*native_triggers(stable, true, true, enum_class, &steps).on_static_use,
            steps
        );
    }

    #[test]
    fn the_first_access_to_a_companion_runs_what_precedes_it() {
        let (class, steps) = leaf();
        let triggers = language_triggers(class, &steps);
        let [base, middle, leaf] = ["p/Base", "p/Middle", "p/Leaf"].map(type_name);
        assert_eq!(
            &*triggers.before_companion,
            [
                Dependency(type_name("q/Root")),
                OwnStatics(base),
                Companion(base),
                Companion(middle),
                OwnStatics(leaf),
            ]
        );
    }

    #[test]
    fn kotlin_wasm_2_4_defers_companions_without_block_statics() {
        let (class, steps) = leaf();
        let profile = ReferenceProfile::of_release(KotlinVersion::V2_4_21)
            .with_quirk(Quirk::NativeClassInitializesAlone, false)
            .with_quirk(Quirk::WasmClassInitializesInItsConstructor, true);
        let triggers = wasm_fixture_triggers(profile, class, &steps);
        let [base, middle] = ["p/Base", "p/Middle"].map(type_name);
        let with_statics = [
            Dependency(type_name("q/Root")),
            OwnStatics(base),
            Companion(base),
            OwnStatics(class),
            Companion(class),
        ];
        assert!(triggers.before_arguments.is_empty());
        let mut constructed = with_statics.to_vec();
        constructed.push(Companion(middle));
        assert_eq!(&*triggers.on_constructor_entry, constructed.as_slice());
        assert_eq!(&*triggers.on_static_use, with_statics);
        assert_eq!(
            native_triggers(profile, false, false, class, &steps),
            language_triggers(class, &steps)
        );
    }

    #[test]
    fn kotlin_wasm_2_4_keeps_a_companion_lazy_with_only_default_storage() {
        let (class, steps) = leaf();
        let profile = ReferenceProfile::of_release(KotlinVersion::V2_4_21);
        let triggers = wasm_triggers(
            profile,
            class,
            &steps,
            |owner| owner != class && steps.contains(&OwnStatics(owner)),
            false,
        );
        assert!(triggers.on_static_use.contains(&OwnStatics(class)));
        assert!(!triggers.on_static_use.contains(&Companion(class)));
        assert!(triggers.on_constructor_entry.contains(&Companion(class)));
    }

    #[test]
    fn kotlin_wasm_2_4_constructs_a_value_class_without_starting_its_companion() {
        let (class, steps) = leaf();
        let has_initializers = |owner| owner != class && steps.contains(&OwnStatics(owner));
        let old = ReferenceProfile::of_release(KotlinVersion::V2_4_21);
        let triggers = wasm_triggers(old, class, &steps, has_initializers, true);
        assert!(!triggers.on_constructor_entry.contains(&Companion(class)));
        assert!(!triggers.before_arguments.contains(&Companion(class)));
        let fixed = ReferenceProfile::of_release(KotlinVersion::V2_5_0);
        let triggers = wasm_triggers(fixed, class, &steps, has_initializers, true);
        assert!(
            triggers.before_arguments.contains(&Companion(class))
                || triggers.on_constructor_entry.contains(&Companion(class))
        );
    }

    #[test]
    fn kotlin_wasm_2_5_initializes_the_hierarchy_after_constructor_arguments() {
        let (class, steps) = leaf();
        let profile = ReferenceProfile::of_release(KotlinVersion::V2_5_0);
        let triggers = wasm_fixture_triggers(profile, class, &steps);
        assert!(triggers.before_arguments.is_empty());
        assert_eq!(&*triggers.on_constructor_entry, steps.as_slice());
        assert_eq!(&*triggers.on_static_use, steps.as_slice());
    }

    #[test]
    fn the_newest_release_reproduces_both_orders() {
        let profile = ReferenceProfile::of_release(KotlinVersion::newest());
        assert!(profile.has(Quirk::NativeClassInitializesAlone));
        assert!(profile.has(Quirk::WasmClassInitializesInItsConstructor));
    }

    #[test]
    fn wasm_superinterface_companions_follow_the_selected_release() {
        let legacy = ReferenceProfile::of_release(KotlinVersion::V2_4_21);
        let stable = ReferenceProfile::of_release(KotlinVersion::V2_5_0);
        let skips = Quirk::WasmSkipsSuperinterfaceCompanionsWithoutBlockStatics;
        for platform in [KotlincPlatform::WasmJs, KotlincPlatform::WasmWasi] {
            assert!(legacy.has_on(skips, platform));
            assert!(!stable.has_on(skips, platform));
        }
    }
}
