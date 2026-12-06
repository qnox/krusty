//! The symbols a [`super::Checker`] reads, whether it checks against the Pass-1 signature graph or
//! the frozen Pass-2 symbols that outlive it.

use super::symbol_table::{PassTwoSymbols, SymbolTable};
use crate::features::Session;
use crate::libraries::SemanticPlatform;
use crate::plugins::registry::NativePlugins;

pub(super) trait CheckerSymbolEnvironment {
    fn libraries(&self) -> &dyn SemanticPlatform;
    fn native_plugins(&self) -> &NativePlugins;
    fn session(&self) -> &Session;
    fn compilation_id(&self) -> u64;
    fn pass_one_symbols(&self) -> Option<&SymbolTable>;
    fn pass_one_symbols_mut(&mut self) -> Option<&mut SymbolTable>;
    fn unresolved_source_aliases(&self) -> Vec<crate::libraries::AliasExpansion>;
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

    fn pass_one_symbols(&self) -> Option<&SymbolTable> {
        Some(self)
    }

    fn pass_one_symbols_mut(&mut self) -> Option<&mut SymbolTable> {
        Some(self)
    }

    fn unresolved_source_aliases(&self) -> Vec<crate::libraries::AliasExpansion> {
        self.error_alias_expansions()
    }
}

impl CheckerSymbolEnvironment for PassTwoSymbols {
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

    fn pass_one_symbols(&self) -> Option<&SymbolTable> {
        None
    }

    fn pass_one_symbols_mut(&mut self) -> Option<&mut SymbolTable> {
        None
    }

    fn unresolved_source_aliases(&self) -> Vec<crate::libraries::AliasExpansion> {
        self.unresolved_aliases.clone()
    }
}
