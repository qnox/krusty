//! A finished method read back into a [`MethodNode`], with the labels its builder bound.
//!
//! Reading the class-file body gives one label per offset a jump or a table names. kotlinc's
//! rewrites see the labels its code generator placed, and several can stand at one offset: a
//! null check's target, and a later label bound where that check's path joins, are not the same
//! label to its null-check rules. So each jump the builder linked names the builder's own label,
//! and those labels stand at their offset in the order they were bound, after the label the
//! tables name. A jump the builder did not link itself (in a body spliced in from elsewhere) keeps
//! the offset's label. The method's implicit `return` gets a label of its own, last at its offset,
//! so that where it lands can be read off the rewritten body.

use crate::fx_hash::HashMap;
use std::collections::BTreeMap;

use super::super::constant_pool_queries::PoolLookup;
use super::super::{ClassWriter, MethodInfo};
use super::RewriteSource;
use crate::jvm::bytecode::instruction_len;
use crate::jvm::classreader::{ExcEntry, MethodLocal};
use crate::jvm::method_node::{
    drop_repeated_first_line, has_optimizable_conditions, place_dead_lines, remove_dead_lines,
    split_dead_lines, CodeAttribute, InlineLocalRange, Insn, LabelId, MethodNode, Node,
};

/// A finished method's body and the label of its implicit `return`, if it has one.
pub(in crate::jvm::classfile) struct FinishedNode {
    pub node: MethodNode,
    pub implicit_return: Option<LabelId>,
}

impl ClassWriter {
    /// The finished `method` read into a node against the writer's own pool. A local-variable entry
    /// without a start covers the method from its first instruction, one without a length runs to
    /// its end; a range reaching past the code is cut at its end.
    pub(in crate::jvm::classfile) fn finished_node(
        &self,
        method: &MethodInfo,
        source: &RewriteSource,
        bytes: &[u8],
        pool: &PoolLookup<'_>,
    ) -> Option<FinishedNode> {
        let code_len = bytes.len();
        let handlers: Vec<ExcEntry> = method
            .exceptions
            .iter()
            .map(|&(start_pc, end_pc, handler_pc, catch_type)| ExcEntry {
                start_pc,
                end_pc,
                handler_pc,
                catch_type,
            })
            .collect();
        let locals: Vec<MethodLocal> = method
            .lvt
            .iter()
            .map(|&(name, desc, slot, start, len)| {
                let start = usize::from(start.unwrap_or(0));
                let end = len.map_or(code_len, |len| start + usize::from(len));
                let (start, end) = (start.min(code_len), end.min(code_len));
                Some(MethodLocal {
                    start_pc: start as u16,
                    length: end.checked_sub(start)? as u16,
                    slot,
                    name: self.cp.utf8_at(name)?.to_string(),
                    descriptor: self.cp.utf8_at(desc)?.to_string(),
                })
            })
            .collect::<Option<_>>()?;
        let (lines, dead_lines) = split_dead_lines(&method.lnt, |index| {
            (bytes == source.builder.bytes)
                .then(|| source.builder.revived_dead_line_pc(index))
                .flatten()
        });
        let code = CodeAttribute {
            max_stack: method.max_stack,
            max_locals: method.max_locals,
            code: bytes,
            handlers: &handlers,
            lines: &lines,
            locals: &locals,
            jumps_after_line: &[],
            inline_local_ranges: &[],
            dead_lines: &[],
        };
        let mut node =
            MethodNode::read_code(source.access, &source.name, &source.desc, &code, pool).ok()?;
        let mut offsets = Vec::new();
        let mut pc = 0;
        while pc < code_len {
            offsets.push(pc);
            pc += instruction_len(bytes, pc)?;
        }
        let implicit_return = method.implicit_void_return_pc.map(|pc| {
            let at = offsets.partition_point(|&at| at < usize::from(pc));
            (at, node.new_label())
        });
        let reader_labels = reader_label_offsets(&node, &offsets, code_len);
        for &exit in &source.builder.marker_ends {
            let mut here: Vec<LabelId> = reader_labels
                .iter()
                .filter(|&(_, &offset)| offset == exit)
                .map(|(&label, _)| label)
                .collect();
            here.sort();
            node.marker_ends.extend(here.first().copied());
        }
        let mut builder_labels = builder_labels(&mut node, source, &offsets, code_len);
        open_regions_after_their_lines(&mut node, source, &offsets, code_len, &mut builder_labels);
        if bytes == source.builder.bytes {
            // A label a table already names stands there and needs no twin: kotlinc's local-range
            // start is the very label `visitVariable` marks.
            let named: crate::fx_hash::HashSet<usize> = reader_labels.values().copied().collect();
            for &offset in source.builder.unnamed_labels.iter() {
                if named.contains(&offset) {
                    continue;
                }
                let label = node.new_label();
                builder_labels
                    .entry(offset)
                    .or_default()
                    .insert(0, (Node::Label(label), false));
                node.unnamed_labels.push(label);
            }
            for &offset in &source.builder.inlined_return_ends {
                let label = node.new_label();
                builder_labels
                    .entry(offset)
                    .or_default()
                    .insert(0, (Node::Label(label), false));
                node.inlined_return_ends.push(label);
            }
        }
        for (range, first_local) in source.builder.inline_local_ranges() {
            let mut add_boundary = |offset| {
                let label = node.new_label();
                builder_labels
                    .entry(offset)
                    .or_default()
                    .push((Node::Label(label), false));
                label
            };
            let start = add_boundary(range.start);
            let end = add_boundary(range.end);
            node.inline_local_ranges.push(InlineLocalRange {
                start,
                end,
                first_local: *first_local,
            });
        }

        // The labels an instruction gets besides the reader's: they stand right after the
        // reader's label there, ahead of its line numbers, as one run of labels does in kotlinc. A
        // label the builder bound only after marking the offset's line stands after that line
        // number instead, as kotlinc's does when it is visited after the `LineNumberNode`.
        let extra = |index: usize, after_line: bool| {
            let offset = offsets.get(index).copied().unwrap_or(code_len);
            let builder = builder_labels
                .get(&offset)
                .into_iter()
                .flatten()
                .filter(move |&&(_, after)| after == after_line)
                .map(|(label, _)| label.clone());
            let implicit = implicit_return
                .filter(|&(at, _)| !after_line && at == index)
                .map(|(_, label)| Node::Label(label));
            builder.chain(implicit)
        };
        let mut nodes = Vec::with_capacity(node.nodes.len() + builder_labels.len() + 1);
        let mut index = 0;
        let mut placed = false;
        for entry in std::mem::take(&mut node.nodes) {
            match entry {
                Node::Label(_) if !placed => {
                    nodes.push(entry);
                    nodes.extend(extra(index, false));
                    placed = true;
                }
                Node::Insn(_) => {
                    if !placed {
                        nodes.extend(extra(index, false));
                    }
                    nodes.extend(extra(index, true));
                    nodes.push(entry);
                    index += 1;
                    placed = false;
                }
                _ => nodes.push(entry),
            }
        }
        if !placed {
            nodes.extend(extra(index, false));
        }
        nodes.extend(extra(index, true));
        node.nodes = nodes;
        if bytes == source.builder.bytes {
            // The offsets are the builder's: say where it dropped no dead instruction.
            let mut index = 0;
            for entry in &node.nodes {
                match entry {
                    Node::Insn(_) => index += 1,
                    Node::Label(label) => {
                        let offset = offsets.get(index).copied().unwrap_or(code_len);
                        if !source.builder.dropped_dead_instruction_at(offset) {
                            node.labels_without_dropped_dead_code.insert(*label);
                        }
                    }
                    Node::Line { .. } => {}
                }
            }
        }
        let placed = place_dead_lines(&mut node, &dead_lines, &offsets);
        if bytes == source.builder.bytes && source.builder.has_copied_line_starts(&method.lnt) {
            source
                .builder
                .restore_copied_line_starts(&mut node, false)?;
        }
        // The table's own ordinals are settled: kotlinc's constant-condition pass removes the dead
        // lines and the repeated first line only after them.
        if has_optimizable_conditions(&node) {
            remove_dead_lines(&mut node, &placed);
            drop_repeated_first_line(&mut node);
        }
        Some(FinishedNode {
            node,
            implicit_return: implicit_return.map(|(_, label)| label),
        })
    }
}

/// Where each label the reader placed in `node` stands.
fn reader_label_offsets(
    node: &MethodNode,
    offsets: &[usize],
    code_len: usize,
) -> HashMap<LabelId, usize> {
    let mut label_offsets: HashMap<LabelId, usize> = HashMap::default();
    let mut index = 0;
    for entry in &node.nodes {
        match entry {
            Node::Label(label) => {
                label_offsets.insert(*label, offsets.get(index).copied().unwrap_or(code_len));
            }
            Node::Insn(_) => index += 1,
            Node::Line { .. } => {}
        }
    }
    label_offsets
}

/// Open each protected region the builder opened after marking its offset's line at a label of
/// its own that stands after that line number, as kotlinc's `try` start label stands after the
/// `try` keyword's `LineNumberNode`. The reader's label at that offset precedes the line, and the
/// node right after a region's start label is where an analysis with pruned exception edges
/// enters the region's handlers (`FastAnalyzer`'s `isTcbStart`).
fn open_regions_after_their_lines(
    node: &mut MethodNode,
    source: &RewriteSource,
    offsets: &[usize],
    code_len: usize,
    standing: &mut BTreeMap<usize, Vec<(Node, bool)>>,
) {
    let opened = source.builder.ranges_opened_after_line();
    if opened.is_empty() {
        return;
    }
    let label_offsets = reader_label_offsets(node, offsets, code_len);
    let at = |label: LabelId| label_offsets.get(&label).copied();
    let mut own: HashMap<usize, LabelId> = HashMap::default();
    for position in 0..node.try_catch_blocks.len() {
        let block = &node.try_catch_blocks[position];
        let Some(range) = at(block.start)
            .zip(at(block.end))
            .zip(at(block.handler))
            .map(|((start, end), handler)| (start, end, handler))
        else {
            continue;
        };
        if !opened.contains(&range) {
            continue;
        }
        let start = *own.entry(range.0).or_insert_with(|| {
            let label = node.new_label();
            standing
                .entry(range.0)
                .or_default()
                .push((Node::Label(label), true));
            label
        });
        node.try_catch_blocks[position].start = start;
    }
}

/// Retarget each jump the builder linked to a label of its own, one per builder label, and return
/// those labels by the offset they stand at, in the order the builder bound them.
fn builder_labels(
    node: &mut MethodNode,
    source: &RewriteSource,
    offsets: &[usize],
    code_len: usize,
) -> BTreeMap<usize, Vec<(Node, bool)>> {
    let builder = &source.builder;
    let mut linked: HashMap<usize, u32> = HashMap::default();
    for &(operand, label) in &builder.fixups {
        if label.builder != builder.id {
            continue;
        }
        if let Some(at) = operand.checked_sub(1) {
            linked.insert(at, label.index);
        }
    }
    let label_offsets = reader_label_offsets(node, offsets, code_len);
    let mut own: BTreeMap<u32, LabelId> = BTreeMap::new();
    let mut fresh = Vec::new();
    let mut index = 0;
    for position in 0..node.nodes.len() {
        let Node::Insn(insn) = &node.nodes[position] else {
            continue;
        };
        let pc = offsets[index];
        index += 1;
        let Insn::Jump { target, .. } = insn else {
            continue;
        };
        let Some(&label) = linked.get(&pc) else {
            continue;
        };
        let bound = builder.labels[label as usize];
        if Some(&bound) != label_offsets.get(target) {
            continue;
        }
        let retargeted = *own.entry(label).or_insert_with(|| {
            fresh.push(label);
            node.new_label()
        });
        if let Node::Insn(Insn::Jump { target, .. }) = &mut node.nodes[position] {
            *target = retargeted;
        }
    }
    for &label in &builder.dead_jump_targets {
        if label.builder != builder.id {
            continue;
        }
        let Some(&offset) = builder.labels.get(label.index as usize) else {
            continue;
        };
        if offset > code_len || builder.is_dead_bound(label.index) {
            continue;
        }
        let target = *own.entry(label.index).or_insert_with(|| {
            fresh.push(label.index);
            node.new_label()
        });
        if !node.dead_arrival_labels.contains(&target) {
            node.dead_arrival_labels.push(target);
        }
    }
    for &label in &builder.flow_ended_labels {
        if label.builder != builder.id {
            continue;
        }
        let Some(&offset) = builder.labels.get(label.index as usize) else {
            continue;
        };
        if offset > code_len || builder.is_dead_bound(label.index) {
            continue;
        }
        let ended = *own.entry(label.index).or_insert_with(|| {
            fresh.push(label.index);
            node.new_label()
        });
        node.flow_ended_labels.insert(ended);
    }
    fresh.sort_by_key(|&label| (builder.bind_sequence(label as usize), label));
    let mut standing: BTreeMap<usize, Vec<(Node, bool)>> = BTreeMap::new();
    for label in fresh {
        let offset = builder.labels[label as usize];
        let after_line = builder.bound_after_its_line(label as usize).is_some();
        standing
            .entry(offset)
            .or_default()
            .push((Node::Label(own[&label]), after_line));
    }
    standing
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jvm::classfile::{ClassWriter, CodeBuilder, ACC_PUBLIC, ACC_STATIC};

    #[test]
    fn finished_body_restores_same_offset_branch_labels_in_bind_order() {
        let mut writer = ClassWriter::new("T", "java/lang/Object");
        let mut code = CodeBuilder::new(0);
        let null_target = code.new_label();
        let join = code.new_label();
        code.aconst_null();
        code.ifnull(null_target);
        code.goto(join);
        code.bind(null_target);
        code.bind(join);
        code.implicit_ret_void();
        code.link();
        writer.add_method(ACC_PUBLIC | ACC_STATIC, "f", "()V", &code);

        let method = &writer.methods[0];
        let source = method.rewrite_source.as_deref().expect("rewrite source");
        let bytes = method.code.as_deref().expect("method body");
        let pool = PoolLookup::new(&writer.cp, &writer.bootstrap_methods);
        let finished = writer
            .finished_node(method, source, bytes, &pool)
            .expect("finished node");

        let return_at = finished
            .node
            .nodes
            .iter()
            .position(|node| *node == Node::Insn(Insn::Op(0xb1)))
            .expect("return");
        let labels: Vec<LabelId> = finished.node.nodes[..return_at]
            .iter()
            .rev()
            .take_while(|node| matches!(node, Node::Label(_)))
            .filter_map(|node| match node {
                Node::Label(label) => Some(*label),
                _ => None,
            })
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        // The reader's offset label comes first. The two distinct branch labels follow in bind
        // order, and the implicit return's provenance label is last.
        assert_eq!(labels.len(), 4);
        let targets: Vec<LabelId> = finished
            .node
            .instructions()
            .filter_map(|insn| match insn {
                Insn::Jump { target, .. } => Some(*target),
                _ => None,
            })
            .collect();
        assert_eq!(targets, labels[1..3]);
        assert_eq!(finished.implicit_return, Some(labels[3]));
    }

    #[test]
    fn a_label_bound_after_its_offsets_line_stands_after_the_line_number() {
        // `if (c) 1 else 2` whose else branch ends by marking line 7 before the join is bound:
        // kotlinc visits the join's label after that `LineNumberNode`, which is what lets its
        // redundant-goto pass thread a jump to the join through a `goto` that follows it.
        let mut writer = ClassWriter::new("T", "java/lang/Object");
        let mut code = CodeBuilder::new(1);
        let otherwise = code.new_label();
        let join = code.new_label();
        code.mark_line(6);
        code.iload(0);
        code.ifeq(otherwise);
        code.push_int(1, &mut writer);
        code.goto(join);
        code.bind(otherwise);
        code.push_int(2, &mut writer);
        code.mark_line(7);
        code.bind(join);
        code.ireturn();
        code.link();
        writer.add_method(ACC_PUBLIC | ACC_STATIC, "f", "(Z)I", &code);

        let method = &writer.methods[0];
        let source = method.rewrite_source.as_deref().expect("rewrite source");
        let bytes = method.code.as_deref().expect("method body");
        let pool = PoolLookup::new(&writer.cp, &writer.bootstrap_methods);
        let finished = writer
            .finished_node(method, source, bytes, &pool)
            .expect("finished node");

        let nodes = &finished.node.nodes;
        let return_at = nodes
            .iter()
            .position(|node| *node == Node::Insn(Insn::Op(0xac)))
            .expect("ireturn");
        let goto_target = finished
            .node
            .instructions()
            .find_map(|insn| match insn {
                Insn::Jump { op: 0xa7, target } => Some(*target),
                _ => None,
            })
            .expect("goto");
        let Node::Label(reader) = nodes[return_at - 3] else {
            panic!("the reader's label: {nodes:?}");
        };
        assert_eq!(
            nodes[return_at - 3..return_at],
            [
                Node::Label(reader),
                Node::Line {
                    line: 7,
                    start: reader
                },
                Node::Label(goto_target),
            ],
            "{nodes:?}"
        );
    }

    #[test]
    fn a_region_opened_after_its_line_starts_after_the_line_number() {
        // `try { return } catch (e: Throwable) {}` whose `try` marks line 3 before binding its
        // region's start: kotlinc's start label follows that `LineNumberNode`, so the `nop` right
        // after it is where an analysis that prunes exception edges enters the handler.
        let mut writer = ClassWriter::new("T", "java/lang/Object");
        let mut code = CodeBuilder::new(1);
        let start = code.new_label();
        let end = code.new_label();
        let handler = code.new_label();
        code.mark_line(3);
        code.bind(start);
        code.nop();
        code.ret_void();
        code.bind(end);
        code.bind_handler(handler, &[(start, end)]);
        code.set_stack(1);
        code.astore(0);
        code.ret_void();
        let throwable = writer.class_ref("java/lang/Throwable");
        code.add_exception(start, end, handler, throwable);
        code.link();
        writer.add_method(ACC_PUBLIC | ACC_STATIC, "f", "()V", &code);

        let method = &writer.methods[0];
        let source = method.rewrite_source.as_deref().expect("rewrite source");
        let bytes = method.code.as_deref().expect("method body");
        let pool = PoolLookup::new(&writer.cp, &writer.bootstrap_methods);
        let finished = writer
            .finished_node(method, source, bytes, &pool)
            .expect("finished node");

        let nodes = &finished.node.nodes;
        let [block] = finished.node.try_catch_blocks.as_slice() else {
            panic!("one protected region: {:?}", finished.node.try_catch_blocks);
        };
        let Node::Label(reader) = nodes[0] else {
            panic!("the reader's label: {nodes:?}");
        };
        assert_eq!(
            nodes[..4],
            [
                Node::Label(reader),
                Node::Line {
                    line: 3,
                    start: reader
                },
                Node::Label(block.start),
                Node::Insn(Insn::Op(0x00)),
            ],
            "{nodes:?}"
        );
    }

    #[test]
    fn a_region_opened_before_its_line_keeps_the_readers_label() {
        let mut writer = ClassWriter::new("T", "java/lang/Object");
        let mut code = CodeBuilder::new(1);
        let start = code.new_label();
        let end = code.new_label();
        let handler = code.new_label();
        code.bind(start);
        code.mark_line(3);
        code.nop();
        code.ret_void();
        code.bind(end);
        code.bind_handler(handler, &[(start, end)]);
        code.set_stack(1);
        code.astore(0);
        code.ret_void();
        let throwable = writer.class_ref("java/lang/Throwable");
        code.add_exception(start, end, handler, throwable);
        code.link();
        writer.add_method(ACC_PUBLIC | ACC_STATIC, "f", "()V", &code);

        let method = &writer.methods[0];
        let source = method.rewrite_source.as_deref().expect("rewrite source");
        let bytes = method.code.as_deref().expect("method body");
        let pool = PoolLookup::new(&writer.cp, &writer.bootstrap_methods);
        let finished = writer
            .finished_node(method, source, bytes, &pool)
            .expect("finished node");

        let nodes = &finished.node.nodes;
        let [block] = finished.node.try_catch_blocks.as_slice() else {
            panic!("one protected region: {:?}", finished.node.try_catch_blocks);
        };
        assert_eq!(
            nodes[..3],
            [
                Node::Label(block.start),
                Node::Line {
                    line: 3,
                    start: block.start
                },
                Node::Insn(Insn::Op(0x00)),
            ],
            "{nodes:?}"
        );
    }

    #[test]
    fn dead_jump_targets_remain_temporary_arrivals() {
        let mut writer = ClassWriter::new("T", "java/lang/Object");
        let mut code = CodeBuilder::new(1);
        let try_start = code.new_label();
        let try_end = code.new_label();
        let handler = code.new_label();
        let join = code.new_label();
        code.add_exception(try_start, try_end, handler, 0);
        code.bind(try_start);
        code.aconst_null();
        code.athrow();
        code.set_kept_dead_lines(true);
        code.aconst_null();
        code.astore(1);
        code.goto(join);
        code.set_kept_dead_lines(false);
        code.bind(try_end);
        code.bind_handler(handler, &[(try_start, try_end)]);
        code.pop();
        code.aconst_null();
        code.astore(1);
        code.bind(join);
        code.aload(1);
        code.areturn();
        code.ensure_locals(2);
        code.link();
        writer.add_method(
            ACC_PUBLIC | ACC_STATIC,
            "f",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
            &code,
        );

        let bytes = writer.finish();
        let read = crate::jvm::classreader::read_method_code(
            &bytes,
            "f",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
        )
        .expect("finished method");
        // Without `join` recorded as a dead arrival, `astore_1; aload_1` folds to empty (1 local).
        assert_eq!(
            read.max_locals, 2,
            "expected astore_1/aload_1 preserved across dead-jump arrival"
        );
    }

    #[test]
    fn revived_dead_line_is_placed_at_resumption_offset_and_removed_when_resumption_dies() {
        let mut writer = ClassWriter::new("T", "java/lang/Object");
        let mut code = CodeBuilder::new(1);
        let after = code.new_label();
        let iae = writer.class_ref("java/lang/IllegalArgumentException");
        let iae_init = writer.methodref(
            "java/lang/IllegalArgumentException",
            "<init>",
            "(Ljava/lang/String;)V",
        );

        code.mark_line(7);
        code.aload(0);
        code.pop();
        code.aconst_null();
        code.ifnonnull(after);
        code.mark_line(8);
        code.push_string("OK", &mut writer);
        code.areturn();
        code.set_kept_dead_lines(true);
        code.mark_line(10);
        code.new_obj(iae);
        code.dup();
        code.push_string("boom", &mut writer);
        code.invokespecial(iae_init, 2, 0);
        code.athrow();
        code.set_kept_dead_lines(false);
        code.bind(after);
        code.aload(0);
        code.pop();
        code.mark_line(9);
        code.push_string("Fail", &mut writer);
        code.areturn();
        code.link();
        writer.add_method(
            ACC_PUBLIC | ACC_STATIC,
            "f",
            "(Ljava/lang/Object;)Ljava/lang/String;",
            &code,
        );

        let bytes = writer.finish();
        let read = crate::jvm::classreader::read_method_code(
            &bytes,
            "f",
            "(Ljava/lang/Object;)Ljava/lang/String;",
        )
        .expect("finished method");
        assert!(
            !read.lines.iter().any(|&(_, line)| line == 10),
            "expected revived dead line at killed continuation removed: {:?}",
            read.lines
        );
    }
}
