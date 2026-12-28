//! Objects a suspend function holds across a suspension, stored in its own machine instance.
//!
//! The machine object of a `suspend fun` is allocated once per call whatever the body does, and
//! it already holds every local of the body in its fields. A construction that initializes one of
//! those fields, and whose object nothing but the body's field accesses and calls that cannot
//! keep it ever reaches, needs no allocation of its own: its bytes are appended to the machine
//! instance, and the field holds the address of that header. A pointer into the frame on the
//! stack would not survive a suspension; a region of the machine does, and the collector traces
//! it as a part of the machine, because the machine's reference offsets list the object's own.
//!
//! The decision is the one `frame_objects` makes for a local of an ordinary function, read off the
//! machine's field instead of a local: the field has one store, that store builds the object, and
//! every other use is one `use_cannot_keep` accepts. The object keeps its identity, because the
//! collector does not move objects, and nothing needs undoing when the coroutine throws or is
//! cancelled: the object is plain memory of a frame that is dropped as a whole.

use super::frame_objects::{
    frame_class, is_element_access, is_iterator_type, is_member_receiver, use_cannot_keep,
    Placement,
};
use super::lists::{FRAME_ITERATOR_LIST_OFFSET, FRAME_ITERATOR_SIZE};
use super::*;
use krusty::fx_hash::{HashMap, HashSet};
use krusty::ir::{ClassId, ExprId};

/// The bytes a machine keeps for one construction or call, and the offsets in them the collector
/// traces.
struct Region {
    size: u32,
    references: Vec<u32>,
}

impl FileLowering<'_> {
    /// Append the objects each machine of this file can hold in itself to its layout. Runs before a
    /// class is declared or a machine allocated: a machine's instance size and traced offsets
    /// include the objects it holds.
    pub(super) fn embed_machine_objects(&mut self) {
        let mut plans = Vec::new();
        for class in 0..self.ir.classes.len() as ClassId {
            let objects = self.machine_objects(class);
            if !objects.is_empty() {
                plans.push((class, objects));
            }
        }
        for (class, objects) in plans {
            let layout = &mut self.model.layouts[class as usize];
            for (construction, Region { size, references }) in objects {
                let offset = layout.instance_size.next_multiple_of(8);
                layout.instance_size = offset + size;
                layout
                    .reference_offsets
                    .extend(references.iter().map(|reference| offset + reference));
                layout.embedded.push(model::EmbeddedObject {
                    construction,
                    offset,
                });
            }
        }
    }

    /// The constructions in `machine`'s `invokeSuspend` whose object it can hold, each with the
    /// class it builds. Empty for a class that is not the machine of a suspend function.
    fn machine_objects(&self, machine: ClassId) -> Vec<(ExprId, Region)> {
        let ir = self.ir;
        let declaration = &ir.classes[machine as usize];
        if !declaration.is_compiler_generated
            || !matches!(
                declaration.enclosure,
                Some(krusty::ir::IrEnclosure::Function(_))
            )
        {
            return Vec::new();
        }
        let named = |name: &str| {
            declaration
                .methods
                .iter()
                .copied()
                .find(|&method| ir.functions[method as usize].name == name)
        };
        // A machine a restartable suspend lambda copies would copy the address of the original's
        // region with its fields.
        if named("create").is_some() {
            return Vec::new();
        }
        let Some(body) = named("invokeSuspend").and_then(|run| ir.functions[run as usize].body)
        else {
            return Vec::new();
        };
        let is_this = |receiver: ExprId| matches!(ir.expr(receiver), IrExpr::GetValue(0));

        let mut stores: HashMap<u32, Vec<ExprId>> = HashMap::default();
        let mut reads: HashMap<u32, Vec<(ExprId, ExprId)>> = HashMap::default();
        let mut pending = vec![body];
        let mut seen = HashSet::default();
        while let Some(parent) = pending.pop() {
            if !seen.insert(parent) {
                continue;
            }
            if let IrExpr::SetField {
                receiver,
                class,
                index,
                value,
            } = ir.expr(parent)
            {
                if *class == machine && is_this(*receiver) {
                    stores.entry(*index).or_default().push(*value);
                }
            }
            krusty::ir::for_each_child(&ir.exprs, parent, &mut |child| {
                if let IrExpr::GetField {
                    receiver,
                    class,
                    index,
                } = ir.expr(child)
                {
                    if *class == machine && is_this(*receiver) {
                        reads.entry(*index).or_default().push((child, parent));
                    }
                }
                pending.push(child);
            });
        }

        let mut found = Vec::new();
        for (field, values) in &stores {
            let [construction] = values[..] else {
                continue;
            };
            // A captured `var`'s cell that no closure took: only its element is read or written.
            if let IrExpr::RefNew { elem, .. } = ir.expr(construction) {
                let element_only = reads.get(field).is_none_or(|uses| {
                    uses.iter()
                        .all(|&(read, reader)| is_element_access(ir, reader, read))
                });
                if element_only {
                    let (_, size, references) = super::functions::layout(self.values, &[*elem]);
                    found.push((construction, Region { size, references }));
                }
                continue;
            }
            if let Some(inner) = frame_class(self, construction) {
                let kept = reads.get(field).is_none_or(|uses| {
                    uses.iter()
                        .all(|&(read, reader)| use_cannot_keep(ir, reader, read, inner, true))
                });
                if kept {
                    let layout = self.model.layout(inner);
                    found.push((
                        construction,
                        Region {
                            size: layout.instance_size,
                            references: layout.reference_offsets.clone(),
                        },
                    ));
                }
            }
            // A `for` loop's iterator, held in a field of the machine: built in place by the
            // runtime when its list answers, and only ever the receiver of a member call.
            let initializer = match ir.expr(construction) {
                IrExpr::NotNullAssert { operand, .. } => *operand,
                _ => construction,
            };
            let iterator_typed = declaration
                .fields
                .get(*field as usize)
                .is_some_and(|declared| is_iterator_type(&declared.ty));
            let receiver_only = reads.get(field).is_some_and(|uses| {
                uses.iter()
                    .all(|&(read, reader)| is_member_receiver(ir, reader, read))
            });
            if matches!(ir.expr(initializer), IrExpr::Call { .. })
                && iterator_typed
                && receiver_only
            {
                found.push((
                    initializer,
                    Region {
                        size: FRAME_ITERATOR_SIZE,
                        references: vec![FRAME_ITERATOR_LIST_OFFSET],
                    },
                ));
            }
        }
        found.sort_unstable_by_key(|(construction, _)| *construction);
        found
    }
}

impl BodyLowering<'_, '_, '_> {
    /// Where the construction `id` puts its object.
    pub(super) fn placement(&self, id: ExprId) -> Placement {
        if let Some(&local) = self.frame_objects.get(&id) {
            Placement::Frame { local }
        } else if let Some(offset) = self.embedded_machine_object(id) {
            Placement::Machine { offset }
        } else if self.stack_objects.contains(&id) {
            Placement::Stack
        } else {
            Placement::Heap
        }
    }

    /// The offset in the machine instance of the object `construction` builds there, when this
    /// body is the machine's.
    pub(super) fn embedded_machine_object(&self, construction: ExprId) -> Option<u32> {
        let krusty::ir::IrEnclosure::Function(function) = self.scope else {
            return None;
        };
        let owner = self.file.ir.functions[function as usize].dispatch_receiver?;
        let owner = self.file.ir.class_id_by_name(owner)?;
        self.file
            .model
            .layout(owner)
            .embedded
            .iter()
            .find(|embedded| embedded.construction == construction)
            .map(|embedded| embedded.offset)
    }

    /// The object at `offset` in the machine this body runs on: zeroed, and stamped with its type
    /// as `kt_gc_allocate` stamps a heap object. A construction run again by a loop gets the same
    /// region, which is safe because nothing outside the machine's own field refers to the
    /// previous object.
    pub(super) fn embedded_object(
        &mut self,
        descriptor: DataId,
        size: u32,
        offset: u32,
    ) -> Result<Value, Unsupported> {
        let object = self.machine_region(offset)?;
        let zero = self.builder.ins().iconst(types::I64, 0);
        for at in (8..size.max(8).next_multiple_of(8)).step_by(8) {
            self.builder.ins().store(trusted(), zero, object, at as i32);
        }
        let header = self.data_address(descriptor);
        self.builder.ins().store(trusted(), header, object, 0);
        Ok(object)
    }

    /// The address `offset` bytes into the machine instance this body runs on.
    pub(super) fn machine_region(&mut self, offset: u32) -> Result<Value, Unsupported> {
        let Some(&(variable, _)) = self.values.get(&0) else {
            return Err("a machine region outside its machine".into());
        };
        let machine = self.builder.use_var(variable);
        Ok(self.builder.ins().iadd_imm_s(machine, i64::from(offset)))
    }
}
