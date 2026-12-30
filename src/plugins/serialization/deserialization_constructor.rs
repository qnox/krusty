//! Construction of the synthetic constructor used by serialization deserialization.

use super::runtime_bindings::{self, SerializationRuntime};
use super::serial_elements::{SerialElements, SerialParent, WireElement};
use super::{class_ty, value_class_underlying};
use crate::ir::{
    ClassId, CtorDelegateTarget, DeclarationAnnotations, IrConst, IrExpr, IrFile,
    IrSecondaryConstructorRole, IrSecondaryCtor, IrStatic,
};
use crate::kt_string::KtString;
use crate::types::{type_name, Ty, TyKind, TypeName, Visibility};

/// Required-element masks in the serialization constructor's ABI shape. kotlinc keeps an extra
/// zero mask at every exact 32-field boundary, so the word count is `len / 32 + 1`.
fn required_masks(optional: &[bool]) -> Vec<i32> {
    let mut masks = vec![0; optional.len() / 32 + 1];
    for (index, optional) in optional.iter().enumerate() {
        if !optional {
            masks[index / 32] |= 1i32.wrapping_shl((index % 32) as u32);
        }
    }
    masks
}

/// Add kotlinc's outer-class `$cachedDescriptor` for a generic serializable class. The synthetic
/// deserialization constructor has no serializer instance, so this stable class-owned field is its
/// descriptor source; recovering one from a serializer spelling or fabricating type serializers
/// would be a fallback.
pub(super) fn add_cached_descriptor(
    ir: &mut IrFile,
    owner: TypeName,
    serial_name: KtString,
    elements: &[(KtString, bool)],
    (line, end_line): (u32, u32),
) -> u32 {
    let descriptor_ty = class_ty("kotlinx/serialization/descriptors/SerialDescriptor");
    let runtime_bindings = ir
        .plugin_facts
        .get::<SerializationRuntime>()
        .cloned()
        .expect("a file with a serializable class bound its descriptor runtime at the handoff");
    let pgsd_internal = runtime_bindings::PLUGIN_GENERATED_DESCRIPTOR;
    let implementation_ty = class_ty(pgsd_internal);
    let name = ir.add_expr(IrExpr::Const(IrConst::String(serial_name)));
    let generated_serializer = ir.add_expr(IrExpr::Const(IrConst::Null));
    let count = ir.add_expr(IrExpr::Const(IrConst::Int(elements.len() as i32)));
    let descriptor = SerializationRuntime::construct(
        ir,
        type_name(pgsd_internal),
        &runtime_bindings.descriptor,
        vec![name, generated_serializer, count],
    );
    let descriptor_value = 0;
    let mut statements = vec![ir.add_expr(IrExpr::Variable {
        index: descriptor_value,
        ty: implementation_ty,
        init: Some(descriptor),
        named: false,
    })];
    for (name, optional) in elements {
        let receiver = ir.add_expr(IrExpr::GetValue(descriptor_value));
        let name = ir.add_expr(IrExpr::Const(IrConst::String(name.clone())));
        let optional = ir.add_expr(IrExpr::Const(IrConst::Boolean(*optional)));
        statements.push(runtime_bindings.add_element_call(
            ir,
            type_name(pgsd_internal),
            receiver,
            name,
            optional,
        ));
    }
    let value = ir.add_expr(IrExpr::GetValue(descriptor_value));
    let value = ir.add_expr(IrExpr::type_op(
        crate::ir::IrTypeOp::Cast,
        value,
        descriptor_ty,
    ));
    let init = ir.add_expr(IrExpr::Block {
        stmts: statements,
        value: Some(value),
    });
    let index = ir.statics.len() as u32;
    ir.statics.push(IrStatic {
        name: "$cachedDescriptor".to_string(),
        ty: descriptor_ty,
        init: Some(init),
        is_var: false,
        is_const: false,
        is_lateinit: false,
        owner: Some(owner),
        visibility: Visibility::Private,
        erased_declared_ty: None,
        accessors: crate::ir::IrStaticAccessors::ABSENT,
        // kotlinc builds the descriptor in the companion's initializer: the store opens on the
        // companion's first line and the class initializer returns on its last.
        line,
        accessor_lines: crate::ir::IrAccessorLines {
            declaration_end: end_line,
            ..Default::default()
        },
        source_order: u32::MAX,
        property_delegate: false,
        deferred: false,
        phase: crate::ir::IrStaticPhases::default(),
    });
    index
}

fn descriptor_access(
    ir: &mut IrFile,
    serializer_id: ClassId,
    cached_descriptor: Option<u32>,
) -> u32 {
    if !ir.classes[serializer_id as usize].is_object {
        return ir.add_expr(IrExpr::GetStatic(cached_descriptor.expect(
            "a generic serialization constructor requires its class-owned cached descriptor",
        )));
    }
    let instance = ir.add_expr(IrExpr::SingletonValue {
        classifier: ir.classes[serializer_id as usize].fq_name_id(),
    });
    let owner = ir.classes[serializer_id as usize].fq_name_id();
    let getter = ir
        .generated_function(owner, super::roles::SerializationFunction::Descriptor)
        .expect("a declared serializer has its descriptor getter");
    let (class, index) = ir
        .method_slot(getter)
        .expect("the recorded descriptor getter belongs to its serializer class");
    let call = ir.add_expr(IrExpr::MethodCall {
        class,
        index,
        receiver: instance,
        args: vec![],
        type_arguments: Box::default(),
    });
    ir.set_logical_type(call, ir.functions[getter as usize].ret);
    call
}

/// `if (required != (required and seen)) throwMissingFieldException(…)` over every seen mask,
/// before the superclass constructor runs.
fn missing_field_check(
    ir: &mut IrFile,
    serializer_id: ClassId,
    cached_descriptor: Option<u32>,
    required_masks: &[i32],
) -> u32 {
    if required_masks.len() == 1 {
        let required_mask = required_masks[0];
        // `if (required != (required and seen)) throwMissingFieldException(...)`, before `super()`.
        let required = ir.add_expr(IrExpr::Const(IrConst::Int(required_mask)));
        let and_lhs = ir.add_expr(IrExpr::Const(IrConst::Int(required_mask)));
        let seen = ir.add_expr(IrExpr::GetValue(1));
        let masked = ir.add_arithmetic(
            crate::ir::IrBinOp::BitAnd,
            and_lhs,
            seen,
            crate::types::Ty::Int,
        );
        let missing = ir.add_expr(IrExpr::primitive_bin_op(
            crate::ir::IrBinOp::Ne,
            required,
            masked,
        ));
        let seen_arg = ir.add_expr(IrExpr::GetValue(1));
        let required_arg = ir.add_expr(IrExpr::Const(IrConst::Int(required_mask)));
        let descriptor = descriptor_access(ir, serializer_id, cached_descriptor);
        let runtime = super::runtime_bindings::SerializationRuntime::of(ir);
        let report = super::runtime_bindings::SerializationRuntime::call(
            ir,
            &runtime.missing_field,
            None,
            vec![seen_arg, required_arg, descriptor],
        );
        let reported = ir.add_expr(IrExpr::Block {
            stmts: vec![report],
            value: None,
        });
        ir.add_expr(IrExpr::When {
            branches: vec![(Some(missing), reported)],
            origin: crate::ir::IrWhenOrigin::Synthesized,
        })
    } else {
        multi_mask_check(ir, serializer_id, cached_descriptor, required_masks)
    }
}

fn multi_mask_check(
    ir: &mut IrFile,
    serializer_id: ClassId,
    cached_descriptor: Option<u32>,
    required_masks: &[i32],
) -> u32 {
    let mut missing_conditions = Vec::with_capacity(required_masks.len());
    for (word, required) in required_masks.iter().enumerate() {
        let expected = ir.add_expr(IrExpr::Const(IrConst::Int(*required)));
        let mask = ir.add_expr(IrExpr::Const(IrConst::Int(*required)));
        let seen = ir.add_expr(IrExpr::GetValue(word as u32 + 1));
        let masked = ir.add_arithmetic(
            crate::ir::IrBinOp::BitAnd,
            mask,
            seen,
            crate::types::Ty::Int,
        );
        missing_conditions.push(ir.add_expr(IrExpr::primitive_bin_op(
            crate::ir::IrBinOp::Ne,
            expected,
            masked,
        )));
    }
    let mut missing_conditions = missing_conditions.into_iter();
    let mut missing = missing_conditions
        .next()
        .expect("multi-mask constructor has masks");
    for rhs in missing_conditions {
        // Kotlin's non-short-circuit `Boolean.or(Boolean): Boolean`.
        missing = ir.add_arithmetic(
            crate::ir::IrBinOp::BitOr,
            missing,
            rhs,
            crate::types::Ty::Boolean,
        );
    }

    let array_ty = class_ty("kotlin/IntArray");
    let seen_elements = (0..required_masks.len())
        .map(|word| ir.add_expr(IrExpr::GetValue(word as u32 + 1)))
        .collect::<Vec<_>>();
    let seen_array = ir.add_expr(IrExpr::Vararg {
        array_type: array_ty,
        spreads: vec![false; seen_elements.len()],
        elements: seen_elements,
        spreads_read_when_filled: Default::default(),
    });

    let required_elements = required_masks
        .iter()
        .map(|mask| ir.add_expr(IrExpr::Const(IrConst::Int(*mask))))
        .collect::<Vec<_>>();
    let required_array = ir.add_expr(IrExpr::Vararg {
        array_type: array_ty,
        spreads: vec![false; required_elements.len()],
        elements: required_elements,
        spreads_read_when_filled: Default::default(),
    });
    let descriptor = descriptor_access(ir, serializer_id, cached_descriptor);
    let runtime = super::runtime_bindings::SerializationRuntime::of(ir);
    let report = super::runtime_bindings::SerializationRuntime::call(
        ir,
        &runtime.array_missing_field,
        None,
        vec![seen_array, required_array, descriptor],
    );
    let reported = ir.add_expr(IrExpr::Block {
        stmts: vec![report],
        value: None,
    });
    ir.add_expr(IrExpr::When {
        branches: vec![(Some(missing), reported)],
        origin: crate::ir::IrWhenOrigin::Synthesized,
    })
}

/// Kotlin's source-level name for the generated constructor's trailing disambiguating parameter.
const MARKER_PARAMETER: &str = "serializationConstructorMarker";

/// The deserialization constructor's mask parameter count: kotlinc keeps one mask slot past every
/// complete 32-element group.
fn mask_count(elements: usize) -> usize {
    elements / 32 + 1
}

/// Declare the deserialization constructor for a plain serializable data class. It is synthetic in
/// the class file but published as an internal Kotlin secondary constructor.
///
/// It takes one argument per serial element after the seen-element masks, inherited elements
/// first, and a trailing `SerializationConstructorMarker`. Its body is realized by
/// [`complete_deserialization_constructor`].
pub(super) fn declare_deserialization_constructor(
    ir: &mut IrFile,
    class_id: ClassId,
    wire: &[WireElement],
) {
    // A value-class element is taken as its NULLABLE type, as kotlinc declares every reference
    // parameter of this constructor nullable. Its representation is that of `V?`: the underlying
    // reference itself, or the box when the underlying is a primitive. The body converts it when
    // storing the field.
    let element_fields = wire
        .iter()
        .map(|element| {
            (
                element.name.clone(),
                deserialization_parameter_ty(element.ty),
            )
        })
        .collect::<Vec<_>>();
    let mask_count = mask_count(element_fields.len());
    let mut params = vec![Ty::Int; mask_count];
    params.extend(element_fields.iter().map(|(_, ty)| *ty));
    params.push(class_ty(
        "kotlinx/serialization/internal/SerializationConstructorMarker",
    ));
    let super_owner = ir.classes[class_id as usize].superclass;
    // Without a serializable superclass, kotlinc delegates to the superclass's no-argument
    // constructor; [`complete_deserialization_constructor`] replaces the delegation of a class
    // that has one, whose own constructor may be declared after this one. A class whose own `super()`
    // passes no arguments selected exactly that one, so the call reuses its target and reaches a
    // sealed or private constructor through the accessor. One that passes arguments selected a
    // different constructor; the plugin does not select the no-argument one for it yet.
    let super_target = {
        let class = &ir.classes[class_id as usize];
        if class.super_args.is_empty() && class.super_ctor_params.is_empty() {
            class.super_ctor
        } else {
            crate::ir::IrConstructorTarget::UNRESTRICTED_PRIMARY
        }
    };
    let is_local_class = ir.classes[class_id as usize].is_local_class;
    let owner_start_line = ir.classes[class_id as usize].decl_start_line;
    let visibility = super::write_self_visibility(&ir.classes[class_id as usize]);
    let ordinal = u32::try_from(ir.classes[class_id as usize].secondary_ctors.len())
        .expect("too many secondary constructors for an IR identity");
    ir.classes[class_id as usize]
        .secondary_ctors
        .push(IrSecondaryCtor {
            // Generated: its debug identity is `generated_debug`, not a source line.
            lines: crate::ir::IrSecondaryCtorLines::default(),
            annotations: DeclarationAnnotations::default(),
            parameter_annotations: Vec::new(),
            source_order: u32::MAX,
            prefix_params: Vec::new(),
            vararg_index: None,
            params,
            declared_spellings: Default::default(),
            named_params: (0..mask_count)
                .map(|word| (format!("seen{word}"), Ty::Int))
                .chain(element_fields.iter().cloned())
                .chain(std::iter::once((
                    MARKER_PARAMETER.to_string(),
                    Ty::nullable(class_ty(
                        "kotlinx/serialization/internal/SerializationConstructorMarker",
                    )),
                )))
                .collect(),
            // Public on an inheritable class, whose subclass's constructor in another module calls
            // it, as its `write$Self` is.
            metadata_visibility: (!is_local_class).then_some(visibility),
            return_value_status: Default::default(),
            generated_debug: crate::ir::IrGeneratedDeclarationDebug::declaration_line(
                owner_start_line,
            ),
            defaults: vec![],
            delegate_prelude: Vec::new(),
            delegate_args: vec![],
            default_parameters: Vec::new(),
            body: None,
            delegate: CtorDelegateTarget::Super {
                owner: super_owner,
                target_params: vec![],
                target: super_target,
                default_masks: vec![],
            },
            synthetic: true,
            platform_visible: false,
            vc_params: false,
            param_checks: Vec::new(),
        });
    ir.record_generated_secondary_constructor(
        class_id,
        IrSecondaryConstructorRole::SerializationDeserialization,
        ordinal,
    );
}

/// Realize the body [`declare_deserialization_constructor`] left out: it initializes every
/// backing field in declaration order, an element from its argument (or its default when the
/// element was absent), and a `@Transient` property — which is not an element — from its
/// initializer, as kotlinc does.
pub(super) fn complete_deserialization_constructor(
    ir: &mut IrFile,
    class_id: ClassId,
    serializer_id: Option<ClassId>,
    named_fields: &[(String, Ty)],
    elements: &SerialElements,
    wire: &[WireElement],
    cached_descriptor: Option<u32>,
) {
    let ordinal = ir
        .generated_secondary_constructor(
            class_id,
            IrSecondaryConstructorRole::SerializationDeserialization,
        )
        .expect("a plain serializable class has its declared deserialization constructor");
    let mask_count = mask_count(wire.len());
    let has_value_field = wire
        .iter()
        .any(|element| value_class_underlying(ir, &element.ty).is_some());
    // An element is optional when its property declares a default: a constructor parameter's
    // default or a body property's initializer.
    let optional = wire
        .iter()
        .map(|element| element.optional)
        .collect::<Vec<_>>();
    // The class's own element `i` is wire element `offset + i`, after the inherited ones.
    let offset = elements.inherited_count();
    let required_masks = required_masks(&optional);
    debug_assert_eq!(required_masks.len(), mask_count);
    let owner = ir.classes[class_id as usize].fq_name_id();

    let mut delegate_prelude = Vec::new();
    // An abstract class has no `$serializer` whose descriptor could name a missing element, and
    // kotlinc checks none there: its concrete subclass's constructor checked the whole mask first.
    if let Some(serializer_id) = serializer_id {
        delegate_prelude.push(missing_field_check(
            ir,
            serializer_id,
            cached_descriptor,
            &required_masks,
        ));
    }

    // A serializable superclass's own deserialization constructor stores the inherited elements:
    // it takes the same seen masks, those elements' arguments and the marker.
    let parent_delegation = elements.parent().map(|parent| {
        let parent_masks = self::mask_count(offset);
        let (owner, target_params, target) = match parent {
            SerialParent::Local(parent) => {
                let parent_ordinal = ir
                    .generated_secondary_constructor(
                        parent,
                        IrSecondaryConstructorRole::SerializationDeserialization,
                    )
                    .expect("a serializable superclass declares its deserialization constructor");
                let target_params = ir.classes[parent as usize].secondary_ctors
                    [parent_ordinal as usize]
                    .params
                    .clone();
                let target = crate::ir::IrConstructorTarget {
                    ordinal: parent_ordinal + 1,
                    access: crate::ir::IrConstructorAccess::Unrestricted,
                };
                (
                    ir.classes[parent as usize].fq_name_id(),
                    target_params,
                    target,
                )
            }
            // A superclass compiled apart from this file declared the same constructor over its
            // elements, which are the inherited ones.
            SerialParent::External(parent) => {
                let target_params = std::iter::repeat_n(Ty::Int, parent_masks)
                    .chain(
                        elements
                            .external_parent_types()
                            .iter()
                            .map(|&ty| deserialization_parameter_ty(ty)),
                    )
                    .chain(std::iter::once(class_ty(
                        "kotlinx/serialization/internal/SerializationConstructorMarker",
                    )))
                    .collect();
                // A dependency's constructor is named by its parameters; a sibling file's is
                // also found by its place among that class's constructors.
                let target = elements.external_parent_constructor().map_or(
                    crate::ir::IrConstructorTarget::UNRESTRICTED_PRIMARY,
                    |ordinal| crate::ir::IrConstructorTarget {
                        ordinal,
                        access: crate::ir::IrConstructorAccess::Unrestricted,
                    },
                );
                (parent, target_params, target)
            }
        };
        // `this` is slot 0; masks occupy 1..=mask_count; element arguments follow them, then the
        // marker.
        let first_element = 1 + mask_count;
        let marker = first_element + wire.len();
        let args = (1..=parent_masks)
            .chain(first_element..first_element + offset)
            .chain(std::iter::once(marker))
            .map(|slot| ir.add_expr(IrExpr::GetValue(slot as u32)))
            .collect::<Vec<_>>();
        let delegate = CtorDelegateTarget::Super {
            owner,
            target_params,
            target,
            default_masks: vec![],
        };
        (delegate, args)
    });
    let this = ir.add_expr(IrExpr::GetValue(0));
    let mut read_field = |ir: &mut IrFile, field: usize| own_field_read(ir, class_id, field);
    // Each store keeps its property's place among the class's initializers, so the `init` blocks
    // can run between them as they do in the primary constructor.
    let mut body_stmts = Vec::with_capacity(named_fields.len());
    for (field, (_, field_ty)) in named_fields.iter().enumerate() {
        let order = super::property_default::field_initialization_order(ir, class_id, field);
        let element = elements
            .fields()
            .iter()
            .position(|&serial| serial == field)
            .map(|own| offset + own);
        // `this` is slot 0; masks occupy 1..=mask_count; element arguments follow them.
        let store_argument = element.map(|element| {
            let argument = ir.add_expr(IrExpr::GetValue(element as u32 + 1 + mask_count as u32));
            if value_class_underlying(ir, field_ty).is_some() {
                // The slot carries the nullable value class, which JVM lowering converts at the
                // erased backing-field store.
                ir.set_physical_type(argument, deserialization_parameter_ty(*field_ty));
            }
            // An unsigned slot carries its box, unboxed into the field as kotlinc does.
            let argument = if field_ty.is_unsigned() {
                ir.add_expr(IrExpr::type_op(
                    crate::ir::IrTypeOp::ImplicitCoercion,
                    argument,
                    *field_ty,
                ))
            } else {
                argument
            };
            ir.add_expr(IrExpr::SetField {
                receiver: this,
                class: class_id,
                index: field as u32,
                value: argument,
            })
        });
        // An element takes its default only when it is optional; a transient property always takes
        // its initializer. A `lateinit` transient property has none and stays unset, as kotlinc
        // leaves it: the frontend rejects every other transient property without an initializer
        // (`serialization::transient_initializer`), so none reaches this constructor.
        let applies_default = match element {
            Some(element) => optional[element],
            None => !ir.classes[class_id as usize].fields[field].is_lateinit(),
        };
        let default = applies_default.then(|| {
            super::property_default::default_in_frame(
                ir,
                class_id,
                field,
                super::property_default::DefaultFrame {
                    // A constructor property re-read off the object is the constructor's own read,
                    // which kotlinc attributes to the class's start line. A read through the
                    // receiver is still the initializer's own.
                    read_line: Some(ir.classes[class_id as usize].decl_start_line)
                        .filter(|line| *line != 0),
                    ..constructor_frame(class_id, ordinal, mask_count, wire.len(), &mut read_field)
                },
            )
            // A default reading a constructor parameter that is not a property has no argument
            // here. Keep an explicit plugin-owned residual so the file is declined with the
            // unsupported-IR diagnostic rather than built with a default that was never applied.
            .unwrap_or_else(|| {
                ir.add_expr(IrExpr::PluginPlaceholder {
                    plugin: "serialization",
                    kind: "deserialization-default",
                    exprs: Vec::new(),
                    data: vec![owner],
                    types: Vec::new(),
                })
            })
        });
        let (Some(default), Some(store_argument), Some(element)) =
            (default, store_argument, element)
        else {
            // At most one of the two exists: a required element, a transient property's
            // initializer, or nothing for a `lateinit` transient property.
            let store = store_argument.or_else(|| {
                let value = default?;
                Some(store_field_default(ir, class_id, this, field, value))
            });
            body_stmts.extend(store.map(|store| (order, store)));
            continue;
        };
        let seen = ir.add_expr(IrExpr::GetValue((element / 32 + 1) as u32));
        let bit = ir.add_expr(IrExpr::Const(IrConst::Int(
            1i32.wrapping_shl((element % 32) as u32),
        )));
        let masked =
            ir.add_arithmetic(crate::ir::IrBinOp::BitAnd, seen, bit, crate::types::Ty::Int);
        let zero = ir.add_expr(IrExpr::Const(IrConst::Int(0)));
        let absent = ir.add_expr(IrExpr::primitive_bin_op(
            crate::ir::IrBinOp::Eq,
            masked,
            zero,
        ));
        let store_default = store_field_default(ir, class_id, this, field, default);
        let defaulted = ir.add_expr(IrExpr::Block {
            stmts: vec![store_default],
            value: None,
        });
        let supplied = ir.add_expr(IrExpr::Block {
            stmts: vec![store_argument],
            value: None,
        });
        let applied = ir.add_when(vec![(Some(absent), defaulted), (None, supplied)], Ty::Unit);
        // kotlinc attributes the seen-bit test to the class's start line, as it does the store;
        // after an `init` block that line is no longer current.
        let start_line = ir.classes[class_id as usize].decl_start_line;
        if start_line != 0 {
            ir.set_statement_line(applied, start_line);
        }
        body_stmts.push((order, applied));
    }
    // The class's `init` blocks run in this constructor too, each at its place among the property
    // initializers, as kotlinc runs them. A constructor property is stored before any of them.
    let initializers = ir
        .checked_class_initializers
        .iter()
        .filter(|initializer| initializer.class == class_id)
        .map(|initializer| (initializer.initialization_order, initializer.body))
        .collect::<Vec<_>>();
    for (order, initializer) in initializers {
        let block = super::property_default::initializer_block_in_frame(
            ir,
            class_id,
            initializer,
            constructor_frame(class_id, ordinal, mask_count, wire.len(), &mut read_field),
        )
        // A block reading a constructor parameter that is not a property has nothing to read here.
        // Decline the file rather than build a constructor that skips the block.
        .unwrap_or_else(|| {
            ir.add_expr(IrExpr::PluginPlaceholder {
                plugin: "serialization",
                kind: "deserialization-initializer",
                exprs: Vec::new(),
                data: vec![owner],
                types: Vec::new(),
            })
        });
        let statements = initializer_statements(ir, initializer, block);
        body_stmts.extend(
            statements
                .into_iter()
                .map(|statement| (Some(order), statement)),
        );
    }
    body_stmts.sort_by_key(|(order, _)| *order);
    let body = ir.add_expr(IrExpr::Block {
        stmts: body_stmts
            .into_iter()
            .map(|(_, statement)| statement)
            .collect(),
        value: None,
    });
    let constructor = &mut ir.classes[class_id as usize].secondary_ctors[ordinal as usize];
    assert!(
        constructor.body.replace(body).is_none(),
        "a declared deserialization constructor receives one body"
    );
    constructor.delegate_prelude = delegate_prelude;
    if let Some((delegate, delegate_args)) = parent_delegation {
        constructor.delegate = delegate;
        constructor.delegate_args = delegate_args;
    }
    // The JVM value-class pass makes this constructor private and emits the ordinary public
    // `DefaultConstructorMarker` accessor. The serialization constructor itself retains
    // only `SerializationConstructorMarker`, matching kotlinc's nestmate call target.
    constructor.vc_params = has_value_field;
}

/// The statements a copied `init` body contributes to the deserialization constructor.
///
/// Lowering wraps an initializer's roots in an effect block, one of which is the `init { … }`
/// block itself. kotlinc copies that block's statements into the constructor, so its locals stay
/// in scope through the constructor's return, and a block in statement position discards its
/// value, so that value is one more statement. Every other block, such as an inline call's region
/// or a nested scope, keeps its identity and the facts recorded on it.
fn initializer_statements(
    ir: &IrFile,
    original: crate::ir::ExprId,
    copy: crate::ir::ExprId,
) -> Vec<crate::ir::ExprId> {
    let (
        IrExpr::Block {
            stmts: sources,
            value: None,
        },
        IrExpr::Block {
            stmts: copies,
            value: None,
        },
    ) = (&ir.exprs[original as usize], &ir.exprs[copy as usize])
    else {
        return vec![copy];
    };
    let mut statements = Vec::new();
    for (source, &statement) in sources.iter().zip(copies) {
        match &ir.exprs[statement as usize] {
            IrExpr::Block { stmts, value } if ir.initializer_blocks.contains(source) => {
                statements.extend(stmts.iter().chain(value.iter()).copied());
            }
            _ => statements.push(statement),
        }
    }
    statements
}

/// Read property (by FIELD index) of the object the deserialization constructor builds.
fn own_field_read(ir: &mut IrFile, class_id: ClassId, field: usize) -> Option<crate::ir::ExprId> {
    let receiver = ir.add_expr(IrExpr::GetValue(0));
    Some(ir.add_expr(IrExpr::GetField {
        receiver,
        class: class_id,
        index: u32::try_from(field).ok()?,
    }))
}

/// The deserialization constructor's frame for a copied class-body initializer: an earlier property
/// is read off the object, which this constructor has already stored, as kotlinc does, and the
/// initializer's own locals move above the constructor's parameters (the marker included).
fn constructor_frame<'a>(
    class_id: ClassId,
    ordinal: u32,
    mask_count: usize,
    element_count: usize,
    read_field: &'a mut dyn FnMut(&mut IrFile, usize) -> Option<crate::ir::ExprId>,
) -> super::property_default::DefaultFrame<'a> {
    super::property_default::DefaultFrame {
        destination: crate::ir::InitializerDestination::Constructor {
            class: class_id,
            // The primary constructor precedes the secondary ones.
            ordinal: ordinal + 1,
        },
        first_free_local: u32::try_from(mask_count + element_count + 2)
            .expect("a constructor's parameters fit u32"),
        read_field,
        receiver: Some(0),
        read_line: None,
        receiver_read_line: None,
    }
}

/// Store property `field`'s default. The default keeps the lines of its own source, as kotlinc's
/// copy of the initializer keeps its offsets. The store is the constructor's own statement, at the
/// class's start line.
fn store_field_default(
    ir: &mut IrFile,
    class_id: ClassId,
    this: u32,
    field: usize,
    default: u32,
) -> u32 {
    let store = ir.add_expr(IrExpr::SetField {
        receiver: this,
        class: class_id,
        index: field as u32,
        value: default,
    });
    let start_line = ir.classes[class_id as usize].decl_start_line;
    if start_line != 0 {
        ir.set_statement_line(store, start_line);
    }
    store
}

/// The deserialization constructor's parameter type for an element of type `ty`. kotlinc declares
/// every parameter that is not a signed primitive nullable, so a value class is taken as `V?`.
/// Whether `ty` is a value class is the backend's question: a sibling file's value class may not
/// be known to this pass when the constructor is declared.
/// The deserialization constructor's parameter type for an element of type `ty`; a provider
/// authenticating a dependency's constructor expects exactly these.
pub(crate) fn deserialization_parameter_ty(ty: Ty) -> Ty {
    let ty = without_type_annotations(ty);
    // An unsigned type is a value class, so it is taken nullable (boxed) like any other.
    if ty.is_jvm_scalar() && !ty.is_unsigned() {
        ty
    } else {
        Ty::nullable(ty.non_null())
    }
}

/// kotlinc declares the deserialization constructor's parameters without type annotations, at any
/// depth. A function type's extension receiver and context parameters are recorded as two of them,
/// so there it is the plain function type of the same parameters.
fn without_type_annotations(ty: Ty) -> Ty {
    match ty.kind() {
        TyKind::Fun(signature) => Ty::fun_with_shape(
            signature
                .params
                .iter()
                .map(|parameter| without_type_annotations(*parameter))
                .collect(),
            without_type_annotations(signature.ret),
            0,
            false,
            signature.suspend,
        ),
        TyKind::Obj(classifier, arguments) => Ty::obj_args_name(
            classifier,
            &arguments
                .iter()
                .map(|argument| without_type_annotations(*argument))
                .collect::<Vec<_>>(),
        ),
        TyKind::Nullable(inner) => Ty::nullable(without_type_annotations(inner)),
        TyKind::PlatformNullable(inner) => Ty::platform_nullable(without_type_annotations(inner)),
        TyKind::InProjection(inner) => Ty::in_projection(without_type_annotations(inner)),
        TyKind::OutProjection(inner) => Ty::out_projection(without_type_annotations(inner)),
        _ => ty,
    }
}

#[cfg(test)]
mod tests {
    use super::{descriptor_access, initializer_statements, required_masks};
    use crate::ir::{IrClass, IrConst, IrExpr, IrFile, IrFunction};

    #[test]
    fn a_missing_field_check_calls_its_recorded_descriptor_getter() {
        let mut ir = IrFile::default();
        let owner = crate::types::type_name("fixture/Serializer");
        let mut class = IrClass::synthetic(owner);
        class.is_object = true;
        let class = ir.add_class(class);
        let getter = ir.add_fun(IrFunction {
            name: "getDescriptor".to_owned(),
            params: Vec::new(),
            ret: crate::types::Ty::obj("kotlinx/serialization/descriptors/SerialDescriptor"),
            body: None,
            is_static: false,
            dispatch_receiver: Some(owner),
            param_checks: Vec::new(),
        });
        ir.classes[class as usize].methods.push(getter);
        ir.record_generated_function(
            owner,
            super::super::roles::SerializationFunction::Descriptor,
            getter,
        );
        let call = descriptor_access(&mut ir, class, None);
        let IrExpr::MethodCall { class, index, .. } = ir.expr(call) else {
            panic!("a generated descriptor call");
        };
        assert_eq!(ir.classes[*class as usize].methods[*index as usize], getter);
    }

    /// A copied `init` body gives the constructor the init block's own statements and its value,
    /// and a block nested in it (a scope, an inline call's region) as that block, identity intact.
    #[test]
    fn only_the_init_block_itself_is_spliced() {
        let mut ir = IrFile::default();
        let first = ir.add_expr(IrExpr::Const(IrConst::Int(1)));
        let nested_statement = ir.add_expr(IrExpr::Const(IrConst::Int(2)));
        let nested = ir.add_expr(IrExpr::Block {
            stmts: vec![nested_statement],
            value: None,
        });
        let last = ir.add_expr(IrExpr::Const(IrConst::Int(3)));
        let init = ir.add_expr(IrExpr::Block {
            stmts: vec![first, nested],
            value: Some(last),
        });
        ir.initializer_blocks.insert(init);
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![init],
            value: None,
        });
        let (copy, cloned) = crate::ir::clone_expression_dag(&mut ir, body);
        assert_eq!(
            initializer_statements(&ir, body, copy),
            [cloned[&first], cloned[&nested], cloned[&last]]
        );
    }

    #[test]
    fn required_masks_cover_exact_word_boundaries() {
        assert_eq!(required_masks(&[false; 31]), [0x7fff_ffff]);
        assert_eq!(required_masks(&[false; 32]), [-1, 0]);
        assert_eq!(required_masks(&[false; 33]), [-1, 1]);
        assert_eq!(required_masks(&[false, true, false]), [5]);
    }
}
