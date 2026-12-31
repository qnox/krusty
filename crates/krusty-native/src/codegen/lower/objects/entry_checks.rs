//! Table entries that test their arguments before the member they hold takes them; see
//! [`krusty::backend::class_tables::argument_checks`].

use super::super::object_entries::BridgeTarget;
use super::*;
use krusty::backend::class_tables::argument_checks::{
    checked_entries, overriding_types, CheckedEntries, CheckedEntry, TablePlaces,
};
use krusty::ir::function_bridge_parameters::BridgeArgumentCheck;

/// What one slot of a class table holds.
#[derive(Clone, Copy)]
pub(in super::super) struct TableEntry {
    /// The function the slot holds.
    pub(in super::super) function: FuncId,
    /// The member it enters once every argument is tested, which is `function` itself where
    /// nothing is tested. A call that names this member passes what it takes and enters it here.
    pub(in super::super) member: FuncId,
}

impl FileLowering<'_> {
    /// The entries of `class`'s tables that test their arguments.
    pub(in super::super) fn class_argument_checks(&self, class: ClassId) -> CheckedEntries {
        let layout = self.model.layout(class);
        let types = overriding_types(
            self.ir,
            &self.model.implemented[class as usize],
            class,
            |class| self.model.layout(class).superclass,
        );
        self.argument_checks(
            &TablePlaces {
                numbers: self.model.numbers(),
                slots: Some(&layout.slots),
                members: Some(&self.model.laid_out_tables[class as usize].members),
            },
            types,
        )
    }

    /// The entries that test their arguments in the interface table of an object implementing
    /// `interfaces`, each named before the interfaces it extends.
    pub(in super::super) fn interface_argument_checks(
        &self,
        interfaces: &[TypeName],
    ) -> CheckedEntries {
        self.argument_checks(
            &TablePlaces {
                numbers: self.model.numbers(),
                slots: None,
                members: None,
            },
            interfaces.iter().rev().copied(),
        )
    }

    fn argument_checks(
        &self,
        places: &TablePlaces<'_>,
        types: impl IntoIterator<Item = TypeName>,
    ) -> CheckedEntries {
        checked_entries(
            &model::NativeRepresentation {
                values: self.values,
                callables: self.callables,
            },
            krusty::ir::function_bridge_parameters::OverrideOperandTests {
                ir: self.ir,
                classifiers: self.classifiers,
            },
            places,
            types,
        )
    }

    /// Stand the entries `checks` names, by their index in `table`, in front of the members the
    /// table holds there. `owner` names the class the table is of, whose entries a later file may
    /// link; `base` names the entries.
    pub(in super::super) fn check_entries(
        &mut self,
        table: Vec<FuncId>,
        checks: &HashMap<u32, CheckedEntry>,
        owner: Option<ClassId>,
        base: &str,
    ) -> Result<Vec<TableEntry>, Unsupported> {
        let missing = self.import("kt_abstract_method_called", &[], Ty::Unit)?;
        let mut entries = Vec::with_capacity(table.len());
        for (index, member) in table.into_iter().enumerate() {
            let checked = checks
                .get(&(index as u32))
                .filter(|_| member != missing)
                .map(|entry| {
                    self.checked_entry(member, entry, owner, &format!("kt_{base}_{index}"))
                })
                .transpose()?;
            entries.push(TableEntry {
                function: checked.unwrap_or(member),
                member,
            });
        }
        Ok(entries)
    }

    fn checked_entry(
        &mut self,
        member: FuncId,
        entry: &CheckedEntry,
        owner: Option<ClassId>,
        name: &str,
    ) -> Result<FuncId, Unsupported> {
        let mut params = vec![any()];
        params.extend_from_slice(&entry.parameters);
        let id = match owner {
            Some(class) => self.declare_class_function(class, name, &params, entry.result)?,
            None => self.declare_local_function(name, &params, entry.result)?,
        };
        let checks: Vec<BridgeArgumentCheck> = entry
            .tested
            .iter()
            .map(|tested| tested.map_or(BridgeArgumentCheck::None, BridgeArgumentCheck::Cast))
            .collect();
        let signature = (entry.parameters.as_slice(), entry.result);
        self.define_converting_bridge(
            signature,
            signature,
            BridgeTarget::Function(member),
            &checks,
            name,
            id,
        )?;
        Ok(id)
    }
}
