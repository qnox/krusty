//! A method's `LocalVariableTable` strings: when its names and descriptors intern.

use super::inline_scope_frames::LocalEntry;
use super::{ClassWriter, CodeBuilder, LvtEntry};

#[derive(Clone, Copy)]
pub(super) enum LocalEntryPlacement {
    Plain,
    Dead,
    FrameMarker(u64),
    FrameBeforeMarker(u64),
    FrameLocal(u64, FrameLocalRole),
}

/// The scope a local of an inlined lambda's body was declared in.
#[derive(Clone, Copy)]
pub enum InlineLocalScope {
    /// The outermost scope of the lambda's body, which its `$i$a$` marker opens.
    LambdaOutermost,
    /// A block at this depth, which may be nested in the lambda's body.
    Block(usize),
}

#[derive(Clone, Copy)]
pub(super) enum FrameLocalRole {
    /// A local of the frame's body, in the scope it was declared in.
    Body(InlineLocalScope),
    DestructuredParameterComponent,
    Operand,
}

/// Exclusive end of a recorded local range. An open-ended range runs through the method.
fn range_end(start: u16, length: Option<u16>) -> u32 {
    match length {
        Some(length) => u32::from(start).saturating_add(u32::from(length)),
        None => u32::MAX,
    }
}

/// The bytes between a frame local and its function marker are only `iload`/`aload` and the other
/// narrow local loads. The inline epilogue removes that load, so the two ranges end together.
fn gap_is_only_local_loads(bytes: &[u8]) -> bool {
    let mut index = 0;
    while index < bytes.len() {
        let opcode = bytes[index];
        let len = match opcode {
            0x15..=0x19 => 2,
            0x1a..=0x2d => 1,
            _ => return false,
        };
        if index + len > bytes.len() {
            return false;
        }
        index += len;
    }
    !bytes.is_empty()
}

impl CodeBuilder {
    /// Record a zero-length local from unreachable code whose slot stays reserved through slot
    /// compaction without anchoring onto an unrelated live instruction (such as a catch handler).
    pub fn add_dead_local_entry(&mut self, slot: u16, name: &str, desc: &str) {
        self.local_entries
            .push((0, Some(0), slot, name.to_string(), desc.to_string()));
        self.local_entry_placements.push(LocalEntryPlacement::Dead);
    }

    /// Record a local owned by an inline frame. Its marker may close later and insert immediately
    /// ahead of the frame's first already-recorded local.
    /// Keep inline-frame locals live across a `checkcast` of the inlined result. The cast is the
    /// call's result, so the frame ends at the store that follows it.
    pub fn extend_inline_frame_locals_ending_at(&mut self, end: u16, extra: u16) {
        for (entry, placement) in self
            .local_entries
            .iter_mut()
            .zip(self.local_entry_placements.iter())
        {
            let inline_frame = matches!(
                placement,
                LocalEntryPlacement::FrameLocal(..) | LocalEntryPlacement::FrameMarker(_)
            );
            let Some(length) = entry.1 else {
                continue;
            };
            if inline_frame && entry.0.saturating_add(length) == end {
                entry.1 = Some(length.saturating_add(extra));
            }
        }
    }

    /// Repeat the inline-frame locals that ended in `ends` over the `length` bytes starting at
    /// `start`: a result stored ahead of that range (the frame's own `Unit` object) is then what
    /// the repeated local initializes, so the optimizer keeps its store. Both ranges are empty
    /// once the `nop`s go, and leave the table.
    pub fn repeat_inline_frame_locals(
        &mut self,
        ends: std::ops::RangeInclusive<u16>,
        start: u16,
        length: u16,
    ) {
        let mut repeated = Vec::new();
        for (entry, placement) in self
            .local_entries
            .iter()
            .zip(self.local_entry_placements.iter())
        {
            let inline_frame = matches!(
                placement,
                LocalEntryPlacement::FrameLocal(..) | LocalEntryPlacement::FrameMarker(_)
            );
            let Some(old) = entry.1 else {
                continue;
            };
            if inline_frame && ends.contains(&entry.0.saturating_add(old)) {
                let mut copy = entry.clone();
                copy.0 = start;
                copy.1 = Some(length);
                repeated.push((copy, *placement));
            }
        }
        for (entry, placement) in repeated {
            self.local_entries.push(entry);
            self.local_entry_placements.push(placement);
        }
    }

    pub fn add_inline_frame_local(
        &mut self,
        frame: u64,
        scope: InlineLocalScope,
        entry: (u16, Option<u16>, u16, String, String),
    ) {
        self.add_frame_local(frame, FrameLocalRole::Body(scope), entry);
    }

    pub fn add_inline_frame_parameter_component(
        &mut self,
        frame: u64,
        entry: (u16, Option<u16>, u16, String, String),
    ) {
        self.add_frame_local(frame, FrameLocalRole::DestructuredParameterComponent, entry);
    }

    pub fn add_inline_frame_operand(
        &mut self,
        frame: u64,
        entry: (u16, Option<u16>, u16, String, String),
    ) {
        self.add_frame_local(frame, FrameLocalRole::Operand, entry);
    }

    fn add_frame_local(&mut self, frame: u64, role: FrameLocalRole, entry: LocalEntry) {
        let position = self
            .local_entry_placements
            .iter()
            .position(|placement| {
                matches!(placement, LocalEntryPlacement::FrameMarker(owner) if *owner == frame)
            })
            .and_then(|marker| {
                self.local_entry_placements[marker + 1..]
                    .iter()
                    .position(|placement| matches!(placement, LocalEntryPlacement::FrameMarker(_)))
                    .map(|next| marker + 1 + next)
            })
            .unwrap_or(self.local_entries.len());
        self.local_entries.insert(position, entry);
        self.local_entry_placements
            .insert(position, LocalEntryPlacement::FrameLocal(frame, role));
    }

    /// Reorder the rows of a lambda with destructured parameters, preserving every other row.
    pub fn order_destructured_lambda_locals(&mut self, frame: u64) {
        let rank = |placement: LocalEntryPlacement| match placement {
            LocalEntryPlacement::FrameLocal(owner, role) if owner == frame => Some(match role {
                FrameLocalRole::Body(_) => 0,
                FrameLocalRole::DestructuredParameterComponent => 2,
                FrameLocalRole::Operand => 3,
            }),
            LocalEntryPlacement::FrameMarker(owner) if owner == frame => Some(1),
            _ => None,
        };
        let mut positions = Vec::new();
        let mut rows = Vec::new();
        for (index, &placement) in self.local_entry_placements.iter().enumerate() {
            if let Some(rank) = rank(placement) {
                positions.push(index);
                rows.push((
                    rank,
                    placement,
                    std::mem::take(&mut self.local_entries[index]),
                ));
            }
        }
        rows.sort_by_key(|row| row.0);
        for (index, (_, placement, entry)) in positions.into_iter().zip(rows) {
            self.local_entry_placements[index] = placement;
            self.local_entries[index] = entry;
        }
    }

    /// Record an inline frame marker.
    ///
    /// A lambda marker precedes its already-recorded locals and keeps every nested-frame and catch
    /// row that belongs ahead of them. A function marker follows a local of its frame whose range
    /// ended before the marker — an iteration's `element` — and the catch rows recorded before
    /// that local. A local that ends with the marker stays after `$i$f$`, including one separated
    /// from it only by a load the inline epilogue removes (`use`'s `closed`). Operands still open
    /// are recorded after this call and follow the marker.
    pub fn insert_inline_frame_marker(
        &mut self,
        frame: u64,
        depth: usize,
        precede_recorded_locals: bool,
        entry: (u16, Option<u16>, u16, String, String),
    ) {
        let marker_end = range_end(entry.0, entry.1);
        let marker_depth = depth;
        let position = if precede_recorded_locals {
            // A local of a block nested in the lambda's body closed with that block, ahead of the
            // outermost scope the marker opens: a block deeper than the block the marker is declared in.
            let frame_locals = || {
                self.local_entries
                    .iter()
                    .zip(self.local_entry_placements.iter())
                    .enumerate()
                    .filter(|(_, (_, placement))| {
                        matches!(
                            placement,
                            LocalEntryPlacement::FrameLocal(owner, _) if *owner == frame
                        )
                    })
            };
            let nested = |placement: &LocalEntryPlacement| {
                matches!(
                    placement,
                    LocalEntryPlacement::FrameLocal(
                        _,
                        FrameLocalRole::Body(InlineLocalScope::Block(depth))
                    ) if *depth > marker_depth
                )
            };
            let first_local = frame_locals()
                .find(|(_, (_, placement))| !nested(placement))
                .map(|(position, _)| position);
            first_local.unwrap_or_else(|| {
                let after_nested = frame_locals().next_back().map(|(position, _)| position + 1);
                let after_catch = self
                    .local_entry_placements
                    .iter()
                    .rposition(|placement| {
                        matches!(
                            placement,
                            LocalEntryPlacement::FrameBeforeMarker(owner) if *owner == frame
                        )
                    })
                    .map(|position| position + 1);
                after_nested
                    .max(after_catch)
                    .unwrap_or(self.local_entries.len())
            })
        } else {
            self.function_marker_position(frame, marker_end)
        };
        self.local_entries.insert(position, entry);
        self.local_entry_placements
            .insert(position, LocalEntryPlacement::FrameMarker(frame));
    }

    /// Where a function marker sits among locals of `frame` that are already in the table.
    ///
    /// Locals that ended strictly earlier, and catch rows ahead of the first local that is still
    /// live at the marker's end, stay in front. Locals that share the marker's end stay behind it.
    /// A gap that is only a local load does too: the inline epilogue removes that load, so the
    /// finished ranges end together and the local follows `$i$f$`.
    fn function_marker_position(&self, frame: u64, marker_end: u32) -> usize {
        let stays_with_marker = |local_end: u32| !self.ended_before_marker(local_end, marker_end);
        let first_following = self
            .local_entries
            .iter()
            .zip(self.local_entry_placements.iter())
            .position(|(recorded, placement)| {
                matches!(placement, LocalEntryPlacement::FrameLocal(owner, _) if *owner == frame)
                    && stays_with_marker(range_end(recorded.0, recorded.1))
            });
        let search_end = first_following.unwrap_or(self.local_entries.len());
        self.local_entries[..search_end]
            .iter()
            .zip(self.local_entry_placements[..search_end].iter())
            .rposition(|(recorded, placement)| match placement {
                LocalEntryPlacement::FrameBeforeMarker(owner) if *owner == frame => true,
                LocalEntryPlacement::FrameLocal(owner, _) if *owner == frame => {
                    !stays_with_marker(range_end(recorded.0, recorded.1))
                }
                _ => false,
            })
            .map_or(
                first_following.unwrap_or(self.local_entries.len()),
                |position| position + 1,
            )
    }

    /// Whether `local_end` is still strictly before `marker_end` once a trailing load the inline
    /// epilogue deletes is ignored. That load sits in the marker's range only, and the finished
    /// table gives both rows the same end.
    fn ended_before_marker(&self, local_end: u32, marker_end: u32) -> bool {
        if local_end >= marker_end {
            return false;
        }
        let Ok(start) = usize::try_from(local_end) else {
            return true;
        };
        let Ok(end) = usize::try_from(marker_end) else {
            return true;
        };
        if end > self.bytes.len() || start > end {
            return true;
        }
        !gap_is_only_local_loads(&self.bytes[start..end])
    }

    /// Record a catch row before its containing inline frame's marker. Handler emission may close
    /// after that marker's lexical scope; placement must not depend on that timing.
    pub fn add_inline_frame_catch(
        &mut self,
        frame: u64,
        entry: (u16, Option<u16>, u16, String, String),
    ) {
        let position = self
            .local_entry_placements
            .iter()
            .position(|placement| {
                matches!(placement, LocalEntryPlacement::FrameMarker(owner) if *owner == frame)
            })
            .unwrap_or(self.local_entries.len());
        self.local_entries.insert(position, entry);
        self.local_entry_placements
            .insert(position, LocalEntryPlacement::FrameBeforeMarker(frame));
    }
}

impl ClassWriter {
    /// The `LocalVariableTable` a method's emission recorded, its strings interned.
    pub(super) fn local_table(&mut self, code: &CodeBuilder) -> Vec<LvtEntry> {
        let entries = self.written_local_entries(code);
        self.interned_local_table(code, &entries)
    }

    fn interned_local_table(
        &mut self,
        code: &CodeBuilder,
        entries: &[LocalEntry],
    ) -> Vec<LvtEntry> {
        entries
            .iter()
            // A `LocalVariableTable` entry recorded past the code array or in an empty body
            // describes no bytecode range and is dropped immediately. An empty range at
            // `code.bytes.len()` (such as a named local declared after a diverging trailing
            // initializer whose dead store `CodeBuilder` dropped) stays until `rewrite_methods()`
            // runs, so `local_slots::compact` preserves its reserved slot before
            // `dead_code::remove_empty_locals` / `MethodInfo::drop_empty_locals` strips every empty
            // range before class-file serialization (JVMS §4.7.13).
            .filter(|(start, len, ..)| {
                let start = usize::from(*start);
                let end = len.map_or(code.bytes.len(), |length| start + usize::from(length));
                !code.bytes.is_empty() && start <= code.bytes.len() && end <= code.bytes.len()
            })
            .map(|(start, len, slot, name, descriptor)| {
                (
                    self.cp.utf8(name),
                    self.cp.utf8(descriptor),
                    *slot,
                    Some(*start),
                    *len,
                )
            })
            .collect()
    }

    /// Keep the tables a constructor's own emission recorded. `add_method` curates every `<init>`'s
    /// line and local tables from its class's declarations; a declared secondary constructor's are
    /// its body's, as for any method.
    pub fn keep_method_debug(&mut self, name: &str, desc: &str, code: &CodeBuilder) {
        let n = self
            .cp
            .lookup_utf8(name)
            .expect("a just-emitted method retains its interned name");
        let d = self
            .cp
            .lookup_utf8(desc)
            .expect("a just-emitted method retains its interned descriptor");
        let index = self
            .methods
            .iter()
            .position(|method| method.name == n && method.desc == d && method.code.is_some())
            .expect("a just-emitted method must exist before retaining its debug tables");
        // `add_method_sig` has stored the constructor's source map with it, so its locals are
        // written against that map, after the methods before it.
        let map = self.methods[index].source_map.clone().unwrap_or_default();
        let entries = self.local_entries_written_after(code, &map, &self.methods[..index]);
        let lvt = self.interned_local_table(code, &entries);
        let method = &mut self.methods[index];
        method.lnt = code.line_marks().to_vec();
        method.lvt = lvt;
    }

    /// Intern a method's `LocalVariableTable` names and descriptors, in table order, once its body
    /// is complete. ASM visits the local variables after the instructions and before `visitMaxs`,
    /// so a nested block's local follows every constant of the method body, not the instruction
    /// that closed its scope, and precedes the frame classes.
    pub(super) fn intern_local_table(&mut self, code: &CodeBuilder) {
        for (_, _, _, local, descriptor) in self.written_local_entries(code).iter() {
            self.cp.utf8(local);
            self.cp.utf8(descriptor);
        }
    }

    /// Intern a method's `LocalVariableTable` names and descriptors BEFORE its code is added.
    ///
    /// ASM visits `visitLocalVariable` before `visitMaxs`, so kotlinc's pool carries a local's name
    /// and descriptor ahead of every class constant the frame computation introduces. krusty builds
    /// the `StackMapTable` inside `add_method`, which interns each parameter's verification type —
    /// so without this reservation a parameter whose class appears NOWHERE else in the class file
    /// (the serialization constructor's marker) lands ahead of the local names instead of behind
    /// them.
    /// Declare a method's `LocalVariableTable` rows ahead of its emission, for a method whose table
    /// is attached after the method is added: `add_method_sig` interns them where kotlinc's
    /// `visitLocalVariable` does, before the frame classes.
    pub fn expect_method_locals(
        &mut self,
        name: &str,
        descriptor: &str,
        locals: Vec<super::LocalRow>,
    ) {
        self.expected_method_locals
            .insert((name.to_string(), descriptor.to_string()), locals);
    }

    pub fn reserve_method_lvt(&mut self, locals: &[(String, String, u16)]) {
        for (name, descriptor, _) in locals {
            self.cp.utf8(name);
            self.cp.utf8(descriptor);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::CodeBuilder;
    use super::InlineLocalScope;

    const FRAME: u64 = 1;

    fn local(start: u16, length: u16, name: &str) -> (u16, Option<u16>, u16, String, String) {
        (start, Some(length), 0, name.to_string(), "I".to_string())
    }

    fn names(code: &CodeBuilder) -> Vec<&str> {
        code.local_entries()
            .iter()
            .map(|(_, _, _, name, _)| name.as_str())
            .collect()
    }

    #[test]
    fn a_function_marker_follows_a_local_that_ended_before_it() {
        let mut code = CodeBuilder::new(0);
        // forEach: `element` ends at 89; `$i$f$` and the receiver end at 93.
        code.add_inline_frame_local(
            FRAME,
            InlineLocalScope::Block(0),
            local(68, 21, "element$iv"),
        );
        code.insert_inline_frame_marker(FRAME, 0, false, local(44, 49, "$i$f$forEach"));
        code.add_inline_frame_local(
            FRAME,
            InlineLocalScope::Block(0),
            local(42, 51, "$this$forEach$iv"),
        );
        assert_eq!(
            names(&code),
            ["element$iv", "$i$f$forEach", "$this$forEach$iv"]
        );
    }

    #[test]
    fn a_function_marker_precedes_a_local_that_ends_with_it() {
        let mut code = CodeBuilder::new(0);
        // use: the catch ends at 84; `closed`, `$i$f$`, and the receiver all end at 108.
        code.add_inline_frame_catch(FRAME, local(58, 26, "e$iv"));
        code.add_inline_frame_local(
            FRAME,
            InlineLocalScope::Block(0),
            local(19, 89, "closed$iv"),
        );
        code.insert_inline_frame_marker(FRAME, 0, false, local(16, 92, "$i$f$consumeAndClose"));
        code.add_inline_frame_local(
            FRAME,
            InlineLocalScope::Block(0),
            local(14, 94, "$this$consumeAndClose$iv"),
        );
        assert_eq!(
            names(&code),
            [
                "e$iv",
                "$i$f$consumeAndClose",
                "closed$iv",
                "$this$consumeAndClose$iv",
            ]
        );
    }

    #[test]
    fn a_function_marker_precedes_a_local_separated_only_by_a_load() {
        let mut code = CodeBuilder::new(0);
        code.nop();
        code.add_inline_frame_local(FRAME, InlineLocalScope::Block(0), local(0, 1, "closed$iv"));
        code.aload(5);
        code.insert_inline_frame_marker(FRAME, 0, false, local(0, 3, "$i$f$consumeAndClose"));
        assert_eq!(names(&code), ["$i$f$consumeAndClose", "closed$iv"]);
    }

    #[test]
    fn a_lambda_marker_follows_the_locals_of_blocks_nested_in_its_scope() {
        let mut code = CodeBuilder::new(0);
        // `t` is of a block nested in the body; `s` is of the body's outermost scope.
        code.add_inline_frame_local(FRAME, InlineLocalScope::Block(1), local(10, 4, "t"));
        code.add_inline_frame_local(FRAME, InlineLocalScope::LambdaOutermost, local(6, 9, "s"));
        code.insert_inline_frame_marker(FRAME, 0, true, local(8, 10, "$i$a$-with"));
        assert_eq!(names(&code), ["t", "$i$a$-with", "s"]);
    }

    #[test]
    fn a_lambda_marker_stays_ahead_of_body_locals_that_end_with_it() {
        let mut code = CodeBuilder::new(0);
        code.add_inline_frame_local(FRAME, InlineLocalScope::Block(0), local(26, 8, "r"));
        code.insert_inline_frame_marker(FRAME, 0, true, local(29, 5, "$i$a$-consumeAndClose"));
        assert_eq!(names(&code), ["$i$a$-consumeAndClose", "r"]);
    }

    #[test]
    fn dead_local_entry_resolves_to_method_end_instead_of_an_interior_offset() {
        let mut code = CodeBuilder::new(0);
        code.nop();
        code.add_dead_local_entry(2, "dead$iv", "Ljava/lang/Object;");
        code.aload(0);
        code.pop();
        let method_end = u16::try_from(code.bytes.len()).expect("short test body");
        assert!(method_end > 1);
        assert_eq!(
            code.named_local_entries().as_ref(),
            [(
                method_end,
                Some(0),
                2,
                "dead$iv".to_string(),
                "Ljava/lang/Object;".to_string(),
            )]
        );
    }
}
