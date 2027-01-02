//! The order of the `BootstrapMethods` table.
//!
//! ASM's `MethodWriter` adds a call site's bootstrap entry when it writes the `invokedynamic`
//! instruction, so kotlinc's table lists the entries in the order the written code first reaches
//! them, method after method. krusty registers an entry when it compiles the call site, which is
//! earlier than the instruction's place when a lambda body is compiled ahead of the operands
//! that precede it in the code. Once every body is final, the table is put in the order the code
//! reaches it.

use super::ClassWriter;

impl ClassWriter {
    /// Reorder `BootstrapMethods` by the first `invokedynamic` of each entry in the code, and
    /// renumber the call-site constants that name them. An entry no instruction reaches keeps its
    /// place after those that are reached.
    pub(super) fn order_bootstrap_methods_by_first_use(&mut self) {
        if self.bootstrap_methods.len() < 2 {
            return;
        }
        let mut order: Vec<u16> = Vec::with_capacity(self.bootstrap_methods.len());
        let mut seen = vec![false; self.bootstrap_methods.len()];
        for code in self
            .methods
            .iter()
            .filter_map(|method| method.code.as_deref())
        {
            let mut pc = 0;
            while let Some(length) = crate::jvm::bytecode::instruction_len(code, pc) {
                if code[pc] == 0xba {
                    let call_site = code
                        .get(pc + 1..pc + 3)
                        .map(|operand| u16::from_be_bytes([operand[0], operand[1]]));
                    if let Some(bootstrap) =
                        call_site.and_then(|index| self.cp.invoke_dynamic_bootstrap(index))
                    {
                        if let Some(first) = seen.get_mut(usize::from(bootstrap)) {
                            if !*first {
                                *first = true;
                                order.push(bootstrap);
                            }
                        }
                    }
                }
                pc += length;
            }
        }
        order.extend(
            (0..self.bootstrap_methods.len() as u16).filter(|&entry| !seen[usize::from(entry)]),
        );
        if order
            .iter()
            .enumerate()
            .all(|(new, &old)| usize::from(old) == new)
        {
            return;
        }
        let mut renumbered = vec![0u16; order.len()];
        for (new, &old) in order.iter().enumerate() {
            renumbered[usize::from(old)] = new as u16;
        }
        let entries = std::mem::take(&mut self.bootstrap_methods);
        self.bootstrap_methods = order
            .iter()
            .map(|&old| entries[usize::from(old)].clone())
            .collect();
        self.cp.renumber_bootstrap_entries(&renumbered);
    }
}
