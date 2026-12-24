//! The module-owned Kotlin exception tag and base Throwable storage.
//!
//! A throw transports the very same GC reference; no host exception wrapper or replacement Kotlin
//! object crosses a catch boundary. The base carrier extends `$Identified`, the prefix of every
//! object with Kotlin's identity semantics (`super::identity`), so an exception has an identity
//! hash like any other object. Its message, cause and nullable suppression list follow.
//!
//! Each runtime exception class has a dispatch table of its own, whose `toString` renders that
//! class's name (`kotlin.Throwable.toString`). The registry declares a class's struct; the runtime
//! then gives the class its table ([`ExceptionTransport::declared_classes`],
//! [`ExceptionTransport::publish_table`]) before anything constructs it.

use super::encode::{
    Code, CompositeType, FieldType, Function, HeapType, Module, StorageType, SubType, ValType,
};
use super::identity::{IdentityObjects, PREFIX_FIELDS};
use super::objects::{immutable, ObjectRoot, REFERENCE};
use krusty::backend::class_tables::ThrowableMember;
use krusty::fx_hash::HashMap;

mod class_registry;

pub(super) struct ExceptionTransport {
    pub(super) tag: u32,
    structure: u32,
    /// Gives a new object its identity hash.
    allocate_hash: u32,
    capture_stack: Option<u32>,
    classes: class_registry::RuntimeClasses,
    /// The dispatch table global of each declared class, by its struct.
    tables: HashMap<u32, u32>,
    /// The table entries reading the runtime's own `message` and `cause` fields, the defaults of
    /// `kotlin.Throwable`'s two slots, in slot order.
    readers: [u32; 2],
}

impl ExceptionTransport {
    pub(super) fn declare(
        module: &mut Module,
        objects: &ObjectRoot,
        identity: &IdentityObjects,
        string: ValType,
        capture_stack: Option<u32>,
    ) -> Self {
        let tag = module.exception_tag(vec![REFERENCE]);
        let structure = module.subtype(SubType {
            composite: CompositeType::Struct(Self::fields(objects.any_table, string)),
            supertype: Some(objects.identified),
            open: true,
        });
        let readers = [
            (objects.throwable_slot_types[0], MESSAGE_FIELD),
            (objects.throwable_slot_types[1], CAUSE_FIELD),
        ]
        .map(|(ty, field)| {
            let mut code = Code::default();
            code.local_get(0)
                .ref_cast(false, HeapType::Concrete(structure))
                .struct_get(structure, field);
            let function = module.declare();
            module.define(
                function,
                Function {
                    ty,
                    locals: Vec::new(),
                    code,
                },
            );
            function
        });
        Self {
            tag,
            structure,
            allocate_hash: identity.allocate,
            capture_stack,
            classes: class_registry::RuntimeClasses::new(structure, objects.any_table, string),
            tables: HashMap::default(),
            readers,
        }
    }

    /// Call `member` of the throwable on the stack, which `this` holds as well: the entry of its own
    /// table, so a class overriding the accessor answers it. Leaves the member's value.
    pub(super) fn call_member(
        &self,
        code: &mut Code,
        objects: &ObjectRoot,
        this: u32,
        member: ThrowableMember,
    ) {
        let table = objects.exception_table;
        let ty = objects.throwable_slot_types
            [(member.slot() - krusty::backend::class_tables::ANY_SLOTS) as usize];
        code.local_get(this)
            .ref_cast(false, HeapType::Concrete(objects.object))
            .struct_get(objects.object, 0)
            .ref_cast(false, HeapType::Concrete(table))
            .struct_get(table, crate::objects::slot_field(member.slot()))
            .call_ref(ty);
    }

    /// The table entry reading the runtime's own storage of `member`: what a runtime exception
    /// class's table holds, and what a program class not overriding it inherits.
    pub(super) fn reader(&self, member: ThrowableMember) -> u32 {
        self.readers[(member.slot() - krusty::backend::class_tables::ANY_SLOTS) as usize]
    }

    pub(super) const BASE_FIELD_COUNT: usize = 4;

    /// Every runtime exception struct begins with the identity prefix and Throwable storage.
    fn fields(table: u32, string: ValType) -> Vec<FieldType> {
        [
            immutable(ValType::reference(table)),
            immutable(ValType::I32),
        ]
        .into_iter()
        .chain(Self::base_fields(string))
        .collect()
    }

    /// Storage shared by platform exceptions and every user class derived from one.
    pub(super) fn base_fields(string: ValType) -> [FieldType; Self::BASE_FIELD_COUNT] {
        [string, REFERENCE, REFERENCE, string].map(|value| FieldType {
            storage: StorageType::Val(value),
            mutable: true,
        })
    }

    /// Store the `message` and `cause` locals into the exception fields of the `object` local.
    pub(super) fn store_base(&self, code: &mut Code, object: u32, message: u32, cause: u32) {
        code.local_get(object)
            .ref_cast(false, HeapType::Concrete(self.structure))
            .local_get(message)
            .struct_set(self.structure, MESSAGE_FIELD)
            .local_get(object)
            .ref_cast(false, HeapType::Concrete(self.structure))
            .local_get(cause)
            .struct_set(self.structure, CAUSE_FIELD);
        if let Some(capture) = self.capture_stack {
            code.local_get(object)
                .ref_cast(false, HeapType::Concrete(self.structure))
                .call(capture)
                .struct_set(self.structure, STACK_FIELD);
        }
    }

    pub(super) fn ensure_class(
        &mut self,
        module: &mut Module,
        source: &dyn krusty::backend::BackendClassifierSource,
        identity: krusty::types::TypeName,
    ) -> Result<u32, String> {
        self.classes.ensure(module, source, identity)
    }

    /// The classes [`Self::ensure_class`] declared since the last call, each with its struct, to
    /// be given their tables.
    pub(super) fn declared_classes(&mut self) -> Vec<(krusty::types::TypeName, u32)> {
        self.classes.take_declared()
    }

    /// Record `table` as the dispatch table of the class whose struct is `structure`.
    pub(super) fn publish_table(&mut self, structure: u32, table: u32) {
        self.tables.insert(structure, table);
    }

    /// Allocate the authenticated selected subtype with the nullable message already evaluated
    /// into a local, or none, and no cause.
    pub(super) fn construct_class(
        &self,
        code: &mut Code,
        structure: u32,
        message: Option<u32>,
        string: u32,
    ) -> Result<(), String> {
        self.construct(code, structure, message, None, string)
    }

    /// Allocate the authenticated selected subtype with its message and cause, both already
    /// evaluated into locals.
    pub(super) fn construct_class_with_cause(
        &self,
        code: &mut Code,
        structure: u32,
        message: Option<u32>,
        cause: u32,
        string: u32,
    ) -> Result<(), String> {
        self.construct(code, structure, message, Some(cause), string)
    }

    fn construct(
        &self,
        code: &mut Code,
        structure: u32,
        message: Option<u32>,
        cause: Option<u32>,
        string: u32,
    ) -> Result<(), String> {
        let table = self
            .tables
            .get(&structure)
            .ok_or("a runtime exception class constructed before its table")?;
        code.global_get(*table).call(self.allocate_hash);
        Self::push_base_fields(code, string, message, cause, self.capture_stack);
        code.struct_new(structure);
        Ok(())
    }

    pub(super) fn push_base_fields(
        code: &mut Code,
        string: u32,
        message: Option<u32>,
        cause: Option<u32>,
        capture_stack: Option<u32>,
    ) {
        match message {
            Some(message) => code.local_get(message),
            None => code.ref_null(HeapType::Concrete(string)),
        };
        match cause {
            Some(cause) => code.local_get(cause),
            None => code.ref_null(HeapType::Eq),
        };
        code.ref_null(HeapType::Eq);
        match capture_stack {
            Some(capture) => code.call(capture),
            None => code.ref_null(HeapType::Concrete(string)),
        };
    }

    /// The JavaScript trace captured when this object was constructed. WASI has no host frames.
    pub(super) fn stack(&self, code: &mut Code) -> bool {
        if self.capture_stack.is_none() {
            code.drop_();
            return false;
        }
        self.cast_receiver(code);
        code.struct_get(self.structure, STACK_FIELD)
            .ref_as_non_null();
        true
    }

    pub(super) fn message(&self, code: &mut Code) {
        code.ref_cast(false, HeapType::Concrete(self.structure))
            .struct_get(self.structure, MESSAGE_FIELD);
    }

    /// Replace the throwable on the stack with its `cause`.
    pub(super) fn cause(&self, code: &mut Code) {
        code.ref_cast(false, HeapType::Concrete(self.structure))
            .struct_get(self.structure, CAUSE_FIELD);
    }

    pub(super) fn suppressed(&self, code: &mut Code) {
        self.cast_receiver(code);
        code.struct_get(self.structure, SUPPRESSED_FIELD);
    }

    pub(super) fn cast_receiver(&self, code: &mut Code) {
        code.ref_cast(false, HeapType::Concrete(self.structure));
    }

    pub(super) fn store_suppressed(&self, code: &mut Code) {
        code.struct_set(self.structure, SUPPRESSED_FIELD);
    }
}

/// The exception struct fields after the identity prefix.
const MESSAGE_FIELD: u32 = PREFIX_FIELDS;
const CAUSE_FIELD: u32 = PREFIX_FIELDS + 1;
const SUPPRESSED_FIELD: u32 = PREFIX_FIELDS + 2;
const STACK_FIELD: u32 = PREFIX_FIELDS + 3;
