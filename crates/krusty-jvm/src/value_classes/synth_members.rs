//! The members a `@JvmInline value class` gets that its source never wrote.
//!
//! `unbox-impl`, `box-impl`, `constructor-impl`, `equals-impl0` and the structural
//! `equals`/`hashCode`/`toString` are JVM realization, not Kotlin declarations, so they are
//! synthesized here rather than in common lowering. The plain single-field class — the field, the
//! `<init>` and the underlying getter — is already in the IR by the time this runs.

use super::*;
use member_signatures::RepresentationMember::*;

mod member_signatures;

/// Exact function identities whose JVM realization this synthesis already finalized, so the
/// signature pass that follows does not lower them a second time.
#[derive(Default)]
pub(super) struct SynthesizedValueMembers {
    /// Computed property accessors realized as static implementations over the carrier, with the
    /// name the box answers to for each. Both names were chosen from the declared accessor
    /// signature; the carrier parameter they gained here is not part of that signature and must
    /// not be hashed into either name again.
    pub(super) accessors: HashMap<u32, String>,
    /// The static `constructor-impl` realizing each source constructor, by its class and its
    /// [`krusty::ir::IrConstructorTarget::ordinal`], so a construction reaches the exact overload
    /// its checked selection named.
    pub(super) constructor_impls: HashMap<(TypeName, u32), u32>,
    /// Exact synthesized expressions that have already rendered a nested value-class carrier to a
    /// String while retaining the nested class as their logical concat-boundary type.
    pub(super) rendered_value_class_text: HashSet<ExprId>,
    /// Exact generated instance methods that delegate Kotlin `Any` members to their static
    /// carrier implementations. A same-spelled source overload is not one of these functions.
    pub(super) any_delegators: HashSet<u32>,
    /// Source `Any` overrides realized as the static `toString-impl`/`hashCode-impl`/`equals-impl`
    /// over the carrier. kotlinc names what it lifts out of one after that realized name.
    pub(super) any_impls: HashSet<u32>,
}

impl SynthesizedValueMembers {
    /// The source parameters of `function` among those `captured` for its declared signature. A
    /// computed accessor gained its carrier here, before the signature pass captured them.
    pub(super) fn source_parameters(&self, function: u32, captured: &[Ty]) -> Vec<Ty> {
        captured[usize::from(self.accessors.contains_key(&function))..].to_vec()
    }

    /// Every user value-class declaration realized as a static over the carrier: the `lowered`
    /// member functions and the computed property accessors. Their bodies, returns, interface
    /// entries and bridge targets follow that one realized ABI alike.
    pub(super) fn static_members(&self, lowered: &HashSet<u32>) -> HashSet<u32> {
        lowered
            .iter()
            .chain(self.accessors.keys())
            .copied()
            .collect()
    }
}

/// A declaration written in a value class's constructor or `init` block (a local class, a lambda's
/// class) is enclosed by the static `constructor-impl` realizing that constructor, the primary's
/// for an `init` block, as kotlinc's `EnclosingMethod` names it: the instance constructor does not
/// exist on the JVM. A callable lifted
/// out of a constructor or an `init` block is likewise contained by that `constructor-impl`, whose
/// name kotlinc gives it (`constructor_impl$lambda$0`). The lambda node's own enclosure and a
/// suspend lambda's recorded outer scope must name that same realized function so declarations
/// nested through either edge never reconstruct the nonexistent instance constructor.
pub(super) fn enclose_in_constructor_impls(ir: &mut IrFile, realized: &SynthesizedValueMembers) {
    let names = ir
        .classes
        .iter()
        .map(|class| class.fq_name)
        .collect::<Vec<_>>();
    let constructor_impl = |enclosure: Option<krusty::ir::IrEnclosure>| match enclosure? {
        krusty::ir::IrEnclosure::Constructor { class, ordinal } => realized
            .constructor_impls
            .get(&(names[class as usize], ordinal))
            .copied()
            .map(krusty::ir::IrEnclosure::Function),
        krusty::ir::IrEnclosure::DefaultConstructor { class, ordinal } => realized
            .constructor_impls
            .get(&(names[class as usize], ordinal))
            .copied()
            .map(krusty::ir::IrEnclosure::DefaultFunction),
        krusty::ir::IrEnclosure::ClassInitializer(class) => realized
            .constructor_impls
            .get(&(names[class as usize], 0))
            .copied()
            .map(krusty::ir::IrEnclosure::Function),
        _ => None,
    };
    for declaration in &mut ir.classes {
        if let Some(updated) = constructor_impl(declaration.enclosure) {
            declaration.enclosure = Some(updated);
        }
    }
    for enclosure in ir.callable_reference_enclosures.values_mut().chain(
        ir.function_facts
            .iter_mut()
            .filter_map(|facts| facts.written_in.as_mut()),
    ) {
        if let Some(updated) = constructor_impl(Some(*enclosure)) {
            *enclosure = updated;
        }
    }
    for entry in ir
        .lifting_sequences
        .values_mut()
        .flat_map(|entries| entries.values_mut())
    {
        if let Some(updated) = constructor_impl(entry.container) {
            entry.container = Some(updated);
        }
    }
}

/// Record every function whose JVM name the value-class pass chose: one it mangled or renamed
/// `-impl`, a static accessor implementation, a source `Any` override's static `-impl`, and each
/// `constructor-impl`.
pub(super) fn record_renamed_functions(
    ir: &mut IrFile,
    realized: &SynthesizedValueMembers,
    renamed: &HashSet<u32>,
) {
    ir.value_class_renamed_functions.extend(
        renamed
            .iter()
            .chain(realized.accessors.keys())
            .chain(&realized.any_impls)
            .chain(realized.constructor_impls.values()),
    );
}

/// kotlinc's boxed `Any` member delegating to a source override's static `-impl` is that override
/// on the box: it stands right after the `-impl`, at the override's place among the declared
/// members, enters on the override's signature line, where its delegating call is built, and
/// returns on its last line. The generated ones follow every declared member and map no line.
fn realize_delegator_of_override(
    ir: &mut IrFile,
    custom: Option<u32>,
    delegator: u32,
    body: ExprId,
) {
    let Some(custom) = custom else {
        return;
    };
    if let Some(order) = ir.facts(custom).source_order.as_ref().copied() {
        ir.facts_mut(delegator).source_order = Some(order);
    }
    let entry = ir.function_position(custom).signature_line;
    if let Some(line) = entry {
        ir.function_position_mut(delegator).decl_line = Some(line);
    }
    let returned = match ir.expr(body) {
        IrExpr::Block { stmts, value: None } => stmts.last().copied(),
        _ => None,
    };
    // kotlinc builds the delegating call at the override's offsets, so the call marks the entry
    // line where it starts.
    let delegated = returned.and_then(|returned| match ir.expr(returned) {
        IrExpr::Return(value) => *value,
        _ => None,
    });
    if let (Some(call), Some(line)) = (delegated, entry) {
        ir.position_generated_tree(call, line);
    }
    // The return's line is an entry of its own only below the entry line; on that same line the
    // method's one entry at its start already covers it.
    let end = ir.function_position(custom).end_line;
    if let (Some(returned), Some(line)) = (returned, end.filter(|&end| Some(end) != entry)) {
        ir.mark_implicit_return_end_line(returned, line);
    }
}

/// Make the generated structural member `function` the box's instance delegator with `body`,
/// placed where kotlinc emits it: right after the static `-impl` it delegates to. It has no source
/// position, so the member schedule keeps it in that place.
fn adopt_delegator(ir: &mut IrFile, function: u32, body: ExprId) -> u32 {
    ir.functions[function as usize].body = Some(body);
    ir.facts_mut(function).source_order.take();
    function
}

/// Synthesize a value class's unboxed-support members directly in the IR (a JVM concern, so it lives in
/// this pass, not common lowering): `unbox-impl`/`box-impl`/`constructor-impl`/`equals-impl0` plus structural
/// `equals`/`hashCode`/`toString` (skipped where the user defined one). The plain single-field class
/// (field, `<init>`, getter) is already present in common IR. `callable_under` is the value-class set
/// JVM member-name mangling consults (it additionally knows the native unsigned classes).
pub(super) fn synth_value_members(
    ir: &mut IrFile,
    class_id: u32,
    under: &Under,
    callable_under: &Under,
    constructor_default: Option<ExprId>,
    realized: &mut SynthesizedValueMembers,
) -> bool {
    let internal_name = ir.classes[class_id as usize].fq_name;
    let fname = ir.classes[class_id as usize].fields[0].name.clone();
    let u_ir = under.get(&internal_name).copied().unwrap_or(Ty::Error);
    // The FULLY-ERASED underlying: a NESTED value class erases through its chain to the first type that
    // stops unboxing — `NZ2(NZ1)` where `NZ1(Z?)` erases to a BOXED `Z` (`LZ;`), not `LNZ1;`. The static
    // `-impl` members take this erased type (matching kotlinc), so their hardcoded delegation descriptors
    // must use it too, or the operand-stack type won't match the actual method signature (a VerifyError).
    let eu = erase(&u_ir, under);
    // A carrier declared as a type parameter bounded by another value class (`A<T : Inner>(val x: T)`)
    // is a generic value to kotlinc's synthesized members: they box it and use `Object` equality and
    // rendering, instead of the nested class's own `-impl` members.
    // A nullable bound that stays boxed already holds the box.
    let generic_nested = ir.classes[class_id as usize].fields[0].type_param.is_some()
        && u_ir.non_null().obj_internal().is_some_and(|nested| {
            under.contains_key(&nested)
                && !(u_ir.is_nullable() && super::nullable_is_boxed(nested, under))
        });
    // The underlying JVM descriptor (`Ljava/lang/String;`, `I`, `LZ;`, …) — the argument type of the
    // static `-impl` members, which the instance methods delegate to (matching kotlinc's value-class shape).
    let udesc = type_descriptor(ir_ty_to_jvm(&eu));
    let x_ir = Ty::obj_name(internal_name);
    let bool_ir = Ty::Boolean;
    let int_ir = Ty::Int;
    let str_ir = Ty::String;
    let any_ir = Ty::obj("kotlin/Any");

    // A value class's declared accessors are static implementations over its carrier. The source IR
    // initially represents a computed accessor like every ordinary member (implicit receiver in slot
    // zero); replacing that receiver with an explicit carrier parameter preserves every body value id
    // while giving emission and metadata the ABI kotlinc exposes.
    let computed_accessors = ir.classes[class_id as usize]
        .properties
        .iter()
        .enumerate()
        .filter(|(_, property)| property.backing_field.is_none())
        .flat_map(|(index, property)| {
            [
                property
                    .getter
                    .map(|getter| (index, getter, property_getter_name(&property.name))),
                property.setter.map(|setter| {
                    (
                        index,
                        setter,
                        krusty::names::property_setter_name(&property.name),
                    )
                }),
            ]
        })
        .flatten()
        .collect::<Vec<_>>();
    for (property_index, accessor, source_name) in computed_accessors {
        // Named from the declared accessor signature, exactly like every other value-class member:
        // `getX-impl`, or kotlinc's hash when that signature mentions a value class. The box
        // answers to the same signature under its entry name (`getX`, or that hash).
        let (jvm_name, entry_name, declared, ret) = {
            let function = &ir.functions[accessor as usize];
            (
                vc_member_impl_name(
                    &source_name,
                    &function.params,
                    &function.ret,
                    callable_under,
                    false,
                ),
                vc_member_entry_name(
                    &source_name,
                    &function.params,
                    &function.ret,
                    callable_under,
                    false,
                ),
                function.params.clone(),
                function.ret,
            )
        };
        realized.accessors.insert(accessor, entry_name);
        let is_getter = {
            let function = &mut ir.functions[accessor as usize];
            function.name.clone_from(&jvm_name);
            super::parameter_guards::prepend_carrier(function, u_ir);
            function.is_static = true;
            ir.classes[class_id as usize].properties[property_index].getter == Some(accessor)
        };
        let member = Receiver {
            rest: &declared,
            ret,
        };
        member_signatures::record(ir, class_id, accessor, member);
        crate::method_parameters::prepend_value_class_receiver(ir, accessor, "arg0");
        let side = if is_getter {
            krusty::ir::JvmAccessorSide::Getter
        } else {
            krusty::ir::JvmAccessorSide::Setter
        };
        let class = ir.classes[class_id as usize].fq_name;
        ir.set_jvm_property_accessor_name(class, property_index as u32, side, jvm_name);
    }

    // User-written Any overrides become the static `-impl` body. Its former receiver slot 0 is exactly
    // the first static parameter slot, so the body itself needs no slot rewrite; value-class property
    // reads inside it are lowered to the carrier later in this pass. The ordinary instance override is
    // synthesized below as the ABI delegator back to this implementation.
    let custom_any_roles = ir.any_member_overrides(internal_name);
    // Common lowering declares the structural trio every final value class generates. On the JVM
    // that declaration is the box's instance member, which delegates to the static `-impl` over the
    // carrier synthesized below; it keeps its identity, so every checked call naming it stays bound.
    let generated = |role| ir.data_class_member(internal_name, role);
    let generated_equals = generated(krusty::ir::IrDataClassMemberRole::Equals);
    let generated_hash_code = generated(krusty::ir::IrDataClassMemberRole::HashCode);
    let generated_to_string = generated(krusty::ir::IrDataClassMemberRole::ToString);
    // Each source override, by the `Any` member it overrides.
    let mut custom_equals = None;
    let mut custom_hash_code = None;
    let mut custom_to_string = None;
    let mut custom_carrier_functions = Vec::new();
    for &fid in &ir.classes[class_id as usize].methods.clone() {
        let Some(function) = ir.functions.get_mut(fid as usize) else {
            continue;
        };
        let custom_impl = match custom_any_roles.get(&fid) {
            Some(krusty::ir::IrValueClassAnyMember::Equals) => {
                custom_equals = Some(fid);
                Some("equals-impl")
            }
            Some(krusty::ir::IrValueClassAnyMember::HashCode) => {
                custom_hash_code = Some(fid);
                Some("hashCode-impl")
            }
            Some(krusty::ir::IrValueClassAnyMember::ToString) => {
                custom_to_string = Some(fid);
                Some("toString-impl")
            }
            _ => None,
        };
        if let Some(name) = custom_impl {
            let declared = (function.params.clone(), function.ret);
            // Metadata describes the override as source declared it; only its JVM realization
            // becomes the static `-impl` over the carrier.
            ir.vc_declared_sigs
                .insert(fid, (function.name.clone(), declared.0.clone(), declared.1));
            function.name = name.to_string();
            super::parameter_guards::prepend_carrier(function, u_ir);
            function.is_static = true;
            realized.any_impls.insert(fid);
            custom_carrier_functions.push((fid, declared));
        }
    }
    for (function, (rest, ret)) in custom_carrier_functions {
        let member = Receiver { rest: &rest, ret };
        member_signatures::record(ir, class_id, function, member);
        crate::method_parameters::prepend_value_class_receiver(ir, function, "arg0");
    }

    let add_static = |ir: &mut IrFile, name: &str, params: Vec<Ty>, ret: Ty, body: ExprId| -> u32 {
        let fid = ir.add_fun(krusty::ir::IrFunction {
            name: name.to_string(),
            params,
            ret,
            body: Some(body),
            is_static: true,
            dispatch_receiver: Some(internal_name),
            param_checks: Vec::new(),
        });
        ir.classes[class_id as usize].methods.push(fid);
        fid
    };
    let add_inst = |ir: &mut IrFile, name: &str, params: Vec<Ty>, ret: Ty, body: ExprId| -> u32 {
        let fid = ir.add_fun(krusty::ir::IrFunction {
            name: name.to_string(),
            params,
            ret,
            body: Some(body),
            is_static: false,
            dispatch_receiver: Some(internal_name),
            param_checks: Vec::new(),
        });
        ir.classes[class_id as usize].methods.push(fid);
        fid
    };
    let this_field = |ir: &mut IrFile| {
        let recv = ir.add_expr(IrExpr::GetValue(0));
        ir.add_expr(IrExpr::GetField {
            receiver: recv,
            class: class_id,
            index: 0,
        })
    };
    let str_const = |ir: &mut IrFile, s: String| {
        ir.add_expr(IrExpr::Const(krusty::ir::IrConst::String(
            krusty::kt_string::KtString::from(s),
        )))
    };
    let ret_block = |ir: &mut IrFile, v: ExprId| {
        let r = ir.add_expr(IrExpr::Return(Some(v)));
        ir.add_expr(IrExpr::Block {
            stmts: vec![r],
            value: None,
        })
    };

    // unbox-impl(): U — kotlinc marks it ACC_SYNTHETIC (a compiler-manufactured box adapter).
    {
        let g = this_field(ir);
        let body = ret_block(ir, g);
        let fid = add_inst(ir, "unbox-impl", vec![], u_ir, body);
        ir.synthetic_methods.insert(fid);
        ir.jvm_value_class_representation_order.insert(fid, 2);
    }
    // box-impl(U): X  — `new X(u)`. Also ACC_SYNTHETIC.
    {
        let arg = ir.add_expr(IrExpr::GetValue(0));
        let box_internal = ir.classes[class_id as usize].fq_name_id();
        let new = ir.add_expr(IrExpr::New {
            internal: box_internal,
            args: vec![arg],
            ctor_params: Some(vec![u_ir]),
            declared_params: None,
            ctor_desc: None,
            external_target: None,
            defaults: Box::new([]),
            default_prefix_count: 0,
        });
        let body = ret_block(ir, new);
        let fid = add_static(ir, "box-impl", vec![u_ir], x_ir, body);
        ir.synthetic_methods.insert(fid);
        ir.jvm_value_class_representation_order.insert(fid, 1);
    }
    // The private `<init>` left behind is kotlinc's rebuilt constructor, whose `Object()` call,
    // field store and `return` are all built at the source constructor's own start
    // (`JvmInlineClassLowering.buildPrimaryValueClassConstructor`), not at the class declaration
    // or the property. Re-anchor the two that common lowering placed elsewhere.
    {
        let class = &mut ir.classes[class_id as usize];
        let constructor_line = class.primary_ctor_lines.decl_line;
        if constructor_line != 0 {
            class.primary_ctor_lines.rebuilt_body_line = constructor_line;
            class.fields[0].constructor_store_line = constructor_line;
        }
    }
    // constructor-impl(U): U  — runs the `init { … }` block (side effects/validation), then returns the
    // constructed value. The init runs HERE, not in `box-impl`/`<init>`: `box-impl` only wraps an
    // already-built value. MOVE `init_body` out of the class (so `<init>` keeps only the field
    // assignment). Like kotlinc, the constructed value is first an unnamed temporary over the carrier
    // (slot 1), which the init block reads as `this` (instance slot 0), while the parameter moves from
    // instance slot 1 to 0. The temporary is typed as the value class, so a read of its property is the
    // carrier and a `this` passed as a reference is boxed (see the `constructor-impl` entry in `s4_bodies`).
    {
        let mut stmts = Vec::new();
        let mut result = 0;
        if let Some(init_root) = ir.classes[class_id as usize].init_body.take() {
            let mut reach = HashSet::default();
            collect_reachable_scoped(&ir.exprs, init_root, &mut reach);
            // `this` is the temporary; the parameter, which is the class's sole property, is read
            // as that property of the temporary. Later locals keep their slots.
            for id in reach {
                match ir.exprs[id as usize] {
                    IrExpr::GetValue(0) => ir.exprs[id as usize] = IrExpr::GetValue(1),
                    IrExpr::GetValue(1) => {
                        let receiver = ir.add_expr(IrExpr::GetValue(1));
                        ir.exprs[id as usize] = IrExpr::GetField {
                            receiver,
                            class: class_id,
                            index: 0,
                        };
                    }
                    _ => {}
                }
            }
            let parameter = ir.add_expr(IrExpr::GetValue(0));
            stmts.push(ir.add_expr(IrExpr::Variable {
                index: 1,
                ty: x_ir,
                init: Some(parameter),
                named: false,
            }));
            if is_initializer_container(ir, init_root) {
                let mut next_local = 2;
                push_initializer_statements(ir, init_root, &mut next_local, &mut stmts);
            } else {
                match ir.exprs[init_root as usize].clone() {
                    IrExpr::Block { stmts: bs, value } => stmts.extend(bs.into_iter().chain(value)),
                    _ => stmts.push(init_root),
                }
            }
            result = 1;
        }
        let arg = ir.add_expr(IrExpr::GetValue(result));
        stmts.push(ir.add_expr(IrExpr::Return(Some(arg))));
        let body = ir.add_expr(IrExpr::Block { stmts, value: None });
        ir.callable_scopes.insert(body);
        let cfid = add_static(ir, "constructor-impl", vec![u_ir], u_ir, body);
        // The moved `init` block's own locals, and the markers of what it inlines, are the
        // method's debug locals, as in any source body.
        ir.facts_mut(cfid).debug_locals = result == 1;
        ir.functions[cfid as usize].param_checks = vec![ir.classes[class_id as usize]
            .ctor_args
            .first()
            .and_then(|argument| argument.check.as_ref())
            .map(|_| krusty::ir::IrParameterCheck::NonNull)];
        let declared = [ir.classes[class_id as usize].fields[0].ty];
        member_signatures::record(ir, class_id, cfid, Constructor(&declared));
        ir.jvm_value_class_representation_order.insert(cfid, 0);
        realized.constructor_impls.insert((internal_name, 0), cfid);
        ir.jvm_value_class_constructor_impls.insert(cfid, 0);
        // `constructor-impl` itself records no line, but its `$default` stub stands on the source
        // constructor's own line, like the rebuilt `<init>` above.
        let constructor_line = ir.classes[class_id as usize].primary_ctor_lines.decl_line;
        if constructor_line != 0 {
            ir.function_position_mut(cfid).signature_line = Some(constructor_line);
        }
        crate::method_parameters::record_function(ir, cfid, &[&fname], &[]);
        // Unlike a source value-class member converted to `member-impl`, this generated function's
        // carrier is its declared constructor parameter, not a former dispatch receiver. Keeping an
        // owner marker here would make the default-stub emitter exclude the parameter from Kotlin's
        // mask ordinals and silently skip its checked default.
        ir.functions[cfid as usize].dispatch_receiver = None;
        ir.open_methods.insert(cfid); // kotlinc emits `constructor-impl` `public static` (non-final)
                                      // A private primary constructor is a private `constructor-impl`: another class reaches it
                                      // through the box's `access$constructor-impl` accessor, as any private static member.
        if ir.ctor_visibilities.get(&internal_name) == Some(&krusty::types::Visibility::Private) {
            ir.set_method_visibility(cfid, krusty::types::Visibility::Private);
        }
        // A default on the single underlying property (`ItemId(val value: String = …)`) → register it as
        // `constructor-impl`'s param default so the backend emits `constructor-impl$default(U, int, marker)`
        // (kotlinc's synthetic). The generic constructor default was reframed to this static layout above.
        if let Some(def) = constructor_default {
            ir.facts_mut(cfid).params = Some(krusty::ir::FnParamInfo::source_defaults(
                vec![fname.clone()],
                vec![Some(def)],
            ));
        }
    }
    // hashCode/equals/toString operate on the value class's IMMEDIATE erased underlying, NOT the final
    // primitive of a nested chain: `ZN(val z: Z1?)` erases to a BOXED `Z1` (`LZ1;`), so it hashes/compares
    // as a reference (`Objects.hashCode`/`areEqual` → `Z1`'s own members), not as the final `Int`.
    let is_ref_under = is_ref(&eu);
    // Keep the exact terminal semantic type through synthesis. A nullable primitive underlying is
    // represented as a reference and therefore takes the null-safe reference branch below; no
    // spelling conversion is needed to distinguish it from the primitive carrier.
    let terminal_underlying = eu.non_null();
    // equals-impl0(U, U): Boolean
    {
        let a = ir.add_expr(IrExpr::GetValue(0));
        let b = ir.add_expr(IrExpr::GetValue(1));
        // With a source `equals` override, kotlinc compares the two boxes through that override:
        // `box-impl(p1).equals(box-impl(p2))`, dispatched on the box.
        let cmp = if custom_equals.is_some() {
            let [left, right] = [a, b].map(|carrier| {
                ir.add_expr(IrExpr::Call {
                    callee: Box::new(Callee::ValueClassAdapter {
                        adapter: ValueClassAdapter::Box,
                        owner: internal_name,
                    }),
                    dispatch_receiver: None,
                    args: vec![carrier],
                })
            });
            ir.add_expr(IrExpr::Call {
                callee: Box::new(Callee::Virtual {
                    owner: internal_name,
                    name: "equals".to_string(),
                    descriptor: "(Ljava/lang/Object;)Z".to_string(),
                    params: None,
                    interface: false,
                    module_target: None,
                    target: None,
                }),
                dispatch_receiver: Some(left),
                args: vec![right],
            })
        } else if generic_nested {
            boxed_are_equal(ir, a, b, u_ir, under)
        } else if let Some(nested) = nested_value_equals(ir, a, b, u_ir, eu, under) {
            nested
        } else {
            vc_underlying_eq(ir, a, b, is_ref_under, terminal_underlying)
        };
        let body = ret_block(ir, cmp);
        let function = add_static(ir, "equals-impl0", vec![u_ir, u_ir], bool_ir, body);
        member_signatures::record(ir, class_id, function, SpecializedEquals);
        ir.facts_mut(function).params = Some(krusty::ir::FnParamInfo::identities(
            [1, 2]
                .map(|ordinal| {
                    krusty::ir::IrParameterIdentity::generated(
                        krusty::ir::IrGeneratedParameterRole::ValueClassEqualsOperand { ordinal },
                        None,
                    )
                })
                .to_vec(),
        ));
        ir.jvm_value_class_representation_order.insert(function, 3);
        ir.jvm_nullability_unannotated_methods.insert(function);
    }
    // kotlinc emits the logic in a static `<name>-impl(U)` operating on the unboxed value, and the
    // instance method delegates to it (`toString()` → `toString-impl(this.field)`). The instance methods
    // and the `-impl` statics are all `open` (non-`final`).
    // toString-impl(U v): "X(field=" + v + ")" ; toString(): return toString-impl(this.field)
    {
        // kotlinc names the class by its own declared name, as a data class's `toString` does: a
        // nested `C.IC1` prints `IC1(s=…)`, and a backticked `Cash$Tag` keeps its `$`.
        let simple = ir.classes[class_id as usize]
            .declaration_name
            .as_ref()
            .expect("a source value class retains its declaration name")
            .name()
            .to_owned();
        if custom_to_string.is_none() {
            // A nested value class held as its carrier is named through its own `toString-impl`
            // (`Outer(i=Inner(x=20))`); the concat then appends that String.
            let rendered = if generic_nested {
                let value = ir.add_expr(IrExpr::GetValue(0));
                boxed_nested(ir, value, u_ir, under, FIRST_FREE_SLOT)
            } else {
                nested_value_text(ir, u_ir, under, 0, &mut realized.rendered_value_class_text)
            };
            // ONE `StringConcat` (not nested `+`): kotlinc builds a single `StringBuilder` and appends the
            // 1-char closing paren via `append(C)` — a nested concat would emit a second builder.
            let prefix = str_const(ir, format!("{simple}({fname}="));
            let close = str_const(ir, ")".to_string());
            let acc = ir.add_expr(IrExpr::StringConcat(
                vec![prefix, rendered, close],
                krusty::ir::IrConcatForm::Template,
            ));
            let sbody = ret_block(ir, acc);
            let impl_fid = add_static(ir, "toString-impl", vec![u_ir], str_ir, sbody);
            ir.jvm_value_class_generated_any
                .insert(impl_fid, krusty::ir::IrValueClassAnyMember::ToString);
            let member = Receiver {
                rest: &[],
                ret: str_ir,
            };
            member_signatures::record(ir, class_id, impl_fid, member);
            crate::method_parameters::record_function(ir, impl_fid, &["arg0"], &[0]);
            ir.open_methods.insert(impl_fid);
            ir.jvm_nullability_unannotated_methods.insert(impl_fid);
        }
        let fv = this_field(ir);
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Static {
                owner: internal_name,
                name: "toString-impl".to_string(),
                descriptor: format!("({udesc})Ljava/lang/String;"),
                inline: InlineKind::None,
            }),
            dispatch_receiver: None,
            args: vec![fv],
        });
        let ibody = ret_block(ir, call);
        let fid = match generated_to_string {
            Some(function) => adopt_delegator(ir, function, ibody),
            None => add_inst(ir, "toString", vec![], str_ir, ibody),
        };
        realized.any_delegators.insert(fid);
        ir.jvm_value_class_any_delegators
            .insert(fid, krusty::ir::IrValueClassAnyMember::ToString);
        realize_delegator_of_override(ir, custom_to_string, fid, ibody);
        ir.open_methods.insert(fid);
        if custom_to_string.is_none() {
            ir.jvm_nullability_unannotated_methods.insert(fid);
        }
    }
    // hashCode-impl(U v): v.hashCode() ; hashCode(): return hashCode-impl(this.field)
    {
        if custom_hash_code.is_none() {
            let h = property_hash(ir, u_ir);
            let sbody = ret_block(ir, h);
            let impl_fid = add_static(ir, "hashCode-impl", vec![u_ir], int_ir, sbody);
            ir.jvm_value_class_generated_any
                .insert(impl_fid, krusty::ir::IrValueClassAnyMember::HashCode);
            let member = Receiver {
                rest: &[],
                ret: int_ir,
            };
            member_signatures::record(ir, class_id, impl_fid, member);
            crate::method_parameters::record_function(ir, impl_fid, &["arg0"], &[0]);
            ir.open_methods.insert(impl_fid);
            ir.jvm_nullability_unannotated_methods.insert(impl_fid);
        }
        let fv = this_field(ir);
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Static {
                owner: internal_name,
                name: "hashCode-impl".to_string(),
                descriptor: format!("({udesc})I"),
                inline: InlineKind::None,
            }),
            dispatch_receiver: None,
            args: vec![fv],
        });
        let ibody = ret_block(ir, call);
        let fid = match generated_hash_code {
            Some(function) => adopt_delegator(ir, function, ibody),
            None => add_inst(ir, "hashCode", vec![], int_ir, ibody),
        };
        realized.any_delegators.insert(fid);
        ir.jvm_value_class_any_delegators
            .insert(fid, krusty::ir::IrValueClassAnyMember::HashCode);
        realize_delegator_of_override(ir, custom_hash_code, fid, ibody);
        ir.open_methods.insert(fid);
        if custom_hash_code.is_none() {
            ir.jvm_nullability_unannotated_methods.insert(fid);
        }
    }
    // equals-impl(U v, Object other): other is X && equals-impl0(v, other.unbox-impl())
    // equals(other): return equals-impl(this.field, other)
    {
        if custom_equals.is_none() {
            // static: v = slot 0, other = slot 1.
            let mut stmts = Vec::new();
            let other = ir.add_expr(IrExpr::GetValue(1));
            let not_inst = ir.add_expr(IrExpr::type_op(
                krusty::ir::IrTypeOp::NotInstanceOf,
                other,
                x_ir,
            ));
            stmts.push(guard_false(ir, not_inst));
            let other_v = ir.add_expr(IrExpr::GetValue(1));
            let ocast = ir.add_expr(IrExpr::type_op(krusty::ir::IrTypeOp::Cast, other_v, x_ir));
            // `unbox-impl`'s return is erased to the fully erased carrier before emission. The
            // temporary is declared as the immediate underlying and erased to that same carrier.
            // The call descriptor has to name the carrier now: a nested value class would otherwise
            // return its box into the primitive store.
            let ounbox = super::unboxing_rewrites::unbox_call(ir, ocast, internal_name);
            // kotlinc INLINES the underlying comparison here (it does not call `equals-impl0`): the
            // other value is unboxed into a temporary and compared as `arg0 == tmp`, then guarded
            // `if (!eq) return false; return true`. Temporary elimination later keeps a reference
            // temporary on the stack (`aload_0; swap`); a primitive one stays in its local.
            const TMP: u32 = 2;
            let declare = ir.add_expr(IrExpr::Variable {
                index: TMP,
                ty: u_ir,
                init: Some(ounbox),
                named: false,
            });
            let v = ir.add_expr(IrExpr::GetValue(0));
            let tmp = ir.add_expr(IrExpr::GetValue(TMP));
            // A non-null nested value class compares through its own `equals-impl0`, as a data
            // class compares such a property; an unsigned one compares its carrier natively.
            let nested_value_class = !u_ir.is_nullable()
                && u_ir
                    .obj_internal()
                    .is_some_and(|nested| under.contains_key(&nested));
            let not_eq = if generic_nested {
                let eq = boxed_are_equal(ir, v, tmp, u_ir, under);
                let zero = ir.add_expr(IrExpr::Const(krusty::ir::IrConst::Int(0)));
                ir.add_expr(IrExpr::primitive_bin_op(krusty::ir::IrBinOp::Eq, eq, zero))
            } else if is_ref_under || nested_value_class {
                // The declared type's own equality, as a data class compares a property: a nested
                // value class's `equals-impl0`, otherwise `Intrinsics.areEqual`.
                let eq = ir.add_expr(IrExpr::Call {
                    callee: Box::new(Callee::Intrinsic {
                        operation: krusty::ir::IrIntrinsic::GeneratedPropertyEquals { ty: u_ir },
                        ret: bool_ir,
                    }),
                    dispatch_receiver: None,
                    args: vec![v, tmp],
                });
                let zero = ir.add_expr(IrExpr::Const(krusty::ir::IrConst::Int(0)));
                ir.add_expr(IrExpr::primitive_bin_op(krusty::ir::IrBinOp::Eq, eq, zero))
            } else {
                vc_underlying_ne(ir, v, tmp, terminal_underlying)
            };
            stmts.push(declare);
            stmts.push(guard_false(ir, not_eq));
            let t = ir.add_expr(IrExpr::Const(krusty::ir::IrConst::Boolean(true)));
            stmts.push(ir.add_expr(IrExpr::Return(Some(t))));
            let sbody = ir.add_expr(IrExpr::Block { stmts, value: None });
            let impl_fid = add_static(ir, "equals-impl", vec![u_ir, any_ir], bool_ir, sbody);
            ir.jvm_value_class_generated_any
                .insert(impl_fid, krusty::ir::IrValueClassAnyMember::Equals);
            let other = [Ty::nullable(any_ir)];
            let member = Receiver {
                rest: &other,
                ret: bool_ir,
            };
            member_signatures::record(ir, class_id, impl_fid, member);
            crate::method_parameters::record_function(ir, impl_fid, &["arg0", "other"], &[0]);
            ir.open_methods.insert(impl_fid);
            ir.jvm_nullability_unannotated_methods.insert(impl_fid);
        }
        // instance equals(other) → return equals-impl(this.field, other)
        let fv = this_field(ir);
        let other_i = ir.add_expr(IrExpr::GetValue(1));
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Static {
                owner: internal_name,
                name: "equals-impl".to_string(),
                descriptor: format!("({udesc}Ljava/lang/Object;)Z"),
                inline: InlineKind::None,
            }),
            dispatch_receiver: None,
            args: vec![fv, other_i],
        });
        let ibody = ret_block(ir, call);
        // `Any.equals` declares `other: Any?`, and an override keeps that parameter type.
        let fid = match generated_equals {
            Some(function) => adopt_delegator(ir, function, ibody),
            None => add_inst(ir, "equals", vec![Ty::nullable(any_ir)], bool_ir, ibody),
        };
        realized.any_delegators.insert(fid);
        ir.jvm_value_class_any_delegators
            .insert(fid, krusty::ir::IrValueClassAnyMember::Equals);
        realize_delegator_of_override(ir, custom_equals, fid, ibody);
        crate::method_parameters::record_function(ir, fid, &["other"], &[]);
        ir.open_methods.insert(fid);
        if custom_equals.is_none() {
            ir.jvm_nullability_unannotated_methods.insert(fid);
        }
    }

    // A secondary constructor becomes a static `constructor-impl` overload. The class's declaration
    // record already describes the source constructor; keep the exact static realization handle a
    // downstream Kotlin compilation follows from it, by the constructor's ordinal.
    let secondary_metadata = ir.classes[class_id as usize]
        .secondary_ctors
        .iter()
        .enumerate()
        .filter(|(_, constructor)| constructor.metadata_visibility.is_some())
        .map(
            |(ordinal, constructor)| krusty::ir::IrJvmValueClassSecondaryCtor {
                ordinal,
                descriptor: method_descriptor(
                    &jvm_tys(
                        &constructor
                            .params
                            .iter()
                            .map(|parameter| erase(parameter, under))
                            .collect::<Vec<_>>(),
                    ),
                    ir_ty_to_jvm(&eu),
                ),
            },
        )
        .collect::<Vec<_>>();
    if !secondary_metadata.is_empty() {
        ir.jvm_value_class_secondary_ctors
            .insert(internal_name, secondary_metadata);
    }
    let secs = std::mem::take(&mut ir.classes[class_id as usize].secondary_ctors);
    if !secs.is_empty() {
        for (secondary, sc) in secs.into_iter().enumerate() {
            if !sc.prefix_params.is_empty() {
                return false;
            }
            let krusty::ir::CtorDelegateTarget::This {
                target_params,
                target: _,
                default_masks,
            } = &sc.delegate
            else {
                return false;
            };
            if !default_masks.is_empty()
                || !sc.default_parameters.is_empty()
                || sc.delegate_args.len() != target_params.len()
            {
                return false;
            }
            // The delegated constructor's declared parameters, before erasure: the checked vector
            // the delegation's arguments are adapted against.
            let declared_target_params = target_params.clone().into_boxed_slice();
            let target_params = target_params
                .iter()
                .map(|parameter| erase(parameter, under))
                .collect::<Vec<_>>();
            let target_descriptor = method_descriptor(&jvm_tys(&target_params), ir_ty_to_jvm(&eu));

            let mut roots = sc.delegate_prelude.clone();
            roots.extend(sc.delegate_args.iter().copied());
            roots.extend(sc.body);
            let delegated_value = max_value_slot(ir, &roots).max(
                u32::try_from(sc.params.len()).expect("value-class constructor parameter count"),
            );

            for &statement in &sc.delegate_prelude {
                shift_slots(ir, statement);
            }
            for &a in &sc.delegate_args {
                shift_slots(ir, a);
            }
            if let Some(body) = sc.body {
                reframe_value_class_secondary(ir, body, delegated_value, sc.lines.decl_line);
            }
            // A default reads the earlier parameters, which move down with the static layout.
            for &default in sc.defaults.iter().flatten() {
                shift_slots(ir, default);
            }

            let mut stmts = sc.delegate_prelude.clone();
            let call = ir.add_expr(IrExpr::Call {
                callee: Box::new(Callee::Static {
                    owner: internal_name,
                    name: "constructor-impl".to_string(),
                    descriptor: target_descriptor,
                    inline: InlineKind::None,
                }),
                dispatch_receiver: None,
                args: sc.delegate_args.clone(),
            });
            ir.call_declared_params.insert(call, declared_target_params);
            // Typed as the value class, like the primary's temporary: `this` is the carrier.
            let delegation = ir.add_expr(IrExpr::Variable {
                index: delegated_value,
                ty: x_ir,
                init: Some(call),
                named: false,
            });
            mark_line(ir, delegation, sc.lines.delegation_line);
            stmts.push(delegation);
            if let Some(body) = sc.body {
                if let IrExpr::Block { stmts: bs, value } = &ir.exprs[body as usize] {
                    stmts.extend(bs.iter().copied());
                    if let Some(value) = value {
                        stmts.push(*value);
                    }
                } else {
                    stmts.push(body);
                }
            }
            // The fall-through return belongs to the declaration, like kotlinc's `return $this`.
            let result = ir.add_expr(IrExpr::GetValue(delegated_value));
            let fall_through = ir.add_expr(IrExpr::Return(Some(result)));
            mark_line(ir, fall_through, sc.lines.decl_line);
            if sc.lines.decl_line != 0 {
                ir.mark_implicit_return_end_line(fall_through, sc.lines.decl_line);
            }
            stmts.push(fall_through);
            let body = ir.add_expr(IrExpr::Block { stmts, value: None });
            ir.callable_scopes.insert(body);
            let constructor = add_static(ir, "constructor-impl", sc.params.clone(), u_ir, body);
            // Preserve the source constructor's entry contract on its static JVM realization.
            // The later representation pass removes a guard when the selected carrier is
            // primitive or admits null; a non-null reference parameter keeps the same guard and
            // source name kotlinc gives the declared constructor.
            ir.functions[constructor as usize].param_checks = sc.param_checks.clone();
            member_signatures::record(ir, class_id, constructor, Constructor(&sc.params));
            if sc.lines.decl_line != 0 {
                ir.function_position_mut(constructor).decl_line = Some(sc.lines.decl_line);
            }
            // Like the primary's, its first parameter is a declared parameter, not a receiver, so
            // the default stub counts it in the mask.
            ir.functions[constructor as usize].dispatch_receiver = None;
            let ordinal = u32::try_from(secondary + 1).expect("constructor ordinal fits in u32");
            realized
                .constructor_impls
                .insert((internal_name, ordinal), constructor);
            ir.jvm_value_class_constructor_impls
                .insert(constructor, ordinal);
            let names = sc
                .named_params
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>();
            // The static takes the constructor's declared parameters as its own, so it owns their
            // identities. Omitted arguments are filled by `constructor-impl$default`, as for the
            // primary.
            let owned_names = names.iter().map(|name| (*name).to_string()).collect();
            ir.facts_mut(constructor).params = Some(if sc.defaults.iter().any(Option::is_some) {
                krusty::ir::FnParamInfo::source_defaults(owned_names, sc.defaults.clone())
            } else {
                krusty::ir::FnParamInfo::source_names(owned_names)
            });
            // A `vararg` stays one on the static: Java calls it in element form, and its
            // `Signature` keeps the element's declaration-site wildcards.
            if let Some(index) = sc.vararg_index {
                ir.declared_parameters_mut(constructor).vararg =
                    Some(krusty::ir::IrVarargParameter {
                        index,
                        is_last: index + 1 == sc.named_params.len(),
                    });
            }
            crate::method_parameters::record_function(ir, constructor, &names, &[]);
            ir.facts_mut(constructor).source_order = Some(sc.source_order);
            // `static`, non-final, and as visible as the declaration — like the primary's
            // `constructor-impl`.
            ir.open_methods.insert(constructor);
            if sc.metadata_visibility == Some(krusty::types::Visibility::Private) {
                ir.set_method_visibility(constructor, krusty::types::Visibility::Private);
            }
        }
    }
    true
}

fn max_value_slot(ir: &IrFile, roots: &[ExprId]) -> u32 {
    let mut reachable = HashSet::default();
    for &root in roots {
        collect_reachable_scoped(&ir.exprs, root, &mut reachable);
    }
    reachable
        .into_iter()
        .filter_map(|id| match &ir.exprs[id as usize] {
            IrExpr::GetValue(index)
            | IrExpr::SetValue { var: index, .. }
            | IrExpr::Variable { index, .. } => Some(*index),
            _ => None,
        })
        .max()
        .unwrap_or(0)
}

fn reframe_value_class_secondary(ir: &mut IrFile, root: ExprId, this_value: u32, decl_line: u32) {
    let mut reachable = HashSet::default();
    collect_reachable_scoped(&ir.exprs, root, &mut reachable);
    for id in reachable {
        let index = match &mut ir.exprs[id as usize] {
            IrExpr::GetValue(index)
            | IrExpr::SetValue { var: index, .. }
            | IrExpr::Variable { index, .. } => index,
            _ => continue,
        };
        if *index == 0 {
            *index = this_value;
        } else {
            *index -= 1;
        }
    }
    // The body's own `return` (always `Unit`) leaves the static `constructor-impl`, so it yields
    // the constructed value, after evaluating any operand other than the `Unit` singleton.
    let returns = reachable_returns(ir, root);
    for id in returns {
        let IrExpr::Return(operand) = ir.exprs[id as usize] else {
            unreachable!("collected a return")
        };
        let value = ir.add_expr(IrExpr::GetValue(this_value));
        let value = match operand {
            Some(operand) if !matches!(ir.exprs[operand as usize], IrExpr::UnitInstance) => ir
                .add_expr(IrExpr::Block {
                    stmts: vec![operand],
                    value: Some(value),
                }),
            _ => value,
        };
        ir.exprs[id as usize] = IrExpr::Return(Some(value));
        // The value loads on the `return`'s own line; the return itself is the declaration's.
        if decl_line != 0 {
            ir.mark_implicit_return_end_line(id, decl_line);
        }
    }
}

fn mark_line(ir: &mut IrFile, statement: ExprId, line: u32) {
    if line != 0 {
        ir.set_statement_line(statement, line);
    }
}

fn reachable_returns(ir: &IrFile, root: ExprId) -> Vec<ExprId> {
    let mut reachable = HashSet::default();
    collect_reachable_scoped(&ir.exprs, root, &mut reachable);
    let mut returns = reachable
        .into_iter()
        .filter(|&id| matches!(ir.exprs[id as usize], IrExpr::Return(_)))
        .collect::<Vec<_>>();
    returns.sort_unstable();
    returns
}

/// The value-class underlying-value equality kotlinc emits: a reference compares via
/// `Intrinsics.areEqual`, an IEEE float/double by TOTAL ORDER (`Float.compare(a,b) == 0`, so
/// `NaN == NaN` and `0.0 != -0.0`), every other primitive natively. Shared by `equals-impl0` and the
/// inlined comparison inside `equals-impl`.
fn vc_underlying_eq(
    ir: &mut IrFile,
    a: ExprId,
    b: ExprId,
    is_ref_under: bool,
    underlying: Ty,
) -> ExprId {
    if is_ref_under {
        return ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Static {
                owner: type_name("kotlin/jvm/internal/Intrinsics"),
                name: "areEqual".into(),
                descriptor: "(Ljava/lang/Object;Ljava/lang/Object;)Z".into(),
                inline: InlineKind::None,
            }),
            dispatch_receiver: None,
            args: vec![a, b],
        });
    }
    if matches!(underlying, Ty::Float | Ty::Double) {
        let (owner, desc) = if underlying == Ty::Float {
            ("java/lang/Float", "(FF)I")
        } else {
            ("java/lang/Double", "(DD)I")
        };
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Static {
                owner: type_name(owner),
                name: "compare".into(),
                descriptor: desc.into(),
                inline: InlineKind::None,
            }),
            dispatch_receiver: None,
            args: vec![a, b],
        });
        let zero = ir.add_expr(IrExpr::Const(krusty::ir::IrConst::Int(0)));
        return ir.add_expr(IrExpr::primitive_bin_op(
            krusty::ir::IrBinOp::Eq,
            call,
            zero,
        ));
    }
    ir.add_expr(IrExpr::primitive_bin_op(krusty::ir::IrBinOp::Eq, a, b))
}

/// `equals-impl0` over a non-null nested value class or unsigned carrier: that class's own
/// `equals-impl0` over the shared erased carrier, as kotlinc emits it.
fn nested_value_equals(
    ir: &mut IrFile,
    a: ExprId,
    b: ExprId,
    underlying: Ty,
    carrier: Ty,
    under: &Under,
) -> Option<ExprId> {
    if underlying.is_nullable() {
        return None;
    }
    let owner = if underlying.is_unsigned() {
        underlying.kotlin_class_internal()?
    } else {
        let nested = underlying.obj_internal()?;
        under.contains_key(&nested).then_some(nested)?
    };
    let carrier = super::desc(&carrier);
    Some(ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::Static {
            owner,
            name: "equals-impl0".into(),
            descriptor: format!("({carrier}{carrier})Z"),
            inline: InlineKind::None,
        }),
        dispatch_receiver: None,
        args: vec![a, b],
    }))
}

/// Past every parameter and local of a synthesized value member.
const FIRST_FREE_SLOT: u32 = 3;

/// `nested`'s box over the carrier `value` holds, typed as that class so a `StringBuilder` appends it
/// as an object. A nullable carrier's `null` stays `null`, tested through the temporary `slot`.
fn boxed_nested(ir: &mut IrFile, value: ExprId, nested: Ty, under: &Under, slot: u32) -> ExprId {
    let owner = nested
        .non_null()
        .obj_internal()
        .expect("a generic nested carrier names a value class");
    if nested.is_nullable() {
        super::box_wrap_nullable(ir, value, owner, under, slot);
        return value;
    }
    ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::ValueClassAdapter {
            adapter: ValueClassAdapter::Box,
            owner,
        }),
        dispatch_receiver: None,
        args: vec![value],
    })
}

/// `Intrinsics.areEqual(box(a), box(b))` over two carriers of the value class `nested`.
fn boxed_are_equal(ir: &mut IrFile, a: ExprId, b: ExprId, nested: Ty, under: &Under) -> ExprId {
    let left = boxed_nested(ir, a, nested, under, FIRST_FREE_SLOT);
    let right = boxed_nested(ir, b, nested, under, FIRST_FREE_SLOT + 1);
    vc_underlying_eq(ir, left, right, true, nested)
}

/// `if (cond) return false`.
/// `a != b` over a primitive underlying, as kotlinc's value-class `equals-impl` negates it: the
/// floating-point types through their wrapper's `compare`, everything else by value.
fn vc_underlying_ne(ir: &mut IrFile, a: ExprId, b: ExprId, underlying: Ty) -> ExprId {
    if matches!(underlying, Ty::Float | Ty::Double) {
        let (owner, desc) = if underlying == Ty::Float {
            ("java/lang/Float", "(FF)I")
        } else {
            ("java/lang/Double", "(DD)I")
        };
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Static {
                owner: type_name(owner),
                name: "compare".into(),
                descriptor: desc.into(),
                inline: InlineKind::None,
            }),
            dispatch_receiver: None,
            args: vec![a, b],
        });
        let zero = ir.add_expr(IrExpr::Const(krusty::ir::IrConst::Int(0)));
        return ir.add_expr(IrExpr::primitive_bin_op(
            krusty::ir::IrBinOp::Ne,
            call,
            zero,
        ));
    }
    ir.add_expr(IrExpr::primitive_bin_op(krusty::ir::IrBinOp::Ne, a, b))
}

fn guard_false(ir: &mut IrFile, cond: ExprId) -> ExprId {
    let f = ir.add_expr(IrExpr::Const(krusty::ir::IrConst::Boolean(false)));
    let r = ir.add_expr(IrExpr::Return(Some(f)));
    let blk = ir.add_expr(IrExpr::Block {
        stmts: vec![r],
        value: None,
    });
    ir.add_expr(IrExpr::When {
        branches: vec![(Some(cond), blk)],
        origin: krusty::ir::IrWhenOrigin::Synthesized,
    })
}

/// Render a non-null nested value class with its static `toString-impl`. The slot already holds
/// that class's carrier, and the call's descriptor names the fully erased carrier. Its logical
/// type stays the nested class, so the `StringBuilder` path appends with `append(Object)`; its
/// physical result is the `String` the call returns, which an `invokedynamic` concat passes as
/// `String`. An array property, nullable or not, renders its contents through `Arrays.toString`.
/// A nullable nested value class the JVM stores UNBOXED (its carrier, which holds the outer `null`)
/// is named the same way behind a null test, `null` rendering as `null`; one stored as its box is
/// left as it is, the box's own `toString` naming the class. The value is read from `slot`.
fn nested_value_text(
    ir: &mut IrFile,
    underlying: Ty,
    under: &Under,
    slot: u32,
    rendered_value_class_text: &mut HashSet<ExprId>,
) -> ExprId {
    let value = ir.add_expr(IrExpr::GetValue(slot));
    if underlying.renders_array_contents() {
        // An array renders its contents (`Bits(raw=[1, 2])`), as a data-class array property does;
        // `Arrays.toString` renders a null array as `null`, so a nullable one takes it as well. An
        // unsigned array is a value class, rendered below through its own `toString-impl`.
        return ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Intrinsic {
                operation: krusty::ir::IrIntrinsic::GeneratedPropertyArrayToString {
                    ty: underlying,
                },
                ret: Ty::String,
            }),
            dispatch_receiver: None,
            args: vec![value],
        });
    }
    if underlying.is_nullable() {
        let Some(nested) = underlying.non_null().obj_internal().filter(|nested| {
            under.contains_key(nested) && !super::nullable_is_boxed(*nested, under)
        }) else {
            return value;
        };
        // kotlinc's `v == null ? "null" : Nested.toString-impl(v)`, whose second read of `v` the
        // null-check fold keeps on the stack (`dup; ifnonnull; pop`).
        let null = ir.add_expr(IrExpr::Const(krusty::ir::IrConst::Null));
        let is_null = ir.add_expr(IrExpr::primitive_bin_op(
            krusty::ir::IrBinOp::RefEq,
            value,
            null,
        ));
        let text = ir.add_expr(IrExpr::Const(krusty::ir::IrConst::String("null".into())));
        let present = ir.add_expr(IrExpr::GetValue(slot));
        let named = nested_to_string_impl(ir, nested, underlying.non_null(), under, present);
        let guarded = ir.add_expr(IrExpr::When {
            branches: vec![(Some(is_null), text), (None, named)],
            origin: krusty::ir::IrWhenOrigin::Synthesized,
        });
        ir.set_physical_type(guarded, Ty::String);
        ir.set_logical_type(guarded, Ty::obj_name(nested));
        rendered_value_class_text.insert(guarded);
        return guarded;
    }
    if underlying.is_unsigned() {
        // kotlinc renders an unsigned carrier through its own `toString-impl`, appended as an
        // object like a nested value class.
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Intrinsic {
                operation: krusty::ir::IrIntrinsic::UnsignedToString { source: underlying },
                ret: Ty::String,
            }),
            dispatch_receiver: Some(value),
            args: vec![],
        });
        rendered_value_class_text.insert(call);
        return call;
    }
    let Some(nested) = underlying.non_null().obj_internal() else {
        return value;
    };
    if !under.contains_key(&nested) {
        return value;
    }
    let call = nested_to_string_impl(ir, nested, underlying, under, value);
    rendered_value_class_text.insert(call);
    call
}

/// `nested`'s static `toString-impl` over the carrier `value` holds: its `String` physically, the
/// nested class logically, so a `StringBuilder` concat appends it as kotlinc does, as an object.
fn nested_to_string_impl(
    ir: &mut IrFile,
    nested: TypeName,
    underlying: Ty,
    under: &Under,
    value: ExprId,
) -> ExprId {
    let carrier = erase(&underlying, under);
    let call = ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::Static {
            owner: nested,
            name: "toString-impl".to_string(),
            descriptor: format!("({})Ljava/lang/String;", super::desc(&carrier)),
            inline: InlineKind::None,
        }),
        dispatch_receiver: None,
        args: vec![value],
    });
    ir.set_physical_type(call, Ty::String);
    ir.set_logical_type(call, Ty::obj_name(nested));
    call
}

/// kotlinc's generated-member hash of the sole property, the one a data class gives each of its
/// properties: the declared type's own hash, behind `v == null ? 0 : …` when the type admits null
/// (`String?`, `Int?`, an unbounded `T`).
fn property_hash(ir: &mut IrFile, underlying: Ty) -> ExprId {
    let hash = |ir: &mut IrFile| {
        let value = ir.add_expr(IrExpr::GetValue(0));
        ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Intrinsic {
                operation: krusty::ir::IrIntrinsic::GeneratedPropertyHash { ty: underlying },
                ret: Ty::Int,
            }),
            dispatch_receiver: None,
            args: vec![value],
        })
    };
    if !underlying.upper_bound_admits_null() {
        return hash(ir);
    }
    let value = ir.add_expr(IrExpr::GetValue(0));
    let null = ir.add_expr(IrExpr::Const(krusty::ir::IrConst::Null));
    let is_null = ir.add_expr(IrExpr::primitive_bin_op(
        krusty::ir::IrBinOp::RefEq,
        value,
        null,
    ));
    let zero = ir.add_expr(IrExpr::Const(krusty::ir::IrConst::Int(0)));
    let non_null = hash(ir);
    ir.add_when(vec![(Some(is_null), zero), (None, non_null)], Ty::Int)
}

/// Decrement every value-slot index (`GetValue`/`SetValue`/`Variable`) reachable from `root` by one —
/// reframing an instance-lowered body (`this` at slot 0) as a static one (params at slot 0).
pub(super) fn shift_slots(ir: &mut IrFile, root: ExprId) {
    let mut reach = HashSet::default();
    collect_reachable_scoped(&ir.exprs, root, &mut reach);
    for id in reach {
        match &mut ir.exprs[id as usize] {
            IrExpr::GetValue(i)
            | IrExpr::SetValue { var: i, .. }
            | IrExpr::Variable { index: i, .. } => {
                *i = i.saturating_sub(1);
            }
            _ => {}
        }
    }
}

/// Flatten `init` block boundaries (and the synthetic initializer wrappers enclosing them)
/// directly into a `constructor-impl` body while keeping nested user blocks intact so top-level
/// `init` locals live through `return tmp0` with disjoint local indices across sibling `init`
/// blocks.
fn push_initializer_statements(
    ir: &mut IrFile,
    expression: ExprId,
    next_local: &mut u32,
    out: &mut Vec<ExprId>,
) {
    if ir.initializer_blocks.contains(&expression) {
        offset_initializer_locals(ir, expression, next_local);
        match ir.exprs[expression as usize].clone() {
            IrExpr::Block { stmts, value } => out.extend(stmts.into_iter().chain(value)),
            _ => out.push(expression),
        }
        return;
    }
    if is_initializer_container(ir, expression) {
        let IrExpr::Block { stmts, value } = ir.exprs[expression as usize].clone() else {
            out.push(expression);
            return;
        };
        for statement in stmts.into_iter().chain(value) {
            push_initializer_statements(ir, statement, next_local, out);
        }
        return;
    }
    out.push(expression);
}

fn offset_initializer_locals(ir: &mut IrFile, initializer: ExprId, next_local: &mut u32) {
    let mut reach = HashSet::default();
    collect_reachable_scoped(&ir.exprs, initializer, &mut reach);
    let mut max_local = None;
    for &id in &reach {
        match &ir.exprs[id as usize] {
            IrExpr::GetValue(index)
            | IrExpr::SetValue { var: index, .. }
            | IrExpr::Variable { index, .. }
                if *index >= 2 =>
            {
                max_local = Some(max_local.map_or(*index, |max: u32| max.max(*index)));
            }
            IrExpr::Try { catches, .. } => {
                for catch in catches {
                    if catch.var >= 2 {
                        max_local =
                            Some(max_local.map_or(catch.var, |max: u32| max.max(catch.var)));
                    }
                }
            }
            _ => {}
        }
    }
    let offset = next_local.saturating_sub(2);
    if offset > 0 {
        for &id in &reach {
            match &mut ir.exprs[id as usize] {
                IrExpr::GetValue(index)
                | IrExpr::SetValue { var: index, .. }
                | IrExpr::Variable { index, .. }
                    if *index >= 2 =>
                {
                    *index += offset;
                }
                IrExpr::Try { catches, .. } => {
                    for catch in catches {
                        if catch.var >= 2 {
                            catch.var += offset;
                        }
                    }
                }
                _ => {}
            }
        }
    }
    if let Some(max) = max_local {
        *next_local = max + offset + 1;
    }
}

/// Whether `expression` is an `init` block itself or a synthetic effect wrapper enclosing one.
fn is_initializer_container(ir: &IrFile, expression: ExprId) -> bool {
    if ir.initializer_blocks.contains(&expression) {
        return true;
    }
    let IrExpr::Block { stmts, value: None } = &ir.exprs[expression as usize] else {
        return false;
    };
    stmts
        .iter()
        .any(|&statement| is_initializer_container(ir, statement))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_constructor_realization_rebinds_lambda_enclosure_edges() {
        let mut ir = IrFile::default();
        let owner = krusty::types::type_name("sample/Value");
        let class = ir.add_class(krusty::ir::IrClass::synthetic(owner));
        let primary_impl = 17;
        let secondary_impl = 23;
        ir.callable_reference_enclosures.insert(
            1,
            krusty::ir::IrEnclosure::Constructor { class, ordinal: 1 },
        );
        ir.callable_reference_enclosures
            .insert(3, krusty::ir::IrEnclosure::Lambda(2));
        ir.facts_mut(2).written_in = Some(krusty::ir::IrEnclosure::ClassInitializer(class));
        let mut realized = SynthesizedValueMembers::default();
        realized.constructor_impls.insert((owner, 0), primary_impl);
        realized
            .constructor_impls
            .insert((owner, 1), secondary_impl);

        enclose_in_constructor_impls(&mut ir, &realized);

        assert_eq!(
            ir.callable_reference_enclosures.get(&1),
            Some(&krusty::ir::IrEnclosure::Function(secondary_impl))
        );
        assert_eq!(
            ir.lambda_written_in(2),
            Some(krusty::ir::IrEnclosure::Function(primary_impl))
        );
        assert_eq!(
            ir.callable_reference_enclosures.get(&3),
            Some(&krusty::ir::IrEnclosure::Lambda(2))
        );
    }

    fn override_edge(
        owner: TypeName,
        implementation: krusty::fir::CallableId,
        role: Option<krusty::types::SemanticCallRole>,
    ) -> krusty::ir::IrFunctionOverride {
        krusty::ir::IrFunctionOverride {
            implementation: krusty::fir::ResolvedFunctionOverrideTarget::Module(implementation),
            implementation_function: None,
            implementation_owner: owner,
            overridden: krusty::fir::ResolvedFunctionOverrideTarget::Module(
                krusty::fir::CallableId::from_raw(99),
            ),
            overridden_owner: krusty::types::type_name("kotlin/Any"),
            overridden_semantic_role: role,
            collection_barrier: None,
            overridden_is_interface: false,
            name: "equals".to_string(),
            declared_parameters: vec![Ty::obj("kotlin/Any")],
            declared_result: Ty::Boolean,
            applied_parameters: vec![Ty::obj("kotlin/Any")],
            applied_result: Ty::Boolean,
            implementation_parameters: vec![Ty::String],
            implementation_parameter_identities: Vec::new(),
            overridden_parameter_identities: Vec::new(),
            implementation_result: Ty::Boolean,
            suspend: false,
            has_kotlin_superclass_override: false,
            depth: 1,
        }
    }

    #[test]
    fn same_named_function_is_custom_any_only_with_the_checked_override_role() {
        let mut ir = IrFile::default();
        let owner = krusty::types::type_name("app/Token");
        let declaration = krusty::fir::CallableId::from_raw(7);
        let function = 3;
        ir.checked_callable_functions.insert(declaration, function);
        ir.function_overrides
            .insert(owner, vec![override_edge(owner, declaration, None)]);

        assert!(ir.any_member_overrides(owner).is_empty());

        ir.function_overrides.get_mut(&owner).unwrap()[0].overridden_semantic_role =
            Some(krusty::types::SemanticCallRole::KotlinAnyEquals);
        assert_eq!(
            ir.any_member_overrides(owner),
            HashMap::from_iter([(function, krusty::ir::IrValueClassAnyMember::Equals)])
        );
    }

    #[test]
    fn value_constructor_flattens_init_blocks_while_keeping_nested_blocks() {
        let mut ir = IrFile::default();
        let init_one_var = ir.add_expr(IrExpr::Variable {
            index: 2,
            ty: Ty::Int,
            init: None,
            named: true,
        });
        let init_one_read = ir.add_expr(IrExpr::GetValue(2));
        let nested_stmt = ir.add_expr(IrExpr::Const(krusty::ir::IrConst::Int(2)));
        let nested_block = ir.add_expr(IrExpr::Block {
            stmts: vec![nested_stmt],
            value: None,
        });
        let init_one = ir.add_expr(IrExpr::Block {
            stmts: vec![init_one_var, init_one_read, nested_block],
            value: None,
        });
        ir.initializer_blocks.insert(init_one);

        let init_one_wrapper = ir.add_expr(IrExpr::Block {
            stmts: vec![init_one],
            value: None,
        });

        let init_two_var = ir.add_expr(IrExpr::Variable {
            index: 2,
            ty: Ty::Int,
            init: None,
            named: true,
        });
        let init_two_read = ir.add_expr(IrExpr::GetValue(2));
        let init_two = ir.add_expr(IrExpr::Block {
            stmts: vec![init_two_var, init_two_read],
            value: None,
        });
        ir.initializer_blocks.insert(init_two);
        let init_two_wrapper = ir.add_expr(IrExpr::Block {
            stmts: vec![init_two],
            value: None,
        });

        let init_root = ir.add_expr(IrExpr::Block {
            stmts: vec![init_one_wrapper, init_two_wrapper],
            value: None,
        });

        let mut next_local = 2;
        let mut out = Vec::new();
        push_initializer_statements(&mut ir, init_root, &mut next_local, &mut out);
        assert_eq!(
            out,
            vec![
                init_one_var,
                init_one_read,
                nested_block,
                init_two_var,
                init_two_read,
            ]
        );
        assert!(matches!(
            ir.expr(init_one_var),
            IrExpr::Variable { index: 2, .. }
        ));
        assert!(matches!(ir.expr(init_one_read), IrExpr::GetValue(2)));
        assert!(matches!(
            ir.expr(init_two_var),
            IrExpr::Variable { index: 3, .. }
        ));
        assert!(matches!(ir.expr(init_two_read), IrExpr::GetValue(3)));
        assert_eq!(next_local, 4);
    }
}
