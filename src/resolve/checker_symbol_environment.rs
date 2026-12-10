//! The symbols a [`super::Checker`] reads, whether it checks against the Pass-1 signature graph or
//! the frozen Pass-2 symbols that outlive it.

use super::symbol_table::{PassTwoSymbols, SymbolTable};
use crate::compilation_target::CompilationTarget;
use crate::features::Session;
use crate::libraries::SemanticPlatform;
use crate::plugins::registry::NativePlugins;

pub(super) trait CheckerSymbolEnvironment {
    fn libraries(&self) -> &dyn SemanticPlatform;
    fn native_plugins(&self) -> &NativePlugins;
    fn session(&self) -> &Session;
    fn compilation_id(&self) -> u64;
    fn compilation_target(&self) -> CompilationTarget;
    fn pass_one_symbols(&self) -> Option<&SymbolTable>;
    fn pass_one_symbols_mut(&mut self) -> Option<&mut SymbolTable>;
}

impl CheckerSymbolEnvironment for SymbolTable {
    fn libraries(&self) -> &dyn SemanticPlatform {
        &*self.libraries
    }

    fn native_plugins(&self) -> &NativePlugins {
        &self.native_plugins
    }

    fn session(&self) -> &Session {
        &self.session
    }

    fn compilation_id(&self) -> u64 {
        self.compilation_id
    }

    fn compilation_target(&self) -> CompilationTarget {
        self.compilation_target
    }

    fn pass_one_symbols(&self) -> Option<&SymbolTable> {
        Some(self)
    }

    fn pass_one_symbols_mut(&mut self) -> Option<&mut SymbolTable> {
        Some(self)
    }
}

/// Pass 2 only reads its symbols, so every file's checker borrows the one frozen set.
impl CheckerSymbolEnvironment for &PassTwoSymbols {
    fn libraries(&self) -> &dyn SemanticPlatform {
        &*self.libraries
    }

    fn native_plugins(&self) -> &NativePlugins {
        &self.native_plugins
    }

    fn session(&self) -> &Session {
        PassTwoSymbols::session(self)
    }

    fn compilation_id(&self) -> u64 {
        self.compilation_id
    }

    fn compilation_target(&self) -> CompilationTarget {
        self.compilation_target
    }

    fn pass_one_symbols(&self) -> Option<&SymbolTable> {
        None
    }

    fn pass_one_symbols_mut(&mut self) -> Option<&mut SymbolTable> {
        None
    }
}
