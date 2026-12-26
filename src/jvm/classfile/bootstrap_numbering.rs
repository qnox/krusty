//! The numbering of a class's `BootstrapMethods`, in the order its code names them.
//!
//! kotlinc's writer (ASM) numbers a bootstrap method when it writes the first `invokedynamic`
//! that needs it, so the table follows the bytecode of the finished class: methods in table order,
//! instructions in code order. krusty registers one while it emits the call site, which differs
//! from the final order wherever a body is emitted apart from the code around it, such as an
//! inline lambda's body spliced into a call whose arguments come first in the code.

use super::{ClassWriter, Const};
use crate::jvm::bytecode::instruction_len;

const INVOKEDYNAMIC: u8 = 0xba;

impl ClassWriter {
    /// Renumber the bootstrap methods by first use in the written code. A method no code names
    /// keeps its place behind those that are used.
    pub(super) fn number_bootstrap_methods_by_use(&mut self) {
        let count = self.bootstrap_methods.len();
        if count < 2 {
            return;
        }
        let mut first_use: Vec<u16> = Vec::with_capacity(count);
        let mut seen = vec![false; count];
        for method in &self.methods {
            let Some(code) = &method.code else { continue };
            let mut pc = 0;
            while pc < code.len() {
                let Some(length) = instruction_len(code, pc) else {
                    break;
                };
                if code[pc] == INVOKEDYNAMIC {
                    let site = u16::from_be_bytes([code[pc + 1], code[pc + 2]]);
                    if let Some(Const::InvokeDynamic(bootstrap, _)) = self.cp.entry_at(site) {
                        let bootstrap = usize::from(*bootstrap);
                        if bootstrap < count && !seen[bootstrap] {
                            seen[bootstrap] = true;
                            first_use.push(bootstrap as u16);
                        }
                    }
                }
                pc += length;
            }
        }
        first_use.extend(
            (0..count)
                .filter(|&index| !seen[index])
                .map(|index| index as u16),
        );
        if first_use
            .iter()
            .enumerate()
            .all(|(new, &old)| usize::from(old) == new)
        {
            return;
        }
        let mut renumbered = vec![0u16; count];
        for (new, &old) in first_use.iter().enumerate() {
            renumbered[usize::from(old)] = new as u16;
        }
        let old_table = std::mem::take(&mut self.bootstrap_methods);
        self.bootstrap_methods = first_use
            .iter()
            .map(|&old| old_table[usize::from(old)].clone())
            .collect();
        self.cp.renumber_bootstrap_methods(&renumbered);
    }
}

impl super::ConstPool {
    /// Name every `invokedynamic` constant's bootstrap method by its new number, `renumbered`
    /// indexed by the old one.
    fn renumber_bootstrap_methods(&mut self, renumbered: &[u16]) {
        for (slot, &entry) in self.slot_entries.iter().enumerate() {
            let Some(Const::InvokeDynamic(bootstrap, site)) = self.entries.get_mut(entry as usize)
            else {
                continue;
            };
            let index = (slot + 1) as u16;
            self.dedup.remove(&Const::InvokeDynamic(*bootstrap, *site));
            *bootstrap = renumbered[usize::from(*bootstrap)];
            self.dedup
                .insert(Const::InvokeDynamic(*bootstrap, *site), index);
        }
    }
}
