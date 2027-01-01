//! JVM realization of a packed vararg/array-literal value.

use super::frame_map::TempRole;
use super::*;
use krusty::jvm::array_representation::array_store_op;

/// An array value to create: its type, and the reification argument kotlinc marks its creation
/// with when a reified body creates it of its own type parameter (`ReifiedMarkers::arrays`).
/// `source` is the vararg expression the array realizes, whose source line owns the array's own
/// instructions; a generated array has none.
#[derive(Clone, Copy)]
pub(super) struct NewArray<'a> {
    pub(super) ty: &'a Ty,
    pub(super) reified_marker: Option<&'a str>,
    pub(super) source: Option<ExprId>,
}

/// Return to the vararg's own line before an instruction of the array itself.
///
/// kotlinc lowers a vararg to `tmp = arrayOfNulls(n); tmp[0] = e0; …; tmp`, every generated
/// statement at the vararg's offsets. Its line therefore comes back before each element store's
/// `[array, index]` prefix and before the final array load, while each element marks its own line.
fn mark_array_line(emitter: &mut Emitter<'_>, array: NewArray<'_>, code: &mut CodeBuilder) {
    if let Some(source) = array.source {
        emitter.mark_expression_start(source, code);
    }
}

/// `anewarray` of `element_type`'s class over the length on the stack, preceded by kotlinc's
/// `reifiedOperationMarker(0, argument)` (`NEW_ARRAY`) when `reified_marker` names one
/// (`ExpressionCodegen.newArrayInstruction`).
pub(super) fn emit_reference_new_array(
    emitter: &mut Emitter<'_>,
    element_type: Ty,
    reified_marker: Option<&str>,
    code: &mut CodeBuilder,
) {
    if let Some(argument) = reified_marker {
        code.push_int(0, emitter.cw);
        code.push_string(argument, emitter.cw);
        let marker = emitter.cw.methodref(
            "kotlin/jvm/internal/Intrinsics",
            "reifiedOperationMarker",
            "(ILjava/lang/String;)V",
        );
        code.invokestatic(marker, 2, 0);
    }
    let class = emitter
        .cw
        .class_ref(&krusty::jvm::names::anewarray_element_class(element_type));
    code.anewarray(class);
}

/// Emit one checked vararg value. Spread validation and both physical array-building strategies
/// live here so frame-recording elements cannot accidentally be handled by only one call shape.
pub(super) fn emit(
    emitter: &mut Emitter<'_>,
    array: NewArray<'_>,
    elements: &[u32],
    spreads: &[bool],
    code: &mut CodeBuilder,
) {
    let array_type = array.ty;
    if spreads.len() != elements.len() {
        emitter
            .run
            .set_emit_error("vararg spread flags do not match the element list".to_string());
        return;
    }
    let ir = emitter.ir;
    let (elements, spreads, components) = flatten_spread_inputs(ir, elements, spreads);
    let (elements, spreads) = (elements.as_slice(), spreads.as_slice());
    if !spreads.iter().any(|&spread| spread) {
        emit_packed_array(emitter, array, elements, &components, code);
        return;
    }

    let element_type = array_jvm_element(array_type);
    if is_kept_spread(ir, elements, spreads) {
        emitter.emit_value(elements[0], code);
        return;
    }

    let narrow = !array
        .source
        .is_some_and(|source| emitter.erased_results.contains(&source));

    // A spread builder is stored and reloaded around each element. An element that cannot carry
    // the reloaded builder (see `spills_operand_prefix`) is evaluated with every other element on
    // an empty stack first, preserving source order and exactly-once evaluation.
    let temps = elements
        .iter()
        .any(|&element| emitter.spills_operand_prefix(element))
        .then(|| {
            if !(elements.len() == 1 && spreads[0]) && !element_type.is_jvm_scalar() {
                elements
                    .iter()
                    .enumerate()
                    .map(|(index, &element)| {
                        let ty = if spreads[index] {
                            emitter.emit_value(element, code);
                            emitter.value_ty(element)
                        } else {
                            emitter.emit_reference_array_element(element, code)
                        };
                        emitter.spill_operand(element, ty, code)
                    })
                    .collect()
            } else {
                emitter.spill_to_temps(elements, code)
            }
        });
    if elements.len() == 1 && spreads[0] {
        if element_type.is_jvm_scalar() {
            emit_primitive_copy(
                emitter,
                array,
                element_type,
                elements[0],
                temps.as_deref(),
                code,
            );
        } else {
            emit_reference_copy(
                emitter,
                array,
                array_type,
                elements[0],
                temps.as_deref(),
                narrow,
                code,
            );
        }
    } else if element_type.is_jvm_scalar() {
        emit_primitive_spread(
            emitter,
            array,
            element_type,
            elements,
            spreads,
            temps.as_deref(),
            code,
        );
    } else {
        emit_reference_spread(
            emitter,
            array,
            element_type,
            Elements {
                values: elements,
                spreads,
                components: &components,
            },
            temps.as_deref(),
            narrow,
            code,
        );
    }
    if let Some(temps) = temps {
        emitter.release_operand_spills(&temps);
    }
}

/// One element of a vararg array after spread literals are flattened into it.
struct FlatElement {
    value: u32,
    spread: bool,
    /// The element type of the spread literal the value was written in, when it was. The value is
    /// adapted to that type, as the literal's own array would have stored it: an `Int` from
    /// `*arrayOf<Int>(1)` is boxed to `Integer` before it joins an `Object[]`.
    component: Option<Ty>,
}

/// The elements of a reference vararg array, with the type each one is adapted to.
struct Elements<'a> {
    values: &'a [u32],
    spreads: &'a [bool],
    components: &'a [Option<Ty>],
}

fn flatten_spread_inputs(
    ir: &IrFile,
    elements: &[u32],
    spreads: &[bool],
) -> (Vec<u32>, Vec<bool>, Vec<Option<Ty>>) {
    let mut flat = Vec::with_capacity(elements.len());
    flatten_spread_literals(ir, elements, spreads, None, &mut flat);
    let values = flat.iter().map(|element| element.value).collect();
    let flat_spreads = flat.iter().map(|element| element.spread).collect();
    let components = flat.iter().map(|element| element.component).collect();
    (values, flat_spreads, components)
}

/// kotlinc's `VarargLowering` does not copy an array literal spread into a vararg
/// (`g(*arrayOf(a, b), c)`): the literal's elements join the enclosing array in place, under the
/// enclosing vararg's line, so an empty `arrayOf()` adds nothing. `emptyArray()` is no literal
/// and stays a spread.
fn flatten_spread_literals(
    ir: &IrFile,
    elements: &[u32],
    spreads: &[bool],
    component: Option<Ty>,
    flat: &mut Vec<FlatElement>,
) {
    for (&element, &spread) in elements.iter().zip(spreads) {
        match ir.expr(element) {
            IrExpr::Vararg {
                array_type,
                elements: literal,
                spreads: literal_spreads,
                ..
            } if spread
                && (!literal.is_empty() || ir.factory_line(element).is_some())
                && literal.len() == literal_spreads.len() =>
            {
                let literal_component = Some(array_jvm_element(array_type));
                flatten_spread_literals(ir, literal, literal_spreads, literal_component, flat);
            }
            _ => flat.push(FlatElement {
                value: element,
                spread,
                component,
            }),
        }
    }
}

/// The scalar a reference array boxes element `index` to: the type of the literal it was
/// flattened from, or the array's own element type.
fn element_box_adapter(components: &[Option<Ty>], index: usize, element_type: Ty) -> Option<Ty> {
    let component = components.get(index).copied().flatten();
    reference_array_scalar_adapter(component.unwrap_or(element_type))
}

/// `Arrays.copyOf(array, array.length)` for one existing reference array. The erased overload
/// returns `Object[]`; standalone emitters request `narrow` when no downstream consumer adapts the
/// stack array.
fn emit_reference_copy(
    emitter: &mut Emitter<'_>,
    array: NewArray<'_>,
    array_type: &Ty,
    element: u32,
    temps: Option<&[(u16, Ty, super::backend_temporaries::TemporaryLease)]>,
    narrow: bool,
    code: &mut CodeBuilder,
) {
    place_array_and_length(emitter, array, element, temps, !narrow, code);
    let copy = emitter.cw.methodref(
        "java/util/Arrays",
        "copyOf",
        "([Ljava/lang/Object;I)[Ljava/lang/Object;",
    );
    code.invokestatic(copy, 2, 1);
    let object_array = "[Ljava/lang/Object;";
    let target = type_descriptor(ir_ty_to_jvm(array_type));
    if narrow && target != object_array {
        let array_class = emitter.cw.class_ref(&target);
        code.checkcast(array_class);
    }
}

/// Whether this vararg lowers via `Arrays.copyOf(Object[], int)` or
/// `SpreadBuilder.toArray(Object[])`, leaving an erased `Object[]` on the stack for the
/// enclosing consumer to narrow only when its target type requires a specific array class.
pub(crate) fn produces_erased_reference_spread(
    ir: &IrFile,
    array_type: &Ty,
    elements: &[u32],
    spreads: &[bool],
) -> bool {
    if spreads.len() != elements.len() || array_jvm_element(array_type).is_jvm_scalar() {
        return false;
    }
    let (values, flat_spreads, _) = flatten_spread_inputs(ir, elements, spreads);
    if !flat_spreads.iter().any(|&spread| spread) {
        return false;
    }
    !is_kept_spread(ir, &values, &flat_spreads)
}

/// A sole spread of an array constructed for this argument is that array. Every other sole spread
/// is `Arrays.copyOf(array, array.length)`, so the caller's array is not aliased; that includes
/// `emptyArray()`, which kotlinc's `VarargLowering` does not count as a construction.
fn is_kept_spread(ir: &IrFile, elements: &[u32], spreads: &[bool]) -> bool {
    elements.len() == 1 && spreads[0] && constructs_array(ir, elements[0])
}

/// Whether `expression` is an array constructor or `arrayOfNulls`: the allocation itself, or the
/// block that allocates an array into a temporary, fills it in a loop that marks no line, and reads
/// it back.
fn constructs_array(ir: &IrFile, expression: u32) -> bool {
    match ir.expr(expression) {
        IrExpr::NewArray { .. } => true,
        IrExpr::Block {
            stmts,
            value: Some(value),
        } => {
            let IrExpr::GetValue(array) = ir.expr(*value) else {
                return false;
            };
            stmts.last().is_some_and(|&fill| {
                matches!(ir.expr(fill), IrExpr::While { .. }) && ir.is_positionless(fill)
            }) && stmts.iter().any(|&statement| {
                matches!(ir.expr(statement), IrExpr::Variable { index, init: Some(init), .. }
                    if index == array && matches!(ir.expr(*init), IrExpr::NewArray { .. }))
            })
        }
        _ => false,
    }
}

fn emit_primitive_spread(
    emitter: &mut Emitter<'_>,
    array: NewArray<'_>,
    element_type: Ty,
    elements: &[u32],
    spreads: &[bool],
    temps: Option<&[(u16, Ty, super::backend_temporaries::TemporaryLease)]>,
    code: &mut CodeBuilder,
) {
    let Some((builder, add_desc, array_desc)) = primitive_spread_builder(element_type) else {
        emitter
            .run
            .set_emit_error("primitive vararg spread has no platform builder".to_string());
        return;
    };
    let class = emitter.cw.class_ref(builder);
    code.new_obj(class);
    code.dup();
    code.push_int(elements.len() as i32, emitter.cw);
    let init = emitter.cw.methodref(builder, "<init>", "(I)V");
    code.invokespecial(init, 1, 0);
    // kotlinc parks the builder in a local and reloads it for every `add` / `addSpread` / `toArray`.
    let builder_ty = Ty::obj(builder);
    let held = emitter.frame.enter_temp(TempRole::VarargArray, builder_ty);
    let builder_slot = held.slot();
    store(builder_ty, builder_slot, code);
    let builder_lease = emitter.lease_frame_temporary(held, builder_ty);
    for (index, &element) in elements.iter().enumerate() {
        mark_array_line(emitter, array, code);
        load(builder_ty, builder_slot, code);
        if let Some(temps) = temps {
            let (slot, ty, _) = temps[index];
            load(ty, slot, code);
        } else {
            emitter.emit_value(element, code);
        }
        mark_array_line(emitter, array, code);
        if spreads[index] {
            let add_spread = emitter
                .cw
                .methodref(builder, "addSpread", "(Ljava/lang/Object;)V");
            code.invokevirtual(add_spread, 1, 0);
        } else {
            let add = emitter.cw.methodref(builder, "add", add_desc);
            code.invokevirtual(add, slot_words(element_type) as i32, 0);
        }
    }
    mark_array_line(emitter, array, code);
    load(builder_ty, builder_slot, code);
    let to_array = emitter
        .cw
        .methodref(builder, "toArray", &format!("(){array_desc}"));
    code.invokevirtual(to_array, 0, 1);
    emitter.release_temporary(builder_lease);
}

/// `Arrays.copyOf(array, array.length)` for one existing primitive array. A local is loaded twice;
/// any other producer is stored once and then loaded twice.
fn emit_primitive_copy(
    emitter: &mut Emitter<'_>,
    array: NewArray<'_>,
    element_type: Ty,
    element: u32,
    temps: Option<&[(u16, Ty, super::backend_temporaries::TemporaryLease)]>,
    code: &mut CodeBuilder,
) {
    let Some((_, _, array_desc)) = primitive_spread_builder(element_type) else {
        emitter
            .run
            .set_emit_error("primitive vararg spread has no platform copy".to_string());
        return;
    };
    place_array_and_length(emitter, array, element, temps, false, code);
    let copy = emitter.cw.methodref(
        "java/util/Arrays",
        "copyOf",
        &format!("({array_desc}I){array_desc}"),
    );
    code.invokestatic(copy, 2, 1);
}

fn is_nested_array_invoke_parameter(emitter: &Emitter<'_>, local: ExprId) -> bool {
    use krusty::ir::{IrGeneratedParameterRole, IrParameterRole};

    if !type_descriptor(emitter.value_ty(local)).starts_with("[[") {
        return false;
    }
    let (Some(function), IrExpr::GetValue(value)) = (emitter.function, emitter.ir.expr(local))
    else {
        return false;
    };
    let Some(ordinal) = value.checked_sub(1) else {
        return false;
    };
    let Some(carrier) = emitter.ir.functions[function as usize]
        .dispatch_receiver
        .and_then(|owner| emitter.ir.class_id_by_name(owner))
        .and_then(|class| emitter.ir.classes[class as usize].func_ref.as_ref())
    else {
        return false;
    };
    carrier.invoke == Some(function)
        && emitter
            .ir
            .function_parameter_identities(function)
            .and_then(|parameters| parameters.get(ordinal as usize))
            .is_some_and(|parameter| {
                parameter.role
                    == IrParameterRole::Generated(IrGeneratedParameterRole::ReferenceInvokeValue {
                        ordinal,
                    })
            })
}

/// The bytecode-inlined call that `element` narrows, when it is a coercion of one.
fn narrowed_inlined_call(ir: &krusty::ir::IrFile, element: u32) -> Option<u32> {
    match ir.expr(element) {
        IrExpr::TypeOp {
            op: krusty::ir::IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } if crate::line_numbers::is_bytecode_inlined_call(ir, *arg) => Some(*arg),
        _ => None,
    }
}

fn place_array_and_length(
    emitter: &mut Emitter<'_>,
    array: NewArray<'_>,
    element: u32,
    temps: Option<&[(u16, Ty, super::backend_temporaries::TemporaryLease)]>,
    consumed_reference_copy: bool,
    code: &mut CodeBuilder,
) {
    if let Some(temps) = temps {
        let (slot, ty, _) = temps[0];
        load(ty, slot, code);
        load(ty, slot, code);
        code.arraylength();
        return;
    }
    let local = match emitter.ir.expr(element) {
        IrExpr::GetValue(_) => Some(element),
        IrExpr::TypeOp {
            op: krusty::ir::IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } if matches!(emitter.ir.expr(*arg), IrExpr::GetValue(_))
            && type_descriptor(emitter.value_ty(*arg))
                == type_descriptor(emitter.value_ty(element)) =>
        {
            Some(*arg)
        }
        _ => None,
    };
    if let Some(local) = local {
        // A callable reference's nested array keeps its checked invoke parameter type. The
        // generated spread reads that parameter as Object[] for both copyOf operands.
        let cast = (consumed_reference_copy && is_nested_array_invoke_parameter(emitter, local))
            .then(|| emitter.cw.class_ref("[Ljava/lang/Object;"));
        for operand in [element, local] {
            emitter.emit_value(operand, code);
            if let Some(class) = cast {
                code.checkcast(class);
            }
        }
        code.arraylength();
        return;
    }
    // The local holding the array for copyOf owns its slot before the spread expression runs.
    // The initializer can introduce locals of its own, including an array it packs in a temp.
    let ty = emitter.value_ty(element);
    let held = emitter.frame.enter_temp(TempRole::VarargArray, ty);
    let slot = held.slot();
    let enclosing = std::mem::replace(
        &mut emitter.operand_lines.array_temporary_initializer,
        narrowed_inlined_call(emitter.ir, element),
    );
    emitter.emit_value(element, code);
    emitter.operand_lines.array_temporary_initializer = enclosing;
    // The temporary is a variable declaration at the vararg's offsets: kotlinc marks its line at
    // the store.
    mark_array_line(emitter, array, code);
    store(ty, slot, code);
    let lease = emitter.lease_frame_temporary(held, ty);
    load(ty, slot, code);
    load(ty, slot, code);
    code.arraylength();
    emitter.release_temporary(lease);
}

fn emit_reference_spread(
    emitter: &mut Emitter<'_>,
    array: NewArray<'_>,
    element_type: Ty,
    elements: Elements<'_>,
    temps: Option<&[(u16, Ty, super::backend_temporaries::TemporaryLease)]>,
    narrow: bool,
    code: &mut CodeBuilder,
) {
    let Elements {
        values: elements,
        spreads,
        components,
    } = elements;
    let builder = "kotlin/jvm/internal/SpreadBuilder";
    let class = emitter.cw.class_ref(builder);
    code.new_obj(class);
    code.dup();
    code.push_int(elements.len() as i32, emitter.cw);
    let init = emitter.cw.methodref(builder, "<init>", "(I)V");
    code.invokespecial(init, 1, 0);
    // kotlinc parks the builder in a local and reloads it for every `add` / `addSpread`, then
    // sizes the result array from it: `toArray(new T[builder.size()])`.
    let builder_ty = Ty::obj(builder);
    let held = emitter.frame.enter_temp(TempRole::VarargArray, builder_ty);
    let builder_slot = held.slot();
    store(builder_ty, builder_slot, code);
    let builder_lease = emitter.lease_frame_temporary(held, builder_ty);
    for (index, &element) in elements.iter().enumerate() {
        mark_array_line(emitter, array, code);
        load(builder_ty, builder_slot, code);
        let produced = if let Some(temps) = temps {
            let (slot, ty, _) = temps[index];
            load(ty, slot, code);
            ty
        } else if spreads[index] {
            emitter.emit_value(element, code);
            emitter.value_ty(element)
        } else {
            emitter.emit_reference_array_element(element, code)
        };
        let method = if spreads[index] {
            emitter
                .cw
                .methodref(builder, "addSpread", "(Ljava/lang/Object;)V")
        } else {
            let box_element = element_box_adapter(components, index, element_type);
            box_reference_scalar(emitter, box_element, produced, code);
            emitter
                .cw
                .methodref(builder, "add", "(Ljava/lang/Object;)V")
        };
        mark_array_line(emitter, array, code);
        code.invokevirtual(method, 1, 0);
    }
    mark_array_line(emitter, array, code);
    load(builder_ty, builder_slot, code);
    load(builder_ty, builder_slot, code);
    let size = emitter.cw.methodref(builder, "size", "()I");
    code.invokevirtual(size, 0, 1);
    emit_reference_new_array(emitter, element_type, array.reified_marker, code);
    let to_array = emitter.cw.methodref(
        builder,
        "toArray",
        "([Ljava/lang/Object;)[Ljava/lang/Object;",
    );
    code.invokevirtual(to_array, 1, 1);
    let target = type_descriptor(ir_ty_to_jvm(array.ty));
    if narrow && target != "[Ljava/lang/Object;" {
        let array_class = emitter.cw.class_ref(&target);
        code.checkcast(array_class);
    }
    emitter.release_temporary(builder_lease);
}

/// Build a packed array through the next local slot, matching kotlinc's evaluation and frame shape.
pub(super) fn emit_packed_array(
    emitter: &mut Emitter<'_>,
    array: NewArray<'_>,
    elements: &[u32],
    components: &[Option<Ty>],
    code: &mut CodeBuilder,
) {
    let array_type = array.ty;
    let element_type = array_jvm_element(array_type);
    let reference_array = array_type.is_reference_array();
    // An element that cannot carry `[array, index]` on the stack (see `spills_operand_prefix`),
    // such as a branchy inlined `takeUnless { … }`, is evaluated with every other element into
    // temps first, on a clean stack. Element evaluation stays left-to-right; an ordinary branchy
    // element keeps the pair on the stack, as kotlinc does.
    if elements
        .iter()
        .any(|&element| emitter.spills_operand_prefix(element))
    {
        emit_packed_array_through_temps(emitter, array, elements, components, code);
        return;
    }
    code.push_int(elements.len() as i32, emitter.cw);
    if element_type.is_jvm_scalar() && !reference_array {
        code.newarray(prim_newarray_atype(element_type));
    } else {
        // Nullability does not change the reference array class.
        emit_reference_new_array(emitter, element_type, array.reified_marker, code);
    }
    // No element is stored, so the fresh array stays on the stack. An `@InlineOnly` spread then
    // duplicates it (`aload; aload; arraylength`) instead of parking an empty array in a local.
    if elements.is_empty() {
        return;
    }

    let array_type = ir_ty_to_jvm(array_type);
    let temporary = emitter.frame.enter_temp(TempRole::VarargArray, array_type);
    let slot = temporary.slot();
    store(array_type, slot, code);
    let array_lease = emitter.lease_frame_temporary(temporary, array_type);

    let (store_op, width) = array_store_op(element_type, reference_array);
    for (index, &element) in elements.iter().enumerate() {
        let box_element = reference_array
            .then(|| element_box_adapter(components, index, element_type))
            .flatten();
        mark_array_line(emitter, array, code);
        load(array_type, slot, code);
        code.push_int(index as i32, emitter.cw);
        let produced = if reference_array {
            emitter.emit_reference_array_element(element, code)
        } else {
            emitter.emit_value(element, code);
            emitter.value_ty(element)
        };
        // A nullable unsigned element is already the boxed value (or null). Boxing again calls
        // `box-impl` on a reference.
        box_reference_scalar(emitter, box_element, produced, code);
        code.array_store(store_op, width);
    }

    mark_array_line(emitter, array, code);
    load(array_type, slot, code);
    emitter.release_temporary(array_lease);
}

/// Build the same packed array with every element evaluated into a temp first. Used when any element
/// introduces control flow; see the caller for why the stack must be clean at that point.
fn emit_packed_array_through_temps(
    emitter: &mut Emitter<'_>,
    array: NewArray<'_>,
    elements: &[u32],
    components: &[Option<Ty>],
    code: &mut CodeBuilder,
) {
    let array_type = array.ty;
    let element_type = array_jvm_element(array_type);
    let reference_array = array_type.is_reference_array();
    let temps = if reference_array {
        elements
            .iter()
            .map(|&element| {
                let ty = emitter.emit_reference_array_element(element, code);
                emitter.spill_operand(element, ty, code)
            })
            .collect()
    } else {
        emitter.spill_to_temps(elements, code)
    };

    mark_array_line(emitter, array, code);
    code.push_int(elements.len() as i32, emitter.cw);
    if element_type.is_jvm_scalar() && !reference_array {
        code.newarray(prim_newarray_atype(element_type));
    } else {
        emit_reference_new_array(emitter, element_type, array.reified_marker, code);
    }

    let jvm_array_type = ir_ty_to_jvm(array_type);
    let temporary = emitter
        .frame
        .enter_temp(TempRole::VarargArray, jvm_array_type);
    let slot = temporary.slot();
    store(jvm_array_type, slot, code);
    let array_lease = emitter.lease_frame_temporary(temporary, jvm_array_type);

    let (store_op, width) = array_store_op(element_type, reference_array);
    for (index, &(temp_slot, temp_ty, _)) in temps.iter().enumerate() {
        let box_element = reference_array
            .then(|| element_box_adapter(components, index, element_type))
            .flatten();
        mark_array_line(emitter, array, code);
        load(jvm_array_type, slot, code);
        code.push_int(index as i32, emitter.cw);
        load(temp_ty, temp_slot, code);
        box_reference_scalar(emitter, box_element, temp_ty, code);
        code.array_store(store_op, width);
    }

    // Newest first: the array was entered above the element temporaries.
    mark_array_line(emitter, array, code);
    load(jvm_array_type, slot, code);
    emitter.release_temporary(array_lease);
    emitter.release_operand_spills(&temps);
}

#[cfg(test)]
mod tests {
    use crate::ir_emit::invariant_tests::emit_for_test;
    use crate::ir_emit::EmitRun;
    use krusty::ir::{Callee, IrExpr, IrFile, IrFunction, IrIntrinsic, IrKlibChecks, IrTypeOp};
    use krusty::jvm::classreader::read_method_code;
    use krusty::types::Ty;

    fn add_erased_fizz(ir: &mut IrFile) -> u32 {
        let param = ir.add_expr(IrExpr::GetValue(0));
        let returned = ir.add_expr(IrExpr::Return(Some(param)));
        ir.add_fun(IrFunction {
            name: "fizz".into(),
            params: vec![Ty::obj("java/lang/Object")],
            ret: Ty::obj("java/lang/Object"),
            body: Some(returned),
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![None],
        })
    }

    fn erased_generic_call(ir: &mut IrFile, fizz: u32, arg: u32) -> u32 {
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Local {
                function: fizz,
                type_arguments: Box::default(),
            }),
            dispatch_receiver: None,
            args: vec![arg],
        });
        ir.set_physical_type(call, Ty::obj("java/lang/Object"));
        ir.add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, call, Ty::Int))
    }

    #[test]
    fn reference_array_stores_keep_erased_generic_call_results_in_object_slot() {
        let mut ir = IrFile::default();
        let fizz = add_erased_fizz(&mut ir);
        let obj_arg = ir.add_expr(IrExpr::GetValue(0));
        let element = erased_generic_call(&mut ir, fizz, obj_arg);
        let array = ir.add_expr(IrExpr::Vararg {
            array_type: Ty::obj_args("kotlin/Array", &[Ty::Int]),
            spreads: vec![false],
            elements: vec![element],
            spreads_read_when_filled: IrKlibChecks::default(),
        });
        let returned = ir.add_expr(IrExpr::Return(Some(array)));
        ir.add_fun(IrFunction {
            name: "pack".into(),
            params: vec![Ty::obj("java/lang/Object")],
            ret: Ty::obj_args("kotlin/Array", &[Ty::Int]),
            body: Some(returned),
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![None],
        });

        let target_array = ir.add_expr(IrExpr::GetValue(0));
        let index = ir.add_expr(IrExpr::Const(krusty::ir::IrConst::Int(0)));
        let set_arg = ir.add_expr(IrExpr::GetValue(1));
        let set_value = erased_generic_call(&mut ir, fizz, set_arg);
        let store = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Intrinsic {
                operation: IrIntrinsic::array_set(),
                ret: Ty::Unit,
            }),
            dispatch_receiver: Some(target_array),
            args: vec![index, set_value],
        });
        let ret_unit = ir.add_expr(IrExpr::Return(None));
        let set_body = ir.add_expr(IrExpr::Block {
            stmts: vec![store, ret_unit],
            value: None,
        });
        ir.add_fun(IrFunction {
            name: "writeAt".into(),
            params: vec![
                Ty::obj_args("kotlin/Array", &[Ty::Int]),
                Ty::obj("java/lang/Object"),
            ],
            ret: Ty::Unit,
            body: Some(set_body),
            is_static: true,
            dispatch_receiver: None,
            param_checks: vec![None, None],
        });

        let run = EmitRun::default();
        let classes = emit_for_test(&ir, "ArraySlotFixtureKt", &run)
            .unwrap_or_else(|| panic!("emission failed: {:?}", run.emit_error()));
        let (_, facade) = classes
            .iter()
            .find(|(name, _)| name == "ArraySlotFixtureKt")
            .expect("facade class");

        // iconst_1; anewarray Integer; astore_1; aload_1; iconst_0; aload_0; invokestatic fizz; aastore; aload_1; areturn
        let pack = read_method_code(facade, "pack", "(Ljava/lang/Object;)[Ljava/lang/Integer;")
            .expect("pack code");
        assert_eq!(pack.code.len(), 14, "pack bytecode: {:02x?}", pack.code);
        assert_eq!(
            [
                pack.code[0],
                pack.code[1],
                pack.code[4],
                pack.code[5],
                pack.code[6],
                pack.code[7],
                pack.code[8],
                pack.code[11],
                pack.code[12],
                pack.code[13],
            ],
            [0x04, 0xbd, 0x4c, 0x2b, 0x03, 0x2a, 0xb8, 0x53, 0x2b, 0xb0]
        );

        // aload_0; iconst_0; aload_1; invokestatic fizz; aastore; return
        let write_at = read_method_code(
            facade,
            "writeAt",
            "([Ljava/lang/Integer;Ljava/lang/Object;)V",
        )
        .expect("writeAt code");
        assert_eq!(
            write_at.code.len(),
            8,
            "writeAt bytecode: {:02x?}",
            write_at.code
        );
        assert_eq!(
            [
                write_at.code[0],
                write_at.code[1],
                write_at.code[2],
                write_at.code[3],
                write_at.code[6],
                write_at.code[7],
            ],
            [0x2a, 0x03, 0x2b, 0xb8, 0x53, 0xb1]
        );
    }
}
