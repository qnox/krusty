//! The `StackMapTable` a method carries, computed from its final instructions the way kotlinc's
//! class writer computes it.
//!
//! kotlinc records no frame while it generates code. Its writer is an ASM
//! `ClassWriter(COMPUTE_MAXS | COMPUTE_FRAMES)`, so the table is ASM's dataflow over the method as
//! written (see [`FrameComputation`]), encoded against the previous frame, and every block nothing
//! reaches is rewritten to `nop`s ending in `athrow` and cut out of the protected ranges. This module
//! does the same for krusty's methods.
//!
//! It runs twice per method:
//!
//! - when the method is added, so the classes its frames name are interned where ASM interns them:
//!   after the method's own constants and before the next method's, from the body kotlinc's
//!   bytecode rewrites leave;
//! - when the class is written, after kotlinc's bytecode rewrites, over the final code, exception
//!   table, line numbers and local ranges. This is the table the class carries.
//!
//! Block boundaries shape a handler's merged locals. ASM splits a block at every label, and the
//! labels that survive into a class file are the ones a jump, a protected range, a line number or a
//! local's range stands at; those are the ones used here, which reproduces every frame of kotlinc's
//! own output.
//!
//! A non-empty emitted body the computation cannot step is an internal backend error. There is no
//! recorded-frame fallback: accepting one would make two authorities for the verifier state and
//! preserve exactly the emitter-specific bookkeeping this path replaces.

use std::ops::Range;
use std::sync::Arc;

use super::bytecode_analysis::{
    entry_frame, ComputedFrame, ComputedFrames, Decline, FrameComputation, Handler, PoolView,
    TypedHandler, VerificationType,
};
use super::method_rewrite::var_slot;
use super::{u2, ClassWriter, CodeBuilder, ConstPool, LvtEntry, VerifSlots, VerifType};
use crate::jvm::inline::{disassemble, insn_offsets_at};

const NOP: u8 = 0x00;
const ATHROW: u8 = 0xbf;

/// A method's body as the frame computation reads it.
pub(super) struct Body<'a> {
    pub access: u16,
    pub name: &'a str,
    pub descriptor: &'a str,
    pub code: &'a [u8],
    /// `(start, end, handler, catch type)` by byte offset.
    pub exceptions: &'a [(u16, u16, u16, u16)],
    /// Byte offsets a label stood at besides jumps and protected ranges: line numbers and the
    /// bounds of local ranges.
    pub labels: Vec<usize>,
}

/// The computed frames of a body, with the byte offset of each of its instructions. A class keeps
/// the frames of every body it computed until it is written, so the instructions themselves are
/// not kept: only the local slots they name, which `COMPUTE_MAXS` counts.
pub(super) struct Computed {
    frames: ComputedFrames,
    offsets: Vec<usize>,
    /// One past the highest local slot a load, store or `iinc` names.
    var_extent: usize,
}

impl Computed {
    /// The frames to write, in instruction order.
    pub(super) fn frames(&self) -> &[ComputedFrame] {
        &self.frames.frames
    }

    /// The byte ranges of the unreachable blocks, each ending before the next block starts.
    fn unreachable_bytes(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        self.frames
            .unreachable
            .iter()
            .map(|range| self.offsets[range.start]..self.offsets[range.end])
    }
}

/// Everything of a [`Body`] its frame computation reads.
#[derive(PartialEq, Eq, Hash)]
struct BodyKey {
    access: u16,
    name: Box<str>,
    descriptor: Box<str>,
    code: Box<[u8]>,
    exceptions: Box<[(u16, u16, u16, u16)]>,
    labels: Box<[usize]>,
}

impl BodyKey {
    fn of(body: &Body<'_>) -> Self {
        BodyKey {
            access: body.access,
            name: body.name.into(),
            descriptor: body.descriptor.into(),
            code: body.code.into(),
            exceptions: body.exceptions.into(),
            labels: body.labels.as_slice().into(),
        }
    }
}

/// The frames already computed for a class's bodies. A method's body is computed when it is added,
/// when its rewrite is judged, and when the class is written, and those are often the same body.
#[derive(Default)]
pub(super) struct ComputedBodies(std::cell::RefCell<crate::fx_hash::HashMap<BodyKey, Frames>>);

/// One body's frames, or why the writer declines to compute them.
type Frames = Result<Arc<Computed>, Decline>;

impl ComputedBodies {
    pub(super) fn clear(&self) {
        self.0.borrow_mut().clear();
    }
}

impl ClassWriter {
    /// The frames `body` implies, or why none can be computed. The computation reads only the body,
    /// the class's name and the classes its pool indices name, and pool entries never move, so the
    /// answer for a body is remembered until the class is written.
    pub(super) fn compute_frames(&self, body: &Body<'_>) -> Frames {
        let key = BodyKey::of(body);
        if let Some(known) = self.computed_bodies.0.borrow().get(&key) {
            return known.clone();
        }
        let computed = self.compute_frames_from(body, None).map(Arc::new);
        self.computed_bodies
            .0
            .borrow_mut()
            .insert(key, computed.clone());
        computed
    }

    /// [`Self::compute_frames`], entered with `entry` (one local per slot) instead of the method's
    /// arguments when it is given.
    pub(super) fn compute_frames_from(
        &self,
        body: &Body<'_>,
        entry: Option<Vec<VerificationType>>,
    ) -> Result<Computed, Decline> {
        let insns = disassemble(body.code).ok_or(Decline::UnsupportedControlFlow)?;
        let offsets = insn_offsets_at(&insns, 0);
        if offsets.last() != Some(&body.code.len()) {
            return Err(Decline::UnsupportedControlFlow);
        }
        let index_of = |pc: u16| offsets.binary_search(&usize::from(pc)).ok();
        let handlers = body
            .exceptions
            .iter()
            .map(|&(start, end, handler, catch_type)| {
                Some(TypedHandler {
                    range: Handler {
                        start: index_of(start)?,
                        end: index_of(end)?,
                        handler: index_of(handler)?,
                    },
                    catch_type: match catch_type {
                        0 => None,
                        index => Some(self.class_name(index)?.to_string()),
                    },
                })
            })
            .collect::<Option<Vec<_>>>()
            .ok_or(Decline::UnsupportedControlFlow)?;
        let mut labels = vec![false; insns.len() + 1];
        for &pc in &body.labels {
            let at = offsets
                .binary_search(&pc)
                .map_err(|_| Decline::UnsupportedControlFlow)?;
            labels[at] = true;
        }
        let computation = FrameComputation {
            insns: &insns,
            handlers: &handlers,
            labels: &labels,
            this_class: &self.internal_name,
            pool: self,
        };
        let frames = match entry {
            Some(entry) => computation.compute_from(entry)?,
            None => computation.compute(body.access, body.name, body.descriptor)?,
        };
        let var_extent = insns
            .iter()
            .filter_map(var_slot)
            .map(|(slot, width)| usize::from(slot) + usize::from(width))
            .max()
            .unwrap_or(0);
        Ok(Computed {
            frames,
            offsets,
            var_extent,
        })
    }

    /// The frames of a body still being emitted, entered with `entry` (one local per slot), by
    /// instruction index with their locals one per slot. `None` when they cannot be computed.
    pub fn builder_frames(
        &self,
        bytes: &[u8],
        code: &CodeBuilder,
        entry: &[VerifType],
    ) -> Option<Vec<(usize, VerifSlots, VerifSlots)>> {
        let body = Body {
            access: 0,
            name: "",
            descriptor: "",
            code: bytes,
            exceptions: &code.resolved_exceptions(),
            labels: builder_labels(code.line_marks(), code.local_entries(), bytes.len()),
        };
        let entry = entry
            .iter()
            .map(|value| VerificationType::from_verif(value, self))
            .collect();
        let computed = self.compute_frames_from(&body, Some(entry)).ok()?;
        Some(verif_frames(computed.frames()))
    }

    /// The local slots `body` uses as ASM's `COMPUTE_MAXS` counts them: its arguments, every slot a
    /// load, store or `iinc` names, and every local-variable entry.
    fn max_locals(&self, body: &Body<'_>, computed: &Computed, lvt: &[LvtEntry]) -> usize {
        let entry = entry_frame(body.access, body.name, body.descriptor, &self.internal_name)
            .expect("a successfully computed method must have a valid entry frame");
        let mut max = entry
            .iter()
            .map(words)
            .sum::<usize>()
            .max(computed.var_extent);
        for &(_, descriptor, slot, _, _) in lvt {
            let width = match self
                .cp
                .utf8_at(descriptor)
                .expect("a local-variable entry must retain its descriptor")
            {
                "J" | "D" => 2,
                _ => 1,
            };
            max = max.max(usize::from(slot) + width);
        }
        max
    }

    /// Encode `computed` as a `StackMapTable` body, interning the classes the written entries name
    /// in the order ASM writes them. `None` when the method needs no table.
    pub(super) fn encode_frames(
        &mut self,
        body: &Body<'_>,
        computed: &Computed,
    ) -> Option<Vec<u8>> {
        if computed.frames.frames.is_empty() {
            return None;
        }
        let entry = entry_frame(body.access, body.name, body.descriptor, &self.internal_name)
            .expect("a successfully computed method must have a valid entry frame");
        // ASM writes a frame's classes straight into the pool, never through kotlinc's type
        // mapper, so a class only a frame names is not one the class's code names.
        let framed: Vec<String> = computed
            .frames
            .frames
            .iter()
            .flat_map(|frame| frame.locals.iter().chain(&frame.stack))
            .filter_map(|value| match value {
                VerificationType::Reference(name) if !self.cp.has_class(name) => {
                    Some(name.to_string())
                }
                _ => None,
            })
            .collect();
        let table = encode(
            &computed.frames.frames,
            &entry,
            &computed.offsets,
            &mut self.cp,
        );
        self.record_unmapped_classes(&framed);
        Some(table)
    }

    /// Intern the classes the table of the method last added names, where kotlinc's writer interns
    /// them. ASM computes that table after kotlinc's bytecode rewrites, so it is the table of the
    /// rewritten body, in which a folded temporary names no class. A constructor or class
    /// initializer gets its line and local tables only after it is added, so its rewrite cannot be
    /// decided yet; its table as emitted stands in. The pool's size once they are in closes the
    /// range of entries the method interned (see [`super::pool_layout`]).
    pub(super) fn intern_frame_classes(&mut self, body: &Body<'_>, computed: &Computed) {
        let index = self.methods.len() - 1;
        self.intern_added_frame_classes(index, body, computed);
        let end = self.cp.slot_count();
        if let Some(source) = self.methods[index].rewrite_source.as_deref_mut() {
            source.pool_end = Some(end);
        }
    }

    fn intern_added_frame_classes(&mut self, index: usize, body: &Body<'_>, computed: &Computed) {
        let rewritten = if body.name == "<init>" || body.name == "<clinit>" {
            None
        } else {
            self.remembered_rewrite(index)
        };
        let Some(rewritten) = rewritten else {
            self.encode_frames(body, computed);
            return;
        };
        let body = Body {
            access: body.access,
            name: body.name,
            descriptor: body.descriptor,
            code: &rewritten.code,
            exceptions: &rewritten.exceptions,
            labels: table_labels(&rewritten.lnt, &rewritten.lvt, rewritten.code.len()),
        };
        let computed = self.compute_frames(&body).unwrap_or_else(|decline| {
            panic!(
                "cannot compute rewritten JVM frames for {}{}: {decline:?}",
                body.name, body.descriptor
            )
        });
        self.encode_frames(&body, &computed);
    }

    /// Replace every method's table with the one its final body implies, rewriting unreachable
    /// blocks as ASM does. Every non-empty emitted body must pass the authoritative computation.
    pub(super) fn compute_stack_maps(&mut self) {
        for index in 0..self.methods.len() {
            let method = &self.methods[index];
            let Some(code) = method.code.as_deref().filter(|code| !code.is_empty()) else {
                continue;
            };
            let name = self
                .cp
                .utf8_at(method.name)
                .expect("an added method must retain its name")
                .to_string();
            let descriptor = self
                .cp
                .utf8_at(method.desc)
                .expect("an added method must retain its descriptor")
                .to_string();
            let body = Body {
                access: method.access,
                name: &name,
                descriptor: &descriptor,
                code,
                exceptions: &method.exceptions,
                labels: table_labels(&method.lnt, &method.lvt, code.len()),
            };
            let computed = self.compute_frames(&body).unwrap_or_else(|decline| {
                panic!("cannot compute final JVM frames for {name}{descriptor}: {decline:?}")
            });
            let dead: Vec<Range<usize>> = computed.unreachable_bytes().collect();
            let mut code = code.to_vec();
            let mut exceptions = method.exceptions.clone();
            for range in &dead {
                code[range.start..range.end - 1].fill(NOP);
                code[range.end - 1] = ATHROW;
                exceptions = remove_range(&exceptions, range);
            }
            let body = Body {
                access: body.access,
                name: &name,
                descriptor: &descriptor,
                code: &code,
                exceptions: &exceptions,
                labels: Vec::new(),
            };
            let stackmap = self.encode_frames(&body, &computed);
            let max_locals = self.max_locals(&body, &computed, &self.methods[index].lvt);
            let method = &mut self.methods[index];
            // kotlinc's writer computes both maxima from the final body (`COMPUTE_MAXS`).
            method.max_stack = u16::try_from(computed.frames.max_stack)
                .expect("a JVM method's computed stack depth must fit u16");
            method.max_locals = u16::try_from(max_locals)
                .expect("a JVM method's computed local count must fit u16");
            if !dead.is_empty() {
                method.code = Some(code);
                method.exceptions = exceptions;
            }
            method.stackmap = stackmap;
        }
        // The class is written: no body of it is computed again.
        self.computed_bodies.clear();
    }
}

/// The byte offsets a method's line numbers and local ranges put a label at.
pub(super) fn table_labels(lnt: &[(u16, u16)], lvt: &[LvtEntry], code_len: usize) -> Vec<usize> {
    let mut labels: Vec<usize> = lnt.iter().map(|&(pc, _)| usize::from(pc)).collect();
    for &(_, _, _, start, length) in lvt {
        let start = usize::from(start.unwrap_or(0));
        labels.push(start);
        labels.push(length.map_or(code_len, |length| start + usize::from(length)));
    }
    labels
}

/// The labels of an emitted body that the class file will record: its line marks and the bounds of
/// its local ranges.
/// `frames` by instruction index in the emitter's form, their locals one per slot.
pub(super) fn verif_frames(frames: &[ComputedFrame]) -> Vec<(usize, VerifSlots, VerifSlots)> {
    frames
        .iter()
        .map(|frame| {
            let mut locals = Vec::with_capacity(frame.locals.len());
            for local in &frame.locals {
                locals.push(local.to_verif());
                if local.is_wide() {
                    locals.push(VerifType::Top);
                }
            }
            let stack = frame.stack.iter().map(VerificationType::to_verif).collect();
            (frame.index, locals, stack)
        })
        .collect()
}

pub(super) fn builder_labels(
    lines: &[(u16, u16)],
    locals: &[(u16, Option<u16>, u16, String, String)],
    code_len: usize,
) -> Vec<usize> {
    let mut labels: Vec<usize> = lines.iter().map(|&(pc, _)| usize::from(pc)).collect();
    for (start, length, ..) in locals {
        let start = usize::from(*start);
        let end = length.map_or(code_len, |length| start + usize::from(length));
        if start < code_len && start < end && end <= code_len {
            labels.push(start);
            labels.push(end);
        }
    }
    labels
}

/// The exception table with `dead` cut out of every protected range, as ASM's
/// `Handler.removeRange` does: a range inside it goes, a range overlapping one end is shortened,
/// and a range around it is split in two, in place.
fn remove_range(
    exceptions: &[(u16, u16, u16, u16)],
    dead: &Range<usize>,
) -> Vec<(u16, u16, u16, u16)> {
    let (cut_start, cut_end) = (dead.start as u16, dead.end as u16);
    let mut out = Vec::with_capacity(exceptions.len() + 1);
    for &(start, end, handler, catch_type) in exceptions {
        if cut_start >= end || cut_end <= start {
            out.push((start, end, handler, catch_type));
        } else if cut_start <= start {
            if cut_end < end {
                out.push((cut_end, end, handler, catch_type));
            }
        } else if cut_end >= end {
            out.push((start, cut_start, handler, catch_type));
        } else {
            out.push((start, cut_start, handler, catch_type));
            out.push((cut_end, end, handler, catch_type));
        }
    }
    out
}

/// ASM's frame compression: each frame against the previous one (the entry frame first), as a
/// `same`, `same_locals_1_stack_item`, `chop`, `append` or `full` frame.
fn encode(
    frames: &[ComputedFrame],
    entry: &[VerificationType],
    offsets: &[usize],
    cp: &mut ConstPool,
) -> Vec<u8> {
    let mut body = Vec::new();
    u2(&mut body, frames.len() as u16);
    let mut previous_locals: &[VerificationType] = entry;
    let mut previous_offset: Option<usize> = None;
    for frame in frames {
        let offset = offsets[frame.index];
        let delta = match previous_offset {
            None => offset,
            Some(previous) => offset - previous - 1,
        } as u16;
        previous_offset = Some(offset);
        let (locals, stack) = (&frame.locals[..], &frame.stack[..]);
        let common = locals.len().min(previous_locals.len());
        let prefix = locals[..common] == previous_locals[..common];
        let same_locals = prefix && locals.len() == previous_locals.len();
        let grown = locals.len() as isize - previous_locals.len() as isize;
        let mut write = |body: &mut Vec<u8>, types: &[VerificationType]| {
            for value in types {
                write_type(value, offsets, body, cp);
            }
        };
        if stack.is_empty() && same_locals {
            if delta < 64 {
                body.push(delta as u8);
            } else {
                body.push(251);
                u2(&mut body, delta);
            }
        } else if stack.is_empty() && prefix && (1..=3).contains(&grown) {
            body.push((251 + grown) as u8);
            u2(&mut body, delta);
            write(&mut body, &locals[previous_locals.len()..]);
        } else if stack.is_empty() && prefix && (-3..=-1).contains(&grown) {
            body.push((251 + grown) as u8);
            u2(&mut body, delta);
        } else if stack.len() == 1 && same_locals {
            write_single_stack_frame_header(&mut body, delta);
            write(&mut body, stack);
        } else {
            body.push(255);
            u2(&mut body, delta);
            u2(&mut body, locals.len() as u16);
            write(&mut body, locals);
            u2(&mut body, stack.len() as u16);
            write(&mut body, stack);
        }
        previous_locals = locals;
    }
    body
}

/// The words a value takes in the locals or on the stack.
fn words(value: &VerificationType) -> usize {
    match value {
        VerificationType::Long | VerificationType::Double => 2,
        _ => 1,
    }
}

/// ASM's computed-frame writer uses the extended encoding at offset delta 63 even though
/// the compact encoding can represent it.
pub(super) fn write_single_stack_frame_header(body: &mut Vec<u8>, delta: u16) {
    if delta < 63 {
        body.push(64 + delta as u8);
    } else {
        body.push(247);
        u2(body, delta);
    }
}

fn write_type(value: &VerificationType, offsets: &[usize], out: &mut Vec<u8>, cp: &mut ConstPool) {
    match value {
        VerificationType::Top => out.push(0),
        VerificationType::Integer => out.push(1),
        VerificationType::Float => out.push(2),
        VerificationType::Double => out.push(3),
        VerificationType::Long => out.push(4),
        VerificationType::Null => out.push(5),
        VerificationType::UninitializedThis => out.push(6),
        VerificationType::Reference(name) => {
            out.push(7);
            u2(out, cp.class(name));
        }
        VerificationType::Uninitialized(index) => {
            out.push(8);
            u2(out, offsets[*index] as u16);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_stack_item_switches_to_the_extended_form_at_63() {
        for (delta, expected) in [(62, &[126][..]), (63, &[247, 0, 63]), (64, &[247, 0, 64])] {
            let frame = ComputedFrame {
                index: 0,
                locals: Vec::new(),
                stack: vec![VerificationType::Integer],
            };
            let mut writer = ClassWriter::new("C", "java/lang/Object");
            let body = encode(&[frame], &[], &[delta], &mut writer.cp);
            assert_eq!(
                body,
                [&[0, 1][..], expected, &[1]].concat(),
                "delta {delta}"
            );
        }
    }

    #[test]
    fn a_debug_label_between_instructions_is_rejected() {
        let writer = ClassWriter::new("C", "java/lang/Object");
        let body = Body {
            access: 0x0008,
            name: "f",
            descriptor: "()V",
            code: &[0x11, 0, 1, 0x57, 0xb1], // sipush 1; pop; return
            exceptions: &[],
            labels: vec![1],
        };
        assert_eq!(
            writer.compute_frames(&body).err(),
            Some(Decline::UnsupportedControlFlow)
        );
    }

    #[test]
    fn a_body_is_computed_once_per_class() {
        let writer = ClassWriter::new("C", "java/lang/Object");
        let body = |code: &'static [u8]| Body {
            access: 0x0008,
            name: "f",
            descriptor: "()V",
            code,
            exceptions: &[],
            labels: Vec::new(),
        };
        let first = writer.compute_frames(&body(&[0x04, 0x57, 0xb1])).unwrap(); // iconst_1; pop; return
        let again = writer.compute_frames(&body(&[0x04, 0x57, 0xb1])).unwrap();
        let other = writer.compute_frames(&body(&[0x05, 0x57, 0xb1])).unwrap(); // iconst_2; pop; return
        assert!(Arc::ptr_eq(&first, &again));
        assert!(!Arc::ptr_eq(&first, &other));
        writer.computed_bodies.clear();
        let fresh = writer.compute_frames(&body(&[0x04, 0x57, 0xb1])).unwrap();
        assert!(!Arc::ptr_eq(&first, &fresh));
        assert_eq!(fresh.frames(), first.frames());
    }

    #[test]
    fn dead_local_ranges_do_not_create_frame_boundaries() {
        let locals = [
            (2, Some(3), 0, "live".to_string(), "I".to_string()),
            (8, Some(1), 1, "past".to_string(), "I".to_string()),
            (3, Some(0), 2, "empty".to_string(), "I".to_string()),
            (4, Some(3), 3, "overrun".to_string(), "I".to_string()),
        ];
        assert_eq!(builder_labels(&[], &locals, 6), vec![2, 5]);
    }

    #[test]
    fn a_dead_range_is_cut_out_of_the_ranges_it_touches() {
        let exceptions = [
            (0, 4, 20, 0),   // ends inside: shortened
            (6, 12, 20, 0),  // starts inside: shortened
            (2, 16, 20, 3),  // around: split
            (4, 8, 20, 0),   // inside: removed
            (12, 14, 20, 0), // disjoint: kept
        ];
        assert_eq!(
            remove_range(&exceptions, &(3..9)),
            vec![
                (0, 3, 20, 0),
                (9, 12, 20, 0),
                (2, 3, 20, 3),
                (9, 16, 20, 3),
                (12, 14, 20, 0),
            ]
        );
    }

    #[test]
    fn frames_compress_against_the_previous_frame_like_asm() {
        let int = VerificationType::Integer;
        let frames = [
            // append one local, 3 bytes in
            ComputedFrame {
                index: 1,
                locals: vec![int.clone(), int.clone()],
                stack: vec![],
            },
            // same locals, one stack item
            ComputedFrame {
                index: 2,
                locals: vec![int.clone(), int.clone()],
                stack: vec![int.clone()],
            },
            // chop back to the entry
            ComputedFrame {
                index: 3,
                locals: vec![int.clone()],
                stack: vec![],
            },
            // a different local: full
            ComputedFrame {
                index: 4,
                locals: vec![VerificationType::Float],
                stack: vec![],
            },
        ];
        let offsets = [0, 3, 5, 9, 70, 71];
        let mut cp = ConstPool::default();
        let table = encode(&frames, std::slice::from_ref(&int), &offsets, &mut cp);
        assert_eq!(
            table,
            vec![
                0,
                4, //
                252,
                0,
                3,
                1, // append_frame(1), delta 3, int
                64 + 1,
                1, // same_locals_1_stack_item, delta 1, int
                250,
                0,
                3, // chop_frame(1), delta 3
                255,
                0,
                60,
                0,
                1,
                2,
                0,
                0, // full_frame, delta 60, [float], []
            ]
        );
    }
}
