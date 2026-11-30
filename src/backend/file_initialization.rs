//! When a file's top-level initializers run, for targets with no file initialization of their
//! own.
//!
//! Kotlin initializes a file on the first access to one of its top-level properties or functions;
//! constructing a class of the file, reading its object or companion, or creating a lambda or
//! function reference does not. A file with an `@EagerInitialization` property initializes when
//! the program starts instead. This plan records which accesses initialize the file and whether
//! it is eager once; a target emits only the representation: one once-only function per file, a
//! call to it on entry to each function the plan names, and a call at each top-level property
//! access.

use std::collections::HashSet;

use crate::ir::{FunId, IrFile, IrLambdaForm};
use crate::kotlin_version::Quirk;

/// How one file's top-level initializers are scheduled.
#[derive(Debug)]
pub struct FileInitializationPlan {
    eager: bool,
    entered_functions: HashSet<FunId>,
}

impl FileInitializationPlan {
    pub fn new(ir: &IrFile) -> Self {
        let eager = ir.checked_properties.values().any(|property| {
            property
                .annotations
                .contains(&crate::types::wk::eager_initialization())
        });
        let entered_functions = ir
            .package_functions
            .iter()
            .map(|declared| declared.function)
            .collect();
        Self {
            eager,
            entered_functions,
        }
    }

    /// The plan Kotlin/Wasm follows: a release with
    /// [`Quirk::WasmLambdaRunInitializesItsFile`] also initializes a file when one of its lambda
    /// literals runs.
    pub fn for_wasm(ir: &IrFile) -> Self {
        let mut plan = Self::new(ir);
        if ir.reference.has(Quirk::WasmLambdaRunInitializesItsFile) {
            plan.entered_functions.extend(
                ir.lambda_origins
                    .iter()
                    .filter(|(_, origin)| origin.form == IrLambdaForm::Literal)
                    .map(|(function, _)| *function as FunId),
            );
        }
        plan
    }

    /// Whether the program's start initializes this file, because one of its top-level
    /// properties is `@EagerInitialization`.
    pub fn is_eager(&self) -> bool {
        self.eager
    }

    /// Whether entering `function` initializes the file: it is a top-level function of it,
    /// however it is reached, a call or the invocation of a reference to it.
    pub fn function_initializes(&self, function: FunId) -> bool {
        self.entered_functions.contains(&function)
    }
}

#[cfg(test)]
mod tests {
    use super::FileInitializationPlan;
    use crate::ir::IrFile;

    #[test]
    fn a_file_without_top_level_declarations_neither_enters_nor_starts_eagerly() {
        let plan = FileInitializationPlan::new(&IrFile::default());
        assert!(!plan.is_eager());
        assert!(!plan.function_initializes(0));
    }
}
