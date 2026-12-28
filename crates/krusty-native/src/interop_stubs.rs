//! The C helpers of stub-mode interop libraries, linked from their bitcode.
//!
//! A cinterop library built from a `.def` file with C code ships that code as LLVM bitcode
//! (`native/cstubs.bc`) and binds each Kotlin declaration to a global named by its `@CCall` id,
//! which holds a pointer to the helper. A program that calls such a declaration references the id
//! as a symbol; this module defines it by translating the helper the global points at, so only the
//! helpers a program reaches are translated and nothing outside krusty reads the bitcode.

use crate::bitcode::{mentions_any, translate, Helper, Module};
use crate::linker::{undefined_symbols, ProgramLinkError};
use crate::NativeTarget;
use std::collections::HashSet;

/// The bitcode of the interop libraries of one program, and the target it links for.
#[derive(Clone, Debug)]
pub struct BitcodeStubs {
    target: NativeTarget,
    /// Each library's description for diagnostics, and its `cstubs.bc`.
    modules: Vec<(String, Vec<u8>)>,
}

impl BitcodeStubs {
    pub(crate) fn new(target: NativeTarget, modules: Vec<(String, Vec<u8>)>) -> Self {
        Self { target, modules }
    }

    /// The stub symbols whose helper runs without waiting for another thread (see
    /// [`Module::runs_without_waiting`]): a call of one needs no hand-off of the mutator lock.
    pub fn non_blocking_symbols(
        &self,
    ) -> Result<krusty::fx_hash::HashSet<String>, ProgramLinkError> {
        let mut symbols = krusty::fx_hash::HashSet::default();
        for (what, bytes) in &self.modules {
            let module = Module::parse(bytes).map_err(|error| {
                ProgramLinkError::InvalidLibrary(format!("the bitcode of {what}: {error}"))
            })?;
            symbols.extend(
                module
                    .function_globals()
                    .filter(|(_, function)| module.runs_without_waiting(&function.name))
                    .map(|(global, _)| global.to_owned()),
            );
        }
        Ok(symbols)
    }

    /// Objects that define the stub symbols `program_objects` reference and nothing else defines.
    /// Empty when no library has bitcode or the program reaches none of it.
    pub fn objects_for(&self, program_objects: &[&[u8]]) -> Result<Vec<Vec<u8>>, ProgramLinkError> {
        if self.modules.is_empty() {
            return Ok(Vec::new());
        }
        let wanted: HashSet<String> = undefined_symbols(program_objects, self.target.arch)?
            .into_iter()
            .collect();
        let mut objects = Vec::new();
        for (what, bytes) in &self.modules {
            let invalid = |error: &dyn std::fmt::Display| {
                ProgramLinkError::InvalidLibrary(format!("the bitcode of {what}: {error}"))
            };
            if !mentions_any(bytes, &wanted).map_err(|error| invalid(&error))? {
                continue;
            }
            let module = Module::parse(bytes).map_err(|error| invalid(&error))?;
            let helpers = module
                .function_globals()
                .filter(|(global, _)| wanted.contains(*global))
                .map(|(global, function)| Helper {
                    function: &function.name,
                    symbol: global,
                })
                .collect::<Vec<_>>();
            if helpers.is_empty() {
                continue;
            }
            objects.push(
                translate(&module, &helpers, self.target).map_err(|error| {
                    ProgramLinkError::InvalidLibrary(format!("{what}: {error}"))
                })?,
            );
        }
        Ok(objects)
    }
}
