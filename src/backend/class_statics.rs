//! The statics a class runs when it is initialized, for targets with no class initialization of
//! their own.
//!
//! Common lowering records which statics wait for their class ([`IrStatic::deferred`]) and what
//! initializing each class initializes ([`crate::ir::IrClass::activation`]). This plan groups a
//! file's deferred statics by the class that runs them and names the activation points: the
//! first construction of a class, the first call of one of its block functions or accessors, and
//! the first read or write of the storage itself. A target emits only the representation: one
//! function per class that runs the class's statics in declaration order behind a once-only flag,
//! set before the initializers run so that an initializer reaching back into its own class sees
//! the storage's default, as Kotlin does, and the steps of the class's activation at each
//! activation point.
//!
//! [`IrStatic::deferred`]: crate::ir::IrStatic::deferred

use std::collections::HashMap;

use crate::ir::{ClassId, FunId, IrClassActivationStep, IrFile, IrStaticPhase};
use crate::kotlin_version::Quirk;
use crate::types::TypeName;

/// The target a plan is made for, which orders a class's statics by its own release's rule.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClassStaticTarget {
    Native,
    Wasm,
}

/// Kotlin 2.5 preserves a failed class or file initializer and reports it on subsequent activation.
/// Earlier KLIB targets raised the platform's underlying initializer failure.
pub fn remembers_initialization_failure(ir: &IrFile) -> bool {
    !ir.reference
        .has(Quirk::KlibInitializersUseLegacyFailureProtocol)
}

/// The statics one class runs when it is initialized.
#[derive(Debug)]
pub struct ClassStatics {
    pub class: ClassId,
    /// Indexes into `IrFile::statics`, in declaration order: the ones the
    /// [`IrClassActivationStep::OwnStatics`] step runs.
    pub statics: Box<[u32]>,
    /// The ones the [`IrClassActivationStep::OwnStaticsAfterCompanion`] step runs, when the
    /// class's activation records it.
    pub after_companion: Option<Box<[u32]>>,
}

/// A class owns a static whose initialization this plan cannot order with the rest of the class:
/// an object or a value class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnorderedClassStatic {
    pub owner: TypeName,
}

/// Which statics of a file wait for their class, and what each activation point initializes.
#[derive(Debug, Default)]
pub struct ClassStaticPlan {
    /// By class id: every class of the file whose activation runs its own statics.
    classes: Vec<ClassStatics>,
    /// The class each waiting static belongs to.
    owners: HashMap<u32, ClassId>,
}

impl ClassStaticPlan {
    pub fn new(ir: &IrFile, target: ClassStaticTarget) -> Result<Self, UnorderedClassStatic> {
        let mut groups: HashMap<ClassId, (Vec<u32>, Option<Vec<u32>>)> = HashMap::new();
        for (position, declaration) in ir.classes.iter().enumerate() {
            let class = ClassId::try_from(position).expect("class ids fit in u32");
            let steps = match target {
                ClassStaticTarget::Native => &declaration.activation.native_steps,
                ClassStaticTarget::Wasm => &declaration.activation.steps,
            };
            if steps.contains(&IrClassActivationStep::OwnStatics(declaration.fq_name)) {
                let after = steps
                    .contains(&IrClassActivationStep::OwnStaticsAfterCompanion(
                        declaration.fq_name,
                    ))
                    .then(Vec::new);
                groups.insert(class, (Vec::new(), after));
            }
        }
        let mut owners = HashMap::new();
        for (index, declaration) in ir.statics.iter().enumerate() {
            if !declaration.deferred {
                continue;
            }
            let owner = declaration
                .owner
                .expect("a static that waits for its class has an owner");
            let unordered = UnorderedClassStatic { owner };
            let class = ir.class_id_by_name(owner).ok_or(unordered)?;
            let class_declaration = &ir.classes[class as usize];
            // Enum initialization uses these same static phases after building the entries.
            if class_declaration.is_object || class_declaration.is_value {
                return Err(unordered);
            }
            let (before, after) = groups.get_mut(&class).ok_or(unordered)?;
            let phase = match target {
                ClassStaticTarget::Native => declaration.phase.native,
                ClassStaticTarget::Wasm => declaration.phase.wasm,
            };
            if phase == IrStaticPhase::AfterCompanion {
                // The activation recorded no step to run it after the companion.
                after.as_mut().ok_or(unordered)?.push(index as u32);
            } else {
                before.push(index as u32);
            }
            owners.insert(index as u32, class);
        }
        let mut classes: Vec<ClassStatics> = groups
            .into_iter()
            .map(|(class, (statics, after_companion))| ClassStatics {
                class,
                statics: statics.into_boxed_slice(),
                after_companion: after_companion.map(Vec::into_boxed_slice),
            })
            .collect();
        classes.sort_unstable_by_key(|group| group.class);
        Ok(Self { classes, owners })
    }

    /// Every class of the file whose activation runs statics of its own, by class id.
    pub fn classes(&self) -> &[ClassStatics] {
        &self.classes
    }

    /// Whether static `index` waits for its class rather than running with the file.
    pub fn is_deferred(&self, index: u32) -> bool {
        self.owners.contains_key(&index)
    }

    /// Whether `class` has statics of its own to run.
    pub fn has_statics(&self, class: ClassId) -> bool {
        self.classes
            .binary_search_by_key(&class, |group| group.class)
            .is_ok()
    }

    /// Whether this target runs the owner's statics before its companion is published.
    pub fn own_statics_precede_companion(
        &self,
        ir: &IrFile,
        class: ClassId,
        target: ClassStaticTarget,
    ) -> bool {
        if !self.has_statics(class) {
            return false;
        }
        let owner = &ir.classes[class as usize];
        let steps = match target {
            ClassStaticTarget::Native if ir.enum_initializers().contains_key(&class) => {
                &owner.activation.native.on_static_use
            }
            ClassStaticTarget::Native => &owner.activation.native.before_companion,
            ClassStaticTarget::Wasm => &owner.activation.steps,
        };
        steps
            .iter()
            .take_while(|&&step| step != IrClassActivationStep::Companion(owner.fq_name))
            .any(|&step| step == IrClassActivationStep::OwnStatics(owner.fq_name))
    }

    /// The class to activate before static `index` is read or written.
    pub fn access_activation(&self, index: u32) -> Option<ClassId> {
        self.owners.get(&index).copied()
    }

    /// The class to activate on entry to `function`: a block function or accessor is a static
    /// member of its class, so calling one initializes the class.
    pub fn function_activation(&self, ir: &IrFile, function: FunId) -> Option<ClassId> {
        ir.companion_blocks.declaring_class(function)
    }
}

#[cfg(test)]
mod tests;
