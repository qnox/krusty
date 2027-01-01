//! Calls into the runtime, and the reads of a list taken in place of one.
//!
//! A `for` over a list asks its iterator `hasNext()` and `next()` once per element, and an indexed
//! loop asks the list for its size and its elements. Where the list is one of the runtime's that
//! holds its own storage, or the iterator one over such a list, the answer is a few loads and
//! compares, so the call site does them itself. The runtime is still called for every other
//! receiver, and for everything a read can raise: a list changed during the walk, an index outside
//! the list, an element that is not what the site reads. A site writes an iterator only once it
//! knows none of those apply, so the runtime always starts from the iterator as it was.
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

/// The runtime entry points a site answers itself. An `Int` entry reads an element as a number not
/// boxed.
#[derive(Clone, Copy)]
enum InPlace {
    HasNext,
    Next { int: bool },
    Size,
    Get { int: bool },
}

impl InPlace {
    fn of(symbol: &str) -> Option<Self> {
        Some(match symbol {
            "kt_iterator_has_next" => Self::HasNext,
            "kt_iterator_next" => Self::Next { int: false },
            "kt_iterator_next_int" => Self::Next { int: true },
            "kt_list_size" | "kt_collection_size" => Self::Size,
            "kt_list_get" => Self::Get { int: false },
            "kt_list_get_int" => Self::Get { int: true },
            _ => return None,
        })
    }
}

/// The blocks a read leaves by: `slow` calls the runtime, `done` receives the answer either way.
#[derive(Clone, Copy)]
struct Exits {
    slow: Block,
    done: Block,
}

/// A read's cursor or index, and for a walk the modification count of the list when it began.
#[derive(Clone, Copy)]
struct Position {
    at: Value,
    began: Option<Value>,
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
        match InPlace::of(symbol) {
            Some(read) => self
                .read_in_place(read, symbol, params, ret, arguments)
                .map(Some),
            None => self.imported_call(symbol, params, ret, arguments),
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

    fn read_in_place(
        &mut self,
        read: InPlace,
        symbol: &str,
        params: &[Ty],
        ret: Ty,
        arguments: &[Value],
    ) -> Result<Value, Unsupported> {
        let answer = self
            .carrier(ret)
            .clif()
            .expect("a list's read answers a value");
        let exits = Exits {
            slow: self.builder.create_block(),
            done: self.builder.create_block(),
        };
        self.builder.set_cold_block(exits.slow);
        self.builder.append_block_param(exits.done, answer);

        let receiver = arguments[0];
        let null = self.is_null(receiver);
        let present = self.builder.ins().bxor_imm_u(null, 1);
        self.step_requires(present, exits.slow);
        match read {
            InPlace::HasNext => {
                self.require_list_iterator(receiver, exits)?;
                self.list_has_next(receiver, exits)?;
            }
            InPlace::Next { int } => {
                self.require_list_iterator(receiver, exits)?;
                self.list_next(int, receiver, exits)?;
            }
            InPlace::Size => {
                let size_known = |body: &mut Self, size: Value| {
                    body.builder.ins().jump(exits.done, &[size.into()]);
                };
                self.list_size(receiver, exits.slow, size_known)?;
            }
            InPlace::Get { int } => self.list_get(int, receiver, arguments[1], exits)?,
        }

        self.continue_in(exits.slow);
        let called = self
            .imported_call(symbol, params, ret, arguments)?
            .expect("a list's read answers a value");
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

    /// Hand `known` the size of a list that holds its own storage. A view of a list, and any other
    /// collection, asks the runtime.
    fn list_size(
        &mut self,
        list: Value,
        slow: Block,
        known: impl Fn(&mut Self, Value),
    ) -> Result<(), Unsupported> {
        let class = self.step_load(types::I64, list, 0);
        let growable = self.builder.create_block();
        let other = self.builder.create_block();
        let is_growable = self.is_exactly(class, "kt_type_mutable_list")?;
        self.builder
            .ins()
            .brif(is_growable, growable, &[], other, &[]);

        self.continue_in(growable);
        let size = self.step_load(types::I32, list, LIST_SIZE);
        known(self, size);

        self.continue_in(other);
        let is_read_only = self.is_exactly(class, "kt_type_list")?;
        self.step_requires(is_read_only, slow);
        let elements = self.step_load(types::I64, list, LIST_ELEMENTS);
        let length = self.step_load(types::I32, elements, ARRAY_LENGTH);
        known(self, length);
        Ok(())
    }

    /// `cursor < size`, as `kt_list_iterator_has_next` answers it.
    fn list_has_next(&mut self, iterator: Value, exits: Exits) -> Result<(), Unsupported> {
        let list = self.step_load(types::I64, iterator, ITERATOR_LIST);
        self.list_size(list, exits.slow, |body, size| {
            let at = body.step_load(types::I32, iterator, ITERATOR_AT);
            let more = body.builder.ins().icmp(IntCC::SignedLessThan, at, size);
            body.builder.ins().jump(exits.done, &[more.into()]);
        })
    }

    /// The element at the cursor of an unchanged list, with the cursor moved past it.
    fn list_next(&mut self, int: bool, iterator: Value, exits: Exits) -> Result<(), Unsupported> {
        let list = self.step_load(types::I64, iterator, ITERATOR_LIST);
        let position = Position {
            at: self.step_load(types::I32, iterator, ITERATOR_AT),
            began: Some(self.step_load(types::I32, iterator, ITERATOR_MODIFICATIONS)),
        };
        self.element_of(int, list, position, exits.slow, |body, element| {
            body.builder
                .ins()
                .store(trusted(), position.at, iterator, ITERATOR_LAST);
            let next = body.builder.ins().iadd_imm_s(position.at, 1);
            body.builder
                .ins()
                .store(trusted(), next, iterator, ITERATOR_AT);
            body.builder.ins().jump(exits.done, &[element.into()]);
        })
    }

    fn list_get(
        &mut self,
        int: bool,
        list: Value,
        index: Value,
        exits: Exits,
    ) -> Result<(), Unsupported> {
        let position = Position {
            at: index,
            began: None,
        };
        self.element_of(int, list, position, exits.slow, |body, element| {
            body.builder.ins().jump(exits.done, &[element.into()]);
        })
    }

    /// Hand `found` the element at `position` of a list that holds its own storage, as a reference
    /// or, for an `int` read, as the number. A position outside the list, and for a walk a list
    /// changed since it began, goes to `slow`.
    fn element_of(
        &mut self,
        int: bool,
        list: Value,
        position: Position,
        slow: Block,
        found: impl Fn(&mut Self, Value),
    ) -> Result<(), Unsupported> {
        let Position { at, began } = position;
        let class = self.step_load(types::I64, list, 0);
        let growable = self.builder.create_block();
        let other = self.builder.create_block();
        // Both shapes meet here with the storage array, the position known to be inside the list.
        let read = self.builder.create_block();
        self.builder.append_block_param(read, types::I64);
        let is_growable = self.is_exactly(class, "kt_type_mutable_list")?;
        self.builder
            .ins()
            .brif(is_growable, growable, &[], other, &[]);

        self.continue_in(growable);
        if let Some(began) = began {
            let now = self.step_load(types::I32, list, LIST_MODIFICATIONS);
            let unchanged = self.builder.ins().icmp(IntCC::Equal, now, began);
            self.step_requires(unchanged, slow);
        }
        let size = self.step_load(types::I32, list, LIST_SIZE);
        // Unsigned, so that a negative position is outside the list too.
        let inside = self.builder.ins().icmp(IntCC::UnsignedLessThan, at, size);
        self.step_requires(inside, slow);
        let elements = self.step_load(types::I64, list, LIST_ELEMENTS);
        self.builder.ins().jump(read, &[elements.into()]);

        self.continue_in(other);
        let is_read_only = self.is_exactly(class, "kt_type_list")?;
        self.step_requires(is_read_only, slow);
        if let Some(began) = began {
            let unchanged = self.builder.ins().icmp_imm_s(IntCC::Equal, began, 0);
            self.step_requires(unchanged, slow);
        }
        let elements = self.step_load(types::I64, list, LIST_ELEMENTS);
        let length = self.step_load(types::I32, elements, ARRAY_LENGTH);
        let inside = self.builder.ins().icmp(IntCC::UnsignedLessThan, at, length);
        self.step_requires(inside, slow);
        self.builder.ins().jump(read, &[elements.into()]);

        self.continue_in(read);
        let elements = self.builder.block_params(read)[0];
        if int {
            return self.int_element(elements, at, slow, found);
        }
        let kind = self.step_load(types::I64, elements, 0);
        let references = self.is_exactly(kind, "kt_type_array")?;
        self.step_requires(references, slow);
        let element = self.element_at(types::I64, elements, at, 3);
        found(self, element);
        Ok(())
    }

    /// An `Int` element, from whichever storage the list has: the number itself, or a box of one.
    fn int_element(
        &mut self,
        elements: Value,
        at: Value,
        slow: Block,
        found: impl Fn(&mut Self, Value),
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
        found(self, number);

        self.continue_in(boxes);
        let references = self.is_exactly(kind, "kt_type_array")?;
        self.step_requires(references, slow);
        let element = self.element_at(types::I64, elements, at, 3);
        let null = self.is_null(element);
        let present = self.builder.ins().bxor_imm_u(null, 1);
        self.step_requires(present, slow);
        let class = self.step_load(types::I64, element, 0);
        let boxed = self.is_exactly(class, "kt_type_int")?;
        self.step_requires(boxed, slow);
        let number = self.step_load(types::I32, element, BOXED_INT);
        found(self, number);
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
}
