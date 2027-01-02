//! JVM emission of a constructor's DEFAULT-argument realizations.
//!
//! A constructor with defaulted parameters gets a synthetic `<init>(…, int mask,
//! DefaultConstructorMarker)` overload that fills each omitted slot and delegates to the real one,
//! and a constructor that is private for a representation reason gets a marker accessor. Both are
//! physical JVM shapes with no Kotlin declaration of their own, so they live here rather than in
//! the emitter facade.

use super::capture_order;
use super::frame_map::FrameKey;
use super::{
    default_mask_bit, default_mask_count, load, method_descriptor, slot_words, store, ClassWriter,
    CodeBuilder, EmitEnv, Emitter,
};
use crate::private_static_access::StaticOwner;
use krusty::ir::IrFile;
use krusty::types::{Ty, TypeName};

/// One constructor declaration's complete default-stub contract. Keeping these facts together
/// makes the selected declaration explicit at each emission site instead of coupling a long list
/// of positional arguments.
pub(super) struct ConstructorDefaultStub<'a> {
    pub(super) owner: &'a str,
    /// The constructed class and the ordinal of the constructor among its constructors.
    pub(super) constructor: (TypeName, u32),
    pub(super) facade: &'a str,
    /// Compiler-supplied parameters before the source declaration's parameters, in identity order.
    /// Enum constructors contribute `(name, ordinal)` here; captured/local constructors contribute
    /// their captures, which the stub takes and forwards in the owner's physical capture order.
    pub(super) prefix: &'a [Ty],
    /// How much of `prefix` is addressable by checked default expressions.
    pub(super) logical_prefix_count: usize,
    pub(super) real_params: &'a [Ty],
    pub(super) defaults: &'a [Option<u32>],
    /// A secondary constructor's entry and closing lines for the stub's `LineNumberTable`. `None`
    /// is the primary constructor's.
    pub(super) secondary_lines: Option<(u32, u32)>,
    /// Whether this exact declaration is hidden behind its marker accessor.
    pub(super) target_uses_marker_accessor: bool,
    /// Whether the declaration is `@Deprecated`; kotlinc repeats the classic attribute on the stub.
    pub(super) deprecated: bool,
    pub(super) access: u16,
}

/// Emit the synthetic `<init>(params…, int mask, DefaultConstructorMarker)` overload for one
/// constructor declaration. Unlike a `$default` method this is a constructor: `this` is slot 0,
/// the real parameters follow, then the mask and marker; masked slots are filled before delegation.
pub(super) fn emit_ctor_default_stub_with_prefix(
    ir: &IrFile,
    stub: ConstructorDefaultStub<'_>,
    cw: &mut ClassWriter,
    env: &EmitEnv,
) {
    emit_constructor_default_stub(ir, stub, None, cw, env);
}

/// A version overload passes the full declaration's ordinals for its retained parameters.
pub(super) fn emit_constructor_default_stub(
    ir: &IrFile,
    stub: ConstructorDefaultStub<'_>,
    parameter_ordinals: Option<&[usize]>,
    cw: &mut ClassWriter,
    env: &EmitEnv,
) {
    let ConstructorDefaultStub {
        owner,
        constructor: (owner_identity, ordinal),
        facade,
        prefix,
        logical_prefix_count,
        real_params,
        defaults,
        secondary_lines,
        target_uses_marker_accessor,
        deprecated,
        access,
    } = stub;
    debug_assert!(logical_prefix_count <= prefix.len());
    let n = real_params.len();
    let owner_class = ir
        .class_id_by_name(owner_identity)
        .and_then(|id| ir.classes.get(id as usize))
        .expect("constructor default stub owner must exist in IR");
    let mask_shift = class_constructor_default_mask_shift(owner_class);
    let mask_count = default_mask_count(mask_shift + n);
    let marker = Ty::obj("kotlin/jvm/internal/DefaultConstructorMarker");
    // `prefix_identities[position]` is the prefix entry the stub takes at that physical position.
    let prefix_identities =
        capture_order::physical_for(ir, owner_identity, (0..prefix.len()).collect());
    let physical_params = prefix_identities
        .iter()
        .map(|&index| prefix[index])
        .chain(real_params.iter().copied())
        .collect::<Vec<_>>();
    // The entry takes some parameters boxed, which the constructor itself takes as carriers.
    let boxed: Vec<Option<Ty>> = (0..n)
        .map(|index| {
            let position = parameter_ordinals.map_or(index, |ordinals| ordinals[index]);
            crate::value_classes::constructor_entry_box(ir, owner_identity, ordinal, position)
        })
        .collect();
    let entry_params = real_params
        .iter()
        .zip(&boxed)
        .map(|(&real, boxed)| boxed.unwrap_or(real))
        .collect::<Vec<_>>();
    let mut stub_params = prefix_identities
        .iter()
        .map(|&index| prefix[index])
        .chain(entry_params.iter().copied())
        .collect::<Vec<_>>();
    stub_params.extend(std::iter::repeat_n(Ty::Int, mask_count));
    stub_params.push(marker);
    let desc = method_descriptor(&stub_params, Ty::Unit);
    // ASM's `visitMethod` interns the stub's name and descriptor before its body's constants.
    cw.reserve_method_pool("<init>", &desc, None, &[]);
    // The FILE facade, not the class. A default initializer is ordinary file-level code that happens
    // to run inside the constructor; same-file top-level calls still belong to the facade.
    let mut e = Emitter::new(
        ir,
        cw,
        env,
        super::EmitterOwner {
            static_owner: Some(StaticOwner::Class(owner_identity)),
            owner,
            facade,
        },
        Ty::Unit,
        defaults.iter().flatten().copied(),
    );
    // Default expressions are source code: an inline call among them opens the same frame, with
    // its marker store and variable-table entries, as it does in any other body.
    e.record_locals = true;
    e.regeneration_site = Some(super::bytecode_inline_call::RegenerationSite::constructor(
        &desc,
        ir.class_id_by_name(owner_identity).is_some_and(|class| {
            super::metadata_policy::in_public_inline_scope(ir, ir.classes[class as usize].enclosure)
        }),
        env.signature_symbols,
    ));
    e.this_uninitialized = true;
    // `this` at slot 0 = value-index 0; real params at value-index 1..=n.
    let receiver = e.frame.enter(FrameKey::Receiver, Ty::obj(owner));
    e.slots.insert(0, (receiver, Ty::obj(owner)));
    let mut prefix_slots = Vec::with_capacity(prefix.len());
    for (position, &index) in prefix_identities.iter().enumerate() {
        let ty = prefix[index];
        let key = if index < logical_prefix_count {
            FrameKey::Value(index as u32 + 1)
        } else {
            FrameKey::Parameter(position as u16)
        };
        let slot = e.frame.enter(key, ty);
        prefix_slots.push((slot, ty));
        if index < logical_prefix_count {
            e.slots.insert(index as u32 + 1, (slot, ty));
        }
    }
    let mut param_slots: Vec<(u16, Ty)> = Vec::new();
    for (i, t) in entry_params.iter().enumerate() {
        let ordinal = parameter_ordinals.map_or(i, |ordinals| ordinals[i]);
        let value = (logical_prefix_count + ordinal + 1) as u32;
        let slot = e.frame.enter(FrameKey::Value(value), *t);
        e.slots.insert(value, (slot, *t));
        param_slots.push((slot, *t));
    }
    let trailing = prefix.len() + real_params.len();
    let mask_slots: Vec<u16> = (0..mask_count)
        .map(|mask| {
            let s = e
                .frame
                .enter(FrameKey::Parameter((trailing + mask) as u16), Ty::Int);
            // Backend temporaries — see the member stub: typed in frames, named by no value.
            // Held for the whole stub: nothing releases a mask word before the method ends.
            let _ = e.lease_temporary(s, Ty::Int);
            s
        })
        .collect();
    let marker_slot = e
        .frame
        .enter(FrameKey::Parameter((trailing + mask_count) as u16), marker);
    let _ = e.lease_temporary(marker_slot, marker);

    // kotlinc's `$default` ctor LineNumberTable: the stub enters on the constructor's line (the
    // CLASS declaration's for a primary, the `constructor` keyword's for a secondary), and so does
    // each mask test and the delegation. A masked fill is generated like any other code: the
    // default expression marks its own lines, nested calls included. The `return` maps to the
    // declaration's closing line.
    let class_decl = ir
        .classes
        .iter()
        .find(|candidate| candidate.fq_name() == owner);
    let entry_line = secondary_lines
        .map(|(entry, _)| entry)
        .unwrap_or_else(|| class_decl.map_or(0, |candidate| candidate.decl_line));
    let mark_entry = |code: &mut CodeBuilder| {
        if entry_line != 0 {
            code.mark_line(entry_line);
        }
    };
    // kotlinc visits the stub's name and descriptor before its body, so the descriptor's constant
    // precedes the default values and the delegation the body interns.
    e.cw.reserve_method_name("<init>");
    e.cw.reserve_descriptor(&desc);
    let mut code = CodeBuilder::new(e.frame.size());
    for (i, def) in defaults.iter().enumerate().take(n) {
        if let Some(def_expr) = def {
            let (pslot, pty) = param_slots[i];
            let bit = mask_shift + i;
            mark_entry(&mut code);
            code.iload(mask_slots[bit / 32]);
            code.push_int(default_mask_bit(bit), e.cw);
            code.iand();
            let skip = code.new_label();
            code.ifeq(skip);
            super::method_defaults::mark_default_fill(&mut e, *def_expr, &mut code);
            e.with_parameter_default(|emitter| {
                emitter.emit_value_as(*def_expr, pty, &mut code);
            });
            store(pty, pslot, &mut code);
            code.bind(skip);
        }
    }
    // `invokespecial <owner>.<init>(realparams)V` — delegate to the real primary constructor.
    mark_entry(&mut code);
    code.aload(0);
    for &(prefix_slot, prefix_ty) in &prefix_slots {
        load(prefix_ty, prefix_slot, &mut code);
    }
    for (&(pslot, pty), boxed) in param_slots.iter().zip(&boxed) {
        load(pty, pslot, &mut code);
        if let Some(value_class) = boxed {
            super::emit_unbox_impl(ir, e.cw, value_class, &mut code);
        }
    }
    // A constructor hidden for its value-class parameters is reached through its marker accessor,
    // as every construction outside the accessor is.
    let mut target_params = physical_params.clone();
    if target_uses_marker_accessor {
        code.aconst_null();
        target_params.push(marker);
    }
    let init_desc = method_descriptor(&target_params, Ty::Unit);
    let aw: i32 = 1 + target_params
        .iter()
        .map(|t| slot_words(*t) as i32)
        .sum::<i32>();
    let m = e.cw.methodref(owner, "<init>", &init_desc);
    code.invokespecial(m, aw, 0);
    // The `return` maps to the declaration's CLOSING line: the primary constructor's `)` for a
    // primary's stub, and the secondary's own last line for a secondary's — kotlinc's rule, and the
    // two are different declarations' lines, so neither may stand in for the other.
    let close_line = match secondary_lines {
        Some((_, close)) => (close != 0).then_some(close),
        None => class_decl
            .and_then(|candidate| ir.ctor_close_lines.get(&candidate.fq_name_id()))
            .copied(),
    };
    if let Some(close) = close_line.filter(|_| entry_line != 0) {
        code.mark_line(close);
    }
    code.ret_void();
    code.ensure_locals(e.frame.max());
    code.link();
    if e.run.emission_failed() {
        return;
    }

    // Once constructor selection recorded that this declaration is reached through a public
    // marker accessor, its default-argument realization is public as well. This is the same exact
    // declaration fact used for the delegation above; do not rediscover it from the owner or the
    // erased descriptor. Ordinary private constructors keep their synthetic-only default stub.
    let access = if target_uses_marker_accessor {
        access | 0x0001
    } else {
        access
    };
    if env.run.add_method(e.cw, access, "<init>", &desc, &code) {
        // `add_method` curates an `<init>`'s tables from its class's declarations. The stub's are its
        // own: the marks its default expressions recorded (an empty table when the generated owner has
        // no declaration line), and the frames their inline calls opened.
        e.cw.keep_method_debug("<init>", &desc, &code);
        if deprecated {
            e.cw.mark_method_deprecated("<init>", &desc);
        }
    }
}

/// Emit the PUBLIC|SYNTHETIC accessor `<init>(…args, DefaultConstructorMarker)` for a class whose primary
/// constructor is private (its parameters mention a value class). It delegates straight to the private
/// `<init>` — `this` at slot 0, the real params, then the marker (unused); `invokespecial` the primary,
/// return. Straight-line (no branches ⇒ no StackMapTable). Distinct from the default-arg overload, which
/// carries the extra `int mask` and fills defaults.
pub(super) fn emit_ctor_marker_accessor(
    owner: &str,
    real_params: &[Ty],
    real_parameter_identities: &[Option<String>],
    attributes: Option<MarkerAccessorAttributes<'_>>,
    cw: &mut ClassWriter,
) {
    assert_eq!(
        real_parameter_identities.len(),
        real_params.len(),
        "marker-accessor identities must match its selected constructor"
    );
    let mut slot = 1u16; // slot 0 = `this`
    let mut param_slots: Vec<(u16, Ty)> = Vec::new();
    for t in real_params {
        param_slots.push((slot, *t));
        slot += slot_words(*t);
    }
    let total = slot + 1; // + the marker local
                          // The accessor's OWN descriptor interns before its body's Methodref — kotlinc visits a method's
                          // signature before its code, so the private ctor this delegates to must not claim the earlier slot.
    let marker = Ty::obj("kotlin/jvm/internal/DefaultConstructorMarker");
    let mut stub_params = real_params.to_vec();
    stub_params.push(marker);
    let desc = method_descriptor(&stub_params, Ty::Unit);
    match &attributes {
        Some(attributes) => {
            cw.reserve_method_pool_with_annotations(
                "<init>",
                &desc,
                None,
                &[],
                attributes.annotations,
                &[],
            );
            cw.reserve_method_parameter_annotation_pool(None, attributes.parameters, &[], false);
        }
        None => cw.reserve_descriptor(&desc),
    }
    let mut code = CodeBuilder::new(total);
    code.aload(0);
    for &(pslot, pty) in &param_slots {
        load(pty, pslot, &mut code);
    }
    let init_desc = method_descriptor(real_params, Ty::Unit);
    let aw: i32 = 1 + real_params
        .iter()
        .map(|t| slot_words(*t) as i32)
        .sum::<i32>();
    let m = cw.methodref(owner, "<init>", &init_desc);
    code.invokespecial(m, aw, 0);
    code.ret_void();
    code.ensure_locals(total);
    code.link();

    cw.add_method(0x1001 /* PUBLIC | SYNTHETIC */, "<init>", &desc, &code);
    let mut locals = vec![("this".to_string(), format!("L{owner};"), 0)];
    locals.extend(
        real_parameter_identities
            .iter()
            .zip(&param_slots)
            .filter_map(|(name, &(slot, ty))| {
                name.clone()
                    .map(|name| (name, super::type_descriptor(ty), slot))
            }),
    );
    locals.push((
        "$constructor_marker".to_string(),
        super::type_descriptor(marker),
        slot,
    ));
    cw.set_method_debug("<init>", &desc, None, &locals);
    if let Some(attributes) = attributes {
        super::function_annotations::emit_constructor_declared(cw, attributes.annotations, &desc);
        cw.set_method_param_annotations("<init>", &desc, attributes.parameters);
    }
}

/// The declared attributes of a constructor that takes a value class. kotlinc leaves the private
/// constructor bare and writes them on its marker accessor instead.
pub(super) struct MarkerAccessorAttributes<'a> {
    pub(super) annotations: &'a krusty::ir::DeclarationAnnotations,
    /// The annotations of each source parameter; the accessor's marker takes none.
    pub(super) parameters: &'a [krusty::ir::DeclarationAnnotations],
}

/// Box the `parameters` after `prefix` that the entry of `(class, ordinal)` takes boxed.
pub(super) fn box_entry_parameters(
    ir: &IrFile,
    (class, ordinal): (TypeName, u32),
    prefix: usize,
    parameters: &mut [Ty],
) {
    for (position, parameter) in parameters.iter_mut().skip(prefix).enumerate() {
        if let Some(boxed) =
            crate::value_classes::constructor_entry_box(ir, class, ordinal, position)
        {
            *parameter = boxed;
        }
    }
}

/// Leading `Capture` parameters on a constructed class's constructors that kotlinc's
/// `LocalDeclarationsLowering` prepends before `DefaultParameterStubGenerator` numbers
/// default-argument mask bits. `EnclosingInstance` (`inner class` dispatch receiver) and enum
/// `(name, ordinal)` prefixes are not counted.
/// How far a construction's default masks shift past `owner`'s leading captures.
pub(super) fn construction_default_mask_shift(
    ir: &IrFile,
    expression: krusty::ir::ExprId,
    owner: TypeName,
    external_target: Option<krusty::fir::ExternalCallableId>,
) -> usize {
    if let Some(id) = ir.class_id_by_name(owner) {
        return class_constructor_default_mask_shift(&ir.classes[id as usize]);
    }
    if external_target.is_some() {
        return 0;
    }
    if let Some(record) = ir
        .module_constructions
        .selected
        .get(&expression)
        .and_then(|declaration| ir.module_constructions.records.get(declaration))
    {
        assert!(
            !record
                .owner_flags
                .has(krusty::fir::DeclarationFlags::LOCAL_CLASS),
            "local constructor owner {} with default arguments must exist in IR",
            owner.render()
        );
        return 0;
    }
    panic!(
        "default-argument constructor owner {} is neither in IR nor a recorded non-local constructor",
        owner.render()
    );
}

/// Leading `Capture` parameters on `superclass`'s constructors when `subclass` omits defaulted
/// super-constructor parameters.
pub(super) fn superclass_default_mask_shift(
    ir: &IrFile,
    subclass: TypeName,
    superclass: TypeName,
) -> usize {
    if let Some(id) = ir.class_id_by_name(superclass) {
        return class_constructor_default_mask_shift(&ir.classes[id as usize]);
    }
    if let Some(record) = ir
        .module_constructions
        .records
        .values()
        .find(|record| record.owner == superclass)
    {
        assert!(
            !record
                .owner_flags
                .has(krusty::fir::DeclarationFlags::LOCAL_CLASS),
            "local superclass {} with default constructor arguments must exist in IR",
            superclass.render()
        );
        return 0;
    }
    if ir.referenced_module_classifiers.contains_key(&superclass)
        || ir
            .superclass_chains
            .get(&subclass)
            .is_some_and(|chain| chain.contains(&superclass))
        || ir
            .classifier_hierarchies
            .get(&subclass)
            .is_some_and(|hierarchy| {
                hierarchy
                    .iter()
                    .any(|applied| applied.classifier == superclass)
            })
    {
        return 0;
    }
    panic!(
        "default-argument superclass {} of {} is neither in IR nor a declared non-local superclass",
        superclass.render(),
        subclass.render()
    );
}

/// Leading `Capture` parameters on `class`'s constructors that shift default-argument mask bits.
pub(super) fn class_constructor_default_mask_shift(class: &krusty::ir::IrClass) -> usize {
    let prefix = class.constructor_prefix_count as usize;
    class
        .ctor_args
        .iter()
        .take(prefix)
        .filter(|arg| arg.provenance == krusty::ir::IrCtorParameterProvenance::Capture)
        .count()
}

/// Push the `int` masks of the omitted parameters and the `DefaultConstructorMarker` that select a
/// constructor's default-argument overload; nothing when no argument is omitted.
pub(super) fn emit_constructor_default_arguments(
    omitted: &[u32],
    parameter_count: usize,
    mask_shift: usize,
    code: &mut CodeBuilder,
    cw: &mut ClassWriter,
) {
    if omitted.is_empty() {
        return;
    }
    let masks = constructor_default_masks(omitted, parameter_count, mask_shift);
    for mask in masks {
        code.push_int(mask, cw);
    }
    code.aconst_null();
}

/// The `int` masks with a bit set for each omitted parameter, shifted by `mask_shift` leading
/// captured parameters.
pub(super) fn constructor_default_masks(
    omitted: &[u32],
    parameter_count: usize,
    mask_shift: usize,
) -> Vec<i32> {
    if omitted.is_empty() {
        return Vec::new();
    }
    let mut masks = vec![0; default_mask_count(mask_shift + parameter_count)];
    for &parameter in omitted {
        let bit = mask_shift + parameter as usize;
        masks[bit / 32] |= default_mask_bit(bit);
    }
    masks
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::ir::{IrClass, IrCtorArg, IrCtorParameterProvenance};
    use krusty::types::type_name;

    fn ctor_arg(provenance: IrCtorParameterProvenance) -> IrCtorArg {
        IrCtorArg {
            name: None,
            context_kind: krusty::types::ContextParameterKind::None,
            ty: Ty::String,
            declared_ty: None,
            is_field: false,
            field_index: None,
            has_default: false,
            is_vararg: false,
            type_param: None,
            check: None,
            anonymous_super_forward: None,
            capture: None,
            provenance,
            capture_identity: None,
        }
    }

    #[test]
    fn shifted_constructor_default_masks_roll_over_32_bit_word_boundary() {
        assert_eq!(constructor_default_masks(&[0], 1, 0), vec![1]);
        assert_eq!(constructor_default_masks(&[0], 1, 1), vec![2]);
        assert_eq!(constructor_default_masks(&[0, 31], 32, 1), vec![2, 1]);
    }

    #[test]
    fn constructor_default_mask_shift_counts_only_leading_captures() {
        let mut class = IrClass::synthetic(type_name("Host$Inner$Local"));
        class.constructor_prefix_count = 3;
        class.ctor_args = vec![
            ctor_arg(IrCtorParameterProvenance::Capture),
            ctor_arg(IrCtorParameterProvenance::EnclosingInstance),
            ctor_arg(IrCtorParameterProvenance::Capture),
            ctor_arg(IrCtorParameterProvenance::Value),
        ];
        assert_eq!(class_constructor_default_mask_shift(&class), 2);
    }

    fn module_constructor_record(
        owner: TypeName,
        owner_flags: krusty::fir::DeclarationFlags,
    ) -> krusty::ir::IrModuleConstructor {
        krusty::ir::IrModuleConstructor {
            owner,
            owner_flags,
            flags: krusty::fir::DeclarationFlags::default(),
            visibility: krusty::types::Visibility::Public,
            context_parameter_count: 0,
            parameters: Box::default(),
            outer: None,
            owner_type_parameters: Box::default(),
            ordinal: 0,
            default_parameters: Box::default(),
        }
    }

    #[test]
    fn non_local_construction_and_superclass_default_mask_shift_require_declaration_evidence() {
        let mut ir = IrFile::default();
        let pkg_owner = type_name("pkg/Base");
        let decl_id = krusty::fir::DeclarationId::from_raw(10);
        ir.module_constructions.selected.insert(0, decl_id);
        ir.module_constructions.records.insert(
            decl_id,
            module_constructor_record(pkg_owner, krusty::fir::DeclarationFlags::default()),
        );
        assert_eq!(construction_default_mask_shift(&ir, 0, pkg_owner, None), 0);

        let ext_owner = type_name("dep/External");
        assert_eq!(
            construction_default_mask_shift(
                &ir,
                1,
                ext_owner,
                Some(krusty::fir::ExternalCallableId::from_raw(1)),
            ),
            0
        );

        let sub = type_name("pkg/Sub");
        ir.superclass_chains.insert(sub, vec![pkg_owner]);
        assert_eq!(superclass_default_mask_shift(&ir, sub, pkg_owner), 0);
    }

    #[test]
    #[should_panic(expected = "local constructor owner")]
    fn missing_local_construction_owner_panics_instead_of_defaulting() {
        let mut ir = IrFile::default();
        let local_owner = type_name("pkg/Kt$local");
        let decl_id = krusty::fir::DeclarationId::from_raw(11);
        ir.module_constructions.selected.insert(0, decl_id);
        ir.module_constructions.records.insert(
            decl_id,
            module_constructor_record(
                local_owner,
                krusty::fir::DeclarationFlags::default()
                    .with(krusty::fir::DeclarationFlags::LOCAL_CLASS, true),
            ),
        );
        let _ = construction_default_mask_shift(&ir, 0, local_owner, None);
    }

    #[test]
    #[should_panic(expected = "neither in IR nor a recorded non-local constructor")]
    fn unrecorded_missing_construction_owner_panics_instead_of_defaulting() {
        let ir = IrFile::default();
        let _ = construction_default_mask_shift(&ir, 0, type_name("pkg/Missing"), None);
    }

    #[test]
    #[should_panic(expected = "neither in IR nor a declared non-local superclass")]
    fn unrecorded_missing_superclass_panics_instead_of_defaulting() {
        let ir = IrFile::default();
        let _ = superclass_default_mask_shift(&ir, type_name("pkg/Sub"), type_name("pkg/Missing"));
    }
}
