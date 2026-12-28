//! A symbol source holding one classifier's declaration name and counting how often it is asked.

use super::{ResolvedSymbols, SymbolNamespace, SymbolSource};
use crate::libraries::ClassifierDeclarationKey as Key;
use crate::types::{type_name, ClassifierDeclarationName, TypeName};
use std::cell::Cell;

pub struct NameRecord {
    pub identity: TypeName,
    pub name: Option<ClassifierDeclarationName>,
    pub probes: Cell<usize>,
}

impl SymbolSource for NameRecord {
    fn classifier_declaration_name(
        &self,
        declaration: Key,
    ) -> Option<Option<ClassifierDeclarationName>> {
        self.probes.set(self.probes.get() + 1);
        (declaration == Key::Ordinary(self.identity)).then(|| self.name.clone())
    }

    fn symbols(&self, _: SymbolNamespace, _: &str) -> std::sync::Arc<ResolvedSymbols> {
        panic!("a bound declaration-name query must not reopen source-name lookup")
    }
}

pub fn record(name: Option<ClassifierDeclarationName>) -> NameRecord {
    NameRecord {
        identity: type_name("name_query/Literal$Name"),
        name,
        probes: Cell::new(0),
    }
}

pub fn top_name() -> ClassifierDeclarationName {
    ClassifierDeclarationName::TopLevel {
        package: type_name("name_query"),
        name: "Literal$Name".into(),
    }
}
