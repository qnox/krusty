//! Calls into the runtime, and the step of a list's iterator taken in place of one.
//!
//! A `for` over a list asks its iterator `hasNext()` and `next()` once per element. Where the
//! iterator is one of the runtime's list iterators the answer is a few loads and compares, so the
//! call site does them itself. The runtime is still called for every other iterator, and for
//! everything a step can raise: a list changed during the walk, a cursor outside the list, an
//! element that is not what the site reads. The site writes the iterator only once it knows none
//! of those apply, so the runtime always starts from the iterator as it was.
//!
//! The offsets and the descriptors read here are those of `runtime/krusty_collections.c`, which
//! asserts the offsets.

use super::objects::ktype;
use super::*;

/// The runtime's `kt_list_iterator_types`, and how many descriptors it holds.
const ITERATOR_TYPES: &str = "kt_list_iterator_types";
const ITERATOR_TYPE_COUNT: usize = 4;

/// `KListIterator`: the list walked, the cursor, the list's modification count when the walk
/// began, and the index the last step answered.
const ITERATOR_LIST: i32 = 8;
const ITERATOR_AT: i32 = 16;
const ITERATOR_MODIFICATIONS: i32 = 20;
const ITERATOR_LAST: i32 = 24;
/// `KList` and `KMutableList`: the storage array, and the growable list's size and count.
const LIST_ELEMENTS: i32 = 8;
const LIST_SIZE: i32 = 16;
const LIST_MODIFICATIONS: i32 = 20;
/// `KArray`: the length and the first element.
const ARRAY_LENGTH: i32 = 8;
const ARRAY_ELEMENTS: i64 = 16;
/// A boxed `Int`'s value.
const BOXED_INT: i32 = 8;

/// The runtime entry points a list iterator's step answers.
#[derive(Clone, Copy)]
enum Step {
    HasNext,
    /// `next()` answering a reference.
    Next,
    /// `next()` answering an `Int` not boxed.
    NextInt,
}

impl Step {
    fn of(symbol: &str) -> Option<Self> {
        Some(match symbol {
            "kt_iterator_has_next" => Self::HasNext,
            "kt_iterator_next" => Self::Next,
            "kt_iterator_next_int" => Self::NextInt,
            _ => return None,
        })
    }
}

/// The blocks a step leaves by: `slow` calls the runtime, `done` receives the answer either way.
#[derive(Clone, Copy)]
struct Exits {
    slow: Block,
    done: Block,
}

impl BodyLowering<'_, '_, '_> {
    /// Call a runtime function by symbol.
    pub(super) fn runtime_call(
        &mut self,
        symbol: &str,
        params: &[Ty],
        ret: Ty,
        arguments: &[Value],
    ) -> Result<Option<Value>, Unsupported> {
        match (Step::of(symbol), arguments) {
            (Some(step), &[iterator]) => self
                .list_iterator_step(step, symbol, params, ret, iterator)
                .map(Some),
            _ => self.imported_call(symbol, params, ret, arguments),
        }
    }

    fn imported_call(
        &mut self,
        symbol: &str,
        params: &[Ty],
        ret: Ty,
        arguments: &[Value],
    ) -> Result<Option<Value>, Unsupported> {
        let id = self.file.import(symbol, params, ret)?;
        let func_ref = self.func_ref(id);
        let call = self.emit_call(func_ref, arguments)?;
        Ok(self.builder.inst_results(call).first().copied())
    }

    fn list_iterator_step(
        &mut self,
        step: Step,
        symbol: &str,
        params: &[Ty],
        ret: Ty,
        iterator: Value,
    ) -> Result<Value, Unsupported> {
        let answer = self
            .carrier(ret)
            .clif()
            .expect("an iterator's step answers a value");
        let exits = Exits {
            slow: self.builder.create_block(),
            done: self.builder.create_block(),
        };
        self.builder.set_cold_block(exits.slow);
        self.builder.append_block_param(exits.done, answer);

        self.require_list_iterator(iterator, exits)?;
        match step {
            Step::HasNext => self.list_has_next(iterator, exits)?,
            Step::Next => self.list_next(false, iterator, exits)?,
            Step::NextInt => self.list_next(true, iterator, exits)?,
        }

        self.continue_in(exits.slow);
        let called = self
            .imported_call(symbol, params, ret, &[iterator])?
            .expect("an iterator's step answers a value");
        self.builder.ins().jump(exits.done, &[called.into()]);
        self.continue_in(exits.done);
        Ok(self.builder.block_params(exits.done)[0])
    }

    /// Continue where `condition` holds and leave for the runtime where it does not.
    fn step_requires(&mut self, condition: Value, slow: Block) {
        let holds = self.builder.create_block();
        self.builder.ins().brif(condition, holds, &[], slow, &[]);
        self.continue_in(holds);
    }

    fn step_load(&mut self, ty: Type, object: Value, offset: i32) -> Value {
        self.builder.ins().load(ty, trusted(), object, offset)
    }

    fn runtime_type(&mut self, symbol: &str) -> Result<Value, Unsupported> {
        let data = self.file.import_data(symbol)?;
        Ok(self.data_address(data))
    }

    /// Whether `object`'s class is the runtime descriptor `symbol`.
    fn is_exactly(&mut self, class: Value, symbol: &str) -> Result<Value, Unsupported> {
        let expected = self.runtime_type(symbol)?;
        Ok(self.builder.ins().icmp(IntCC::Equal, class, expected))
    }

    fn require_list_iterator(&mut self, iterator: Value, exits: Exits) -> Result<(), Unsupported> {
        let null = self.is_null(iterator);
        let present = self.builder.ins().bxor_imm_u(null, 1);
        self.step_requires(present, exits.slow);
        let class = self.step_load(types::I64, iterator, 0);
        let first = self.runtime_type(ITERATOR_TYPES)?;
        let offset = self.builder.ins().isub(class, first);
        let span = (ITERATOR_TYPE_COUNT * ktype::SIZE) as i64;
        let span = self.builder.ins().iconst(types::I64, span);
        let listed = self
            .builder
            .ins()
            .icmp(IntCC::UnsignedLessThan, offset, span);
        self.step_requires(listed, exits.slow);
        Ok(())
    }

    /// `cursor < size` for a list that holds its own storage, as `kt_list_iterator_has_next`
    /// answers it. A view of a list asks the runtime.
    fn list_has_next(&mut self, iterator: Value, exits: Exits) -> Result<(), Unsupported> {
        let list = self.step_load(types::I64, iterator, ITERATOR_LIST);
        let class = self.step_load(types::I64, list, 0);
        let growable = self.builder.create_block();
        let other = self.builder.create_block();
        let is_growable = self.is_exactly(class, "kt_type_mutable_list")?;
        self.builder
            .ins()
            .brif(is_growable, growable, &[], other, &[]);

        self.continue_in(growable);
        let size = self.step_load(types::I32, list, LIST_SIZE);
        self.answer_has_next(iterator, size, exits.done);

        self.continue_in(other);
        let is_read_only = self.is_exactly(class, "kt_type_list")?;
        self.step_requires(is_read_only, exits.slow);
        let elements = self.step_load(types::I64, list, LIST_ELEMENTS);
        let length = self.step_load(types::I32, elements, ARRAY_LENGTH);
        self.answer_has_next(iterator, length, exits.done);
        Ok(())
    }

    fn answer_has_next(&mut self, iterator: Value, size: Value, done: Block) {
        let at = self.step_load(types::I32, iterator, ITERATOR_AT);
        let more = self.builder.ins().icmp(IntCC::SignedLessThan, at, size);
        self.builder.ins().jump(done, &[more.into()]);
    }

    /// The element at the cursor of an unchanged list, with the cursor moved past it.
    fn list_next(
        &mut self,
        as_int: bool,
        iterator: Value,
        exits: Exits,
    ) -> Result<(), Unsupported> {
        let list = self.step_load(types::I64, iterator, ITERATOR_LIST);
        let class = self.step_load(types::I64, list, 0);
        let at = self.step_load(types::I32, iterator, ITERATOR_AT);
        let began = self.step_load(types::I32, iterator, ITERATOR_MODIFICATIONS);
        let growable = self.builder.create_block();
        let other = self.builder.create_block();
        // Both shapes meet here with the storage array, the cursor known to be inside the list.
        let read = self.builder.create_block();
        self.builder.append_block_param(read, types::I64);
        let is_growable = self.is_exactly(class, "kt_type_mutable_list")?;
        self.builder
            .ins()
            .brif(is_growable, growable, &[], other, &[]);

        self.continue_in(growable);
        let now = self.step_load(types::I32, list, LIST_MODIFICATIONS);
        let unchanged = self.builder.ins().icmp(IntCC::Equal, now, began);
        self.step_requires(unchanged, exits.slow);
        let size = self.step_load(types::I32, list, LIST_SIZE);
        // Unsigned, so that a negative cursor is outside the list too.
        let inside = self.builder.ins().icmp(IntCC::UnsignedLessThan, at, size);
        self.step_requires(inside, exits.slow);
        let elements = self.step_load(types::I64, list, LIST_ELEMENTS);
        self.builder.ins().jump(read, &[elements.into()]);

        self.continue_in(other);
        let is_read_only = self.is_exactly(class, "kt_type_list")?;
        self.step_requires(is_read_only, exits.slow);
        let unchanged = self.builder.ins().icmp_imm_s(IntCC::Equal, began, 0);
        self.step_requires(unchanged, exits.slow);
        let elements = self.step_load(types::I64, list, LIST_ELEMENTS);
        let length = self.step_load(types::I32, elements, ARRAY_LENGTH);
        let inside = self.builder.ins().icmp(IntCC::UnsignedLessThan, at, length);
        self.step_requires(inside, exits.slow);
        self.builder.ins().jump(read, &[elements.into()]);

        self.continue_in(read);
        let elements = self.builder.block_params(read)[0];
        if as_int {
            return self.read_int_element(iterator, elements, at, exits);
        }
        let kind = self.step_load(types::I64, elements, 0);
        let references = self.is_exactly(kind, "kt_type_array")?;
        self.step_requires(references, exits.slow);
        let element = self.element_at(types::I64, elements, at, 3);
        self.commit_step(iterator, at, element, exits.done);
        Ok(())
    }

    /// An `Int` element, from whichever storage the list has: the number itself, or a box of one.
    fn read_int_element(
        &mut self,
        iterator: Value,
        elements: Value,
        at: Value,
        exits: Exits,
    ) -> Result<(), Unsupported> {
        let kind = self.step_load(types::I64, elements, 0);
        let numbers = self.builder.create_block();
        let boxes = self.builder.create_block();
        let are_numbers = self.is_exactly(kind, "kt_type_int_array")?;
        self.builder
            .ins()
            .brif(are_numbers, numbers, &[], boxes, &[]);

        self.continue_in(numbers);
        let number = self.element_at(types::I32, elements, at, 2);
        self.commit_step(iterator, at, number, exits.done);

        self.continue_in(boxes);
        let references = self.is_exactly(kind, "kt_type_array")?;
        self.step_requires(references, exits.slow);
        let element = self.element_at(types::I64, elements, at, 3);
        let null = self.is_null(element);
        let present = self.builder.ins().bxor_imm_u(null, 1);
        self.step_requires(present, exits.slow);
        let class = self.step_load(types::I64, element, 0);
        let boxed = self.is_exactly(class, "kt_type_int")?;
        self.step_requires(boxed, exits.slow);
        let number = self.step_load(types::I32, element, BOXED_INT);
        self.commit_step(iterator, at, number, exits.done);
        Ok(())
    }

    /// The element `at` an index already proven inside `elements`, `1 << shift` bytes wide.
    fn element_at(&mut self, ty: Type, elements: Value, at: Value, shift: i64) -> Value {
        let index = self.builder.ins().uextend(types::I64, at);
        let offset = self.builder.ins().ishl_imm_u(index, shift);
        let offset = self.builder.ins().iadd_imm_s(offset, ARRAY_ELEMENTS);
        let address = self.builder.ins().iadd(elements, offset);
        self.step_load(ty, address, 0)
    }

    /// Move the cursor past `at`, remember it for `set`, and answer `value`.
    fn commit_step(&mut self, iterator: Value, at: Value, value: Value, done: Block) {
        self.builder
            .ins()
            .store(trusted(), at, iterator, ITERATOR_LAST);
        let next = self.builder.ins().iadd_imm_s(at, 1);
        self.builder
            .ins()
            .store(trusted(), next, iterator, ITERATOR_AT);
        self.builder.ins().jump(done, &[value.into()]);
    }
}
