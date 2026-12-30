//! ASM's `LocalVariablesSorter`, which kotlinc's inliner runs the body through: every local above
//! the parameters gets a fresh slot, handed out in the order the body first names it.
//!
//! A slot is keyed by its index and its size, so a slot the body uses for both an `int` and a
//! `long` becomes two locals. The sorter sees accesses in the order kotlinc's visitor does: the
//! body's instructions, an inlined lambda's instructions and variable table where its `invoke`
//! was, and the body's own variable table last (see `lambda_expansion`).

use crate::jvm::method_node::{Insn, LocalVariable};

const LLOAD: u8 = 0x16;
const DLOAD: u8 = 0x18;
const LSTORE: u8 = 0x37;
const DSTORE: u8 = 0x39;

/// The sorter's state: the first slot it renumbers and the next slot it hands out.
pub(crate) struct Sorter {
    first_local: u16,
    next_local: u16,
    /// `2 * slot + size - 1` → the new slot plus one (zero while unassigned).
    remapped: Vec<u16>,
    /// Words that stay where they are: no other slot is renumbered onto them.
    pinned: std::collections::BTreeSet<u16>,
}

impl Sorter {
    /// A sorter that leaves the slots below `first_local` (the parameters' words) where they are.
    pub(crate) fn new(first_local: u16) -> Sorter {
        Sorter {
            first_local,
            next_local: first_local,
            remapped: Vec::new(),
            pinned: std::collections::BTreeSet::new(),
        }
    }

    /// Keep `slot` where it is and never hand its words to another slot.
    pub(crate) fn pin(&mut self, slot: u16, size: u16) {
        self.pinned.extend(slot..slot + size);
    }

    pub(crate) fn remap(&mut self, slot: u16, size: u16) -> Option<u16> {
        if slot.checked_add(size)? <= self.first_local {
            return Some(slot);
        }
        let key = 2 * usize::from(slot) + usize::from(size) - 1;
        if key >= self.remapped.len() {
            self.remapped.resize(key + 1, 0);
        }
        if self.remapped[key] == 0 {
            while (self.next_local..self.next_local.checked_add(size)?)
                .any(|word| self.pinned.contains(&word))
            {
                self.next_local = self.next_local.checked_add(1)?;
            }
            let local = self.next_local;
            self.next_local = self.next_local.checked_add(size)?;
            self.remapped[key] = local + 1;
        }
        Some(self.remapped[key] - 1)
    }

    /// Renumber the local an instruction accesses, if it accesses one.
    pub(super) fn visit(&mut self, insn: &mut Insn) {
        if let Some((slot, size)) = instruction_slot(insn) {
            *slot = self
                .remap(*slot, size)
                .expect("inline local fits in the JVM frame");
        }
    }

    /// Renumber a local-variable entry's slot.
    pub(super) fn visit_local(&mut self, local: &mut LocalVariable) {
        local.slot = self
            .remap(local.slot, local_width(local))
            .expect("inline debug local fits in the JVM frame");
    }

    /// The method's `max_locals` once every access was visited.
    pub(crate) fn max_locals(&self) -> u16 {
        self.next_local
    }
}

pub(crate) fn instruction_slot(insn: &mut Insn) -> Option<(&mut u16, u16)> {
    match insn {
        Insn::Var { op, slot } => Some((
            slot,
            if matches!(*op, LLOAD | DLOAD | LSTORE | DSTORE) {
                2
            } else {
                1
            },
        )),
        Insn::Iinc { slot, .. } => Some((slot, 1)),
        _ => None,
    }
}

pub(crate) fn local_width(local: &LocalVariable) -> u16 {
    if matches!(local.desc.as_str(), "J" | "D") {
        2
    } else {
        1
    }
}
