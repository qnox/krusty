//! The code a plugin puts where the compiled body of an inlined dependency function asks for a
//! plugin-defined operation (kotlinc's `ReifiedTypeInliner.processPlugin`). The frontend planned the
//! operand; this emits it as detached code and hands the inliner the instructions. Nothing here knows
//! which plugin defined the marker.

use super::*;
use krusty::jvm::method_node::{Insn, Node};
use krusty::jvm::reified_arguments::{PluginMarkerRewrite, ReifiedArguments};

const ARETURN: u8 = 0xb0;

impl Emitter<'_> {
    /// `reified` extended with the plugin's replacement for each marker `body` loads and a plan
    /// answers. `None` when no marker of the body has a plan, so a call that uses none emits no
    /// code for any.
    pub(super) fn reified_with_plugin_markers(
        &mut self,
        call: u32,
        body: &krusty::jvm::classreader::MethodCode,
        reified: &ReifiedArguments,
    ) -> Option<ReifiedArguments> {
        let planned = self.ir.reified_markers.plugin_markers.get(&call)?.clone();
        let mut arguments = reified.clone();
        for marker in planned
            .into_iter()
            .filter(|marker| !marker.parameter.is_empty())
        {
            for stub in marker.stubs {
                let loaded = body.source_cp.iter().any(
                    |entry| matches!(entry, krusty::jvm::classreader::C::Utf8(text) if text == stub.marker),
                );
                if !loaded {
                    continue;
                }
                let Some(nodes) = self.plugin_operand_nodes(marker.operand) else {
                    continue;
                };
                arguments
                    .plugin_markers
                    .entry(stub.marker.to_owned())
                    .or_default()
                    .insert(
                        marker.parameter.clone(),
                        PluginMarkerRewrite {
                            consumed: stub.consumed,
                            reads_loaded_operand: stub.reads_loaded_operand,
                            nodes,
                        },
                    );
            }
        }
        (!arguments.plugin_markers.is_empty()).then_some(arguments)
    }

    /// The instructions that leave `operand`'s value on the stack, emitted detached from the method
    /// being written. Straight-line code only: an operand that branches or stores a local is not
    /// something the marker's place in the body can hold.
    fn plugin_operand_nodes(&mut self, operand: u32) -> Option<Vec<Node>> {
        let mut scratch = CodeBuilder::new(0);
        self.emit_value(operand, &mut scratch);
        scratch.areturn();
        let node = self.read_scratch(&scratch, "()Ljava/lang/Object;")?;
        let mut nodes = Vec::new();
        for entry in node.nodes {
            match entry {
                Node::Insn(Insn::Op(ARETURN)) => {}
                Node::Insn(Insn::Var { .. } | Insn::Jump { .. }) => return None,
                Node::Insn(_) => nodes.push(entry),
                _ => {}
            }
        }
        Some(nodes)
    }
}
