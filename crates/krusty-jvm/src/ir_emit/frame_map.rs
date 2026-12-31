//! The local-slot frame of the method being emitted: the one owner of every local-slot allocation
//! and release.
//!
//! This mirrors kotlinc's `FrameMapBase` (`codegen/FrameMap.kt`), which `IrFrameMap` keys by symbol:
//! a STACK of entered locals over a `currentSize` cursor. `enter` hands out the cursor and moves it
//! up by the local's width; `leave` pops a keyed local and throws unless that local is the top
//! entry; `enterTemp`/`leaveTemp` do the same for an unnamed temporary; `mark`/`dropTo` release
//! everything entered since a point. The slot numbers kotlinc writes are that stack order,
//! renumbered only by its final gap-closing pass (`local_slots::compact` here).
//!
//! # Releases lower the cursor
//!
//! Leaving the top live entry moves the cursor back to its slot, whether it is a keyed local or a
//! temporary, as kotlinc's `leave` and `leaveTemp` do: the statements after a block reuse the slots
//! of the locals the block declared, and the code after a released temporary reuses its slot. A
//! release that kotlinc's stack would reject — an entry left while something entered after it is
//! still live — is reported under the `slots` trace category instead of failing, and keeps the
//! cursor.
//!
//! Two cursor movements kotlinc's frame does not make are kept as named operations until the
//! inline-call stage removes them: [`FrameMap::rewind_to`] (each copy of a spliced lambda body is
//! laid out from the same base) and [`FrameMap::reserve_through`] (a spliced inline body's locals
//! are claimed without being entered).

use super::slot_words;
use krusty::types::Ty;

/// Identity of a keyed local: kotlinc's `IrSymbol` key.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum FrameKey {
    /// Slot 0 of an instance method or constructor, or an object's `<clinit>` instance local.
    Receiver,
    /// A physical parameter no semantic value names — an enum constructor's name and ordinal, a
    /// default stub's mask words and marker — by its position in the physical parameter list.
    Parameter(u16),
    /// A semantic value: a declared parameter, a source local or a catch parameter.
    Value(u32),
    /// A value lowering holds one call operand in (`IrFile::call_operand_bindings`). kotlinc has
    /// no local for it: the operand is on the stack until its call, or in the call's own
    /// argument temporary.
    CallOperand(u32),
    /// An inline-expansion frame boundary, keyed by its declaration. It is not a semantic value.
    InlineFrameMarker(u32),
}

/// What an unkeyed temporary holds. It only labels trace reports: a temporary's identity is its
/// [`TempSlot`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum TempRole {
    /// An operand evaluated ahead of its consumer and held across the operands after it.
    OperandSpill,
    /// The left operand of an eager `&&`/`||` held across a branchy right operand.
    BooleanOperand,
    /// A vararg array under construction.
    VarargArray,
    /// The temporary kotlinc declares for a platform value checked in place. Its store and loads
    /// fold into a `dup` afterwards, so it holds no value; its slot is reserved while the checked
    /// value is evaluated and the unused-slot pass closes the gap it leaves.
    PlatformValueCheck,
    /// The packed argument array passed to high-arity `FunctionN.invoke`.
    FunctionArguments,
    /// A `try` expression's result, parked across the finalizer.
    TryResult,
    /// A returned value, parked across the finalizers the `return` runs.
    ReturnValue,
    /// The throwable a `finally` catch-all holds across its finalizer copy.
    CaughtException,
    /// An inline function's argument, stored into its parameter slot before the body.
    InlineArgument,
    /// A lambda capture materialized for a spliced lambda body.
    LambdaCapture,
    /// A coroutine machine's `$result`, continuation or suspension-marker local.
    CoroutineMachine,
    /// The `$i$f$<name>` inline-depth marker of an emitted inline function.
    InlineDepthMarker,
    /// Words FixStack will fill with the operand stack saved across an inline lambda body.
    InlineStackSpill,
    /// The `StringBuilder` a long concatenation appends to in chunks.
    StringBuilder,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Occupant {
    Key(FrameKey),
    Temp(TempRole),
}

#[derive(Debug)]
struct Entry {
    /// Entry order, never reused: a [`Mark`] and a [`TempSlot`] name entries by it, so removing an
    /// entry out of order cannot shift what they refer to.
    id: u32,
    occupant: Occupant,
    slot: u16,
    words: u16,
}

#[derive(Debug)]
struct DeferredEntry {
    /// Declaration order controls lexical lifetime even though physical entry happens later.
    id: u32,
    key: FrameKey,
    slot: u16,
    words: u16,
}

/// A live unkeyed temporary. Not `Copy`: leaving it consumes it, so it is left at most once.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct TempSlot {
    id: u32,
    slot: u16,
}

impl TempSlot {
    pub(super) fn slot(&self) -> u16 {
        self.slot
    }
}

/// A point in the frame's history: kotlinc's `FrameMapBase.Mark`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Mark {
    id: u32,
    size: u16,
}

#[derive(Default, Debug)]
pub(super) struct FrameMap {
    /// The next free slot: kotlinc's `currentSize`.
    size: u16,
    /// The highest `size` has reached.
    max: u16,
    /// The highest `size` has reached since the last [`FrameMap::begin_peak`].
    peak: u16,
    /// The physically live entries, in entry order.
    entries: Vec<Entry>,
    /// Keyed locals declared outside the physical frame until their first store.
    deferred: Vec<DeferredEntry>,
    /// Deferred locals whose first store came while a newer local still held their declared slot.
    /// They sit above the live locals without moving the cursor: a local entered later takes the
    /// slots a left local frees below them and steps over a floating one only where they meet.
    floating: Vec<DeferredEntry>,
    next_id: u32,
}

impl FrameMap {
    /// The next free slot.
    pub(super) fn size(&self) -> u16 {
        self.size
    }

    fn record_growth(&mut self) {
        self.max = self.max.max(self.size);
        self.peak = self.peak.max(self.size);
    }

    /// Start measuring how far the cursor reaches, returning the enclosing measurement to restore
    /// with [`FrameMap::end_peak`].
    pub(super) fn begin_peak(&mut self) -> u16 {
        std::mem::replace(&mut self.peak, self.size)
    }

    /// The highest the cursor reached since the matching [`FrameMap::begin_peak`], with the
    /// enclosing measurement carried on.
    pub(super) fn end_peak(&mut self, enclosing: u16) -> u16 {
        let reached = self.peak;
        self.peak = enclosing.max(reached);
        reached
    }

    /// A spliced inline body laid its locals out below `top`: they count toward how far the cursor
    /// has reached, though the cursor itself stays where the call's frame leaves it.
    pub(super) fn note_reach(&mut self, top: u16) {
        self.max = self.max.max(top);
        self.peak = self.peak.max(top);
    }

    /// The width every local handed out so far fits under.
    pub(super) fn max(&self) -> u16 {
        self.max
    }

    /// The declarations of the inline-expansion frames open in this frame, outermost first.
    pub(super) fn open_inline_frames(&self) -> impl Iterator<Item = u32> + '_ {
        self.entries
            .iter()
            .filter_map(|entry| match entry.occupant {
                Occupant::Key(FrameKey::InlineFrameMarker(declaration)) => Some(declaration),
                _ => None,
            })
    }

    /// Enter a keyed local of type `ty` and return its slot.
    pub(super) fn enter(&mut self, key: FrameKey, ty: Ty) -> u16 {
        self.push_with_peak(Occupant::Key(key), ty, true).1
    }

    /// Enter a keyed temporary that may be eliminated by bytecode peephole folding without
    /// advancing [`Self::peak`].
    pub(super) fn enter_without_peak(&mut self, key: FrameKey, ty: Ty) -> u16 {
        self.push_with_peak(Occupant::Key(key), ty, false).1
    }

    /// Record a keyed local at the current cursor without occupying its slot yet.
    ///
    /// This is the JVM shape of an inline-return result: its declaration precedes the expression
    /// that computes it, but kotlinc lets locals inside that expression reuse the result slot. The
    /// first store occupies that slot once those locals have left, or the next free slot when one
    /// of them is still live.
    pub(super) fn enter_deferred(&mut self, key: FrameKey, ty: Ty) -> u16 {
        let id = self.next_id;
        self.next_id += 1;
        let slot = self.size;
        self.deferred.push(DeferredEntry {
            id,
            key,
            slot,
            words: slot_words(ty),
        });
        slot
    }

    /// Make a deferred keyed local occupy a real slot.
    ///
    /// The reserved slot is used only when the physical cursor has returned to it. If any newer
    /// local remains live, the deferred entry is pushed above it like every ordinary frame entry.
    pub(super) fn activate_deferred(&mut self, key: FrameKey, on_empty_stack: bool) -> u16 {
        if let Some(entry) = self.floating.iter().rev().find(|entry| entry.key == key) {
            return entry.slot;
        }
        if let Some(entry) = self
            .entries
            .iter()
            .rev()
            .find(|entry| entry.occupant == Occupant::Key(key))
        {
            return entry.slot;
        }
        let index = self
            .deferred
            .iter()
            .rposition(|entry| entry.key == key)
            .unwrap_or_else(|| panic!("deferred frame entry {key:?} was never declared"));
        let entry = self.deferred.remove(index);
        // Reuse the declaration cursor only when the physical frame has returned to it. Otherwise
        // the result lies above every still-live value without holding the cursor. kotlinc's
        // inliner gives an inlined return's result its slot past the lambda's own locals and the
        // optimizer folds its store away, so the locals left below must stay reusable.
        if on_empty_stack && self.size > entry.slot {
            let slot = self.clear_of_floating(self.size, entry.words);
            self.max = self.max.max(slot + entry.words);
            self.peak = self.peak.max(slot + entry.words);
            self.floating.push(DeferredEntry { slot, ..entry });
            return slot;
        }
        // Otherwise it is entered above every still-live value: FrameMap is a stack allocator and
        // must not fabricate a hole below a newer entry.
        let slot = self.clear_of_floating(self.size.max(entry.slot), entry.words);
        self.entries.push(Entry {
            id: entry.id,
            occupant: Occupant::Key(entry.key),
            slot,
            words: entry.words,
        });
        self.size = slot
            .checked_add(entry.words)
            .expect("a local slot index does not fit in u16");
        self.record_growth();
        slot
    }

    /// Enter an unkeyed temporary of type `ty`.
    pub(super) fn enter_temp(&mut self, role: TempRole, ty: Ty) -> TempSlot {
        let (id, slot) = self.push(Occupant::Temp(role), ty);
        TempSlot { id, slot }
    }

    /// Leave the most recently entered local keyed `key`.
    pub(super) fn leave(&mut self, key: FrameKey) {
        let occupant = Occupant::Key(key);
        match self
            .entries
            .iter()
            .rposition(|entry| entry.occupant == occupant)
        {
            Some(index) => self.leave_at(index),
            None => match self.deferred.iter().rposition(|entry| entry.key == key) {
                Some(index) => {
                    self.deferred.remove(index);
                }
                None => match self.floating.iter().rposition(|entry| entry.key == key) {
                    Some(index) => {
                        self.floating.remove(index);
                    }
                    None => krusty::trace_compiler!("slots", "leave {key:?}: never entered"),
                },
            },
        }
    }

    /// Leave a temporary.
    pub(super) fn leave_temp(&mut self, temp: TempSlot) {
        match self.entries.iter().rposition(|entry| entry.id == temp.id) {
            Some(index) => self.leave_at(index),
            None => krusty::trace_compiler!(
                "slots",
                "leave temporary at slot {}: already dropped",
                temp.slot
            ),
        }
    }

    /// Leave the keyed locals entered since `mark`, newest first, as kotlinc's block end leaves the
    /// variables it declared. Temporaries entered since then stay: each is left by its owner.
    pub(super) fn leave_block(&mut self, mark: Mark) {
        let mut index = self.entries.len();
        while index > 0 {
            index -= 1;
            let entry = &self.entries[index];
            if entry.id >= mark.id && matches!(entry.occupant, Occupant::Key(_)) {
                self.leave_at(index);
            }
        }
        self.deferred.retain(|entry| entry.id < mark.id);
        self.floating.retain(|entry| entry.id < mark.id);
    }

    /// The frame size below call-operand holders that already occupy their target parameter slots.
    /// Only a top run belonging to this call is considered, and every holder must have the same
    /// slot and width after the callee's parameters are laid out from the candidate base. Thus the
    /// spliced parameter stores write each holder's own value back into its own slot; reordered,
    /// duplicated, or shifted operands conservatively keep the current size.
    pub(super) fn aligned_call_operand_base(&self, parameters: &[(Option<u32>, u16)]) -> u16 {
        let mut base = self.size;
        let mut holders = Vec::new();
        for entry in self.entries.iter().rev() {
            match entry.occupant {
                Occupant::Key(FrameKey::CallOperand(value))
                    if parameters
                        .iter()
                        .any(|(operand, _)| *operand == Some(value))
                        && entry.slot < base =>
                {
                    base = entry.slot;
                    holders.push((value, entry.slot, entry.words));
                }
                _ => break,
            }
        }
        if holders.is_empty() {
            return self.size;
        }
        let mut target = base;
        let mut matched = 0;
        for &(operand, words) in parameters {
            if let Some(value) = operand {
                if let Some(&(_, slot, held_words)) =
                    holders.iter().find(|&&(held, _, _)| held == value)
                {
                    let unique = parameters
                        .iter()
                        .filter(|(candidate, _)| *candidate == Some(value))
                        .count()
                        == 1;
                    if !unique || slot != target || held_words != words {
                        return self.size;
                    }
                    matched += 1;
                }
            }
            let Some(next) = target.checked_add(words) else {
                return self.size;
            };
            target = next;
        }
        if matched == holders.len() {
            base
        } else {
            self.size
        }
    }

    pub(super) fn mark(&self) -> Mark {
        Mark {
            id: self.next_id,
            size: self.size,
        }
    }

    /// Release every entry made since `mark`, in any order, as kotlinc's `Mark.dropTo` does.
    pub(super) fn drop_to(&mut self, mark: Mark) {
        self.entries.retain(|entry| entry.id < mark.id);
        self.deferred.retain(|entry| entry.id < mark.id);
        self.floating.retain(|entry| entry.id < mark.id);
    }

    /// Release everything entered since `mark` AND move the cursor back to it: the next spliced copy
    /// of a lambda body is laid out from the same base as the one before it.
    pub(super) fn rewind_to(&mut self, mark: Mark) {
        self.drop_to(mark);
        self.size = self
            .entries
            .iter()
            .map(|entry| entry.slot + entry.words)
            .fold(mark.size, u16::max);
    }

    /// Claim every slot below `top` without entering it: a spliced inline body lays its own locals
    /// out above its base, and the frame learns only how far they reach.
    pub(super) fn reserve_through(&mut self, top: u16) {
        self.size = self.size.max(top);
        self.record_growth();
    }

    /// Move the cursor above every floating local, for code that runs while their values are
    /// still to be read (a `finally` between a `return`'s store and its landing). Returns the
    /// cursor to give back to [`Self::release_floating`].
    pub(super) fn hold_floating(&mut self) -> u16 {
        let cursor = self.size;
        let top = self.floating.iter().map(|f| f.slot + f.words).max();
        self.size = cursor.max(top.unwrap_or(0));
        cursor
    }

    /// Give back the cursor [`Self::hold_floating`] moved.
    pub(super) fn release_floating(&mut self, cursor: u16) {
        self.size = cursor;
    }

    /// The first slot at or above `slot` where `words` slots overlap no floating local.
    fn clear_of_floating(&self, mut slot: u16, words: u16) -> u16 {
        while let Some(floating) = self
            .floating
            .iter()
            .find(|f| slot < f.slot + f.words && f.slot < slot + words)
        {
            slot = floating.slot + floating.words;
        }
        slot
    }

    fn push(&mut self, occupant: Occupant, ty: Ty) -> (u32, u16) {
        self.push_with_peak(occupant, ty, true)
    }

    fn push_with_peak(&mut self, occupant: Occupant, ty: Ty, record_peak: bool) -> (u32, u16) {
        let id = self.next_id;
        self.next_id += 1;
        let words = slot_words(ty);
        let slot = self.clear_of_floating(self.size, words);
        self.entries.push(Entry {
            id,
            occupant,
            slot,
            words,
        });
        self.size = slot + words;
        if record_peak {
            self.record_growth();
        } else {
            self.max = self.max.max(self.size);
        }
        (id, slot)
    }

    /// Remove one entry. kotlinc throws "Descriptor can be left only if it is last" when it is not
    /// the top one; here that is reported and the cursor is kept. An entry left from the top returns
    /// the cursor to its slot.
    fn leave_at(&mut self, index: usize) {
        let entry = self.entries.remove(index);
        match self.entries.get(index) {
            None => self.size = entry.slot,
            Some(above) => krusty::trace_compiler!(
                "slots",
                "leave {:?} at slot {} is not last: {:?} at slot {} was entered after it and is live ({} above)",
                entry.occupant,
                entry.slot,
                above.occupant,
                above.slot,
                self.entries.len() - index
            ),
        }
    }

    #[cfg(test)]
    fn occupants(&self) -> Vec<(Occupant, u16)> {
        self.entries
            .iter()
            .map(|entry| (entry.occupant, entry.slot))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enter_hands_out_the_cursor_by_width() {
        let mut frame = FrameMap::default();
        assert_eq!(frame.enter(FrameKey::Receiver, Ty::obj("A")), 0);
        assert_eq!(frame.enter(FrameKey::Value(1), Ty::Long), 1);
        assert_eq!(frame.enter(FrameKey::Value(2), Ty::Int), 3);
        let temp = frame.enter_temp(TempRole::OperandSpill, Ty::Double);
        assert_eq!(temp.slot(), 4);
        assert_eq!((frame.size(), frame.max()), (6, 6));
    }

    #[test]
    fn a_deferred_entry_lends_its_slot_until_the_first_store() {
        let mut frame = FrameMap::default();
        let result = FrameKey::Value(0);
        assert_eq!(frame.enter_deferred(result, Ty::Int), 0);
        assert_eq!(frame.size(), 0);

        let operand = frame.mark();
        assert_eq!(frame.enter(FrameKey::Value(1), Ty::Int), 0);
        frame.leave_block(operand);
        assert_eq!(frame.activate_deferred(result, false), 0);
        assert_eq!((frame.size(), frame.max()), (1, 1));

        // The entry predates the operand scope, so restoring that scope cannot release it.
        frame.leave_block(operand);
        assert_eq!(frame.enter(FrameKey::Value(2), Ty::Int), 1);
    }

    #[test]
    fn a_deferred_entry_moves_when_its_slot_is_still_borrowed() {
        let mut frame = FrameMap::default();
        let result = FrameKey::Value(0);
        assert_eq!(frame.enter_deferred(result, Ty::Int), 0);
        assert_eq!(frame.enter(FrameKey::Value(1), Ty::Int), 0);
        assert_eq!(frame.activate_deferred(result, false), 1);
        assert_eq!((frame.size(), frame.max()), (2, 2));

        frame.leave(FrameKey::Value(1));
        assert_eq!(frame.size(), 2);
        assert_eq!(frame.enter(FrameKey::Value(2), Ty::Int), 2);
    }

    #[test]
    fn a_deferred_entry_stays_above_a_later_live_local() {
        let mut frame = FrameMap::default();
        let result = FrameKey::Value(0);
        assert_eq!(frame.enter_deferred(result, Ty::Int), 0);
        assert_eq!(frame.enter(FrameKey::Value(1), Ty::Int), 0);
        assert_eq!(frame.enter(FrameKey::Value(2), Ty::Long), 1);
        frame.leave(FrameKey::Value(1));
        assert_eq!(frame.activate_deferred(result, false), 3);
        assert_eq!(frame.size(), 4);
    }

    #[test]
    fn a_result_stored_on_an_empty_stack_floats_above_the_live_locals() {
        let mut frame = FrameMap::default();
        let result = FrameKey::Value(0);
        assert_eq!(frame.enter_deferred(result, Ty::Int), 0);
        assert_eq!(frame.enter(FrameKey::Value(1), Ty::Int), 0);
        assert_eq!(frame.enter(FrameKey::Value(2), Ty::Int), 1);
        assert_eq!(frame.activate_deferred(result, true), 2);
        // A second store reads the same slot.
        assert_eq!(frame.activate_deferred(result, true), 2);

        // The cursor stays under the result: a local that follows reuses a freed slot, and steps
        // over the result only where they meet.
        frame.leave(FrameKey::Value(2));
        assert_eq!(frame.enter(FrameKey::Value(3), Ty::Int), 1);
        assert_eq!(frame.enter(FrameKey::Value(4), Ty::Int), 3);
        assert_eq!(frame.max(), 4);
    }

    #[test]
    fn a_second_deferred_result_steps_over_a_floating_one() {
        let mut frame = FrameMap::default();
        let long = FrameKey::Value(0);
        let second = FrameKey::Value(3);
        assert_eq!(frame.enter_deferred(long, Ty::Long), 0);
        assert_eq!(frame.enter(FrameKey::Value(1), Ty::Int), 0);
        assert_eq!(frame.activate_deferred(long, true), 1);
        assert_eq!(frame.enter_deferred(second, Ty::Int), 1);
        assert_eq!(frame.activate_deferred(second, true), 3);
    }

    #[test]
    fn an_activated_outer_deferred_entry_survives_the_inner_scope() {
        let mut frame = FrameMap::default();
        let result = FrameKey::Value(0);
        assert_eq!(frame.enter_deferred(result, Ty::Int), 0);
        let inner = frame.mark();
        assert_eq!(frame.enter(FrameKey::Value(1), Ty::Int), 0);
        assert_eq!(frame.activate_deferred(result, false), 1);

        frame.leave_block(inner);

        assert_eq!(frame.size(), 2);
        assert_eq!(frame.enter(FrameKey::Value(2), Ty::Int), 2);
    }

    #[test]
    fn a_unit_local_takes_no_slot() {
        let mut frame = FrameMap::default();
        assert_eq!(frame.enter(FrameKey::Value(0), Ty::Unit), 0);
        assert_eq!(frame.enter(FrameKey::Value(1), Ty::Int), 0);
        assert_eq!(frame.size(), 1);
    }

    #[test]
    fn a_block_end_returns_its_locals_slots_to_the_next_statement() {
        let mut frame = FrameMap::default();
        frame.enter(FrameKey::Value(0), Ty::Boolean);
        let then_branch = frame.mark();
        assert_eq!(frame.enter(FrameKey::Value(1), Ty::Int), 1);
        frame.leave_block(then_branch);
        let else_branch = frame.mark();
        assert_eq!(frame.enter(FrameKey::Value(2), Ty::Long), 1);
        frame.leave_block(else_branch);
        assert_eq!(frame.enter(FrameKey::Value(3), Ty::Int), 1);
        assert_eq!((frame.size(), frame.max()), (2, 3));
    }

    #[test]
    fn a_call_reuses_only_operand_holders_aligned_with_its_parameter_slots() {
        let mut frame = FrameMap::default();
        frame.enter(FrameKey::Value(0), Ty::Int);
        frame.enter(FrameKey::CallOperand(1), Ty::Long);
        assert_eq!(frame.enter(FrameKey::CallOperand(2), Ty::obj("A")), 3);
        assert_eq!(
            frame.aligned_call_operand_base(&[(Some(1), 2), (Some(2), 1)]),
            1
        );
        assert_eq!(
            frame.aligned_call_operand_base(&[(Some(2), 1), (Some(1), 2)]),
            4
        );
        assert_eq!(
            frame.aligned_call_operand_base(&[(Some(1), 2), (Some(1), 2)]),
            4
        );
        assert_eq!(frame.aligned_call_operand_base(&[(Some(2), 1)]), 3);
        assert_eq!(
            frame.aligned_call_operand_base(&[(None, 1), (Some(2), 1)]),
            4
        );
        frame.enter(FrameKey::Value(3), Ty::Int);
        assert_eq!(
            frame.aligned_call_operand_base(&[(Some(1), 2), (Some(2), 1)]),
            5
        );
    }

    #[test]
    fn a_temporary_released_from_the_top_returns_its_slot() {
        let mut frame = FrameMap::default();
        frame.enter(FrameKey::Value(0), Ty::Int);
        let temp = frame.enter_temp(TempRole::BooleanOperand, Ty::Boolean);
        frame.leave_temp(temp);
        assert_eq!((frame.size(), frame.max()), (1, 2));
        assert_eq!(frame.enter(FrameKey::Value(1), Ty::Long), 1);
    }

    #[test]
    fn a_temporary_released_under_a_live_one_keeps_the_cursor() {
        let mut frame = FrameMap::default();
        let array = frame.enter_temp(TempRole::VarargArray, Ty::obj("A"));
        let above = frame.enter_temp(TempRole::OperandSpill, Ty::Int);
        frame.leave_temp(array);
        assert_eq!(frame.size(), 2);
        frame.leave_temp(above);
        assert_eq!(frame.size(), 1);
    }

    #[test]
    fn a_keyed_leave_reclaims_released_temporaries_above_it() {
        let mut frame = FrameMap::default();
        let block = frame.mark();
        frame.enter(FrameKey::Value(0), Ty::Int);
        let temp = frame.enter_temp(TempRole::BooleanOperand, Ty::Boolean);
        frame.leave_temp(temp);
        frame.leave_block(block);
        assert!(frame.occupants().is_empty());
        assert_eq!((frame.size(), frame.max()), (0, 2));
    }

    #[test]
    fn a_keyed_leave_under_a_live_entry_keeps_the_cursor() {
        let mut frame = FrameMap::default();
        let block = frame.mark();
        frame.enter(FrameKey::Value(0), Ty::Int);
        let _kept = frame.enter_temp(TempRole::CaughtException, Ty::obj("T"));
        frame.leave_block(block);
        assert_eq!(frame.size(), 2);
        assert_eq!(frame.enter(FrameKey::Value(1), Ty::Int), 2);
    }

    #[test]
    fn a_rewind_cannot_strand_a_handler_slot() {
        // kotlinc enters a handler's throwable at the handler and leaves it before the `athrow`,
        // so no handler slot outlives its handler for a rewind to strand. One entered inside a
        // spliced copy is dropped with the copy; one entered after the rewind comes from the
        // cursor, and a local entered while it is live goes above it.
        let mut frame = FrameMap::default();
        frame.enter(FrameKey::Receiver, Ty::obj("A"));
        let inline_call = frame.mark();
        let inner = frame.enter_temp(TempRole::CaughtException, Ty::obj("java/lang/Throwable"));
        frame.leave_temp(inner);
        frame.enter(FrameKey::Value(0), Ty::Long);

        frame.rewind_to(inline_call);

        assert_eq!(
            frame.occupants(),
            vec![(Occupant::Key(FrameKey::Receiver), 0)]
        );
        assert_eq!(frame.size(), 1);
        let handler = frame.enter_temp(TempRole::CaughtException, Ty::obj("java/lang/Throwable"));
        assert_eq!(handler.slot(), 1);
        assert_eq!(frame.enter(FrameKey::Value(1), Ty::Int), 2);
        assert_eq!(
            frame.occupants(),
            vec![
                (Occupant::Key(FrameKey::Receiver), 0),
                (Occupant::Temp(TempRole::CaughtException), 1),
                (Occupant::Key(FrameKey::Value(1)), 2),
            ]
        );
    }

    #[test]
    fn leave_pops_the_newest_entry_with_that_key() {
        let mut frame = FrameMap::default();
        frame.enter(FrameKey::Value(7), Ty::Int);
        frame.enter(FrameKey::Value(7), Ty::Int);
        frame.leave(FrameKey::Value(7));
        assert_eq!(
            frame.occupants(),
            vec![(Occupant::Key(FrameKey::Value(7)), 0)]
        );
    }

    #[test]
    fn a_leave_out_of_stack_order_still_removes_only_that_entry() {
        let mut frame = FrameMap::default();
        let first = frame.enter_temp(TempRole::OperandSpill, Ty::Int);
        let second = frame.enter_temp(TempRole::OperandSpill, Ty::Int);
        frame.leave_temp(first);
        assert_eq!(
            frame.occupants(),
            vec![(Occupant::Temp(TempRole::OperandSpill), 1)]
        );
        frame.leave_temp(second);
        assert!(frame.occupants().is_empty());
        assert_eq!(frame.size(), 1);
    }

    #[test]
    fn a_block_leaves_its_keyed_locals_and_keeps_live_temporaries() {
        let mut frame = FrameMap::default();
        frame.enter(FrameKey::Value(0), Ty::Int);
        let block = frame.mark();
        frame.enter(FrameKey::Value(1), Ty::Int);
        let temp = frame.enter_temp(TempRole::TryResult, Ty::Int);
        frame.enter(FrameKey::Value(2), Ty::Long);
        frame.leave_block(block);
        assert_eq!(
            frame.occupants(),
            vec![
                (Occupant::Key(FrameKey::Value(0)), 0),
                (Occupant::Temp(TempRole::TryResult), 2),
            ]
        );
        frame.leave_temp(temp);
        assert_eq!(frame.occupants().len(), 1);
    }

    #[test]
    fn a_mark_survives_an_earlier_entry_leaving_out_of_order() {
        let mut frame = FrameMap::default();
        let spill = frame.enter_temp(TempRole::OperandSpill, Ty::Int);
        let block = frame.mark();
        frame.enter(FrameKey::Value(3), Ty::Int);
        frame.leave_temp(spill);
        frame.leave_block(block);
        assert!(frame.occupants().is_empty());
    }

    #[test]
    fn drop_to_releases_everything_since_the_mark_without_moving_the_cursor() {
        let mut frame = FrameMap::default();
        frame.enter(FrameKey::Receiver, Ty::obj("A"));
        let call = frame.mark();
        let _capture = frame.enter_temp(TempRole::LambdaCapture, Ty::obj("B"));
        frame.enter(FrameKey::Value(4), Ty::Int);
        frame.drop_to(call);
        assert_eq!(
            frame.occupants(),
            vec![(Occupant::Key(FrameKey::Receiver), 0)]
        );
        assert_eq!(frame.size(), 3);
    }

    #[test]
    fn rewind_lays_the_next_copy_out_from_the_same_base() {
        let mut frame = FrameMap::default();
        frame.enter(FrameKey::Value(0), Ty::Int);
        let copies = frame.mark();
        let first = frame.enter(FrameKey::Value(1), Ty::Long);
        frame.rewind_to(copies);
        assert!(frame.occupants().len() == 1 && frame.size() == 1);
        assert_eq!(frame.enter(FrameKey::Value(1), Ty::Long), first);
        assert_eq!(frame.max(), 3);
    }

    #[test]
    fn reserve_through_only_raises() {
        let mut frame = FrameMap::default();
        frame.enter(FrameKey::Value(0), Ty::Int);
        frame.reserve_through(5);
        frame.reserve_through(3);
        assert_eq!((frame.size(), frame.max()), (5, 5));
        assert_eq!(frame.enter(FrameKey::Value(1), Ty::Int), 5);
    }
}
