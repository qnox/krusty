//! Declaration-owned field coordinates shared by constructor, member and accessor bodies: the
//! instance fields of a class, and the static storage of a top-level property.

use super::*;
use crate::ir::{ClassId, IrBinOp, IrCheckedOperation};
use crate::libraries::AtomicOperation;
use crate::metadata::klib_ir::tree::{KlibIrArguments, KlibIrMemberAccess};
use crate::metadata::klib_ir::KlibIrSignature;

/// The receivers a property reference's access binds. A slot the producer left empty binds none:
/// a `PROPERTY_REFERENCE_FOR_DELEGATE` reference serializes its receiver slot as absent.
fn bound_receiver_count(access: &KlibIrMemberAccess) -> usize {
    super::calls::arguments(access).iter().flatten().count()
}

#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
enum Access {
    Initializer,
    ValueReadOnly,
    /// A member of an ordinary or file-local class: it reads its receiver's fields and writes the
    /// mutable ones.
    Member,
    /// A lambda inside such a member. It neither reads nor writes a field itself; a property
    /// reference in it may designate one of the member's class fields, on the receiver the
    /// reference binds, for an atomic access the lambda's inline expansion performs.
    Designation,
}

#[derive(Clone, Copy)]
struct Field<'a> {
    symbol: &'a KlibIrSymbol,
    index: u32,
    ty: Ty,
    final_: bool,
}

#[derive(Clone)]
pub(super) struct InstanceStorageFrame<'a> {
    class: ClassId,
    /// The serialized declaration of `class`, which declares every one of `fields`.
    declaring: &'a KlibIrSymbol,
    receiver: Option<Ty>,
    fields: Vec<Field<'a>>,
    /// A member's class properties with a backing field: the property, then that field.
    properties: Vec<(&'a KlibIrSymbol, &'a KlibIrSymbol)>,
    access: Access,
    /// The class an inner class's instance is held by, for designation only: its fields are
    /// the ones a property reference in this body may name beyond the body's own class's.
    enclosing: Option<Box<InstanceStorageFrame<'a>>>,
}

/// The storage of the class enclosing an inner class, as much as a body of the inner class may
/// designate: the class, its serialized declaration, its fields with their types and finality in
/// declaration order, the properties those fields back, and its instance type.
#[derive(Clone)]
pub(in super::super) struct EnclosingStorage<'a> {
    pub(in super::super) class: ClassId,
    pub(in super::super) declaring: &'a KlibIrSymbol,
    pub(in super::super) fields: Vec<(&'a KlibIrSymbol, Ty, bool)>,
    pub(in super::super) properties: Vec<(&'a KlibIrSymbol, &'a KlibIrSymbol)>,
    pub(in super::super) receiver: Ty,
}

impl<'a> EnclosingStorage<'a> {
    /// The storage of `declaration`, the serialized class named `classifier` whose instances have
    /// the type `receiver`, once it is materialized in `ir` with the fields its declaration lists.
    pub(in super::super) fn of(
        ir: &crate::ir::IrFile,
        classifier: crate::types::TypeName,
        declaration: &'a crate::metadata::klib_ir::tree::KlibIrClass,
        receiver: Ty,
    ) -> Option<Self> {
        let class = ir.class_id_by_name(classifier)?;
        let stored = &ir.classes[class as usize].fields;
        let declared = declaration
            .members
            .iter()
            .filter_map(super::super::class_storage::member_field)
            .collect::<Vec<_>>();
        // An enclosing class that is itself inner stores its own outer instance after its fields.
        if declared.len() > stored.len() {
            return None;
        }
        Some(Self {
            class,
            declaring: &declaration.base.symbol,
            fields: declared
                .into_iter()
                .zip(stored)
                .map(|(field, stored)| (&field.base.symbol, stored.ty, stored.is_final()))
                .collect(),
            properties: super::super::class_storage::backed_properties(&declaration.members),
            receiver,
        })
    }
}

impl<'a> InstanceStorageFrame<'a> {
    /// This frame with the storage of the class enclosing its class, which its bodies designate
    /// but neither read nor write.
    pub(super) fn within(mut self, enclosing: Option<EnclosingStorage<'a>>) -> Self {
        self.enclosing = enclosing.map(|enclosing| {
            let mut frame = Self::member(
                enclosing.class,
                enclosing.declaring,
                enclosing.fields,
                enclosing.properties,
                Some(enclosing.receiver),
                false,
            );
            frame.access = Access::Designation;
            Box::new(frame)
        });
        self
    }

    /// The frame, this body's own or an enclosing class's, whose class declares the property
    /// `property` with a backing field, and that field.
    fn declaring_frame(
        &self,
        property: &KlibIrSymbol,
    ) -> Option<(&InstanceStorageFrame<'a>, &'a KlibIrSymbol)> {
        let mut frame = self;
        loop {
            if let Some(&(_, field)) = frame
                .properties
                .iter()
                .find(|(declared, _)| *declared == property)
            {
                return Some((frame, field));
            }
            frame = frame.enclosing.as_deref()?;
        }
    }

    /// The frame of a lambda inside this body: an initializer's storage, or a member's fields
    /// for designation only ([`Access::Designation`]), which a lambda nested in that lambda has
    /// as well.
    pub(super) fn nested(&self) -> Option<Self> {
        match self.access {
            Access::Initializer => Some(self.clone()),
            Access::Member => Some(Self {
                access: Access::Designation,
                ..self.clone()
            }),
            Access::Designation => Some(self.clone()),
            Access::ValueReadOnly => None,
        }
    }

    pub(super) fn initializer(
        class: ClassId,
        plan: &'a super::super::class_initialization::ClassInitialization<'a, 'a>,
    ) -> Self {
        Self {
            class,
            declaring: &plan.header.class.base.symbol,
            receiver: Some(super::super::class_headers::declared_receiver(
                plan.header.contract,
            )),
            fields: plan
                .field_declarations
                .iter()
                .enumerate()
                .map(|(index, field)| Field {
                    symbol: &field.base.symbol,
                    index: u32::try_from(index).expect("a field list fits u32"),
                    ty: plan.storage.fields[index].ty,
                    final_: plan.storage.fields[index].final_,
                })
                .collect(),
            properties: Vec::new(),
            access: Access::Initializer,
            enclosing: None,
        }
    }

    pub(super) fn local_initializer(
        class: ClassId,
        declaring: &'a KlibIrSymbol,
        receiver: Ty,
        fields: &[super::super::same_library_class::LocalStoredField<'a>],
        value: bool,
    ) -> Self {
        // A value class's initialization reads its one field, the value it was constructed from.
        Self::local(
            class,
            declaring,
            receiver,
            fields,
            Vec::new(),
            if value {
                Access::ValueReadOnly
            } else {
                Access::Initializer
            },
        )
    }

    /// A member body of a same-library file-local class, reading its receiver's `fields` and the
    /// `properties` those fields back.
    pub(super) fn local_member(
        class: ClassId,
        declaring: &'a KlibIrSymbol,
        receiver: Ty,
        fields: &[super::super::same_library_class::LocalStoredField<'a>],
        properties: Vec<(&'a KlibIrSymbol, &'a KlibIrSymbol)>,
        value: bool,
    ) -> Self {
        Self::local(
            class,
            declaring,
            receiver,
            fields,
            properties,
            if value {
                Access::ValueReadOnly
            } else {
                Access::Member
            },
        )
    }

    fn local(
        class: ClassId,
        declaring: &'a KlibIrSymbol,
        receiver: Ty,
        fields: &[super::super::same_library_class::LocalStoredField<'a>],
        properties: Vec<(&'a KlibIrSymbol, &'a KlibIrSymbol)>,
        access: Access,
    ) -> Self {
        Self {
            class,
            declaring,
            receiver: Some(receiver),
            fields: fields
                .iter()
                .enumerate()
                .map(|(index, field)| Field {
                    symbol: field.symbol,
                    index: u32::try_from(index).expect("a field list fits u32"),
                    ty: field.ty,
                    final_: field.final_,
                })
                .collect(),
            properties,
            access,
            enclosing: None,
        }
    }

    /// A member body of `class`, the class `declaring` declares, reading its receiver's fields,
    /// each with its declared type and finality, and the `properties` those fields back. A value
    /// class member's one field is its value, which it never writes.
    pub(super) fn member(
        class: ClassId,
        declaring: &'a KlibIrSymbol,
        fields: impl IntoIterator<Item = (&'a KlibIrSymbol, Ty, bool)>,
        properties: Vec<(&'a KlibIrSymbol, &'a KlibIrSymbol)>,
        receiver: Option<Ty>,
        value: bool,
    ) -> Self {
        Self {
            class,
            declaring,
            receiver,
            fields: fields
                .into_iter()
                .enumerate()
                .map(|(index, (symbol, ty, final_))| Field {
                    symbol,
                    index: u32::try_from(index).expect("a field list fits u32"),
                    ty,
                    final_,
                })
                .collect(),
            properties,
            access: if value {
                Access::ValueReadOnly
            } else {
                Access::Member
            },
            enclosing: None,
        }
    }

    /// A member of an object literal, whose fields hold its captured values first and then the
    /// `fields` its properties with storage declare, from `first_index`.
    pub(super) fn object_member(
        class: ClassId,
        declaring: &'a KlibIrSymbol,
        first_index: u32,
        fields: impl IntoIterator<Item = (&'a KlibIrSymbol, Ty, bool)>,
        properties: Vec<(&'a KlibIrSymbol, &'a KlibIrSymbol)>,
        receiver: Ty,
    ) -> Self {
        let mut frame = Self::member(class, declaring, fields, properties, Some(receiver), false);
        for field in &mut frame.fields {
            field.index += first_index;
        }
        frame
    }

    /// The initializer of an object literal: its `init` blocks and property initializers store
    /// the object's own fields, final ones included, as a class's initializer does. It holds the
    /// same fields as [`Self::object_member`].
    pub(super) fn object_initializer(
        class: ClassId,
        declaring: &'a KlibIrSymbol,
        first_index: u32,
        fields: impl IntoIterator<Item = (&'a KlibIrSymbol, Ty, bool)>,
        properties: Vec<(&'a KlibIrSymbol, &'a KlibIrSymbol)>,
        receiver: Ty,
    ) -> Self {
        Self {
            access: Access::Initializer,
            ..Self::object_member(class, declaring, first_index, fields, properties, receiver)
        }
    }

    fn field(&self, symbol: &KlibIrSymbol) -> Lowered<Field<'a>> {
        let mut matches = self.fields.iter().filter(|field| field.symbol == symbol);
        let Some(field) = matches.next().copied() else {
            return Err(mismatch(match self.access {
                Access::Initializer => {
                    "an initializer accesses a field outside its exact declaring class"
                }
                Access::ValueReadOnly => {
                    "a value class member reads a field outside its declaring class"
                }
                Access::Member | Access::Designation => {
                    "a class member accesses a field outside its declaring class"
                }
            }));
        };
        if matches.next().is_some() {
            return Err(mismatch(
                "a class field has an invalid or repeated storage identity",
            ));
        }
        Ok(field)
    }
}

impl<'a> BodyLowering<'a> {
    /// A declaration initializer stores through the same exact field projection as decoded access.
    pub(super) fn initializer_store(
        &mut self,
        symbol: &KlibIrSymbol,
        receiver: ExprId,
        value: KlibIrExprId,
    ) -> Lowered<ExprId> {
        let frame = self
            .instance_storage
            .as_ref()
            .expect("initializer frame is installed");
        if !matches!(frame.access, Access::Initializer) {
            return unsupported("a field write");
        }
        let field = frame.field(symbol)?;
        let (class, receiver_ty) = (
            frame.class,
            frame.receiver.expect("initializer receiver is declared"),
        );
        let receiver = self.typed(receiver, receiver_ty);
        let value = self.operand(value, field.ty)?;
        let store = self.ir.add_expr(IrExpr::SetField {
            receiver,
            class,
            index: field.index,
            value,
        });
        Ok(self.typed(store, Ty::Unit))
    }

    /// A field access, whose super qualifier, when it has one, names the class through which it
    /// reaches the field. Every field the frame stores is its own class's, so a qualifier names
    /// that class; one naming a superclass reaches storage this frame does not own.
    pub(super) fn initialized_field(
        &mut self,
        symbol: &KlibIrSymbol,
        super_qualifier: Option<&KlibIrSymbol>,
        receiver: Option<KlibIrExprId>,
        value: Option<KlibIrExprId>,
        ty: Ty,
    ) -> Lowered<ExprId> {
        if receiver.is_none() {
            if let Some(field) = self.linker.static_field(self.ir, symbol)? {
                return self.static_field(field, value, ty);
            }
        }
        let Some(frame) = self.instance_storage.as_ref() else {
            // A read of a class this unit does not materialize goes through the property's
            // getter, as a source read of the property does.
            if let (None, Some(receiver)) = (value, receiver) {
                if let Some(getter) = self.linker.field_getter(self.function.symbol, symbol) {
                    if let KlibIrSignature::Accessor(accessor) = &getter.signature {
                        let access = KlibIrMemberAccess {
                            symbol: getter.clone(),
                            arguments: KlibIrArguments::Flat(vec![Some(receiver)]),
                            type_arguments: Vec::new(),
                            origin: None,
                        };
                        return self.accessor_call(accessor, &access, ty);
                    }
                }
            }
            return unsupported(if value.is_some() {
                "a field write"
            } else {
                "a field read"
            });
        };
        if super_qualifier.is_some_and(|qualifier| qualifier != frame.declaring) {
            return unsupported(if value.is_some() {
                "a superclass field write"
            } else {
                "a superclass field read"
            });
        }
        if value.is_some() && matches!(frame.access, Access::ValueReadOnly) {
            return unsupported("a field write");
        }
        if value.is_some() && matches!(frame.access, Access::Designation) {
            return unsupported("a field write");
        }
        let field = frame.field(symbol)?;
        if value.is_some() && matches!(frame.access, Access::Member) && field.final_ {
            return Err(mismatch("a class member writes a final field"));
        }
        let (class, declared_receiver, access) = (frame.class, frame.receiver, frame.access);
        // Preserve the value-member boundary's original error order: type before receiver.
        if matches!(access, Access::ValueReadOnly) && ty != field.ty {
            return Err(mismatch(
                "a field read disagrees with its declared storage type",
            ));
        }
        let declared_receiver = declared_receiver.ok_or_else(|| {
            mismatch(match access {
                Access::ValueReadOnly => "a value class member has no receiver",
                Access::Initializer | Access::Member | Access::Designation => {
                    "a class member has no receiver"
                }
            })
        })?;
        let receiver =
            receiver.ok_or_else(|| mismatch("an instance field access has no receiver"))?;
        let receiver = self.operand(receiver, declared_receiver)?;
        let lowered = match value {
            Some(value) => {
                if ty != Ty::Unit {
                    return Err(mismatch("a field store is not typed Unit"));
                }
                let value = self.operand(value, field.ty)?;
                self.ir.add_expr(IrExpr::SetField {
                    receiver,
                    class,
                    index: field.index,
                    value,
                })
            }
            None => {
                if ty != field.ty {
                    return Err(mismatch(
                        "a field read disagrees with its declared storage type",
                    ));
                }
                self.ir.add_expr(IrExpr::GetField {
                    receiver,
                    class,
                    index: field.index,
                })
            }
        };
        Ok(self.typed(lowered, ty))
    }

    /// A read or write of the static storage of a top-level property.
    fn static_field(
        &mut self,
        field: super::StaticField,
        value: Option<KlibIrExprId>,
        ty: Ty,
    ) -> Lowered<ExprId> {
        let lowered = match (field.storage, value) {
            (super::StaticStorage::Local(index), Some(value)) => {
                if ty != Ty::Unit {
                    return Err(mismatch("a field store is not typed Unit"));
                }
                if !field.writable {
                    return Err(mismatch("a body writes a final static field"));
                }
                let value = self.operand(value, field.ty)?;
                self.ir.add_expr(IrExpr::SetStatic { index, value })
            }
            (super::StaticStorage::Local(index), None) => {
                if ty != field.ty {
                    return Err(mismatch(
                        "a field read disagrees with its declared storage type",
                    ));
                }
                self.ir.add_expr(IrExpr::GetStatic(index))
            }
            (super::StaticStorage::External { module, file, slot }, Some(value)) => {
                if ty != Ty::Unit {
                    return Err(mismatch("a field store is not typed Unit"));
                }
                if !field.writable {
                    return Err(mismatch("a body writes a final static field"));
                }
                let value = self.operand(value, field.ty)?;
                self.ir.add_expr(IrExpr::Call {
                    callee: Box::new(crate::ir::Callee::DependencySupportEntry {
                        entry: crate::ir::DependencySupportEntry::StaticWrite {
                            module,
                            file,
                            slot,
                        },
                        params: vec![field.ty],
                        ret: Ty::Unit,
                    }),
                    dispatch_receiver: None,
                    args: vec![value],
                })
            }
            (super::StaticStorage::External { module, file, slot }, None) => {
                if ty != field.ty {
                    return Err(mismatch(
                        "a field read disagrees with its declared storage type",
                    ));
                }
                self.ir.add_expr(IrExpr::Call {
                    callee: Box::new(crate::ir::Callee::DependencySupportEntry {
                        entry: crate::ir::DependencySupportEntry::StaticRead { module, file, slot },
                        params: Vec::new(),
                        ret: field.ty,
                    }),
                    dispatch_receiver: None,
                    args: Vec::new(),
                })
            }
        };
        Ok(self.typed(lowered, ty))
    }

    /// The body of the function that stores a top-level property's initial value: its serialized
    /// initializer, evaluated once by its file's initialization and stored in its static.
    pub(in super::super) fn initialize_static(
        mut self,
        field: super::StaticField,
        initializer: KlibIrExprId,
    ) -> Lowered<ExprId> {
        let value = self.operand(initializer, field.ty)?;
        let store = match field.storage {
            super::StaticStorage::Local(index) => {
                self.ir.add_expr(IrExpr::SetStatic { index, value })
            }
            super::StaticStorage::External { module, file, slot } => {
                self.ir.add_expr(IrExpr::Call {
                    callee: Box::new(crate::ir::Callee::DependencySupportEntry {
                        entry: crate::ir::DependencySupportEntry::StaticWrite {
                            module,
                            file,
                            slot,
                        },
                        params: vec![field.ty],
                        ret: Ty::Unit,
                    }),
                    dispatch_receiver: None,
                    args: vec![value],
                })
            }
        };
        self.ir.set_logical_type(store, Ty::Unit);
        let body = self.ir.add_expr(IrExpr::Block {
            stmts: vec![store],
            value: None,
        });
        self.ir.callable_scopes.insert(body);
        Ok(body)
    }

    /// The target stdlib's atomic access `operation` through a reference to a property of this
    /// member's class: the same access to the property's backing field, on the reference's one
    /// bound receiver. The reference is not a value and its accessor lambdas are not called; the
    /// operands follow, in order, after that receiver. A reference this body does not hold itself
    /// (a lambda's result, in an inline helper) is resolved once inline expansion has replaced it
    /// with the lambda's own reference ([`IrCheckedOperation::AtomicFieldThrough`]).
    pub(super) fn atomic_field(
        &mut self,
        operation: AtomicOperation,
        access: &KlibIrMemberAccess,
        ty: Ty,
    ) -> Lowered<ExprId> {
        let arguments = super::calls::arguments(access);
        let [Some(reference), operands @ ..] = arguments.as_slice() else {
            return Err(mismatch("an atomic field access has no property reference"));
        };
        let reference = self.returned_reference(*reference);
        let operands = operands.iter().copied().collect::<Option<Vec<_>>>();
        let Some(operands) = operands.filter(|operands| operands.len() == operation.operands())
        else {
            return Err(mismatch(
                "an atomic field access has another shape than its declaration's",
            ));
        };
        let reference_ty = self.ty(self.arena.expr(reference), "atomic field reference")?;
        let held = matches!(
            self.arena.expr(reference).kind,
            KlibIrExprKind::RichPropertyReference { .. } | KlibIrExprKind::PropertyReference { .. }
        );
        let reference = if held {
            self.field_designation(self.arena.expr(reference), reference_ty)?
        } else {
            // An inline helper's reference is its lambda's result, typed with the erasure of the
            // function class's result in a KLIB produced before Kotlin 2.4; the access consumes
            // the invoked value itself, at the type its function type declares.
            let lowered = self.operand(reference, reference_ty)?;
            self.without_erasure_coercion(lowered)
        };
        // The field's storage type types every operand; until the reference is resolved, the
        // intrinsic's type argument, the referenced property's type, does.
        let field_ty = match self.ir.expr(reference) {
            IrExpr::Checked(operation) => match &**operation {
                IrCheckedOperation::FieldDesignation { ty, .. } => Some(*ty),
                _ => None,
            },
            _ => None,
        };
        let operand_ty = match (field_ty, access.type_arguments.as_slice()) {
            (Some(field_ty), _) => field_ty,
            (None, &[Some(property)]) => self.semantic(property)?,
            (None, _) => {
                return Err(mismatch(
                    "an atomic field access does not apply its property's type",
                ))
            }
        };
        // Each operand is a value of the intrinsic's parameter, the field's storage type: a value
        // of a subtype, as atomicfu stores a reference into its `Any?` field, crosses into it.
        let operands = operands
            .into_iter()
            .map(|operand| {
                let lowered = self.operand(operand, operand_ty)?;
                Ok(if self.lowered_type(lowered) == operand_ty {
                    lowered
                } else {
                    let coerced = self.coercion(lowered, operand_ty);
                    self.typed(coerced, operand_ty)
                })
            })
            .collect::<Lowered<Vec<_>>>()?;
        let through = self.ir.add_expr(IrExpr::Checked(Box::new(
            IrCheckedOperation::AtomicFieldThrough {
                operation,
                reference,
                operands,
            },
        )));
        let through = self.typed(through, ty);
        if field_ty.is_some() {
            return super::super::atomic_references::resolve(self.ir, through).map(|()| through);
        }
        Ok(through)
    }

    /// `value`, of the type `actual`, as a value of `expected` when it is what an atomic access of
    /// a reference atomic returns: atomicfu stores such an atomic in an `Any?` field and hands
    /// the value an access returns, cast to that `Any?` at most, to the atomic's declared type
    /// without a cast of its own. kotlinc's backends read the reference as it is; the value
    /// crosses with the coercion a generic declaration's boundary places.
    pub(super) fn atomic_reference_read(
        &mut self,
        value: ExprId,
        actual: Ty,
        expected: Ty,
    ) -> Option<ExprId> {
        if actual != Ty::nullable(Ty::obj("kotlin/Any")) || !expected.is_reference() {
            return None;
        }
        let mut read = value;
        loop {
            match self.ir.expr(read) {
                IrExpr::Checked(operation)
                    if matches!(
                        **operation,
                        IrCheckedOperation::AtomicFieldThrough { .. }
                            | IrCheckedOperation::AtomicField { .. }
                    ) =>
                {
                    break;
                }
                IrExpr::TypeOp {
                    op: crate::ir::IrTypeOp::Cast,
                    arg,
                    type_operand,
                    ..
                } if *type_operand == actual => read = *arg,
                _ => return None,
            }
        }
        let coerced = self.coercion(value, expected);
        Some(self.typed(coerced, expected))
    }

    /// Whether `reference` names a property of this member's class with a backing field, which
    /// it designates rather than reflects. A designation names the field of one receiver, so a
    /// reference that binds none is a `KProperty` value, as an atomic delegate's accessors take.
    pub(super) fn designates_field(&self, reference: &KlibIrExpr) -> bool {
        let (property, bound) = match &reference.kind {
            KlibIrExprKind::RichPropertyReference {
                bound_values,
                reflection_target: Some(property),
                setter: Some(_),
                ..
            } => (property, bound_values.len()),
            // An atomic access writes its designated field, so only a reference with a setter
            // designates one; a getter-only reference is the `KProperty` a delegate receives.
            KlibIrExprKind::PropertyReference {
                access,
                setter: Some(_),
                ..
            } => (&access.symbol, bound_receiver_count(access)),
            _ => return false,
        };
        if bound != 1 {
            return false;
        }
        self.instance_storage.as_ref().is_some_and(|frame| {
            matches!(frame.access, Access::Member | Access::Designation)
                && frame.declaring_frame(property).is_some()
        })
    }

    /// The field a property reference to a property of this body's class designates, on the
    /// one receiver the reference binds: the only use a library body makes of such a reference
    /// is as the receiver of an atomic access, directly or as a lambda's result. A producer
    /// without rich callable references in KLIBs serializes the reference as a plain property
    /// reference whose access binds the receiver; one with them as a rich reference with its
    /// bound values.
    pub(super) fn field_designation(&mut self, reference: &KlibIrExpr, ty: Ty) -> Lowered<ExprId> {
        let field = self.designated_field(reference)?;
        let designation = self.ir.add_expr(IrExpr::Checked(Box::new(
            IrCheckedOperation::FieldDesignation {
                receiver: field.receiver,
                class: field.class,
                index: field.index,
                ty: field.ty,
                final_: field.final_,
            },
        )));
        Ok(self.typed(designation, ty))
    }

    /// `kotlin.isInitialized` called on a reference to a `lateinit` property of this member's
    /// class: kotlinc's null check of the property's backing field, which has no guard against
    /// the uninitialized read. The reference is not a value and its accessor lambdas are not
    /// called.
    pub(super) fn lateinit_initialization(
        &mut self,
        access: &KlibIrMemberAccess,
        ty: Ty,
    ) -> Lowered<ExprId> {
        let arguments = super::calls::arguments(access);
        let &[Some(reference)] = arguments.as_slice() else {
            return Err(mismatch(
                "`isInitialized` is called with another shape than its declaration's",
            ));
        };
        let reference = self.returned_reference(reference);
        if ty != Ty::Boolean {
            return Err(mismatch("`isInitialized` is not typed `Boolean`"));
        }
        let field = self.designated_field(self.arena.expr(reference))?;
        let read = self.ir.add_expr(IrExpr::LateinitInitialized {
            receiver: field.receiver,
            class: field.class,
            index: field.index,
        });
        self.ir
            .set_logical_type(read, Ty::nullable(Ty::obj("kotlin/Any")));
        self.ir.lateinit_initialization_probes.insert(read);
        let null = self.ir.add_expr(IrExpr::Const(IrConst::Null));
        self.ir.set_logical_type(null, Ty::Null);
        let probe = self
            .ir
            .add_expr(IrExpr::primitive_bin_op(IrBinOp::RefNe, read, null));
        Ok(self.typed(probe, ty))
    }

    /// The field of this member's class the property reference `reference` designates, on the
    /// one receiver the reference binds.
    fn designated_field(&mut self, reference: &KlibIrExpr) -> Lowered<DesignatedField> {
        let (property, bound) = match &reference.kind {
            KlibIrExprKind::RichPropertyReference {
                bound_values,
                reflection_target: Some(property),
                setter: Some(_),
                ..
            } => (property, bound_values.clone()),
            KlibIrExprKind::PropertyReference {
                access,
                setter: Some(_),
                ..
            } => (
                &access.symbol,
                super::calls::arguments(access)
                    .into_iter()
                    .collect::<Option<Vec<_>>>()
                    .unwrap_or_default(),
            ),
            _ => return unsupported("a property reference"),
        };
        let &[bound] = bound.as_slice() else {
            return unsupported(
                "an atomic access through a property reference without one bound receiver",
            );
        };
        let Some(frame) = self
            .instance_storage
            .as_ref()
            .filter(|frame| matches!(frame.access, Access::Member | Access::Designation))
        else {
            return unsupported("a property reference outside a member of its class");
        };
        let Some((owner, field)) = frame.declaring_frame(property) else {
            return Err(mismatch(
                "a property reference names a property outside its member's class",
            ));
        };
        let field = owner.field(field)?;
        let (class, receiver_ty) = (owner.class, owner.receiver);
        let receiver_ty = receiver_ty.ok_or_else(|| mismatch("a class member has no receiver"))?;
        let receiver = self.operand(bound, receiver_ty)?;
        Ok(DesignatedField {
            receiver,
            class,
            index: field.index,
            ty: field.ty,
            final_: field.final_,
        })
    }

    /// The expression `reference` stands for: itself, or, for a returnable block whose only
    /// statement returns a value to it, directly or as the only statement of the inlined function
    /// block it holds, that value. A library that inlines before it serializes leaves a lambda
    /// returning a property reference as such a block, which `returnable_block` lowers to the
    /// returned value alone.
    fn returned_reference(&self, mut reference: KlibIrExprId) -> KlibIrExprId {
        loop {
            let KlibIrExprKind::ReturnableBlock {
                symbol, statements, ..
            } = &self.arena.expr(reference).kind
            else {
                return reference;
            };
            let mut statements = statements.as_slice();
            let returned = loop {
                let [KlibIrStatement::Expression(only)] = statements else {
                    return reference;
                };
                match &self.arena.expr(*only).kind {
                    KlibIrExprKind::InlinedFunctionBlock {
                        statements: inlined,
                        origin: None,
                        ..
                    } => statements = inlined,
                    KlibIrExprKind::Return { target, value } if target == symbol => break *value,
                    _ => return reference,
                }
            };
            reference = returned;
        }
    }
}

/// A field of the member's class a property reference designates.
struct DesignatedField {
    receiver: ExprId,
    class: crate::ir::ClassId,
    index: u32,
    ty: Ty,
    final_: bool,
}
