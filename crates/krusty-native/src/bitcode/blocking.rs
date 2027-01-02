//! Which helpers of a module cannot make the calling thread wait.
//!
//! A program that calls a C function hands the runtime's mutator lock to the other Kotlin threads
//! for the length of the call, because the callee may block or call back into Kotlin. A helper
//! this crate translates itself has a body the decoder read whole, so for some of them that cannot
//! happen, and the hand-off is pure cost: a few instructions of fd-set arithmetic should not wake
//! another thread.
//!
//! A helper qualifies when everything it can run is a straight-line body of this module: no call
//! through a pointer, no inline assembly (a `syscall` is one), no intrinsic, no function this
//! module only declares (the C library, the program), and no cycle among the helpers. The decoder
//! refuses any body with a branch, so a qualifying helper also cannot loop: it ends after the
//! instructions it contains.

use super::module::{Instruction, Module, ValueKind};

impl Module {
    /// Whether calling the function named `name` runs to its return without waiting for another
    /// thread, calling code outside this module or looping.
    pub fn runs_without_waiting(&self, name: &str) -> bool {
        match self
            .functions
            .iter()
            .position(|function| function.name == name)
        {
            Some(index) => self.function_runs_without_waiting(index, &mut Vec::new()),
            None => false,
        }
    }

    fn function_runs_without_waiting(&self, index: usize, path: &mut Vec<usize>) -> bool {
        if path.contains(&index) {
            return false;
        }
        let function = &self.functions[index];
        let Ok(Some(body)) = &function.body else {
            return false;
        };
        path.push(index);
        let settled = body.instructions.iter().all(|instruction| {
            let Instruction::Call { callee, .. } = instruction else {
                return true;
            };
            match &body.values[*callee as usize].kind {
                ValueKind::Function(target) => {
                    !self.functions[*target].name.starts_with("llvm.")
                        && self.function_runs_without_waiting(*target, path)
                }
                // Inline assembly, a pointer, anything that is not a function of this module.
                _ => false,
            }
        });
        path.pop();
        settled
    }
}
