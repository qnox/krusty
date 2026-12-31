//! When a file's top-level initializers run, for targets with no file initialization of their
//! own.
//!
//! Kotlin initializes a file on the first access to one of its top-level properties or functions;
//! constructing a class of the file, reading its object or companion, or creating a lambda or
//! function reference does not. A file with an `@EagerInitialization` property initializes when
//! the program starts instead. This plan records which accesses initialize the file and whether
//! it is eager once ([`crate::backend::BackendModuleFacts::eager_initialization_files`], which
//! the program's start reads); a target emits only the representation: one once-only function
//! per file, a call to it on entry to each function the plan names, and a call at each top-level
//! property access.

use std::collections::HashSet;

use crate::ir::{FunId, IrFile, IrLambdaForm};

/// How one file's top-level initializers are scheduled.
#[derive(Debug)]
pub struct FileInitializationPlan {
    entered_functions: HashSet<FunId>,
}

impl FileInitializationPlan {
    pub fn new(ir: &IrFile) -> Self {
        Self::entering(
            has_top_level_storage(ir),
            ir.package_functions
                .iter()
                .map(|declared| declared.function),
        )
    }

    /// The plan Kotlin/Wasm follows: a release with
    /// [`crate::kotlin_version::Quirk::WasmLambdaRunInitializesItsFile`] also initializes a file when
    /// one of its ordinary lambda literals runs. Suspend lambda bodies initialize it at top-level
    /// accesses, like declared methods.
    pub fn for_wasm(ir: &IrFile) -> Self {
        let lambdas = ir
            .lambda_origins
            .iter()
            .filter(|(function, origin)| {
                origin.form == IrLambdaForm::Literal && !ir.suspend_funs.contains(function)
            })
            .map(|(function, _)| *function as FunId)
            .filter(|_| ir.reproduces_wasm_lambda_run_file_initialization());
        Self::entering(
            has_top_level_storage(ir),
            ir.package_functions
                .iter()
                .map(|declared| declared.function)
                .chain(lambdas),
        )
    }

    /// The plan of a file whose initialization is entered through `functions`, when it has
    /// anything to initialize. A file that stores nothing has no initializer to run and no
    /// property an initializer could be observed through, so entering its functions asks nothing.
    fn entering(initializes: bool, functions: impl IntoIterator<Item = FunId>) -> Self {
        let entered_functions = if initializes {
            functions.into_iter().collect()
        } else {
            HashSet::new()
        };
        Self { entered_functions }
    }

    /// Whether entering `function` initializes the file: it is a top-level function of it,
    /// however it is reached, a call or the invocation of a reference to it.
    pub fn function_initializes(&self, function: FunId) -> bool {
        self.entered_functions.contains(&function)
    }
}

/// Whether the file declares storage its initialization sets up: a top-level property, or a
/// static a class of the file keeps there.
fn has_top_level_storage(ir: &IrFile) -> bool {
    !ir.statics.is_empty()
}

#[cfg(test)]
mod tests {
    use super::FileInitializationPlan;
    use crate::ir::IrFile;

    #[test]
    fn a_file_without_top_level_declarations_enters_nothing() {
        let plan = FileInitializationPlan::new(&IrFile::default());
        assert!(!plan.function_initializes(0));
    }

    #[test]
    fn entering_a_function_initializes_only_a_file_with_storage() {
        let stores = FileInitializationPlan::entering(true, [3, 5]);
        assert!(stores.function_initializes(3));
        assert!(stores.function_initializes(5));
        assert!(!stores.function_initializes(4));

        let stores_nothing = FileInitializationPlan::entering(false, [3, 5]);
        assert!(!stores_nothing.function_initializes(3));
        assert!(!stores_nothing.function_initializes(5));
    }
}
