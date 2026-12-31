//! Debug tables for primary constructors and synthesized class members.

use super::*;

type VcDebugMethod = (String, String, Vec<(String, String, u16)>);

/// What emitting the primary constructor recorded for its debug tables.
#[derive(Default)]
pub(super) struct PrimaryConstructorDebug<'a> {
    /// The primary constructor method emission actually produced and the source-mapped body offset
    /// it reached after any parameter guards. Neither the physical descriptor nor the bytecode
    /// position may be reconstructed later from fields or semantic constructor arguments.
    pub(super) method: Option<(&'a str, u16)>,
    /// Extra ctor LineNumberTable entries (body-property initializers + the trailing `return`),
    /// with their real pcs captured during emission. Empty ⇒ the ctor gets kotlinc's single entry.
    pub(super) lines: &'a [(u16, u32)],
    /// Offsets in `lines` where a store writes its line again after an inlined value.
    pub(super) restored_lines: &'a [u16],
    pub(super) init_locals: &'a [(u16, u16, u16, String, String)],
}

pub(super) fn attach_synth_debug_tables(
    ir: &IrFile,
    override_results: &crate::override_results::OverrideResults,
    c: &krusty::ir::IrClass,
    cw: &mut ClassWriter,
    param_assertions: bool,
    constructor: PrimaryConstructorDebug<'_>,
) {
    let PrimaryConstructorDebug {
        method: primary_ctor_debug,
        lines: ctor_lines,
        restored_lines,
        init_locals,
    } = constructor;
    let line = c.decl_line;
    // A class with no declaration behind it has no line, but its members still have locals.
    if line == 0 && ir.declarationless_class(c.fq_name_id()).is_none() {
        return;
    }
    let at = |pc: u16, line: u32| (line != 0).then_some((pc, line));
    let desc = |t: Ty| krusty::jvm::names::type_descriptor(t);
    let slot_size = |t: Ty| -> u16 {
        match desc(t).as_str() {
            "J" | "D" => 2,
            _ => 1,
        }
    };
    // `aload <slot>` byte length: 1 (aload_0..3), 2 (aload u1), or 4 (wide aload u2). Synthesized
    // setter debug still uses this until those accessors carry their own emission provenance too.
    let aload_len = |slot: u16| -> u16 {
        if slot <= 3 {
            1
        } else if slot <= 255 {
            2
        } else {
            4
        }
    };
    let this_desc = format!("L{};", c.fq_name());
    // A data class's `copy` parameters are exactly its property-backed constructor parameters.
    // This is not the primary constructor's physical descriptor (plain parameters may also exist
    // there), so keep the two identities deliberately separate.
    // Primary constructor: `this` + one local per ctor parameter (a property-backed param). An
    // `enum class`'s ctor is `(String name, int ordinal, …declared params)`: kotlinc prepends the two
    // synthetic `Enum` parameters and names them `$enum$name` / `$enum$ordinal` in the LVT.
    let is_enum = c.is_enum;
    let mut ctor_locals = vec![("this".to_string(), this_desc.clone(), 0u16)];
    let mut slot = 1u16;
    if is_enum {
        ctor_locals.push((
            "$enum$name".to_string(),
            "Ljava/lang/String;".to_string(),
            slot,
        ));
        ctor_locals.push(("$enum$ordinal".to_string(), "I".to_string(), slot + 1));
        slot += 2;
    }
    // Before Kotlin 2.4.20 an anonymous context parameter has no LVT row; since then its generated
    // reflection/assertion label names the physical constructor local too.
    let constructor_locals = crate::parameter_names::constructor_local_variables(ir, c);
    let arguments = c.ctor_args.iter().zip(constructor_locals).collect();
    for (argument, name) in super::capture_order::physical(ir, c, arguments) {
        if let Some(name) = name {
            ctor_locals.push((name, local_variable_desc(argument.ty), slot));
        }
        slot += slot_size(argument.ty);
    }
    let this_only = [("this".to_string(), this_desc.clone(), 0u16)];
    // kotlinc maps the `super()` call to where the DECLARATION starts — annotations included — and
    // the ctor's trailing `return` (pushed into `ctor_lines` by the emitter) back to the class
    // HEADER line. The two coincide unless an annotation sits on its own line above the header.
    let ctor_start_line = c.primary_delegation_line().unwrap_or(line);
    if let Some((ctor_desc, ctor_pc)) = primary_ctor_debug {
        cw.reserve_ranged_local_names(init_locals);
        cw.set_method_debug(
            "<init>",
            ctor_desc,
            at(ctor_pc, ctor_start_line),
            &ctor_locals,
        );
        cw.prepend_ranged_locals("<init>", ctor_desc, init_locals);
        if !ctor_lines.is_empty() {
            // A script's delegation has no line of its own; its first entry is its operands'. An
            // inner class's pre-super `this$0` store also opens `ctor_lines` at `ctor_pc`.
            let mut entries =
                if c.is_script || ctor_lines.first().is_some_and(|&(pc, _)| pc == ctor_pc) {
                    Vec::new()
                } else {
                    vec![(ctor_pc, ctor_start_line)]
                };
            entries.extend_from_slice(ctor_lines);
            // kotlinc never emits two consecutive entries for the same line — a run of stores on the
            // class-declaration line (a single-line `class C(val a: Int)`) collapses to one entry —
            // except where a store writes its line again after an inlined value.
            entries.dedup_by(|(pc, line), (_, previous)| {
                line == previous && !restored_lines.contains(pc)
            });
            cw.set_method_lines("<init>", ctor_desc, &entries);
        }
    }
    // A marker accessor gets the same locals as the primary constructor plus its synthetic marker.
    if has_ctor_marker_accessor(ir, c) {
        const MARKER: &str = "Lkotlin/jvm/internal/DefaultConstructorMarker;";
        let mut acc_locals = ctor_locals.clone();
        let marker_slot = c
            .fields
            .iter()
            .take(c.ctor_param_count as usize)
            .map(|f| slot_size(f.ty))
            .sum::<u16>()
            + 1;
        acc_locals.push((
            "$constructor_marker".to_string(),
            MARKER.to_string(),
            marker_slot,
        ));
        let acc_desc = format!("({}{MARKER})V", ctor_field_descs(ir, c));
        cw.set_method_debug("<init>", &acc_desc, None, &acc_locals);
    }
    // Synthesized property setters guard by the declared type's nullability, independent of the
    // constructor's exact `IrCtorArg.check` facts above: a value class may omit its
    // private-constructor guard while its public mutable-property setter still requires one.
    // Property accessors: getter has only `this`; a `var` setter also has its value parameter (named
    // `<set-?>` by kotlinc), guarded when the property type is a non-null reference.
    for (field_index, f) in c.fields.iter().enumerate() {
        // Compiler-generated storage backs no property, so it has no synthesized accessor.
        if f.is_compiler_generated() {
            continue;
        }
        // An accessor represented as a real function carries its own debug contract. Decide the
        // getter and setter independently: a `var` can declare one and retain the synthesized other.
        // The plugin-generated `descriptor` getter intentionally has NO line table, which this
        // class-level synthesis would otherwise overwrite with the declaration line.
        let declared_index = c
            .properties
            .iter()
            .position(|property| property.backing_field == Some(field_index as u32));
        let declared_property = declared_index.map(|index| &c.properties[index]);
        // The accessors' own type: an explicit backing field stores a narrower one.
        let accessor_ty = declared_index.map_or(f.ty, |index| {
            declared_property_accessor_jvm(ir, c, index as u32, f)
        });
        // A scalar getter result over a reference-returning overridden getter is the wrapper.
        let getter_result = if declared_index
            .is_some_and(|index| override_results.boxes_member_property(c.fq_name, index as u32))
        {
            Ty::nullable(f.ty)
        } else {
            accessor_ty
        };
        // A CTOR-parameter property's accessors sit on the class-declaration line; a BODY property's
        // sit on its own `val`/`var` line. A written default accessor has no function of its own, but
        // its source header still belongs to this exact declaration. Keep the backing-field join made
        // above: property spelling is metadata payload, not identity.
        let pline = match declared_property {
            Some(property)
                if property.origin == krusty::ir::IrPropertyOrigin::PluginDeclaration =>
            {
                0
            }
            declared => declared
                .map(|property| property.decl_line)
                .filter(|&line| line != 0)
                .unwrap_or(line),
        };
        let accessor_line = |line: u32| if line == 0 { pline } else { line };
        let getter_line = declared_property
            .map(|property| accessor_line(property.accessor_lines.getter))
            .unwrap_or(pline);
        let setter_line = declared_property
            .map(|property| accessor_line(property.accessor_lines.setter))
            .unwrap_or(pline);
        let (g, s) = accessor_jvm_names(ir, c, &f.name);
        let static_accessor = |side| {
            declared_property.is_some_and(|property| {
                super::jvm_static_members::singleton_static_accessor(c, property, side)
            })
        };
        if declared_property.is_none_or(|property| property.getter.is_none()) {
            let locals: &[(String, String, u16)] = if static_accessor(PropertyAccessorSide::Getter)
            {
                &[]
            } else {
                &this_only
            };
            cw.set_method_debug(
                &g,
                &format!("(){}", desc(getter_result)),
                at(0, getter_line),
                locals,
            );
        }
        // A plugin's `val` may keep its field mutable; it still has no setter.
        if !f.is_final()
            && declared_property.is_none_or(|property| property.is_var && property.setter.is_none())
        {
            let pd = desc(accessor_ty);
            // The setter's value param is slot 1 (`this`=0), or slot 0 of a static one: guard =
            // `aload`(value) + the `<set-?>` String's real ldc width + invokestatic(3).
            let value_slot = u16::from(!static_accessor(PropertyAccessorSide::Setter));
            let set_pc = if param_assertions && is_nonnull_reference_field(ir, f.ty) {
                aload_len(value_slot) + cw.string_ldc_len("<set-?>").unwrap_or(2) + 3
            } else {
                0
            };
            let mut locals = Vec::new();
            if value_slot == 1 {
                locals.push(("this".to_string(), this_desc.clone(), 0));
            }
            locals.push(("<set-?>".to_string(), pd.clone(), value_slot));
            cw.set_method_debug(&s, &format!("({pd})V"), at(set_pc, setter_line), &locals);
        }
    }
    // HOISTED companion properties: no companion field, but the delegating accessors get the same
    // debug shape kotlinc gives ordinary accessors (getter: `this` only; a `var` setter also has
    // its `<set-?>` value parameter, guarded when the property type is a non-null reference). An
    // explicit setter keeps its own header line; otherwise the setter uses the property line.
    // A `@JvmField` property has NO accessors — nothing to describe.
    for (property_index, property) in c.properties.iter().enumerate() {
        if property.backing_field.is_some()
            || static_fields::jvm_field_static_for(ir, c, property_index)
        {
            continue;
        }
        let Some(hoisted) = static_fields::hoisted_static_for(ir, c, property_index) else {
            continue;
        };
        let pline = if property.decl_line != 0 {
            property.decl_line
        } else {
            line
        };
        let pd = krusty::jvm::names::type_descriptor(jvm_declared_ty(&hoisted.ty));
        let (_, s) = accessor_jvm_names(ir, c, &property.name);
        let getter_line = if property.accessor_lines.getter != 0 {
            property.accessor_lines.getter
        } else {
            pline
        };
        // The getter is the companion's own function, under the JVM name it was finally given: a
        // value-class result mangles it (`getZero-eEFUqEU`), which the property's spelling does
        // not know. A private property has none.
        if let Some(getter) = property
            .getter
            .and_then(|getter| ir.functions.get(getter as usize))
        {
            cw.set_method_debug(
                &getter.name,
                &format!("(){pd}"),
                Some((0, getter_line)),
                &this_only,
            );
        }
        if hoisted.is_var {
            let setter_line = if property.accessor_lines.setter != 0 {
                property.accessor_lines.setter
            } else {
                pline
            };
            let set_pc = if param_assertions && is_nonnull_reference_field(ir, hoisted.ty) {
                aload_len(1) + cw.string_ldc_len("<set-?>").unwrap_or(2) + 3
            } else {
                0
            };
            cw.set_method_debug(
                &s,
                &format!("({pd})V"),
                Some((set_pc, setter_line)),
                &[
                    ("this".to_string(), this_desc.clone(), 0),
                    ("<set-?>".to_string(), pd.clone(), 1),
                ],
            );
        }
    }
    // A `@JvmInline value class`'s synthesized members: the static `-impl` family (taking the erased
    // underlying) and their instance delegators.
    for (name, d, locals) in &value_class_member_debug(c) {
        cw.set_method_debug(name, d, None, locals);
    }
}

/// The `LocalVariableTable` rows of a `@JvmInline value class`'s synthesized members, as `(name,
/// descriptor, locals)`: kotlinc gives each a LocalVariableTable but no LineNumberTable. The static
/// impls name their parameter positionally (`arg0`/`v`/`p1`/`p2`) except `constructor-impl`, which
/// keeps the property name.
pub(super) fn value_class_member_debug(c: &krusty::ir::IrClass) -> Vec<VcDebugMethod> {
    let this_desc = format!("L{};", c.fq_name());
    let Some(f0) = c.fields.first().filter(|_| c.is_value) else {
        return Vec::new();
    };
    let u = krusty::jvm::names::type_descriptor(f0.ty);
    let obj = "Ljava/lang/Object;".to_string();
    let w: u16 = if matches!(u.as_str(), "J" | "D") {
        2
    } else {
        1
    };
    let one = |n: &str, d: &String, slot: u16| vec![(n.to_string(), d.clone(), slot)];
    vec![
        (
            "toString-impl".into(),
            format!("({u})Ljava/lang/String;"),
            one("arg0", &u, 0),
        ),
        (
            "toString".into(),
            "()Ljava/lang/String;".into(),
            one("this", &this_desc, 0),
        ),
        (
            "hashCode-impl".into(),
            format!("({u})I"),
            one("arg0", &u, 0),
        ),
        ("hashCode".into(), "()I".into(), one("this", &this_desc, 0)),
        (
            "equals-impl".into(),
            format!("({u}Ljava/lang/Object;)Z"),
            vec![
                ("arg0".to_string(), u.clone(), 0),
                ("other".to_string(), obj.clone(), w),
            ],
        ),
        (
            "equals".into(),
            "(Ljava/lang/Object;)Z".into(),
            vec![
                ("this".to_string(), this_desc.clone(), 0),
                ("other".to_string(), obj.clone(), 1),
            ],
        ),
        (
            "constructor-impl".into(),
            format!("({u}){u}"),
            one(&f0.name, &u, 0),
        ),
        (
            "box-impl".into(),
            format!("({u}){this_desc}"),
            one("v", &u, 0),
        ),
        (
            "unbox-impl".into(),
            format!("(){u}"),
            one("this", &this_desc, 0),
        ),
        (
            "equals-impl0".into(),
            format!("({u}{u})Z"),
            vec![
                (
                    crate::parameter_names::value_class_equals_operand(1).to_string(),
                    u.clone(),
                    0,
                ),
                (
                    crate::parameter_names::value_class_equals_operand(2).to_string(),
                    u.clone(),
                    w,
                ),
            ],
        ),
    ]
}
