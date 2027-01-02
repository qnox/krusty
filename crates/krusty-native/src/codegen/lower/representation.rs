//! Semantic-to-physical value representation at the Native lowering boundary.

use super::*;
use krusty::types::TypeName;

/// The runtime ABI of a box whose descriptor is owned by Native's runtime.
pub(super) enum RuntimeValueBoxAbi {
    Reference {
        allocate: &'static str,
        read: &'static str,
    },
    Address,
}

pub(super) struct RuntimeValueBox {
    pub(super) abi: RuntimeValueBoxAbi,
    pub(super) descriptor: &'static str,
}

pub(super) fn runtime_value_box(
    classifiers: &dyn krusty::backend::BackendClassifierSource,
    classifier: TypeName,
) -> Option<RuntimeValueBox> {
    if classifier.matches("kotlin/Result") {
        return Some(RuntimeValueBox {
            abi: RuntimeValueBoxAbi::Reference {
                allocate: "kt_result_box",
                read: "kt_result_unbox",
            },
            descriptor: "kt_type_result",
        });
    }
    if !krusty::backend::address_carriers::is_declared_address_class(classifiers, classifier) {
        return None;
    }
    let descriptor = if classifier.matches("kotlin/native/internal/NativePtr") {
        "kt_type_native_ptr"
    } else if classifier.matches("kotlinx/cinterop/CPointer") {
        "kt_type_c_pointer"
    } else {
        return None;
    };
    Some(RuntimeValueBox {
        abi: RuntimeValueBoxAbi::Address,
        descriptor,
    })
}

impl BodyLowering<'_, '_, '_> {
    /// Store `value` in the declaration `variable` stands for. Under `-Xkotlinc-native-runtime`, a
    /// scalar a primitive-typed declaration holds no longer remembers the box it was read out of,
    /// so storing it into a generic position boxes it again as kotlinc-native does
    /// (`Quirk::NativeUnboxedScalarIsReboxed`). A generic result handed straight to a generic
    /// position never reaches a declaration and keeps its box.
    pub(super) fn bind_declaration(&mut self, variable: Variable, value: Value) {
        if self
            .file
            .ir
            .reference
            .has(krusty::kotlin_version::Quirk::NativeUnboxedScalarIsReboxed)
        {
            self.unboxed_from.remove(&value);
        }
        self.builder.def_var(variable, value);
    }

    /// An expression coerced to the carrier of `target`.
    pub(super) fn coerce(&mut self, arg: u32, target: Ty) -> Result<Option<Value>, Unsupported> {
        let holding = self.conversion_holding(arg, target);
        let arg = self.smart_cast_operand(arg, target).unwrap_or(arg);
        let arg = self.scalar_operand(arg, target);
        let Some(value) = self.expression(arg)? else {
            // `Unit` is a value in Kotlin, and a position that wants a reference wants that value:
            // `val u: Any = Unit`, an argument of type `Any?`, a `Unit`-returning lambda's result.
            // The runtime owns the singleton, so there is one of it program-wide.
            if !self.terminated && self.carrier(target) == Carrier::Ref {
                return self.runtime_call("kt_unit", &[], any(), &[]);
            }
            return Ok(None);
        };
        if self.terminated {
            return Ok(Some(value));
        }
        let value = self.checked_library_result(arg, value, target)?;
        let source = self.physical_type(arg);
        let converted = match self.held_box_type(arg, source, target) {
            None => self.convert(value, source, target)?,
            Some(boxed) => match self.convert(value, source, boxed)? {
                Some(unboxed) if !self.terminated => self.convert(unboxed, Some(boxed), target)?,
                unboxed => unboxed,
            },
        };
        if let Some(answered) = converted {
            self.note_conversion(value, answered, holding);
        }
        Ok(converted)
    }

    /// The primitive or unsigned type whose box `arg`'s reference is, where `target` reads it at
    /// another width or sign. An inlined library body keeps a `UInt` element in an erased slot
    /// and reads it as the `Int` beneath it (`toInt`), and a `Char` as its code: the box is still
    /// the checked type's, so it is unboxed as that, which checks it, and converted from there.
    fn held_box_type(&self, arg: u32, source: Option<Ty>, target: Ty) -> Option<Ty> {
        if self.carrier(source?) != Carrier::Ref || self.carrier(target) == Carrier::Ref {
            return None;
        }
        let held = self.checked_type(arg)?;
        (!held.is_nullable()
            && held != target.non_null()
            && box_suffix(held).is_some()
            && matches!(self.carrier(held), Carrier::Scalar(..)))
        .then_some(held)
    }

    /// An argument evaluated once, at its own type, for a call whose arms each convert it from
    /// there. `Unit` is a value in Kotlin, so an argument of that type is the `Unit` instance
    /// whether or not evaluating it left anything behind. `None` once evaluation has left.
    pub(super) fn operand(&mut self, arg: u32) -> Result<Option<(Value, Option<Ty>)>, Unsupported> {
        let value = self.expression(arg)?;
        if self.terminated {
            return Ok(None);
        }
        let source = self.physical_type(arg);
        match value {
            Some(value) if source.is_none_or(|ty| self.carrier(ty) != Carrier::Void) => {
                Ok(Some((value, source)))
            }
            _ => Ok(self
                .runtime_call("kt_unit", &[], any(), &[])?
                .map(|unit| (unit, Some(any())))),
        }
    }

    /// The reference beneath a smart cast to a primitive, when `target` is a reference again.
    ///
    /// A smart cast only narrows what a reference is known to hold, so a value that goes straight
    /// back into a reference slot is that same object. Unboxing it to the primitive and boxing the
    /// primitive again would answer a new box with another identity, which `===` can tell apart
    /// outside the range the runtime caches. A coercion that converts a declaration's erased
    /// result to its use-site type keeps its own conversion semantics.
    pub(super) fn smart_cast_operand(&self, arg: u32, target: Ty) -> Option<u32> {
        if self.carrier(target) != Carrier::Ref {
            return None;
        }
        self.smart_cast_ref_operand_with(arg, |operand| self.physical_type(operand))
    }

    fn smart_cast_ref_operand_with(
        &self,
        arg: u32,
        resolve_physical: impl Fn(u32) -> Option<Ty>,
    ) -> Option<u32> {
        // Stacked smart casts to one primitive are one narrowing of the same reference.
        let mut primitive = None;
        let mut operand = arg;
        while let IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg: inner,
            type_operand,
            ..
        } = self.file.ir.expr(operand)
        {
            if self.file.ir.declaration_result_coercions.contains(&operand)
                || type_operand.is_nullable()
                || !matches!(self.carrier(*type_operand), Carrier::Scalar(..))
                || self.file.values.unboxed(*type_operand).is_some()
                || primitive.is_some_and(|primitive| primitive != *type_operand)
            {
                return None;
            }
            primitive = Some(*type_operand);
            operand = *inner;
        }
        let primitive = primitive?;
        let operand_physical = resolve_physical(operand)?;
        if self.carrier(operand_physical) != Carrier::Ref {
            return None;
        }
        let narrowed = self
            .file
            .ir
            .checked_type(operand)
            .unwrap_or(operand_physical);
        let same_primitive = narrowed.non_null() == primitive;
        let plain_reference = narrowed.non_null().boxed_ref().is_none()
            && self.file.values.unboxed(narrowed).is_none()
            && self.carrier(narrowed) == Carrier::Ref;
        (same_primitive || plain_reference).then_some(operand)
    }

    fn pre_inventory_is_smart_cast_ref_operand(&self, arg: u32) -> bool {
        self.smart_cast_ref_operand_with(arg, |operand| match self.file.ir.expr(operand) {
            IrExpr::GetValue(slot) => self
                .values
                .get(slot)
                .map(|&(_, ty)| ty)
                .or_else(|| self.erased_value_types.get(slot).copied())
                .or_else(|| self.declared_value_types.get(slot).copied())
                .or_else(|| self.physical_type(operand)),
            _ => self.physical_type(operand),
        })
        .is_some()
    }

    /// Learn what the slots of the body rooted at `root` hold, before any read of one is lowered.
    pub(super) fn record_root_slots(&mut self, root: u32) {
        self.declared_value_types
            .extend(self.file.ir.declared_value_slot_types(root));
        self.erased_value_types
            .extend(self.file.ir.erased_inline_value_slot_types(root));
        self.record_guarded_inline_primitive_slots(root);
    }

    /// Inventory scalar inline call-operand bindings initialized directly or transitively from a
    /// guarded reference smart cast so Native keeps the guarded box under
    /// `Quirk::NativeSmartCastReusesGuardedPrimitiveBox` before any downstream consumer queries
    /// `physical_type`.
    fn record_guarded_inline_primitive_slots(&mut self, root: u32) {
        if !self
            .file
            .ir
            .reference
            .has(krusty::kotlin_version::Quirk::NativeSmartCastReusesGuardedPrimitiveBox)
        {
            return;
        }
        let exprs = krusty::ir::value_namespace_expressions(self.file.ir, root);
        let reassigned: krusty::fx_hash::HashSet<u32> = exprs
            .iter()
            .filter_map(|&expr| match self.file.ir.expr(expr) {
                IrExpr::SetValue { var, .. } => Some(*var),
                _ => None,
            })
            .collect();
        let mut guarded_box_slots: krusty::fx_hash::HashSet<u32> = self
            .guarded_inline_primitive_boxes
            .keys()
            .copied()
            .collect();
        let mut changed = true;
        while changed {
            changed = false;
            for &decl in &exprs {
                let IrExpr::Variable {
                    index,
                    ty,
                    init: Some(init),
                    ..
                } = *self.file.ir.expr(decl)
                else {
                    continue;
                };
                if reassigned.contains(&index)
                    || self.file.ir.deferred_local_types.contains_key(&decl)
                    || self.file.inert_singleton_bindings.contains(&decl)
                {
                    continue;
                }
                let carries_guarded_box = self.pre_inventory_is_smart_cast_ref_operand(init)
                    || matches!(
                        self.file.ir.expr(init),
                        IrExpr::GetValue(src) if guarded_box_slots.contains(src)
                    );
                if !carries_guarded_box {
                    continue;
                }
                if self.file.ir.call_operand_bindings.contains(&decl)
                    && !self.erased_value_types.contains_key(&index)
                    && !ty.is_nullable()
                    && matches!(self.carrier(ty), Carrier::Scalar(..))
                    && self.file.values.unboxed(ty).is_none()
                {
                    let boxed = Ty::nullable(ty);
                    self.erased_value_types.insert(index, boxed);
                    self.guarded_inline_primitive_boxes.insert(index, boxed);
                    guarded_box_slots.insert(index);
                    changed = true;
                } else {
                    let stored_ty = self.erased_value_types.get(&index).copied().unwrap_or(ty);
                    if self.carrier(stored_ty) == Carrier::Ref && guarded_box_slots.insert(index) {
                        changed = true;
                    }
                }
            }
        }
    }

    /// The value a checked cast of an object answers is that object again: every value naming it
    /// has the same root, so what is known of one is known of the others.
    pub(super) fn object_root(&self, mut value: Value) -> Value {
        while let Some(&checked_from) = self.same_object.get(&value) {
            value = checked_from;
        }
        value
    }

    /// An expression in a position that requires a reference, boxing a scalar if necessary.
    pub(super) fn reference(&mut self, id: u32) -> Result<Value, Unsupported> {
        match self.coerce(id, any())? {
            Some(value) => Ok(value),
            // Only a lowering that already left has no value here; anything else, including
            // `Unit`, `coerce` materialized.
            None => Ok(self.builder.ins().iconst(types::I64, 0)),
        }
    }

    /// What a construction of `class` answers, given the object its constructor filled: that
    /// object, except for a value class, whose instance is the VALUE. The constructor ran on a box
    /// — its `init` blocks and property initializers are the class's own, and that is where they
    /// run — and the value is read back out of it.
    pub(super) fn constructed(
        &mut self,
        object: Value,
        class: ClassId,
    ) -> Result<Option<Value>, Unsupported> {
        if self.terminated {
            return Ok(Some(object));
        }
        let classifier = self.file.ir.classes[class as usize].fq_name;
        if !self.file.values.is_value_class(classifier) {
            return Ok(Some(object));
        }
        self.unbox_value(object, classifier).map(Some)
    }

    /// A construction of a library value class whose constructor only stores the value it is
    /// given — an unsigned integer, a `Result`. This target carries the class as that value, so
    /// the instance is the argument at the class's own type.
    pub(super) fn value_construction(
        &mut self,
        internal: TypeName,
        args: &[u32],
    ) -> Option<Result<Option<Value>, Unsupported>> {
        // The pointer classes hold only the address they wrap
        // ([`krusty::backend::address_carriers`]).
        let address = krusty::backend::address_carriers::is_declared_address_class(
            self.file.classifiers,
            internal,
        ) && !internal.matches("kotlin/native/internal/NonNullNativePtr");
        if !address && !super::super::super::intrinsics::constructs_as_its_value(internal) {
            return None;
        }
        let [argument] = args else {
            return Some(Err(declined!(
                "construction of `{}` from {} arguments",
                internal.render(),
                args.len()
            )));
        };
        // The argument travels at the class's underlying type, which IS the carrier of the class:
        // coercing it to the class itself would read a reference argument as a box of it.
        let class = Ty::obj_name(internal);
        let Some(underlying) = class
            .scalar_value_repr()
            .or_else(|| self.file.values.underlying(internal))
        else {
            return Some(Err(declined!(
                "construction of `{}` with no underlying type",
                internal.render()
            )));
        };
        Some(self.coerce(*argument, underlying))
    }

    /// A value of value class `classifier` put in a box of its own type — what `Any`, a type
    /// parameter or an interface holds it as. Only the value is stored: Kotlin's box runs no
    /// constructor, the value having been validated when it was made.
    pub(super) fn box_value(
        &mut self,
        value: Value,
        classifier: TypeName,
    ) -> Result<Value, Unsupported> {
        if let Some(runtime) = runtime_value_box(self.file.classifiers, classifier) {
            let boxed = match runtime.abi {
                RuntimeValueBoxAbi::Reference { allocate, .. } => {
                    self.runtime_call(allocate, &[any()], any(), &[value])?
                }
                RuntimeValueBoxAbi::Address => {
                    let descriptor = self.file.import_data(runtime.descriptor)?;
                    let descriptor = self.data_address(descriptor);
                    self.runtime_call(
                        "kt_address_box",
                        &[Ty::Long, any()],
                        any(),
                        &[value, descriptor],
                    )?
                }
            };
            return Ok(boxed.expect("a runtime box answers a reference"));
        }
        if self.is_carried_pointed(classifier) {
            let descriptor = self.file.address_box_descriptor(classifier)?.descriptor;
            let descriptor = self.data_address(descriptor);
            let boxed = self.runtime_call(
                "kt_address_box",
                &[Ty::Long, any()],
                any(),
                &[value, descriptor],
            )?;
            return Ok(boxed.expect("a runtime box answers a reference"));
        }
        let class = match self.value_class(classifier)? {
            ValueClassHome::Here(class) => class,
            ValueClassHome::Entries(entries) => {
                return self.entry_box_value(value, classifier, &entries)
            }
        };
        let (offset, _) = self.file.value_storage(class)?;
        let descriptor = self.file.classes[class as usize].descriptor;
        let size = self.file.model.layout(class).instance_size;
        let object = self.allocate(descriptor, size)?;
        self.builder.ins().store(trusted(), value, object, offset);
        Ok(object)
    }

    /// The value a box of value class `classifier` holds.
    pub(super) fn unbox_value(
        &mut self,
        object: Value,
        classifier: TypeName,
    ) -> Result<Value, Unsupported> {
        if let Some(runtime) = runtime_value_box(self.file.classifiers, classifier) {
            let value = match runtime.abi {
                RuntimeValueBoxAbi::Reference { read, .. } => {
                    self.runtime_call(read, &[any()], any(), &[object])?
                }
                RuntimeValueBoxAbi::Address => {
                    let descriptor = self.file.import_data(runtime.descriptor)?;
                    let descriptor = self.data_address(descriptor);
                    self.runtime_call(
                        "kt_address_unbox",
                        &[any(), any()],
                        Ty::Long,
                        &[object, descriptor],
                    )?
                }
            };
            return Ok(value.expect("a runtime unbox answers its underlying value"));
        }
        if self.is_carried_pointed(classifier) {
            let descriptor = self.file.address_box_descriptor(classifier)?.descriptor;
            let descriptor = self.data_address(descriptor);
            let value = self.runtime_call(
                "kt_address_unbox",
                &[any(), any()],
                Ty::Long,
                &[object, descriptor],
            )?;
            return Ok(value.expect("a runtime unbox answers its underlying value"));
        }
        let class = match self.value_class(classifier)? {
            ValueClassHome::Here(class) => class,
            ValueClassHome::Entries(entries) => {
                return self.entry_unbox_value(object, classifier, &entries)
            }
        };
        let (offset, ty) = self.file.value_storage(class)?;
        let clif = self.carrier(ty).clif().expect("a value is never `Unit`");
        Ok(self.builder.ins().load(clif, trusted(), object, offset))
    }

    /// Whether `classifier` is a `kotlinx.cinterop.NativePointed` class carried as its address,
    /// which boxes as the runtime's address box under a descriptor of its own.
    fn is_carried_pointed(&self, classifier: TypeName) -> bool {
        krusty::backend::address_carriers::native_pointed_carrier(self.file.classifiers, classifier)
            .is_some()
    }

    /// Where a boxed value class is laid out: by a class of this file, or by another file, which
    /// boxes and unboxes it for every other — a file of this module, or of an earlier source
    /// module of the program, which published its entries by the class's exact identity. A value
    /// class no source of this program declares has no layout the program owns, and boxing one
    /// declines.
    fn value_class(&self, classifier: TypeName) -> Result<ValueClassHome, Unsupported> {
        if let Some(class) = self.file.ir.class_id_by_name(classifier) {
            return Ok(ValueClassHome::Here(class));
        }
        if self.file.values.is_module_declared(classifier) {
            let (box_symbol, unbox_symbol) = super::super::super::symbols::module_value_box_symbols(
                self.file.module_name,
                classifier,
            );
            return Ok(ValueClassHome::Entries(ValueBoxEntries {
                box_symbol,
                unbox_symbol,
            }));
        }
        if let Some(identity) = self
            .file
            .classifiers
            .classifier(classifier)
            .and_then(|fact| fact.klib_identity.clone())
        {
            if let Some(entries) = self.file.laid_out.published_value_boxes(&identity)? {
                return Ok(ValueClassHome::Entries(entries.clone()));
            }
        }
        Err(declined!(
            "a boxed `{}`, a value class no source of this program declares",
            classifier.render().replace('/', ".")
        ))
    }

    /// A representation change between two SEMANTIC types.
    ///
    /// A value class travels as its value wherever the representation policy projects it and as
    /// a box of its own type everywhere else, so crossing between the two is a boxing or an
    /// unboxing of THAT class — never of the value inside, whose box would answer `is`,
    /// `toString` and `equals` as the wrong type. Everything else is a change between the
    /// projected types' carriers.
    pub(super) fn convert(
        &mut self,
        value: Value,
        source: Option<Ty>,
        target: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        self.convert_reading(value, source, target, BoxRead::Tested)
    }

    /// [`Self::convert`] of a reference some earlier cast already checked against `target`: a box
    /// of a value class is read without asking its class again.
    pub(super) fn convert_checked_reference(
        &mut self,
        value: Value,
        source: Option<Ty>,
        target: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        self.convert_reading(value, source, target, BoxRead::Trusted)
    }

    fn convert_reading(
        &mut self,
        value: Value,
        source: Option<Ty>,
        target: Ty,
        read: BoxRead,
    ) -> Result<Option<Value>, Unsupported> {
        let values = self.file.values;
        let unboxed_source = source.and_then(|source| values.unboxed(source));
        let unboxed_target = values.unboxed(target);
        match (unboxed_source, unboxed_target) {
            // One class on both sides, unboxed on both — `V` into `V?` where `V?` is carried as
            // the value, or a carried class into its superclass or back (a cinterop struct as
            // `NativePointed`; only a class this target carries extends another): the change, if
            // any, is between the values' own carriers.
            (Some(from), Some(to))
                if from == to
                    || self.file.classifiers.is_subclassifier(from, to)
                    || self.file.classifiers.is_subclassifier(to, from) =>
            {
                self.convert_carriers(
                    value,
                    source.map(|source| values.project(source)),
                    values.project(target),
                )
            }
            (Some(from), _) => {
                let source = source.expect("an unboxed source has a type");
                let boxed = self.box_nullable(value, from, source)?;
                self.convert_carriers(boxed, Some(any()), values.project(target))
            }
            (None, Some(to)) => {
                // The literal `null` is no box to ask: it has no class, and what reads it never
                // runs.
                let read = if source == Some(Ty::Null) {
                    BoxRead::Trusted
                } else {
                    read
                };
                self.unbox_nullable(value, to, target, read)
            }
            (None, None) => self.convert_carriers(
                value,
                source.map(|source| values.project(source)),
                values.project(target),
            ),
        }
    }

    /// Box a value of value class `class` carried unboxed at `ty`. A `V?` carried as its value
    /// uses the value's own `null` for the outer one, and that `null` stays `null`.
    fn box_nullable(
        &mut self,
        value: Value,
        class: TypeName,
        ty: Ty,
    ) -> Result<Value, Unsupported> {
        if !ty.is_nullable() {
            return self.box_value(value, class);
        }
        let is_null = self.is_null(value);
        let present = self.builder.create_block();
        let merge = self.builder.create_block();
        self.builder.append_block_param(merge, types::I64);
        self.builder
            .ins()
            .brif(is_null, merge, &[BlockArg::Value(value)], present, &[]);
        self.continue_in(present);
        self.builder.seal_block(present);
        let boxed = self.box_value(value, class)?;
        self.builder.ins().jump(merge, &[BlockArg::Value(boxed)]);
        self.continue_in(merge);
        self.builder.seal_block(merge);
        Ok(self.builder.block_params(merge)[0])
    }

    /// The box `object` is of value class `class`: a reference of any other class, or `null`, is
    /// not one, and reading the value out of it would read another object's memory. A reference a
    /// cast already checked is passed as it is.
    fn box_of_class(
        &mut self,
        object: Value,
        class: TypeName,
        read: BoxRead,
    ) -> Result<Value, Unsupported> {
        if read == BoxRead::Trusted {
            return Ok(object);
        }
        let Some(descriptor) = self.file.type_descriptor(Ty::obj_name(class))? else {
            return Ok(object);
        };
        let descriptor = self.data_address(descriptor);
        let checked = self.runtime_call(
            "kt_cast_non_null",
            &[any(), any()],
            any(),
            &[object, descriptor],
        )?;
        Ok(checked.unwrap_or(object))
    }

    /// The value in a box of value class `class`, where `target` carries it unboxed. A `null`
    /// reaching a `V?` carried as the value is that value's own `null`.
    fn unbox_nullable(
        &mut self,
        object: Value,
        class: TypeName,
        target: Ty,
        read: BoxRead,
    ) -> Result<Option<Value>, Unsupported> {
        if !target.is_nullable() {
            let object = self.box_of_class(object, class, read)?;
            return self.unbox_value(object, class).map(Some);
        }
        let is_null = self.is_null(object);
        let present = self.builder.create_block();
        let merge = self.builder.create_block();
        self.builder.append_block_param(merge, types::I64);
        self.builder
            .ins()
            .brif(is_null, merge, &[BlockArg::Value(object)], present, &[]);
        self.continue_in(present);
        self.builder.seal_block(present);
        let object = self.box_of_class(object, class, read)?;
        let value = self.unbox_value(object, class)?;
        self.builder.ins().jump(merge, &[BlockArg::Value(value)]);
        self.continue_in(merge);
        self.builder.seal_block(merge);
        Ok(Some(self.builder.block_params(merge)[0]))
    }

    /// The primitive or unsigned type a type parameter is bounded by: through each bound the
    /// parameter was declared with (`T : X, X : Comparable<UInt>` and `where X : UInt` bounds `X`
    /// by both) and through the constituents of an intersection. It is the type whose box a value
    /// of the parameter is.
    fn primitive_bound(&self, ty: Ty, seen: &mut Vec<krusty::types::TyParamName>) -> Option<Ty> {
        let ty = ty.non_null();
        match ty.kind() {
            krusty::types::TyKind::TyParam(name, bound) => {
                if seen.contains(&name) {
                    return None;
                }
                seen.push(name);
                let declared: Vec<Ty> = match self.file.ir.type_parameter_declaration(name) {
                    Some(declaration) => {
                        declaration.bounds.iter().map(|&(bound, _)| bound).collect()
                    }
                    None => vec![bound],
                };
                declared
                    .into_iter()
                    .find_map(|bound| self.primitive_bound(bound, seen))
            }
            krusty::types::TyKind::Intersection(parts) => parts
                .as_slice()
                .iter()
                .find_map(|&part| self.primitive_bound(part, seen)),
            _ => (box_suffix(ty).is_some() && self.carrier(ty) != Carrier::Ref).then_some(ty),
        }
    }

    /// The payload of a runtime box read in place. A box is the header followed by its value, so
    /// the read is one load, once the object is known to be that box. A `null` and an object of
    /// another type both take `absent`, in a cold block: the runtime's own answer for them,
    /// which may raise and is followed by the pending check every runtime call carries.
    pub(super) fn payload_or(
        &mut self,
        object: Value,
        ty: Ty,
        descriptor: DataId,
        absent: impl FnOnce(&mut Self) -> Result<Option<Value>, Unsupported>,
    ) -> Result<Value, Unsupported> {
        let clif = self.carrier(ty).clif().expect("a box holds a value");
        let is_null = self.is_null(object);
        let typed = self.builder.create_block();
        let present = self.builder.create_block();
        let other = self.builder.create_block();
        let merge = self.builder.create_block();
        self.builder.append_block_param(merge, clif);
        self.builder.set_cold_block(other);
        self.builder.ins().brif(is_null, other, &[], typed, &[]);
        self.continue_in(typed);
        self.builder.seal_block(typed);
        let actual = self
            .builder
            .ins()
            .load(super::types::I64, trusted(), object, 0);
        let expected = self.data_address(descriptor);
        let is_box = self
            .builder
            .ins()
            .icmp(super::IntCC::Equal, actual, expected);
        self.builder.ins().brif(is_box, present, &[], other, &[]);
        self.continue_in(present);
        self.builder.seal_block(present);
        let payload = self
            .builder
            .ins()
            .load(clif, trusted(), object, model::HEADER_SIZE as i32);
        self.builder.ins().jump(merge, &[BlockArg::Value(payload)]);
        self.continue_in(other);
        self.builder.seal_block(other);
        let answered = absent(self)?.expect("a runtime read of a box answers its value");
        self.builder.ins().jump(merge, &[BlockArg::Value(answered)]);
        self.continue_in(merge);
        self.builder.seal_block(merge);
        Ok(self.builder.block_params(merge)[0])
    }

    /// Unbox `object` as `ty`, reading a box of exactly that type in place.
    fn unbox_payload(
        &mut self,
        object: Value,
        ty: Ty,
        suffix: &str,
    ) -> Result<Option<Value>, Unsupported> {
        let Some(descriptor) = self.file.type_descriptor(ty)? else {
            return Ok(None);
        };
        let unbox = format!("kt_unbox_{suffix}");
        self.payload_or(object, ty, descriptor, |lower| {
            lower.runtime_call(&unbox, &[Ty::obj("kotlin/Any")], ty, &[object])
        })
        .map(Some)
    }

    /// A representation change between carriers of types already PROJECTED: boxing a scalar into
    /// a reference, unboxing one out, or widening/narrowing between scalars. An undetermined
    /// source leaves the value alone.
    pub(super) fn convert_carriers(
        &mut self,
        value: Value,
        source: Option<Ty>,
        target: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        let target_ty = target;
        let target = self.carrier(target);
        match (source.map(|ty| self.carrier(ty)), target) {
            (None, target) => {
                // The lowering could not type the expression. Its machine type is still known,
                // and when that already is the target's carrier nothing needs doing; otherwise a
                // conversion would be a guess, and a guess is declined.
                let actual = self.builder.func.dfg.value_type(value);
                match target.clif() {
                    Some(clif) if clif == actual => Ok(Some(value)),
                    None => Ok(None),
                    Some(clif) => Err(declined!(
                        "a value of undetermined type (carried as `{actual}`) where a `{clif}` is \
                         required"
                    )),
                }
            }
            (Some(Carrier::Ref), Carrier::Ref) => Ok(Some(value)),
            (Some(source), target) if source == target => Ok(Some(value)),
            (Some(Carrier::Scalar(_, _)), Carrier::Ref) => {
                let ty = source.expect("known scalar");
                let Some(suffix) = box_suffix(ty) else {
                    return Err(declined!(
                        "a `{ty:?}` in a position that requires a reference"
                    ));
                };
                // Kotlin promises no identity for a box, so the box a scalar was read out of is
                // handed back rather than a second one allocated. `-Xjvm-platform-behavior` asks
                // for the JVM's answers (`Quirk::NativeSmartCastReusesGuardedPrimitiveBox`) and
                // `-Xkotlinc-native-runtime` for kotlinc-native's, which box again a scalar a
                // primitive-typed declaration held (`Quirk::NativeUnboxedScalarIsReboxed`, see
                // `bind_declaration`).
                let reference = self.file.ir.reference;
                if reference
                    .has(krusty::kotlin_version::Quirk::NativeSmartCastReusesGuardedPrimitiveBox)
                {
                    if let Some(&(boxed, unboxed_ty)) = self.unboxed_from.get(&value) {
                        if unboxed_ty == ty {
                            return Ok(Some(boxed));
                        }
                    }
                }
                let boxed = self.runtime_call(
                    &format!("kt_box_{suffix}"),
                    &[ty],
                    Ty::obj("kotlin/Any"),
                    &[value],
                )?;
                if let Some(boxed) = boxed {
                    self.note_box_payload(boxed, value, ty);
                }
                Ok(boxed)
            }
            (Some(Carrier::Ref), Carrier::Scalar(_, _)) => {
                // The TARGET's own type, not one recovered from its carrier: a carrier cannot tell
                // a `UByte` from a `Boolean`, and each unboxes through its own descriptor.
                let mut ty = target_ty.non_null();
                // A value whose type is a type parameter bounded by a primitive or unsigned type
                // (`T : Byte`, `T : UInt`) is read at another width by a conversion or a widening
                // (`UInt.toInt()`, `a..b`). The box in hand is the bound's: it is unboxed as that
                // type, which checks it, and the number is converted from there. Unboxing it as the
                // target would reject a box that is exactly what it should be.
                let mut converts_from = None;
                if let Some(bound) =
                    source.and_then(|source| self.primitive_bound(source, &mut vec![]))
                {
                    if bound != ty {
                        converts_from = Some(bound);
                        ty = bound;
                    }
                }
                let Some(suffix) = box_suffix(ty) else {
                    return Err(declined!("an unboxing to `{ty:?}`"));
                };
                let unboxed = if is_runtime_payload_box(ty) {
                    self.unbox_payload(value, ty, suffix)?
                } else {
                    self.runtime_call(
                        &format!("kt_unbox_{suffix}"),
                        &[Ty::obj("kotlin/Any")],
                        ty,
                        &[value],
                    )?
                };
                if let Some(scalar) = unboxed {
                    self.unboxed_from.insert(scalar, (value, ty));
                    let object = self.object_root(value);
                    self.note_box_payload(object, scalar, ty);
                }
                match (converts_from, unboxed) {
                    (Some(bound), Some(unboxed)) if !self.terminated => {
                        self.convert_carriers(unboxed, Some(bound), target_ty)
                    }
                    _ => Ok(unboxed),
                }
            }
            (Some(Carrier::Scalar(from, signed)), Carrier::Scalar(to, _)) => {
                Ok(Some(self.resize(value, from, signed, to)))
            }
            (Some(_), Carrier::Void) => Ok(None),
            // `Unit` is a value in Kotlin: where a reference is wanted it is the program's one
            // instance, whatever the expression that evaluated to it left behind.
            (Some(Carrier::Void), Carrier::Ref) => self.runtime_call("kt_unit", &[], any(), &[]),
            (Some(Carrier::Void), _) => Err("a coercion from `Unit`".into()),
        }
    }
}

/// Whether the runtime boxes `ty` as the header followed by the bare value: the signed integers,
/// `Char`, `Boolean` and the floating-point types. The unsigned boxes are descriptors of their own.
fn is_runtime_payload_box(ty: Ty) -> bool {
    matches!(
        ty,
        Ty::Boolean | Ty::Byte | Ty::Short | Ty::Char | Ty::Int | Ty::Long | Ty::Float | Ty::Double
    )
}

/// The file whose layout a boxed value class has: this one, or another, reached through the box
/// entries it defines.
enum ValueClassHome {
    Here(ClassId),
    Entries(ValueBoxEntries),
}

#[cfg(test)]
mod tests {
    use krusty::compilation_target::CompilationTarget;
    use krusty::diag::DiagSink;
    use krusty::features::{LangFeatures, Session};
    use krusty::frontend::{analyze_source_set_streaming, PlatformProvider, SourceInput};
    use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};
    use krusty::kotlin_version::{KotlinVersion, QuirkFixes, QuirkKind};
    use krusty::language_version::LanguageVersion;
    use object::read::{Object, ObjectSection, ObjectSymbol, RelocationTarget};

    fn emits_int_box(source: &str, fixes: QuirkFixes) -> bool {
        emits_symbol(source, fixes, "kt_box_int")
    }

    fn emits_symbol(source: &str, fixes: QuirkFixes, symbol_name: &str) -> bool {
        emits_symbol_for_release(source, KotlinVersion::V2_5_0, fixes, symbol_name)
    }

    fn emits_symbol_for_release(
        source: &str,
        release: KotlinVersion,
        fixes: QuirkFixes,
        symbol_name: &str,
    ) -> bool {
        let target = crate::NativeTarget::new(crate::Arch::Aarch64, crate::Os::Linux);
        let stdlib = krusty::toolchain::kotlin_stdlib_klib_or_reason(CompilationTarget::Native)
            .unwrap_or_else(|reason| panic!("Native stdlib must be provisioned: {reason}"));
        let libraries = KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(
            stdlib,
            KlibStdlibSemantics::Native,
        )])
        .expect("open Native stdlib");
        let lang = LanguageVersion::default_for(release);
        let features = LangFeatures::for_release(release, lang, lang).with_fixes(fixes);
        let inputs = [SourceInput::kotlin(source).with_file_stem("Sample")];
        let platform = PlatformProvider::new(CompilationTarget::Native, Box::new(libraries));
        let mut diags = DiagSink::new();
        let analysis = analyze_source_set_streaming(
            &inputs,
            platform,
            &Session::new(features, "sample"),
            &mut diags,
        );
        assert_eq!(diags.diags.len(), 0, "{:?}", diags.diags);
        let stems = vec!["Sample".to_string()];
        let backend = crate::CraneliftBackend::new(target)
            .with_entry(crate::Entry::Main)
            .verified();
        let artifacts = krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags);
        assert_eq!(diags.diags.len(), 0, "{:?}", diags.diags);
        artifacts
            .into_iter()
            .filter(|(name, _)| name.ends_with(".o"))
            .any(|(_, bytes)| {
                let elf =
                    object::read::elf::ElfFile64::<object::LittleEndian>::parse(bytes.as_slice())
                        .expect("ELF object");
                elf.sections().any(|section| {
                    section.relocations().any(|(_, reloc)| {
                        matches!(
                            reloc.target(),
                            RelocationTarget::Symbol(symbol)
                                if elf.symbol_by_index(symbol).ok().and_then(|s| s.name().ok())
                                    == Some(symbol_name)
                        )
                    })
                })
            })
    }

    #[test]
    fn native_safe_call_inline_lambda_box_reuse_follows_platform_quirk_while_erased_t_keeps_box() {
        let same_box = r#"
fun checkSameBox(value: Int?): Boolean {
    val original: Any? = value
    return value?.let {
        val boxed: Any = it
        boxed === original
    } ?: false
}
fun main() { checkSameBox(null) }
"#;
        assert!(
            !emits_int_box(same_box, QuirkFixes::NONE),
            "default Native profile must preserve the guarded box through inline `it`"
        );
        assert!(
            emits_int_box(same_box, QuirkFixes::all(QuirkKind::PlatformBehavior)),
            "-Xjvm-platform-behavior must unbox `it` and allocate a new box at `val boxed: Any`"
        );

        let observe = r#"
inline fun <T> T.observe(original: Any?, consume: (Boolean) -> Boolean): Boolean =
    consume(this === original)
fun checkObserve(value: Int?): Boolean {
    val original: Any? = value
    return value?.observe(original) { it } ?: false
}
fun main() { checkObserve(null) }
"#;
        assert!(
            !emits_int_box(observe, QuirkFixes::all(QuirkKind::PlatformBehavior)),
            "erased type-parameter target must keep the guarded box even with platform quirks disabled"
        );
    }

    #[test]
    fn guarded_inline_primitive_slots_stay_verified_across_arithmetic_and_generic_iterators() {
        let add_guarded_unit = r#"
fun addGuarded(value: Int?): Int {
    var acc = 0
    value?.let { acc = it + 1 }
    return acc
}
fun main() { addGuarded(null) }
"#;
        assert!(
            !emits_int_box(add_guarded_unit, QuirkFixes::NONE),
            "arithmetic on guarded inline parameter must unbox without re-boxing"
        );

        let add_guarded_return = r#"
fun addGuardedReturn(value: Int?): Int = value?.let { it + 1 } ?: 0
fun main() { addGuardedReturn(null) }
"#;
        // `let`'s return type parameter `R` is erased so returning `it + 1` boxes at the
        // inline-call result boundary; verify Cranelift lowering and IR verification succeed.
        let _ = emits_int_box(add_guarded_return, QuirkFixes::NONE);

        let sum_generic = r#"
fun sumGeneric(xs: List<Int>): Int = xs.sumOf { it }
fun main() { sumGeneric(emptyList()) }
"#;
        assert!(
            !emits_int_box(sum_generic, QuirkFixes::NONE),
            "generic iterator element lowered through sumOf must stay unboxed"
        );

        let non_call_operand = r#"
fun nonCallOperandUnboxesBeforeInline(value: Int?): Boolean {
    val original: Any? = value
    if (value == null) return false
    val local: Int = value
    return local.let {
        val boxed: Any = it
        boxed === original
    }
}
fun main() { nonCallOperandUnboxesBeforeInline(null) }
"#;
        assert!(
            emits_int_box(non_call_operand, QuirkFixes::all(QuirkKind::NativeRuntime)),
            "ordinary local variable unboxes before entering inline lambda so subsequent boxing \
             allocates, as kotlinc-native's runtime does"
        );
        assert!(
            !emits_int_box(non_call_operand, QuirkFixes::NONE),
            "krusty's own runtime hands back the box the scalar was read from"
        );

        let bool_when = r#"
fun branchGuarded(value: Boolean?): String = value?.let { if (it) "bad" else "OK" } ?: "null"
fun main() { branchGuarded(null) }
"#;
        assert!(
            emits_symbol(bool_when, QuirkFixes::NONE, "kt_unbox_boolean"),
            "branch condition on guarded inline Boolean must unbox before brif"
        );
        assert!(
            !emits_symbol(bool_when, QuirkFixes::NONE, "kt_box_boolean"),
            "branch condition on guarded inline Boolean must not re-box"
        );

        let bool_loop = r#"
fun loopGuarded(value: Boolean?): Int = value?.let {
    var count = 0
    while (it) {
        count += 1
        break
    }
    count
} ?: -1
fun main() { loopGuarded(null) }
"#;
        assert!(
            emits_symbol(bool_loop, QuirkFixes::NONE, "kt_unbox_boolean"),
            "loop condition on guarded inline Boolean must unbox before brif"
        );
    }

    #[test]
    fn boxed_locals_identity_checks_dominance_across_try_if_and_loop() {
        let fixes = QuirkFixes::all(QuirkKind::NativeRuntime);
        let non_dominating = r#"
fun sameTry(original: Any): Boolean {
    val number = try {
        original as Int
    } catch (e: Exception) {
        -1
    }
    val again: Any = number
    return again === original
}
fun sameIf(original: Any, take: Boolean): Boolean {
    val number = if (take) original as Int else -1
    val again: Any = number
    return again === original
}
fun sameLoop(original: Any, count: Int): Boolean {
    var number = -1
    for (i in 0 until count) {
        number = original as Int
    }
    val again: Any = number
    return again === original
}
fun main() {
    sameTry(1000)
    sameIf(1000, true)
    sameLoop(1000, 1)
}
"#;
        assert!(
            !emits_symbol_for_release(non_dominating, KotlinVersion::V2_4_21, fixes, "kt_equals"),
            "non-dominating unboxing in try/if/loop must not fold identity after merge"
        );

        let dominating = r#"
fun insideIf(original: Any, take: Boolean): Boolean {
    if (take) {
        val number: Int = original as Int
        val again: Any = number
        return again === original
    }
    return false
}
fun main() { insideIf(1000, true) }
"#;
        assert!(
            emits_symbol_for_release(dominating, KotlinVersion::V2_4_21, fixes, "kt_equals"),
            "dominating unboxing inside branch must fold boxed local identity on 2.4.21"
        );
    }
}

/// Whether a reference read as a box of a value class has been asked its class already.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BoxRead {
    /// Nothing asked: the read tests the box.
    Tested,
    /// A cast checked it: the read takes the payload.
    Trusted,
}
