//! Reference native plugin for `kotlinx.serialization`. See `docs/PLUGIN_API.md`.
//!
//! For a `@Serializable class Foo(val a: Int, val b: String)`, kotlinc's serialization plugin
//! synthesizes (across its FIR + IR backend extensions):
//!
//!   - a nested `Foo.$serializer` **object** implementing `kotlinx/serialization/KSerializer<Foo>`
//!     with `getDescriptor`, `serialize`, `deserialize`, `childSerializers`;
//!   - `Foo.serializer()` returning that `KSerializer` (kotlinc puts it on `Foo.Companion`).
//!
//! `generate_declarations` creates the `$serializer` object, its member signatures, and the
//! `serializer()` accessor. `transform_bodies` fills descriptor, serializer-list, serialize, and
//! deserialize bodies.

mod associated_serializer;
mod cached_serializer;
mod constructed_standard_serializers;
mod custom_serializer_class;
mod declared_elements;
mod declared_serializer;
mod descriptor_element;
mod deserialization_constructor;
mod deserialize_body;
pub(super) mod element_serializer;
mod enum_serializer;
mod external_parent;
mod external_serializer;
mod intrinsic_serializer;
mod override_edges;
mod runtime_bindings;
pub(crate) use deserialization_constructor::deserialization_parameter_ty;
pub use external_parent::ExternalSerializableParents;
pub(crate) use external_parent::{external_serializable_parents, inherited_element_types};
pub(crate) use external_serializer::{
    custom_class_serializer, generated_external_serializer, plain_enum_serializer,
};
pub use external_serializer::{ExternalSerializer, PolymorphicBase};
pub(crate) mod generated_classifier;
mod generated_members;
mod program_order_metadata;
mod property_default;
mod roles;
mod runtime_abi;
mod sealed_serializer;
mod serial_elements;
mod serial_info;
mod serialize_body;
mod serializer_class;
mod serializer_factory;
mod synthesized_accessor;
mod transient_initializer;
mod type_argument_serializers;
mod type_parameter_serializers;
mod use_serializers;
mod value_class_body;
mod value_class_types;

use crate::ir::{Callee, ClassId, ExprId, FunId, IrConst, IrExpr, IrFile, IrFunction, IrTypeOp};
use crate::kt_string::KtString;
use crate::names::property_getter_name;
use crate::plugins::{
    FrontendCallable, FrontendClassContext, FrontendExpressionContext, IrPlugin, PluginContext,
    PluginExpressionPlan, PluginOperationPlan,
};
use crate::types::{type_name, Ty, TyKind, TypeName};

use crate::fx_hash::HashMap;
use constructed_standard_serializers::constructed_standard_serializer;
use declared_serializer::build_field_serializer_instance;
use deserialization_constructor::add_cached_descriptor;
use deserialize_body::DeserializeBody;
use element_serializer::element_serializer_expr;
use generated_classifier::{
    publish_generated_classifier_facts, publish_serializer_accessor_declaration,
    publish_serializer_factory_declaration, serializer_name, SERIALIZER_OBJECT_NAME,
};
use generated_members::{
    add_serializer_members, descriptor_property, install_inherited_type_parameter_serializers,
    publish_write_self, write_self_is_public, write_self_visibility, GeneratedSerializerMembers,
};
pub use runtime_abi::SerializationAbi;
use runtime_bindings::SerializationRuntime;
use serial_elements::{SerialElements, SerializedProperties, WireElement};
use serialize_body::SerializeBody;
use serialize_body::SerializedClassElements;
use std::sync::Mutex;
pub(super) use type_argument_serializers::named_serializers;
use type_parameter_serializers::TypeParameterSerializers;
use value_class_body::ValueClassBody;
use value_class_types::value_class_underlying;

mod child_serializer_cache;
use child_serializer_cache::{
    add_child_serializer_cache, ChildSerializerCachePlan, ChildSerializersBody,
    PendingChildSerializerCache,
};
mod annotations;
mod signatures;

use annotations::{
    custom_serializer_of, declared_serializer_of, field_serializer_of,
    generated_serializer_annotations, property_is_contextual, serial_name_of, type_is_contextual,
};
use signatures::generated_serializer_signature;

pub(crate) use serial_info::serial_info_markers;
pub use serial_info::SerialInfoAnnotationClasses;

pub const SERIALIZABLE_FQ: &str = "kotlinx/serialization/Serializable";
pub const KSERIALIZER_FQ: &str = "kotlinx/serialization/KSerializer";
/// `@kotlinx.serialization.Transient`: the property is not a serial element.
const TRANSIENT_FQ: &str = "kotlinx/serialization/Transient";
pub(crate) const GENERATED_SERIALIZER_FQ: &str =
    "kotlinx/serialization/internal/GeneratedSerializer";

/// Complete semantic input/result shape of one member a generated serializer overrides.
pub(crate) struct GeneratedSerializerMemberShape {
    pub(crate) name: &'static str,
    pub(crate) parameters: Vec<Ty>,
    pub(crate) result: Ty,
}

/// The four override slots whose inherited declaration status is copied to plugin-generated
/// serializer members. This is the plugin ABI contract; Pass 1 matches each shape against the
/// runtime's ordinary declaration model rather than selecting by arity in a backend.
pub(crate) fn generated_serializer_member_shapes(
    serialized: Ty,
) -> [GeneratedSerializerMemberShape; 4] {
    let serializer_array = || {
        Ty::obj_args(
            "kotlin/Array",
            &[kserializer_of(Ty::star_projection(Ty::nullable(Ty::obj(
                "kotlin/Any",
            ))))],
        )
    };
    [
        GeneratedSerializerMemberShape {
            name: "serialize",
            parameters: vec![
                Ty::obj("kotlinx/serialization/encoding/Encoder"),
                serialized,
            ],
            result: unit(),
        },
        GeneratedSerializerMemberShape {
            name: "deserialize",
            parameters: vec![Ty::obj("kotlinx/serialization/encoding/Decoder")],
            result: serialized,
        },
        GeneratedSerializerMemberShape {
            name: "childSerializers",
            parameters: Vec::new(),
            result: serializer_array(),
        },
        GeneratedSerializerMemberShape {
            name: "typeParametersSerializers",
            parameters: Vec::new(),
            result: serializer_array(),
        },
    ]
}

/// `StringFormat.encodeToString(SerializationStrategy, value): String` — the 2-arg member a reified
/// `fmt.encodeToString(x)` lowers to. Owned here (not core) so a new serialization runtime is a
/// plugin concern. Specializes a core `PluginPlaceholder { kind: "encodeToString" }`.
const ENCODE_TO_STRING_DESC: &str =
    "(Lkotlinx/serialization/SerializationStrategy;Ljava/lang/Object;)Ljava/lang/String;";
/// `StringFormat.decodeFromString(DeserializationStrategy, String): Any` — the 2-arg member a reified
/// `fmt.decodeFromString<C>(s)` lowers to (its erased `Object` result is `checkcast` to `C`).
const DECODE_FROM_STRING_DESC: &str =
    "(Lkotlinx/serialization/DeserializationStrategy;Ljava/lang/String;)Ljava/lang/Object;";

/// The serialization extension, pinned to a target runtime ABI + the compilation's module name
/// (needed for the >=1.6 `write$Self$<module>` mangling).
pub struct SerializationPlugin {
    pub abi: SerializationAbi,
    pub module: String,
    /// Whether the target looks up a class's serializer through its associated objects: every
    /// target but the JVM, where `serializer()` is found by reflection.
    associates_serializers: bool,
    /// What each serialized class's `$childSerializers` cache is, published by the pass that builds
    /// it and consumed by every reader. Keyed by the SERIALIZED class, not the `$serializer`.
    child_serializer_caches: Mutex<HashMap<TypeName, ChildSerializerCachePlan>>,
}

impl SerializationPlugin {
    pub fn new(abi: SerializationAbi, module: impl Into<String>) -> Self {
        Self {
            abi,
            module: module.into(),
            associates_serializers: false,
            child_serializer_caches: Mutex::new(HashMap::default()),
        }
    }

    /// Fill `class_id`'s `write$Self`, and `serialize`, its `$serializer`'s delegation to it, when
    /// the class has a `$serializer`.
    fn generate_write_self(
        &self,
        ir: &mut IrFile,
        ctx: &PluginContext,
        class_id: ClassId,
        class: &SerializedClassElements<'_>,
        serialize: Option<serialize_body::GeneratedSerialize>,
    ) {
        let SerializedClassElements {
            properties,
            elements,
            type_parameter_serializers,
        } = class;
        SerializeBody {
            serialize,
            serialized_class: class_id,
            fields: &properties.fields,
            elements: elements.fields(),
            inherited: elements.parent().map(|parent| {
                let (owner, write_self) = match parent {
                    serial_elements::SerialParent::Local(parent) => {
                        let owner = ir.classes[parent as usize].fq_name_id();
                        let write_self = ir
                            .generated_function(owner, roles::SerializationFunction::WriteSelf)
                            .expect("a serializable superclass declares its write$Self");
                        (owner, Some(write_self))
                    }
                    serial_elements::SerialParent::External(owner) => (owner, None),
                };
                serialize_body::InheritedElements {
                    count: elements.inherited_count(),
                    type_arguments: elements.parent_type_arguments().to_vec(),
                    write_self,
                    owner,
                }
            }),
            field_defaults: &properties.constant_defaults,
            nested_serializers: &properties.nested_serializers,
            type_parameter_serializers: *type_parameter_serializers,
            write_self: ir
                .generated_function(
                    ir.classes[class_id as usize].fq_name_id(),
                    roles::SerializationFunction::WriteSelf,
                )
                .expect("a plain serializable class declares its write$Self"),
            cache: self.child_serializer_cache(ir.classes[class_id as usize].fq_name_id()),
        }
        .generate(ir, ctx);
    }

    /// The per-class write-helper name for the target ABI. On core >= 1.6 a final class's helper is
    /// internal, so the module name is mangled into the suffix with every non-`[A-Za-z0-9]`
    /// character replaced by `_` (kotlinc sanitizes the module name so it is a legal JVM
    /// method-name segment — `com.example_x-api` → `com_example_x_api`). An inheritable class's
    /// helper is public, because a subclass in another module calls it, and keeps its plain name.
    fn write_self_name(&self, class: &crate::ir::IrClass) -> String {
        match self.abi {
            SerializationAbi::V1_6Plus if !write_self_is_public(class) => {
                let mangled: String = self
                    .module
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                    .collect();
                format!("write$Self${mangled}")
            }
            _ => "write$Self".to_string(),
        }
    }

    /// The cache plan for `owner`, or `None` when that class has no cache at all.
    ///
    /// A reader asks this rather than searching `ir.statics` for the field's spelling: the
    /// builder's answer IS the contract, so the two cannot disagree about which properties have a
    /// slot.
    fn child_serializer_cache(&self, owner: TypeName) -> Option<ChildSerializerCachePlan> {
        self.child_serializer_caches
            .lock()
            .expect("child serializer cache plans")
            .get(&owner)
            .cloned()
    }
}

impl Default for SerializationPlugin {
    fn default() -> Self {
        Self::new(SerializationAbi::default(), "main")
    }
}

fn frontend_serializer_accessor(ir: &IrFile, owner: crate::types::TypeName) -> Option<u32> {
    let declaration = crate::libraries::PluginExpressionDeclaration {
        plugin: "serialization",
        operation: "serializer",
    };
    frontend_declaration(ir, owner, &declaration)
}

/// The function the frontend declared on `owner` for `declaration`.
fn frontend_declaration(
    ir: &IrFile,
    owner: crate::types::TypeName,
    declaration: &crate::libraries::PluginExpressionDeclaration,
) -> Option<u32> {
    ir.plugin_declaration_functions
        .get(declaration)?
        .iter()
        .copied()
        .find(|&function| ir.functions[function as usize].dispatch_receiver == Some(owner))
}

/// The owner of a serializable class's frontend-declared `serializer()`: an object is its own
/// singleton receiver; any other class declares it on its companion, its own or the one the
/// frontend generated.
fn serializer_accessor_owner(ir: &IrFile, class_id: ClassId) -> TypeName {
    let class = &ir.classes[class_id as usize];
    if class.is_object {
        return class.fq_name_id();
    }
    class.companion_class.unwrap_or_else(|| {
        panic!(
            "serializable {} has no companion to own its serializer() declaration",
            class.fq_name()
        )
    })
}

/// Whether `class_id` names a custom serializer and so does its `@Serializable` companion object,
/// which then declares the one `serializer()` on that companion.
fn companion_declares_the_accessor(ctx: &PluginContext, ir: &IrFile, class_id: ClassId) -> bool {
    custom_serializer_of(ctx, ir, class_id).is_some()
        && ir.classes[class_id as usize]
            .companion_class
            .is_some_and(|companion| {
                ctx.classes_with(type_name(SERIALIZABLE_FQ))
                    .into_iter()
                    .any(|serializable| ir.classes[serializable as usize].fq_name_id() == companion)
            })
}

/// The plugin-owned body of a generated function whose target realization is still to come.
const GENERATED_BODY: &str = "generated-body";

/// A body placeholder for a function declared at the handoff. It marks the function as
/// implemented for every declaration record; the target's realization replaces it, and one that
/// survives makes the backend decline the file.
fn generated_body_placeholder(ir: &mut IrFile, owner: TypeName) -> ExprId {
    ir.add_expr(IrExpr::PluginPlaceholder {
        plugin: "serialization",
        kind: GENERATED_BODY,
        exprs: Vec::new(),
        data: vec![owner],
        types: Vec::new(),
    })
}

/// Replace a declared function's placeholder with its realized body. The placeholder's slot is
/// emptied too: a target declines any placeholder left in the arena, reachable or not.
fn complete_generated_body(ir: &mut IrFile, function: u32, body: ExprId) {
    let declared = ir.functions[function as usize]
        .body
        .replace(body)
        .filter(|&declared| {
            matches!(
                ir.expr(declared),
                IrExpr::PluginPlaceholder {
                    plugin: "serialization",
                    kind: GENERATED_BODY,
                    ..
                }
            )
        })
        .expect("a generated declaration receives exactly one realized body");
    ir.exprs[declared as usize] = IrExpr::Block {
        stmts: Vec::new(),
        value: None,
    };
}

/// Give `class_id`'s frontend-declared `serializer()` its placeholder body.
fn declare_serializer_accessor(ir: &mut IrFile, class_id: ClassId) -> u32 {
    let owner = serializer_accessor_owner(ir, class_id);
    let accessor = frontend_serializer_accessor(ir, owner).unwrap_or_else(|| {
        panic!(
            "serializable {} has no frontend-declared serializer() on {}",
            ir.classes[class_id as usize].fq_name(),
            owner.render(),
        )
    });
    let body = generated_body_placeholder(ir, owner);
    assert!(
        ir.functions[accessor as usize].body.replace(body).is_none(),
        "a frontend plugin declaration is declared once"
    );
    accessor
}

/// Realize the frontend-declared `serializer()` on `owner` with `body`.
fn complete_frontend_serializer_accessor(ir: &mut IrFile, owner: TypeName, body: ExprId) -> u32 {
    let function = frontend_serializer_accessor(ir, owner).unwrap_or_else(|| {
        panic!(
            "{} has no frontend-declared serializer() to complete",
            owner.render()
        )
    });
    complete_generated_body(ir, function, body);
    function
}

/// The frontend publishes one serializer accessor on the selected singleton owner. Its parameter
/// count validates this use of the declaration.
fn generated_serializer_accessor(ir: &IrFile, classifier: TypeName, arity: usize) -> Option<FunId> {
    let class = &ir.classes[ir.class_id_by_name(classifier)? as usize];
    let owner = if class.is_object {
        classifier
    } else {
        class.companion_class?
    };
    let function = frontend_serializer_accessor(ir, owner)?;
    (ir.functions[function as usize].params.len() == arity).then_some(function)
}

fn call_generated_serializer(
    ir: &mut IrFile,
    function: FunId,
    args: Vec<ExprId>,
    instantiated_signature: Option<(Vec<Ty>, Ty)>,
) -> ExprId {
    let declaration = &ir.functions[function as usize];
    let (params, ret) =
        instantiated_signature.unwrap_or_else(|| (declaration.params.clone(), declaration.ret));
    let classifier = declaration
        .dispatch_receiver
        .expect("a frontend-declared serializer has its singleton receiver");
    let receiver = ir.add_expr(IrExpr::SingletonValue { classifier });
    let (class, index) = ir
        .method_slot(function)
        .expect("a frontend-declared serializer is a method of its singleton owner");
    let call = ir.add_expr(IrExpr::MethodCall {
        class,
        index,
        receiver,
        args: args.into_iter().map(Some).collect(),
        type_arguments: Box::default(),
    });
    ir.set_logical_type(call, ret);
    declare_runtime_call(ir, call, &params);
    call
}

/// Emit the accessor the plugin actually generated. A referenced classifier that has not been
/// visited yet remains a plugin operation until the post-generation specialization pass; guessing
/// static-vs-companion shape from the declaration would create a second realization path.
fn serializer_of_name(
    ir: &mut IrFile,
    classifier: crate::types::TypeName,
    params: Vec<Ty>,
    ret: Ty,
    args: Vec<ExprId>,
) -> ExprId {
    if let Some(accessor) = generated_serializer_accessor(ir, classifier, args.len()) {
        return call_generated_serializer(ir, accessor, args, Some((params, ret)));
    }
    // Operand types followed by the instantiated result. The post-generation pass uses these only
    // to specialize the exact generated declaration it finds; owner/dispatch never comes from the
    // shape recorded here.
    let mut types = params;
    types.push(ret);
    ir.add_expr(IrExpr::PluginPlaceholder {
        plugin: "serialization",
        kind: "serializer",
        exprs: args,
        data: vec![classifier, classifier],
        types,
    })
}

fn unit() -> Ty {
    Ty::Unit
}

fn class_ty(fq: &str) -> Ty {
    Ty::obj(fq)
}

/// The singleton value of the object `classifier`, however the target stores it.
fn singleton_of(ir: &mut IrFile, classifier: TypeName) -> ExprId {
    ir.add_expr(IrExpr::SingletonValue { classifier })
}

/// The singleton value of the object `classifier` another file or a dependency declares. The
/// reference is recorded as a referenced object so a target that stores singletons by declaration
/// finds this one's storage; a generated `$serializer` of a sibling file has no source declaration
/// to publish it.
fn external_singleton_of(ir: &mut IrFile, classifier: TypeName) -> ExprId {
    ir.referenced_module_classifiers
        .entry(classifier)
        .or_insert(crate::ir::IrModuleClassifier {
            singleton: true,
            companion_owner: None,
            kind: crate::ir::IrClassifierKind::Object,
        });
    singleton_of(ir, classifier)
}

/// The singleton value of the object class `class` of this file.
fn singleton_of_class(ir: &mut IrFile, class: ClassId) -> ExprId {
    let classifier = ir.classes[class as usize].fq_name_id();
    singleton_of(ir, classifier)
}

/// `<companion>.serializer(args…)`: the generated accessor on `classifier`'s companion object
/// `owner`.
fn call_external_companion_serializer(
    ir: &mut IrFile,
    classifier: TypeName,
    owner: TypeName,
    args: Vec<ExprId>,
) -> Option<ExprId> {
    if owner == classifier {
        return None;
    }
    let receiver = ir.add_expr(IrExpr::SingletonValue { classifier: owner });
    let params = vec![kserializer_of(class_ty("kotlin/Any")); args.len()];
    let ret = kserializer_of(Ty::obj_name(classifier));
    let declared = params.clone();
    let call = ir.add_expr(IrExpr::Call {
        callee: Box::new(Callee::realized_virtual(
            owner,
            "serializer".to_string(),
            String::new(),
            Some((params, ret)),
            false,
        )),
        dispatch_receiver: Some(receiver),
        args,
    });
    declare_runtime_call(ir, call, &declared);
    Some(call)
}

/// The serialized type a reified round-trip call names, flattened into the placeholder's name
/// payload. A `@Serializable` classifier is one name; a supported constructed standard type over
/// `@Serializable` arguments is its own classifier followed by them. That is as much shape as
/// `Vec<TypeName>`
/// carries, so a deeper nesting (`List<List<Foo>>`) has no spelling here and keeps the generic
/// inline path.
fn serialized_type_spelling(
    ctx: &FrontendExpressionContext<'_>,
    serializable: TypeName,
    ty: Ty,
) -> Option<Vec<TypeName>> {
    let classifier = ty.kotlin_class_internal()?;
    if ctx.has_classifier_annotation(classifier, serializable) {
        return Some(vec![classifier]);
    }
    // Only a constructed standard type whose every argument is itself annotated is planned. A
    // wider gate would capture calls the generic path already compiles correctly and turn a working
    // file into a declined placeholder.
    constructed_standard_serializer(classifier)?;
    let TyKind::Obj(_, arguments) = ty.non_null().kind() else {
        return None;
    };
    // Every currently mapped serializer is constructed over at least one checked type argument.
    // The argument count comes from this selected semantic type, never from the classifier's name.
    if arguments.is_empty() {
        return None;
    }
    let mut spelling = vec![classifier];
    for argument in arguments {
        let argument = argument.kotlin_class_internal()?;
        if !ctx.has_classifier_annotation(argument, serializable) {
            return None;
        }
        spelling.push(argument);
    }
    Some(spelling)
}

/// Rebuild the serialized type from the flattened spelling the planner recorded.
fn serialized_ty(spelling: &[TypeName]) -> Option<Ty> {
    match spelling {
        [classifier] => Some(Ty::obj_name(*classifier)),
        [classifier, arguments @ ..] => Some(Ty::obj_args_name(
            *classifier,
            &arguments
                .iter()
                .copied()
                .map(Ty::obj_name)
                .collect::<Vec<_>>(),
        )),
        [] => None,
    }
}

/// Rewrite every frontend-planned `PluginPlaceholder { plugin: "serialization" }` into its concrete
/// runtime call. For a reified `StringFormat` round-trip, core recorded the operands
/// (`exprs = [receiver, serializer, value-or-string]`) and the resolved name ids (`data = [format
/// internal, @Serializable class internal]`); the kotlinx member descriptors are owned here. Each
/// placeholder's arena slot is overwritten in place (the index-based IR makes this a local edit):
/// encode becomes the `encodeToString` call; decode becomes the `decodeFromString` call wrapped in a
/// `checkcast` to the decoded class (the member returns erased `Object`).
fn specialize_expression_placeholders(ir: &mut IrFile, ctx: &PluginContext) {
    let markers: Vec<usize> = ir
        .exprs
        .iter()
        .enumerate()
        .filter_map(|(i, e)| match e {
            IrExpr::PluginPlaceholder {
                plugin: "serialization",
                kind,
                ..
            } if *kind != GENERATED_BODY => Some(i),
            _ => None,
        })
        .collect();
    for mid in markers {
        let IrExpr::PluginPlaceholder {
            kind,
            exprs,
            data,
            types,
            ..
        } = &ir.exprs[mid]
        else {
            continue;
        };
        let kind = *kind;
        let exprs = exprs.clone();
        let data = data.clone();
        let types = types.clone();
        if descriptor_element::specialize(ir, mid, kind, &exprs)
            || intrinsic_serializer::specialize(ir, ctx, mid, kind, &exprs, &data, &types)
        {
            continue;
        }
        if kind == "serializer" {
            let [class_internal, selected_owner] = data.as_slice() else {
                continue;
            };
            let (class_internal, selected_owner) = (*class_internal, *selected_owner);
            let first_built = ir.exprs.len();
            let realized = if let Some(accessor) =
                generated_serializer_accessor(ir, class_internal, exprs.len())
            {
                let instantiated_signature = types
                    .split_last()
                    .filter(|(_, params)| params.len() == exprs.len())
                    .map(|(&ret, params)| (params.to_vec(), ret));
                call_generated_serializer(ir, accessor, exprs.clone(), instantiated_signature)
            } else {
                if ctx.external_serializer(class_internal).is_none() {
                    continue;
                }
                let Some(call) = call_external_companion_serializer(
                    ir,
                    class_internal,
                    selected_owner,
                    exprs.clone(),
                ) else {
                    continue;
                };
                call
            };
            // kotlinc builds the call and its companion or object receiver at the call's offsets.
            let position = ir.position(mid as ExprId);
            ir.settle_positions(first_built..ir.exprs.len(), position);
            ir.exprs[mid] = ir.exprs[realized as usize].clone();
            if let Some(declared) = ir.call_declared_params.get(&realized).cloned() {
                ir.call_declared_params.insert(mid as u32, declared);
            }
            if let Some(result) = ir.logical_type(realized) {
                ir.set_logical_type(mid as ExprId, result);
            }
            continue;
        }
        // Operand/name layout is fixed by the plugin planner; a malformed node is left untouched
        // (`jvm_can_emit` then declines the file rather than miscompiling).
        let [fmt, spelling @ ..] = data.as_slice() else {
            continue;
        };
        let fmt = *fmt;
        let Some(serialized) = serialized_ty(spelling) else {
            continue;
        };
        let (recv, ser, arg) = match exprs.as_slice() {
            [recv, ser, arg] => (*recv, *ser, *arg),
            [recv, arg] => {
                let Some(serializer) = element_serializer_expr(ir, ctx, &serialized) else {
                    continue;
                };
                (*recv, serializer, *arg)
            }
            _ => continue,
        };
        let call = |descriptor: &str| IrExpr::Call {
            callee: Box::new(Callee::realized_virtual(
                fmt,
                kind.to_string(),
                descriptor.to_string(),
                None,
                false,
            )),
            dispatch_receiver: Some(recv),
            args: vec![ser, arg],
        };
        match kind {
            "encodeToString" => {
                ir.exprs[mid] = call(ENCODE_TO_STRING_DESC);
                declare_runtime_call(
                    ir,
                    mid as ExprId,
                    &[
                        class_ty("kotlinx/serialization/SerializationStrategy"),
                        Ty::nullable(class_ty("kotlin/Any")),
                    ],
                );
            }
            "decodeFromString" => {
                let decoded = ir.add_expr(call(DECODE_FROM_STRING_DESC));
                declare_runtime_call(
                    ir,
                    decoded,
                    &[
                        class_ty("kotlinx/serialization/DeserializationStrategy"),
                        Ty::String,
                    ],
                );
                ir.exprs[mid] = IrExpr::type_op(IrTypeOp::Cast, decoded, serialized);
            }
            _ => {}
        }
    }
}

/// The target descriptor for a property getter result.
fn ty_descriptor(ctx: &PluginContext, ty: &Ty) -> Option<String> {
    ctx.target_type_descriptor(*ty)
}

/// The `CompositeDecoder.decode<T>Element` method + descriptor for a property type, or `None` for a
/// reference/richer type (which needs `decodeSerializableElement`). Covers the full primitive set +
/// String; backend lowering owns any wider physical carrier/local representation.
fn decode_element_method(ty: &Ty) -> Option<(&'static str, &'static str)> {
    if ty.non_null().is_ty_param() {
        return None;
    }
    let fq = ty.kotlin_class_internal()?;
    Some(if fq.matches("kotlin/Byte") {
        (
            "decodeByteElement",
            "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)B",
        )
    } else if fq.matches("kotlin/Short") {
        (
            "decodeShortElement",
            "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)S",
        )
    } else if fq.matches("kotlin/Char") {
        (
            "decodeCharElement",
            "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)C",
        )
    } else if fq.matches("kotlin/Int") {
        (
            "decodeIntElement",
            "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)I",
        )
    } else if fq.matches("kotlin/Long") {
        (
            "decodeLongElement",
            "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)J",
        )
    } else if fq.matches("kotlin/Boolean") {
        (
            "decodeBooleanElement",
            "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)Z",
        )
    } else if fq.matches("kotlin/Float") {
        (
            "decodeFloatElement",
            "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)F",
        )
    } else if fq.matches("kotlin/Double") {
        (
            "decodeDoubleElement",
            "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)D",
        )
    } else if fq.matches("kotlin/String") {
        (
            "decodeStringElement",
            "(Lkotlinx/serialization/descriptors/SerialDescriptor;I)Ljava/lang/String;",
        )
    } else {
        return None; // reference/richer types: decodeSerializableElement (future work)
    })
}

/// Publish the runtime declaration's parameters on a call the plugin generates. The serialization
/// runtime and the JVM runtime support it targets declare no value-class parameter, so each is the
/// parameter's own type.
fn declare_runtime_call(ir: &mut IrFile, call: ExprId, parameters: &[Ty]) {
    ir.call_declared_params.insert(call, parameters.into());
}

/// An `invokeinterface` callee on a runtime interface (`Encoder`/`CompositeEncoder`/…).
fn virtual_iface(owner: &str, name: &str, descriptor: &str) -> Callee {
    Callee::realized_virtual(
        type_name(owner),
        name.to_string(),
        descriptor.to_string(),
        None,
        true,
    )
}

/// The `CompositeEncoder.encode<T>Element` method + descriptor for a property type, or `None` if the
/// type isn't a directly-encodable primitive/String (a richer type needs `encodeSerializableElement`).
fn encode_element_method(ty: &Ty) -> Option<(&'static str, &'static str)> {
    if ty.non_null().is_ty_param() {
        return None;
    }
    let fq = ty.kotlin_class_internal()?;
    let d = "Lkotlinx/serialization/descriptors/SerialDescriptor;";
    Some(if fq.matches("kotlin/Byte") {
        (
            "encodeByteElement",
            "(Lkotlinx/serialization/descriptors/SerialDescriptor;IB)V",
        )
    } else if fq.matches("kotlin/Short") {
        (
            "encodeShortElement",
            "(Lkotlinx/serialization/descriptors/SerialDescriptor;IS)V",
        )
    } else if fq.matches("kotlin/Char") {
        (
            "encodeCharElement",
            "(Lkotlinx/serialization/descriptors/SerialDescriptor;IC)V",
        )
    } else if fq.matches("kotlin/Int") {
        (
            "encodeIntElement",
            "(Lkotlinx/serialization/descriptors/SerialDescriptor;II)V",
        )
    } else if fq.matches("kotlin/Long") {
        (
            "encodeLongElement",
            "(Lkotlinx/serialization/descriptors/SerialDescriptor;IJ)V",
        )
    } else if fq.matches("kotlin/Boolean") {
        (
            "encodeBooleanElement",
            "(Lkotlinx/serialization/descriptors/SerialDescriptor;IZ)V",
        )
    } else if fq.matches("kotlin/Double") {
        (
            "encodeDoubleElement",
            "(Lkotlinx/serialization/descriptors/SerialDescriptor;ID)V",
        )
    } else if fq.matches("kotlin/Float") {
        (
            "encodeFloatElement",
            "(Lkotlinx/serialization/descriptors/SerialDescriptor;IF)V",
        )
    } else if fq.matches("kotlin/String") {
        (
            "encodeStringElement",
            "(Lkotlinx/serialization/descriptors/SerialDescriptor;ILjava/lang/String;)V",
        )
    } else {
        let _ = d;
        return None;
    })
}

fn kserializer_of(arg: Ty) -> Ty {
    Ty::obj_args(KSERIALIZER_FQ, &[arg])
}

fn is_nullable(ty: &Ty) -> bool {
    ty.is_nullable()
}

/// Wrap an element serializer in `.nullable` (the `nullable` extension property), the way kotlinc
/// builds the element serializer for a NULLABLE property carrying an explicit serializer — the nullable
/// descriptor's `serialName` gains the trailing `?`.
fn wrap_nullable_serializer(ir: &mut IrFile, base: ExprId, serialized: Ty) -> ExprId {
    let runtime = runtime_bindings::SerializationRuntime::of(ir);
    let call = runtime_bindings::SerializationRuntime::extension_call(
        ir,
        &runtime.nullable_serializer,
        base,
    );
    runtime_bindings::SerializationRuntime::with_type_arguments(
        ir,
        call,
        &runtime.nullable_serializer,
        &[serialized.non_null()],
    )
}

/// `new ContextualSerializer(<type>::class, fallback, typeArgumentsSerializers)` — the serializer
/// kotlinc builds for every contextual type, a property's or a collection element's alike.
fn build_contextual_property_serializer(
    ir: &mut IrFile,
    classifier: TypeName,
    fallback: ExprId,
    type_arguments: ExprId,
) -> ExprId {
    let kclass = cached_serializer::kclass_literal(ir, classifier);
    construct_contextual_serializer(ir, vec![kclass, fallback, type_arguments])
}

/// `new ContextualSerializer(arguments…)` through the runtime constructor the file bound for that
/// many operands, which every target resolves from the runtime library itself.
fn construct_contextual_serializer(ir: &mut IrFile, arguments: Vec<ExprId>) -> ExprId {
    let class = type_name(runtime_bindings::CONTEXTUAL_SERIALIZER);
    let runtime = runtime_bindings::SerializationRuntime::of(ir);
    runtime_bindings::SerializationRuntime::construct(
        ir,
        class,
        runtime.standard_constructor(class, arguments.len()),
        arguments,
    )
}

/// The frontend-selected construction of `class_fq`'s `@Serializable(with = custom)` serializer
/// class, or `None` when no source construction was selected (an object serializer, or a class
/// serializer from the dependency/runtime class path).
///
/// A recorded construction is realized ONLY through the frontend-published accessor it was planned
/// for, with the serializer it was selected for. A record without that accessor, or for another
/// serializer, is an inconsistent lowering, not a reason to realize the serializer another way: it
/// fails hard instead of falling back to the `new X(KClass)` convention.
fn recorded_custom_serializer_construction(
    ir: &IrFile,
    class_name: TypeName,
    custom: TypeName,
    frontend_owner: TypeName,
) -> Option<&crate::ir::IrCustomSerializerConstruction> {
    let construction = ir.custom_serializer_constructions.get(&class_name)?;
    assert!(
        construction.serializer == custom,
        "the custom serializer construction recorded for {} selects {}, \
         but its @Serializable(with = …) names {}",
        class_name.render(),
        construction.serializer.render(),
        custom.render(),
    );
    assert!(
        frontend_serializer_accessor(ir, frontend_owner).is_some(),
        "the custom serializer construction recorded for {} has no frontend-published \
         serializer() accessor on {}",
        class_name.render(),
        frontend_owner.render(),
    );
    Some(construction)
}

impl SerializationPlugin {
    /// Add `static serializer(): KSerializer<C>` returning the explicit serializer `X` from
    /// `@Serializable(with = X::class)`. An `object` serializer (`object Other : KSerializer<…>`) is its
    /// `INSTANCE`; a serializer class the frontend selected a primary constructor for is
    /// `new X(typeSerial0, …)` through exactly that recorded construction; another class
    /// serializer (`ContextualSerializer`/`PolymorphicSerializer`, single `KClass` ctor) is
    /// `new X(Reflection.getOrCreateKotlinClass(C.class))`.
    fn add_custom_serializer_accessor(
        ir: &mut IrFile,
        class_id: u32,
        class_name: TypeName,
        custom: TypeName,
    ) {
        let frontend_owner = serializer_accessor_owner(ir, class_id);
        // The frontend selected and validated the serializer's primary constructor and mapped the
        // accessor's `typeSerialN` operands onto its parameters. The accessor is a member of its
        // owner, so slot 0 is the receiver and the declared operands start at 1.
        let construction =
            recorded_custom_serializer_construction(ir, class_name, custom, frontend_owner)
                .cloned();
        // An OBJECT serializer has no public constructor — return its singleton `INSTANCE`.
        let inst = if let Some(construction) = construction {
            let args = construction
                .operands
                .iter()
                .map(|&operand| ir.add_expr(IrExpr::GetValue(operand + 1)))
                .collect();
            // A primary constructor this file declares is realized from its own class; another
            // file's is reached through its declared parameters, as an ordinary module call is.
            let declared_here = ir.class_id_by_name(construction.serializer).is_some();
            let (target, external_target) = match construction.target {
                crate::ir::IrCustomSerializerConstructorTarget::Module(target) => {
                    (Some(target), None)
                }
                crate::ir::IrCustomSerializerConstructorTarget::External(target) => {
                    (None, Some(target.declaration))
                }
            };
            let new = ir.add_expr(IrExpr::New {
                internal: construction.serializer,
                args,
                ctor_params: (!declared_here).then(|| construction.parameters.to_vec()),
                declared_params: Some(construction.parameters.clone()),
                ctor_desc: None,
                external_target,
                defaults: Box::new([]),
                default_prefix_count: 0,
            });
            if let Some(target) = target {
                ir.construction_targets.insert(new, target);
            }
            ir.add_expr(IrExpr::type_op(
                IrTypeOp::Cast,
                new,
                kserializer_of(Ty::obj_name(class_name)),
            ))
        } else if ir
            .classes
            .iter()
            .any(|c| c.fq_name_id() == custom && c.is_object)
        {
            ir.add_expr(IrExpr::SingletonValue { classifier: custom })
        } else if ir.class_id_by_name(custom).is_some() {
            panic!(
                "the source custom serializer class {} for {} has no frontend-selected construction",
                custom.render(),
                class_name.render(),
            );
        } else {
            let kclass = cached_serializer::kclass_literal(ir, class_name);
            ir.new_external_name(custom, "(Lkotlin/reflect/KClass;)V", vec![kclass])
        };
        let ret = ir.add_expr(IrExpr::Return(Some(inst)));
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![ret],
            value: None,
        });
        complete_frontend_serializer_accessor(ir, frontend_owner, body);
    }

    /// Modern (`kotlinx.serialization` ≥ 1.5) `@Serializable enum` codegen: `serializer()` lives on a
    /// nested `Companion` and returns a runtime `EnumSerializer(name, E.values())` cached in a
    /// `private static final Lazy $cachedSerializer$delegate` on the enum, read through a
    /// `public static final Lazy access$get$cachedSerializer$delegate$cp()` accessor. Matches kotlinc's
    /// member set (Companion class + `Companion` field + the accessor; no static `serializer()`).
    fn add_enum_serializer_companion(
        ir: &mut IrFile,
        ctx: &PluginContext,
        class_id: u32,
        class_name: TypeName,
    ) {
        // `$cachedSerializer$delegate = LazyKt.lazy(PUBLICATION) { EnumsKt
        //     .createSimpleEnumSerializer(<name>, E.values()) }`.
        let name = ir.add_expr(IrExpr::Const(IrConst::String(
            annotations::class_serial_name(ir, class_id),
        )));
        let enums = enum_serializer::enum_values_array(ir, class_name);
        let enum_ser = enum_serializer::factory_call(ir, class_id, name, enums);
        cached_serializer::add_companion_cached_serializer(ir, ctx, class_id, class_name, enum_ser);
    }
}

impl IrPlugin for SerializationPlugin {
    fn name(&self) -> &str {
        "kotlinx.serialization"
    }

    fn runtime_requirements(
        &self,
    ) -> Vec<crate::plugins::runtime_declarations::RuntimeRequirement> {
        runtime_bindings::requirements()
    }

    fn record_source_facts(
        &self,
        ir: &mut IrFile,
        source: &crate::plugins::PluginSourceView<'_>,
        runtime: &mut dyn crate::plugins::runtime_declarations::PluginRuntime,
        rejections: &mut Vec<crate::plugins::PluginRejection>,
    ) {
        runtime_bindings::record(ir, source, runtime, rejections);
    }

    fn class_metadata_fields(&self) -> &'static [u32] {
        &[program_order_metadata::PROPERTIES_NAMES_IN_PROGRAM_ORDER]
    }

    fn write_class_metadata(
        &self,
        ir: &IrFile,
        class: &crate::ir::IrClass,
        out: &mut crate::plugins::class_metadata::ClassMetadataExtensions<'_>,
    ) {
        program_order_metadata::write(ir, class, out);
    }

    fn generate_frontend_declarations(
        &self,
        ctx: &FrontendClassContext<'_>,
        members: &mut Vec<FrontendCallable>,
    ) {
        publish_serializer_accessor_declaration(ctx, members);
        if self.associates_serializers {
            publish_serializer_factory_declaration(ctx, members);
        }
    }

    fn publish_frontend_generated_classifiers(
        &self,
        header: &crate::plugins::FrontendClassifierHeader<'_>,
        classifiers: &mut Vec<crate::types::GeneratedClassifierFact>,
    ) {
        publish_generated_classifier_facts(header, classifiers);
    }

    fn check_frontend_class(
        &self,
        ctx: &crate::plugins::FrontendClassCheckContext<'_>,
        diagnostics: &mut Vec<crate::plugins::FrontendPluginDiagnostic>,
    ) {
        diagnostics.extend(transient_initializer::missing_initializers(ctx));
    }

    fn declared_serializable_elements(
        &self,
        class: &crate::plugins::FrontendDeclaredClass<'_>,
    ) -> Option<crate::types::SerializableClassElements> {
        declared_elements::declared_serializable_elements(class)
    }

    fn select_named_class_constructor(
        &self,
        ctx: &crate::plugins::FrontendNamedClassContext<'_>,
        diagnostics: &mut Vec<crate::plugins::FrontendPluginDiagnostic>,
    ) -> Option<crate::plugins::FrontendNamedClassConstruction> {
        custom_serializer_class::select_constructor(ctx, diagnostics)
    }

    /// Where the compiled body of a reified `StringFormat` helper can be inlined (the JVM), the
    /// library's own body runs and its `serializer<T>()` markers get the planned serializer. A
    /// target that expands dependency inline functions from KLIB IR has no consumer for these
    /// markers yet, so it plans the helpers as plugin operations instead (see the round trip below).
    fn plan_reified_markers(
        &self,
        ctx: &FrontendExpressionContext<'_>,
        plans: &mut Vec<(crate::ast::ExprId, Vec<crate::plugins::PluginReifiedMarker>)>,
    ) {
        if self.associates_serializers {
            return;
        }
        for call in &ctx.calls {
            if let Some(markers) = intrinsic_serializer::plan_markers(ctx, call) {
                plans.push((call.expression, markers));
            }
        }
    }

    fn plan_frontend_expressions(
        &self,
        ctx: &FrontendExpressionContext<'_>,
        plans: &mut Vec<(crate::ast::ExprId, PluginExpressionPlan)>,
    ) {
        let serializer_type = type_name(KSERIALIZER_FQ);
        let serializable_annotation = type_name(SERIALIZABLE_FQ);
        for call in &ctx.calls {
            // The JVM inlines kotlinx's `element<T>` body and the plugin replaces its serializer
            // marker; only the KLIB expansion still plans the helper as a plugin operation.
            if self.associates_serializers {
                if let Some(plan) = descriptor_element::plan(ctx, call) {
                    plans.push((call.expression, plan));
                    continue;
                }
            }
            if let Some(plan) = intrinsic_serializer::plan_call(ctx, call) {
                plans.push((call.expression, plan));
                continue;
            }
            // The public reified StringFormat helpers are splice-only declarations. Once ordinary
            // resolution has selected that exact extension and fixed `T`, retain a plugin-owned
            // checked operation instead of emitting a direct call to its throwing placeholder body.
            // The plugin later supplies `T.serializer()` and the concrete two-argument member ABI.
            let round_trip = (|| {
                if !self.associates_serializers {
                    return None;
                }
                let operation = match call.name.as_str() {
                    "encodeToString" => "encodeToString",
                    "decodeFromString" => "decodeFromString",
                    _ => return None,
                };
                let signature = call.generic_sig.as_ref()?;
                let string_format_declaration = signature
                    .receiver
                    .and_then(Ty::kotlin_class_internal)
                    .is_some_and(|receiver| receiver.matches("kotlinx/serialization/StringFormat"))
                    || call.owner.matches("kotlinx/serialization/json/Json");
                if !string_format_declaration
                    || !call.inline.can_inline()
                    || signature.formals.len() != 1
                    || call.params.len() != 1
                {
                    return None;
                }
                let (receiver, receiver_ty) = call.explicit_receiver?;
                let [Some(argument)] = call.argument_slots.as_slice() else {
                    return None;
                };
                let serialized = match call.type_arguments.as_slice() {
                    [Some(argument)] => *argument,
                    _ if operation == "encodeToString" => call.params[0],
                    _ => return None,
                };
                let spelling = serialized_type_spelling(ctx, serializable_annotation, serialized)?;
                let format = receiver_ty.kotlin_class_internal()?;
                let mut data = vec![format];
                data.extend(spelling);
                Some(PluginExpressionPlan::Operation(PluginOperationPlan {
                    plugin: "serialization",
                    operation,
                    data,
                    types: Vec::new(),
                    implicit_receiver: false,
                    operands: vec![(receiver, receiver_ty), (*argument, call.params[0])],
                    synthesized: Vec::new(),
                }))
            })();
            if let Some(plan) = round_trip {
                plans.push((call.expression, plan));
                continue;
            }
            let Some(implementation) = call.implementation else {
                continue;
            };
            // Another file's `serializer()` is an ordinary call of a declared member, which every
            // target links to the file that declares it.
            if implementation.plugin != "serialization"
                || implementation.operation != "serializer"
                || call.declared_in_another_file
            {
                continue;
            }
            // A generated declaration such as `Box.serializer(KSerializer<T>)` has method type
            // argument `T`, but the operation constructs a serializer for `Box<T>`. Its selected
            // return is therefore authoritative.
            let Some(classifier) = (call.ret.kotlin_class_internal() == Some(serializer_type))
                .then(|| call.ret.type_args().first().copied())
                .flatten()
                .and_then(Ty::kotlin_class_internal)
            else {
                continue;
            };
            let operands = call
                .argument_slots
                .iter()
                .zip(&call.params)
                .filter_map(|(argument, parameter)| argument.map(|argument| (argument, *parameter)))
                .collect::<Vec<_>>();
            if operands.len() != call.params.len() {
                continue;
            }
            plans.push((
                call.expression,
                PluginExpressionPlan::Operation(PluginOperationPlan {
                    plugin: implementation.plugin,
                    operation: implementation.operation,
                    data: vec![classifier, call.owner],
                    types: Vec::new(),
                    implicit_receiver: false,
                    operands,
                    synthesized: Vec::new(),
                }),
            ));
        }
    }

    /// Declare the `serializer()` accessor's body, and for a plain serializable class its
    /// `$serializer` class, `write$Self` and deserialization constructor.
    fn generate_declarations(&self, ir: &mut IrFile, ctx: &PluginContext) {
        serial_info::record_declared(ir, ctx);
        for class_id in ctx.classes_with(type_name(SERIALIZABLE_FQ)) {
            if companion_declares_the_accessor(ctx, ir, class_id) {
                continue;
            }
            let accessor = declare_serializer_accessor(ir, class_id);
            serializer_factory::declare(ir, class_id);
            let class = &ir.classes[class_id as usize];
            if custom_serializer_of(ctx, ir, class_id).is_some() || class.is_enum {
                continue;
            }
            if class.is_object {
                // A plugin-generated member has no source position: kotlinc appends it after the
                // object's own declarations, in the class file and in `@Metadata` alike.
                ir.facts_mut(accessor).source_order.take();
                continue;
            }
            if cached_serializer::is_polymorphic_base(class) {
                serializer_class::declare_polymorphic_base(ir, ctx, class_id);
                continue;
            }
            if class.is_sealed {
                continue;
            }
            serializer_class::declare(
                ir,
                ctx,
                class_id,
                ctx.generated_serializer_statuses()
                    .expect("Pass 1 must publish the exact generated-serializer override statuses"),
            );
        }
    }

    /// Complete every declaration: the accessors' bodies, each `$serializer`'s bridges and
    /// descriptor initializer, and the storage and helpers kotlinc generates beside them.
    fn complete_declarations(&self, ir: &mut IrFile, ctx: &PluginContext) {
        // A host can be reused for another IR file; generated `FunId`s belong only to this arena.
        self.child_serializer_caches
            .lock()
            .expect("child serializer cache plans")
            .clear();
        let mut pending_caches: Vec<PendingChildSerializerCache> = Vec::new();
        let mut polymorphic_bases = Vec::new();
        for class_id in ctx.classes_with(type_name(SERIALIZABLE_FQ)) {
            let class_name = ir.classes[class_id as usize].fq_name_id();
            self.associate_serializer(ir, ctx, class_id);
            if companion_declares_the_accessor(ctx, ir, class_id) {
                continue;
            }
            // `@Serializable(with = X::class)`: no generated `$serializer` — `serializer()` returns an
            // instance of the explicit serializer `X` (`new X(C::class)`), the way kotlinc compiles it.
            if let Some(custom) = custom_serializer_of(ctx, ir, class_id) {
                Self::add_custom_serializer_accessor(ir, class_id, class_name, custom);
                continue;
            }
            // A `@Serializable enum`: no generated `$serializer` — `serializer()` lives on a nested
            // `Companion` and returns a runtime `EnumSerializer(name, E.values())` cached in a `Lazy`.
            if ir.classes[class_id as usize].is_enum {
                Self::add_enum_serializer_companion(ir, ctx, class_id, class_name);
                continue;
            }
            // A `@Serializable object`: no generated `$serializer` — `serializer()` is a member of
            // the object returning a cached `ObjectSerializer` over its `INSTANCE`.
            if ir.classes[class_id as usize].is_object {
                cached_serializer::add_object_serializer(ir, ctx, class_id, class_name);
                continue;
            }
            // An abstract or sealed class: `serializer()` returns a cached `PolymorphicSerializer`
            // or `SealedClassSerializer`, and its subclasses still call its `write$Self` and
            // deserialization constructor.
            if cached_serializer::is_polymorphic_base(&ir.classes[class_id as usize]) {
                pending_caches.push(serializer_class::complete_polymorphic_base(
                    self, ir, ctx, class_id,
                ));
                // A generic one builds its serializer on every `serializer(typeSerial…)` call.
                if ir.classes[class_id as usize].type_params.is_empty() {
                    polymorphic_bases.push((class_id, class_name));
                } else {
                    cached_serializer::add_generic_polymorphic_serializer_accessor(
                        ir, ctx, class_id, class_name,
                    );
                }
                continue;
            }
            // A sealed interface or generic sealed class: no generated `$serializer` — its
            // `serializer()` returns a new `SealedClassSerializer` over its subclasses.
            if ir.classes[class_id as usize].is_sealed {
                sealed_serializer::add_sealed_serializer_accessor(ir, ctx, class_id);
                continue;
            }
            pending_caches.extend(serializer_class::complete(self, ir, ctx, class_id));
        }
        for class_id in ctx.classes_with(type_name(SERIALIZABLE_FQ)) {
            serializer_factory::complete(ir, class_id);
        }
        for (class_id, serialized, foo_fields) in pending_caches {
            if let Some(plan) =
                add_child_serializer_cache(ir, ctx, class_id, serialized, &foo_fields)
            {
                self.child_serializer_caches
                    .lock()
                    .expect("child serializer cache plans")
                    .insert(serialized, plan);
            }
            serializer_class::complete_deserialization(ir, ctx, class_id);
        }
        // kotlinc generates an abstract or sealed class's cached serializer after its child-serializer
        // cache.
        for (class_id, class_name) in polymorphic_bases {
            cached_serializer::add_polymorphic_serializer(ir, ctx, class_id, class_name);
        }
    }

    /// IR backend generation: fill `childSerializers` with a real per-field element-serializer array
    /// (arity == field count), and `serialize`/`deserialize` with placeholder `return` bodies.
    fn transform_bodies(&self, ir: &mut IrFile, ctx: &PluginContext) {
        // Specialize the generic reified-serialization placeholders core emitted in user bodies
        // (`fmt.encodeToString(x)` / `fmt.decodeFromString<C>(s)`) into the concrete `StringFormat`
        // member calls — the kotlinx descriptors live here, not in core lowering.
        specialize_expression_placeholders(ir, ctx);
        for class_id in ctx.classes_with(type_name(SERIALIZABLE_FQ)) {
            // `@Serializable(with=X)` classes have no generated `$serializer` to fill (handled wholly in
            // `generate_declarations`).
            let class = &ir.classes[class_id as usize];
            if custom_serializer_of(ctx, ir, class_id).is_some()
                || (class.is_sealed && !cached_serializer::is_polymorphic_base(class))
                || ir.classes[class_id as usize].is_enum
                || ir.classes[class_id as usize].is_object
            {
                continue;
            }
            let properties = SerializedProperties::of(ir, class_id);
            let elements = SerialElements::of(ctx, ir, class_id);
            if let Some(superclass) = elements.undescribed_parent() {
                // The inherited elements are unknown, so the generated members cannot write,
                // describe or store them; the file is declined rather than miscompiled.
                ir.add_expr(IrExpr::PluginPlaceholder {
                    plugin: "serialization",
                    kind: "undescribed-serializable-superclass",
                    exprs: Vec::new(),
                    data: vec![superclass],
                    types: Vec::new(),
                });
            }
            if cached_serializer::is_polymorphic_base(&ir.classes[class_id as usize]) {
                let type_parameter_identities =
                    type_parameter_serializers::identities(ir, class_id);
                let class = SerializedClassElements {
                    properties: &properties,
                    elements: &elements,
                    type_parameter_serializers: TypeParameterSerializers::parameters(
                        0,
                        &type_parameter_identities,
                    ),
                };
                self.generate_write_self(ir, ctx, class_id, &class, None);
                continue;
            }
            let wire = elements.wire(ir, class_id);
            let fields = &properties.fields;
            crate::trace_compiler!(
                "lower",
                "serialization fields class_id={class_id} types={:?} elements={:?}",
                properties.serializer_types,
                elements.fields(),
            );
            let class_classifier = ir.classes[class_id as usize].fq_name_id();
            let ser_idx = ir
                .generated_class(class_classifier, roles::SerializationClass::Serializer)
                .expect("a serializable class publishes its generated serializer identity");
            // The serialized class's ClassId (for constructing it in `deserialize`).
            let foo_id = class_id;
            let type_parameter_identities = type_parameter_serializers::identities(ir, class_id);
            let type_parameter_serializers =
                TypeParameterSerializers::new(ser_idx, &type_parameter_identities);
            let serializer = ir.classes[ser_idx as usize].fq_name_id();
            let members = GeneratedSerializerMembers::declared(ir, serializer);
            for (role, fid) in [
                (roles::SerializationFunction::Descriptor, members.descriptor),
                (roles::SerializationFunction::Serialize, members.serialize),
                (
                    roles::SerializationFunction::Deserialize,
                    members.deserialize,
                ),
                (
                    roles::SerializationFunction::ChildSerializers,
                    members.child_serializers,
                ),
                (
                    roles::SerializationFunction::TypeParameterSerializers,
                    members.type_parameter_serializers,
                ),
            ] {
                match role {
                    roles::SerializationFunction::Descriptor => {
                        // return this.descriptor
                        let recv = ir.add_expr(IrExpr::GetValue(0));
                        let d = ir.add_expr(IrExpr::GetField {
                            receiver: recv,
                            class: ser_idx,
                            index: 0,
                        });
                        let ret = ir.add_expr(IrExpr::Return(Some(d)));
                        let body = ir.add_expr(IrExpr::Block {
                            stmts: vec![ret],
                            value: None,
                        });
                        complete_generated_body(ir, fid, body);
                    }
                    roles::SerializationFunction::Serialize
                    | roles::SerializationFunction::Deserialize
                        if ir.classes[foo_id as usize].is_value =>
                    {
                        let Some(property) = fields.first() else {
                            continue;
                        };
                        let body = ValueClassBody {
                            function: fid,
                            serializer_class: ser_idx,
                            serialized_class: foo_id,
                            property,
                            type_parameter_serializers,
                        };
                        if role == roles::SerializationFunction::Serialize {
                            body.serialize(ir, ctx);
                        } else {
                            body.deserialize(ir, ctx);
                        }
                    }
                    roles::SerializationFunction::Serialize => self.generate_write_self(
                        ir,
                        ctx,
                        foo_id,
                        &SerializedClassElements {
                            properties: &properties,
                            elements: &elements,
                            type_parameter_serializers,
                        },
                        Some(serialize_body::GeneratedSerialize {
                            function: fid,
                            serializer_class: ser_idx,
                        }),
                    ),
                    roles::SerializationFunction::Deserialize => {
                        DeserializeBody {
                            function: fid,
                            serializer_class: ser_idx,
                            serialized_class: foo_id,
                            fields: &wire,
                            type_parameter_serializers,
                            cache: self
                                .child_serializer_cache(ir.classes[foo_id as usize].fq_name_id()),
                        }
                        .generate(ir, ctx);
                    }
                    roles::SerializationFunction::ChildSerializers => {
                        ChildSerializersBody {
                            function: fid,
                            serialized_class: foo_id,
                            elements: &wire,
                            type_parameter_serializers,
                            plan: self
                                .child_serializer_cache(ir.classes[foo_id as usize].fq_name_id()),
                        }
                        .generate(ir, ctx);
                    }
                    // A serializer without type parameters keeps the semantic interface-default
                    // delegation installed when its member was declared.
                    roles::SerializationFunction::TypeParameterSerializers
                        if !type_parameter_identities.is_empty() =>
                    {
                        type_parameter_serializers.install_member_body(ir, fid);
                    }
                    roles::SerializationFunction::TypeParameterSerializers => {}
                    roles::SerializationFunction::WriteSelf
                    | roles::SerializationFunction::TypeSerializerGetter(_) => {
                        unreachable!("the serializer member ledger holds only its declared members")
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::libraries::InlineKind;
    use crate::plugins::{synthetic_class, PluginHost};

    fn jvm_type_descriptor(ty: Ty) -> Option<String> {
        Some(crate::jvm::names::type_descriptor(ty))
    }

    fn plugin_context() -> PluginContext {
        // These direct body-phase fixtures model an older runtime whose four overridden
        // declarations carry no return-value status. A real compilation publishes this exact
        // Pass-1 selection before plugin declaration generation; keep the same contract explicit
        // here rather than letting the body phase invent a default.
        PluginContext::default()
            .with_target_type_descriptor(jvm_type_descriptor)
            .with_generated_serializer_statuses(
                crate::types::SerializationGeneratedMemberStatuses::new(
                    crate::types::ReturnValueStatus::Unspecified,
                    crate::types::ReturnValueStatus::Unspecified,
                    crate::types::ReturnValueStatus::Unspecified,
                    crate::types::ReturnValueStatus::Unspecified,
                ),
            )
    }

    #[test]
    fn a_generated_serializer_call_keeps_the_frontend_accessor_identity() {
        let (mut ir, ctx, id) = serializable_class("demo/Holder", &["kotlin/Int"]);
        declare_frontend_accessors(&mut ir, &ctx);
        let owner = serializer_accessor_owner(&ir, id);
        let declared = frontend_serializer_accessor(&ir, owner).unwrap();
        let unrelated = ir.functions[declared as usize].clone();
        let unrelated = ir.add_fun(unrelated);
        let class = ir.class_id_by_name(owner).unwrap();
        ir.classes[class as usize].methods.insert(0, unrelated);

        let classifier = ir.classes[id as usize].fq_name_id();
        let accessor = generated_serializer_accessor(&ir, classifier, 0).unwrap();
        let call = call_generated_serializer(&mut ir, accessor, vec![], None);
        let IrExpr::MethodCall { class, index, .. } = ir.expr(call) else {
            panic!("a generated serializer call");
        };
        assert_eq!(
            ir.classes[*class as usize].methods[*index as usize],
            declared
        );
    }

    #[test]
    fn generated_generic_serializer_plan_keeps_classifier_and_selected_owner() {
        let inner = Ty::obj("demo/Inner");
        let boxed = Ty::obj_args("demo/Box", &[inner]);
        let serializer = |value| Ty::obj_args(KSERIALIZER_FQ, &[value]);
        let argument = crate::ast::ExprId(7);
        let context = FrontendExpressionContext {
            calls: vec![crate::plugins::FrontendSelectedCall {
                expression: crate::ast::ExprId(8),
                explicit_receiver: None,
                implicit_receiver: None,
                owner: type_name("demo/Box$Companion"),
                top_level_package: None,
                name: "serializer".to_owned(),
                params: vec![serializer(inner)],
                ret: serializer(boxed),
                generic_sig: None,
                inline: InlineKind::None,
                implementation: Some(crate::libraries::PluginExpressionDeclaration {
                    plugin: "serialization",
                    operation: "serializer",
                }),
                declared_in_another_file: false,
                type_arguments: vec![Some(inner)],
                argument_slots: vec![Some(argument)],
            }],
            classifier_annotations: &crate::plugins::ClassifierAnnotationMap::default(),
            call_resolver: None,
        };
        let mut plans = Vec::new();
        SerializationPlugin::default().plan_frontend_expressions(&context, &mut plans);
        assert_eq!(plans.len(), 1);
        let PluginExpressionPlan::Operation(plan) = &plans[0].1 else {
            panic!("expected operation plan");
        };
        assert_eq!(
            plan.data,
            [type_name("demo/Box"), type_name("demo/Box$Companion")]
        );
        assert_eq!(plan.operands, [(argument, serializer(inner))]);
    }

    #[test]
    fn descriptor_element_plan_keeps_selected_receiver_defaults_and_element_type() {
        let builder = Ty::obj(descriptor_element::CLASS_SERIAL_DESCRIPTOR_BUILDER_FQ);
        let element = Ty::obj_args("demo/Box", &[Ty::String]);
        let params = vec![
            Ty::String,
            Ty::obj_args("kotlin/collections/List", &[Ty::obj("kotlin/Annotation")]),
            Ty::Boolean,
        ];
        let name = crate::ast::ExprId(3);
        let optional = crate::ast::ExprId(4);
        let call = crate::plugins::FrontendSelectedCall {
            expression: crate::ast::ExprId(5),
            explicit_receiver: None,
            implicit_receiver: Some(builder),
            owner: type_name(descriptor_element::SERIAL_DESCRIPTORS_FQ),
            top_level_package: Some(type_name("kotlinx/serialization/descriptors")),
            name: "element$default".to_owned(),
            params: params.clone(),
            ret: Ty::Unit,
            generic_sig: Some(crate::libraries::GenericSig {
                formals: vec![crate::types::TyParamName::new("T")],
                formal_bounds: vec![Vec::new()],
                receiver: Some(builder),
                params,
                ret: Ty::Unit,
                return_policy: crate::libraries::GenericReturnPolicy::Exact,
            }),
            inline: InlineKind::MustInline,
            implementation: None,
            declared_in_another_file: false,
            type_arguments: vec![Some(element)],
            argument_slots: vec![Some(name), None, Some(optional)],
        };
        let mut plans = Vec::new();
        SerializationPlugin::default().plan_frontend_expressions(
            &FrontendExpressionContext {
                calls: vec![call.clone()],
                classifier_annotations: &crate::plugins::ClassifierAnnotationMap::default(),
                call_resolver: None,
            },
            &mut plans,
        );
        assert_eq!(plans.len(), 1);
        let PluginExpressionPlan::Operation(plan) = &plans[0].1 else {
            panic!("expected operation plan");
        };
        assert_eq!(plan.operation, "descriptorElementDefaultAnnotations");
        assert!(plan.types.is_empty());
        // With no singleton accessor published for it, the element's serializer is the
        // intrinsic's general lookup over the selected type.
        assert!(matches!(
            plan.synthesized.as_slice(),
            [crate::plugins::PluginSynthesizedOperand::Operation {
                operation: "typeSerializer",
                types,
                operands,
                ..
            }] if types.as_slice() == [element] && operands.is_empty()
        ));
        assert!(plan.implicit_receiver);
        assert_eq!(plan.operands, [(name, Ty::String), (optional, Ty::Boolean)]);

        let mut unrelated = call;
        unrelated.owner = type_name("demo/SerialDescriptorsKt");
        let mut plans = Vec::new();
        SerializationPlugin::default().plan_frontend_expressions(
            &FrontendExpressionContext {
                calls: vec![unrelated],
                classifier_annotations: &crate::plugins::ClassifierAnnotationMap::default(),
                call_resolver: None,
            },
            &mut plans,
        );
        assert!(
            plans.is_empty(),
            "a same-named non-plugin call is not special"
        );
    }

    /// Build `@Serializable class <name>(<one val per field type>)` as IR + an annotation table.
    fn serializable_class(name: &str, field_types: &[&str]) -> (IrFile, PluginContext, u32) {
        let mut ir = IrFile::default();
        runtime_bindings::record_for_test(&mut ir);
        let mut c = synthetic_class(name);
        c.fields = field_types
            .iter()
            .enumerate()
            .map(|(i, ty)| crate::ir::IrField::new(format!("f{i}"), class_ty(ty)))
            .collect();
        c.ctor_param_count = field_types.len() as u32;
        let id = ir.add_class(c);
        ir.record_class_source_qualified_name(id, name.replace('/', "."));
        let mut ctx = plugin_context();
        ctx.class_annotations
            .insert(id, vec![type_name(SERIALIZABLE_FQ)]);
        (ir, ctx, id)
    }

    /// Lower the `serializer()` declaration the frontend publishes for each `@Serializable` class
    /// in `ctx`, on its companion (generated when the class has none) or, for an object, on the
    /// object itself.
    fn declare_frontend_accessors(ir: &mut IrFile, ctx: &PluginContext) {
        for class_id in ctx.classes_with(type_name(SERIALIZABLE_FQ)) {
            let class = &ir.classes[class_id as usize];
            let classifier = class.fq_name_id();
            let owner = if class.is_object {
                classifier
            } else if let Some(companion) = class.companion_class {
                companion
            } else {
                let companion = crate::types::type_name_nested_child(classifier, "Companion");
                let mut generated = crate::plugins::synthetic_class_name(companion);
                generated.is_companion = true;
                ir.add_class(generated);
                ir.classes[class_id as usize].companion_class = Some(companion);
                companion
            };
            let type_parameters = ir
                .class_signature_name(classifier)
                .map(|signature| {
                    signature
                        .type_params
                        .iter()
                        .map(|parameter| {
                            let bound = parameter
                                .bounds
                                .first()
                                .map(|(bound, _)| *bound)
                                .unwrap_or_else(|| Ty::nullable(class_ty("kotlin/Any")));
                            Ty::ty_param(&parameter.semantic_name, bound)
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let serialized = if type_parameters.is_empty() {
                Ty::obj_name(classifier)
            } else {
                Ty::obj_args_name(classifier, &type_parameters)
            };
            let accessor = ir.add_fun(IrFunction {
                name: "serializer".to_string(),
                params: type_parameters
                    .iter()
                    .map(|&parameter| kserializer_of(parameter))
                    .collect(),
                ret: kserializer_of(serialized),
                body: None,
                is_static: false,
                dispatch_receiver: Some(owner),
                param_checks: Vec::new(),
            });
            let owner_class = ir.class_id_by_name(owner).expect("accessor owner") as usize;
            ir.classes[owner_class].methods.push(accessor);
            ir.plugin_declaration_functions
                .entry(crate::libraries::PluginExpressionDeclaration {
                    plugin: "serialization",
                    operation: "serializer",
                })
                .or_default()
                .push(accessor);
        }
    }

    fn run(ir: &mut IrFile, ctx: &PluginContext) {
        declare_frontend_accessors(ir, ctx);
        let mut host = PluginHost::new();
        host.register(Box::new(SerializationPlugin::default()));
        host.declare(ir, ctx);
        host.complete(ir, ctx);
    }

    fn find_class<'a>(ir: &'a IrFile, fq: &str) -> &'a crate::ir::IrClass {
        ir.classes
            .iter()
            .find(|c| c.fq_name_matches(fq))
            .unwrap_or_else(|| panic!("class {fq} not found"))
    }

    fn calls_method(ir: &IrFile, name: &str) -> bool {
        let bound = runtime_bindings::SerializationRuntime::of(ir).codec_target(name);
        ir.exprs.iter().any(|e| {
            let IrExpr::Call { callee, .. } = e else {
                return false;
            };
            match &**callee {
                Callee::Virtual { name: n, .. } => n == name,
                Callee::External { target, .. } => Some(*target) == bound,
                _ => false,
            }
        })
    }

    fn refs_external_static(ir: &IrFile, owner: &str) -> bool {
        ir.exprs.iter().any(|e| match e {
            IrExpr::ExternalStaticInstance { owner: o, .. } => o.matches(owner),
            IrExpr::SingletonValue { classifier } => classifier.matches(owner),
            _ => false,
        })
    }

    /// `@Serializable(with = TaggedSerializer::class) class Tagged<K, V>` whose frontend selected
    /// `TaggedSerializer(KSerializer<V>, KSerializer<K>)` -- recorded, but with no
    /// frontend-published `serializer()` accessor on `Tagged$Companion` to realize it through.
    fn recorded_construction_without_accessor(serializer: &str) -> (IrFile, u32) {
        let mut ir = IrFile::default();
        runtime_bindings::record_for_test(&mut ir);
        let mut tagged = synthetic_class("demo/Tagged");
        tagged.companion_class = Some(type_name("demo/Tagged$Companion"));
        let id = ir.add_class(tagged);
        let kserializer = |p| Ty::obj_args(KSERIALIZER_FQ, &[Ty::obj(p)]);
        ir.custom_serializer_constructions.insert(
            type_name("demo/Tagged"),
            crate::ir::IrCustomSerializerConstruction {
                serializer: type_name(serializer),
                parameters: vec![kserializer("V"), kserializer("K")].into(),
                operands: vec![1, 0].into(),
                target: crate::ir::IrCustomSerializerConstructorTarget::Module(
                    crate::ir::IrConstructorTarget::UNRESTRICTED_PRIMARY,
                ),
            },
        );
        (ir, id)
    }

    #[test]
    #[should_panic(expected = "has no frontend-published serializer() accessor")]
    fn a_recorded_custom_serializer_construction_requires_its_accessor() {
        // Contract: a source serializer class's construction is realized only through the accessor
        // the frontend planned it for. Without it the accessor must fail hard, never fall back to
        // `new TaggedSerializer(KClass)` nor synthesize a second `serializer()`.
        let (mut ir, id) = recorded_construction_without_accessor("demo/TaggedSerializer");
        SerializationPlugin::add_custom_serializer_accessor(
            &mut ir,
            id,
            type_name("demo/Tagged"),
            type_name("demo/TaggedSerializer"),
        );
    }

    #[test]
    #[should_panic(expected = "selects demo/OtherSerializer")]
    fn a_recorded_custom_serializer_construction_must_select_the_named_serializer() {
        let (mut ir, id) = recorded_construction_without_accessor("demo/OtherSerializer");
        SerializationPlugin::add_custom_serializer_accessor(
            &mut ir,
            id,
            type_name("demo/Tagged"),
            type_name("demo/TaggedSerializer"),
        );
    }

    #[test]
    #[should_panic(expected = "has no frontend-selected construction")]
    fn a_source_custom_serializer_class_requires_a_recorded_construction() {
        // A missing record is valid only for a dependency/runtime serializer class. A source
        // non-object class must have been selected by the frontend; treating it as the external
        // `new X(KClass)` convention would hide an incomplete semantic handoff.
        let mut ir = IrFile::default();
        runtime_bindings::record_for_test(&mut ir);
        let mut tagged = synthetic_class("demo/Tagged");
        tagged.companion_class = Some(type_name("demo/Tagged$Companion"));
        let id = ir.add_class(tagged);
        ir.add_class(synthetic_class("demo/TaggedSerializer"));
        SerializationPlugin::add_custom_serializer_accessor(
            &mut ir,
            id,
            type_name("demo/Tagged"),
            type_name("demo/TaggedSerializer"),
        );
    }

    #[test]
    fn nullable_string_field_routes_through_nullable_serializable_calls() {
        // `@Serializable class N(val a: Int, val b: String?)` — the nullable element must go through
        // encode/decodeNullableSerializableElement with the builtin StringSerializer singleton, not
        // the plain encode/decodeStringElement path (which can't represent null).
        let (mut ir, ctx, id) = serializable_class("N", &["kotlin/Int", "kotlin/String"]);
        ir.classes[id as usize].fields[1].ty = Ty::nullable(ir.classes[id as usize].fields[1].ty);
        run(&mut ir, &ctx);
        assert!(
            calls_method(&ir, "encodeNullableSerializableElement"),
            "serialize must use encodeNullableSerializableElement for String?"
        );
        assert!(
            calls_method(&ir, "decodeNullableSerializableElement"),
            "deserialize must use decodeNullableSerializableElement for String?"
        );
        assert!(
            refs_external_static(&ir, "kotlinx/serialization/internal/StringSerializer"),
            "must getstatic StringSerializer.INSTANCE as the element serializer"
        );
        // The non-null Int element still uses the direct primitive path.
        assert!(
            calls_method(&ir, "encodeIntElement") && calls_method(&ir, "decodeIntElement"),
            "non-null Int still uses encode/decodeIntElement"
        );
    }

    #[test]
    fn nullable_primitive_keeps_semantic_name_and_uses_builtin_serializer() {
        // Common IR retains the semantic classifier for `Int?`; choosing `java/lang/Integer` is a
        // JVM-backend decision. The plugin must route that semantic type through the nullable
        // serializable calls with the builtin IntSerializer singleton.
        let (mut ir, ctx, id) = serializable_class("P", &["kotlin/Int"]);
        ir.classes[id as usize].fields[0].ty = Ty::nullable(Ty::Int);
        run(&mut ir, &ctx);
        assert!(
            calls_method(&ir, "encodeNullableSerializableElement")
                && calls_method(&ir, "decodeNullableSerializableElement"),
            "nullable Int? must use the nullable serializable calls"
        );
        assert!(
            refs_external_static(&ir, "kotlinx/serialization/internal/IntSerializer"),
            "nullable Int? must reference IntSerializer.INSTANCE"
        );
    }

    #[test]
    fn runtime_wrapper_name_is_not_a_semantic_builtin_identity() {
        assert_eq!(
            element_serializer::builtin_element_key(&Ty::obj("java/lang/Integer")),
            None,
            "plugins must not recover Kotlin semantics from a JVM carrier name"
        );
    }

    #[test]
    fn runtime_dependent_builtin_requires_the_active_declaration() {
        let ir = IrFile::default();
        let instant = Ty::obj("kotlin/time/Instant");
        assert!(element_serializer::element_serializer_plan(
            &ir,
            &PluginContext::default(),
            &instant
        )
        .is_none());

        let serializer = type_name("kotlinx/serialization/internal/InstantSerializer");
        let ctx = PluginContext::default()
            .with_runtime_serializers(crate::fx_hash::HashSet::from_iter([serializer]));
        assert!(matches!(
            element_serializer::element_serializer_plan(&ir, &ctx, &instant),
            Some(element_serializer::ElementSerializerPlan::Builtin(found)) if found == serializer
        ));
    }

    #[test]
    fn nullable_nested_composite_uses_nullable_serializable_calls() {
        // `@Serializable class Outer(val inner: Inner?, val label: String)` where Inner is itself
        // @Serializable — the nullable nested element must go through encode/decodeNullable-
        // SerializableElement (not the plain serializable element, which can't represent null).
        let mut ir = IrFile::default();
        runtime_bindings::record_for_test(&mut ir);
        let mut inner = synthetic_class("Inner");
        inner.fields = vec![crate::ir::IrField::new(
            "v".to_string(),
            class_ty("kotlin/Int"),
        )];
        inner.ctor_param_count = 1;
        let inner_id = ir.add_class(inner);
        ir.record_class_source_qualified_name(inner_id, "Inner");
        let mut outer = synthetic_class("Outer");
        outer.fields = vec![
            crate::ir::IrField::new("inner".to_string(), Ty::nullable(Ty::obj("Inner"))),
            crate::ir::IrField::new("label".to_string(), class_ty("kotlin/String")),
        ];
        outer.ctor_param_count = 2;
        let outer_id = ir.add_class(outer);
        ir.record_class_source_qualified_name(outer_id, "Outer");
        let mut ctx = plugin_context();
        ctx.class_annotations
            .insert(inner_id, vec![type_name(SERIALIZABLE_FQ)]);
        ctx.class_annotations
            .insert(outer_id, vec![type_name(SERIALIZABLE_FQ)]);
        run(&mut ir, &ctx);
        assert!(
            calls_method(&ir, "encodeNullableSerializableElement")
                && calls_method(&ir, "decodeNullableSerializableElement"),
            "Inner? must use the nullable serializable element calls"
        );
        // The non-null String field still uses the direct primitive path.
        assert!(
            calls_method(&ir, "encodeStringElement"),
            "non-null String still uses encodeStringElement"
        );
    }

    #[test]
    fn collection_serializer_cache_has_a_fully_applied_semantic_type() {
        let (mut ir, ctx, id) = serializable_class("Bag", &["kotlin/Int"]);
        ir.classes[id as usize].fields[0].ty = Ty::obj_args("kotlin/collections/List", &[Ty::Int]);
        run(&mut ir, &ctx);

        let cache = ir
            .statics
            .iter()
            .find(|field| field.name == "$childSerializers")
            .expect("a collection field needs a child-serializer cache");
        assert_eq!(
            cache.ty,
            Ty::obj_args(
                "kotlin/Array",
                &[Ty::nullable(Ty::obj_args(
                    "kotlin/Lazy",
                    &[kserializer_of(class_ty("kotlin/Any"))],
                ))],
            )
        );
    }

    #[test]
    fn synthesizes_serializer_object_with_members() {
        let (mut ir, ctx, owner) = serializable_class("demo/Foo", &["kotlin/Int", "kotlin/String"]);
        run(&mut ir, &ctx);

        let ser_id = ir
            .generated_class(
                ir.classes[owner as usize].fq_name_id(),
                roles::SerializationClass::Serializer,
            )
            .expect("the declaration phase publishes the generated classifier");
        let ser = &ir.classes[ser_id as usize];
        assert!(ser.is_object, "$serializer is a singleton object");
        assert_eq!(
            ser.interfaces.to_vec(),
            vec![GENERATED_SERIALIZER_FQ.to_string()]
        );
        // supertype is KSerializer<Foo> (parameterized by the serialized type).
        match ser.supertypes[0].non_null().obj_internal() {
            Some(fq_name) => {
                assert_eq!(fq_name, KSERIALIZER_FQ);
                assert_eq!(ser.supertypes[0].type_args(), &[class_ty("demo/Foo")]);
            }
            None => panic!("expected KSerializer<Foo>, got {:?}", ser.supertypes[0]),
        }
        let names: Vec<&str> = ser
            .methods
            .iter()
            .map(|&fid| ir.functions[fid as usize].name.as_str())
            .collect();
        // kotlinc's emission order — `getDescriptor` is DECLARED first (the descriptor field it
        // returns is built in `<init>`) but EMITTED after `deserialize`.
        assert_eq!(
            names,
            vec![
                "serialize",
                "deserialize",
                "getDescriptor",
                "childSerializers",
                "typeParametersSerializers"
            ]
        );
        let members = GeneratedSerializerMembers::declared(&ir, ser.fq_name_id());
        assert_eq!(
            [
                members.serialize,
                members.deserialize,
                members.descriptor,
                members.child_serializers,
                members.type_parameter_serializers,
            ],
            ser.methods.as_slice()
        );
        for function in ser.methods.iter().copied() {
            assert!(
                ir.functions[function as usize].body.is_some(),
                "every exact generated-member identity is completed"
            );
        }
    }

    #[test]
    fn singleton_descriptor_init_keeps_jvm_casts_out_of_common_ir() {
        let (mut ir, ctx, _) = serializable_class("demo/Foo", &["kotlin/Int"]);
        run(&mut ir, &ctx);

        let serializer = find_class(&ir, "demo/Foo$$serializer");
        let init = serializer
            .init_body
            .expect("generated serializer initializer");
        let IrExpr::Block { stmts, value: None } = ir.expr(init) else {
            panic!("generated serializer initializer is not a statement block");
        };
        let IrExpr::Variable {
            init: Some(descriptor),
            ..
        } = ir.expr(stmts[0])
        else {
            panic!("descriptor initializer does not declare its semantic local");
        };
        let IrExpr::New { args, .. } = ir.expr(*descriptor) else {
            panic!("descriptor initializer is not a constructor call");
        };
        assert!(
            matches!(ir.expr(args[1]), IrExpr::SingletonValue { .. }),
            "the semantic singleton argument must not be wrapped in a JVM-only cast"
        );
        let descriptor_store = stmts
            .iter()
            .find_map(|statement| match ir.expr(*statement) {
                IrExpr::SetField {
                    index: 0, value, ..
                } => Some(*value),
                _ => None,
            })
            .expect("descriptor field store");
        assert!(
            matches!(ir.expr(descriptor_store), IrExpr::GetValue(_)),
            "the semantic descriptor value must not be wrapped in a JVM-only cast"
        );
    }

    #[test]
    fn deserialize_uses_symbolic_local_identities_for_wide_values() {
        let (mut ir, ctx, _) = serializable_class("demo/Wide", &["kotlin/Long", "kotlin/Double"]);
        run(&mut ir, &ctx);

        let serializer = find_class(&ir, "demo/Wide$$serializer");
        let deserialize = serializer
            .methods
            .iter()
            .copied()
            .find(|function| ir.functions[*function as usize].name == "deserialize")
            .expect("generated deserialize function");
        let body = ir.functions[deserialize as usize]
            .body
            .expect("generated deserialize body");
        let IrExpr::Block { stmts, .. } = ir.expr(body) else {
            panic!("deserialize body is not a block");
        };
        let locals = stmts
            .iter()
            .filter_map(|statement| match ir.expr(*statement) {
                IrExpr::Variable { index, .. } => Some(*index),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            locals,
            [2, 3, 4, 5, 6, 7, 8],
            "semantic identities stay consecutive; a backend assigns wide physical slots"
        );
        assert!(
            !ir.exprs
                .iter()
                .any(|expression| matches!(expression, IrExpr::Continue { .. })),
            "common IR must not encode the JVM's terminal switch jump as continue"
        );
    }

    #[test]
    fn deser_ctor_seq_mask_count_is_floor_div_32_plus_1() {
        for (n, expect) in [(1usize, 1usize), (31, 1), (32, 2), (33, 2), (64, 3)] {
            let tys: Vec<&str> = std::iter::repeat_n("kotlin/String", n).collect();
            let (mut ir, ctx, _) = serializable_class("demo/M", &tys);
            run(&mut ir, &ctx);
            let ctor = find_class(&ir, "demo/M")
                .secondary_ctors
                .iter()
                .find(|c| c.synthetic)
                .expect("synthetic deserialization ctor");
            let masks = ctor.params.iter().take_while(|t| **t == Ty::Int).count();
            assert_eq!(
                masks, expect,
                "n={n} fields: expected {expect} seq-mask ints"
            );
            assert_eq!(ctor.params.len(), expect + n + 1, "n={n} total ctor params");
        }
    }

    #[test]
    fn deserialization_constructor_publishes_exact_internal_metadata_shape() {
        let (mut ir, ctx, class) =
            serializable_class("demo/Published", &["kotlin/Int", "kotlin/String"]);
        run(&mut ir, &ctx);

        let ordinal = ir
            .generated_secondary_constructor(
                class,
                crate::ir::IrSecondaryConstructorRole::SerializationDeserialization,
            )
            .expect("deserialization constructor identity");
        let constructor = &ir.classes[class as usize].secondary_ctors[ordinal as usize];
        assert!(
            constructor.synthetic,
            "the classfile constructor stays synthetic"
        );
        assert_eq!(
            constructor.metadata_visibility,
            Some(crate::types::Visibility::Internal)
        );
        assert_eq!(
            constructor.named_params,
            [
                ("seen0".to_string(), Ty::Int),
                ("f0".to_string(), Ty::Int),
                // kotlinc declares every non-primitive parameter nullable.
                ("f1".to_string(), Ty::nullable(class_ty("kotlin/String"))),
                (
                    "serializationConstructorMarker".to_string(),
                    Ty::nullable(class_ty(
                        "kotlinx/serialization/internal/SerializationConstructorMarker"
                    )),
                ),
            ],
            "metadata parameters are the mask, declaration-ordered fields, and nullable marker"
        );
    }

    #[test]
    fn serializer_accessor_reads_singleton() {
        let (mut ir, ctx, _) = serializable_class("demo/Foo", &["kotlin/Int"]);
        run(&mut ir, &ctx);

        // The Companion gains an instance `serializer()` returning KSerializer<Foo>.
        let acc_fid = *find_class(&ir, "demo/Foo$Companion")
            .methods
            .iter()
            .find(|&&fid| ir.functions[fid as usize].name == "serializer")
            .expect("serializer() accessor synthesized on the Companion");
        let acc = &ir.functions[acc_fid as usize];
        assert!(!acc.is_static);
        match acc.ret.non_null().obj_internal() {
            Some(fq_name) => assert_eq!(fq_name, KSERIALIZER_FQ),
            None => panic!("expected KSerializer, got {:?}", acc.ret),
        }
        // Its body returns the $$serializer singleton NARROWED to the declared interface
        // (`return (KSerializer) Foo$$serializer.INSTANCE`) — kotlinc's shape. The cast is not
        // needed to verify, so only a byte comparison catches its absence.
        let ser_id = ir
            .classes
            .iter()
            .position(|c| c.fq_name_matches("demo/Foo$$serializer"))
            .unwrap() as u32;
        let Some(IrExpr::Block { stmts, .. }) = acc.body.map(|b| ir.expr(b).clone()) else {
            panic!("accessor body is not a block");
        };
        let Some(IrExpr::Return(Some(v))) = stmts.first().map(|&s| ir.expr(s).clone()) else {
            panic!("accessor body does not return a value");
        };
        let IrExpr::TypeOp {
            op,
            arg,
            type_operand,
            ..
        } = ir.expr(v).clone()
        else {
            panic!("expected a narrowing cast, got {:?}", ir.expr(v));
        };
        assert_eq!(op, crate::ir::IrTypeOp::Cast);
        match type_operand.non_null().obj_internal() {
            Some(fq_name) => assert_eq!(fq_name, KSERIALIZER_FQ),
            None => panic!("expected a cast to KSerializer, got {type_operand:?}"),
        }
        match ir.expr(arg) {
            IrExpr::SingletonValue { classifier } => {
                assert!(ir.classes[ser_id as usize].fq_name_matches(&classifier.render()));
            }
            other => panic!("expected the serializer singleton, got {other:?}"),
        }
    }

    #[test]
    fn generic_serializer_returns_type_parameter_serializers() {
        let mut ir = IrFile::default();
        runtime_bindings::record_for_test(&mut ir);
        let mut c = synthetic_class("demo/Box");
        c.type_params = vec!["T".to_string()];
        c.fields = vec![crate::ir::IrField::new(
            "value".to_string(),
            Ty::ty_param("T", class_ty("kotlin/Any")),
        )];
        c.ctor_param_count = 1;
        let id = ir.add_class(c);
        ir.record_class_source_qualified_name(id, "demo.Box");
        ir.insert_class_signature(
            "demo/Box",
            crate::ir::IrGenericSig {
                type_params: vec![crate::ir::IrTypeParameter {
                    name: "T".to_string(),
                    semantic_name: "T".to_string(),
                    erased_upper_bound: crate::ir::erased_upper_bound(&[]),
                    bounds: Vec::new(),
                    variance: crate::types::TypeVariance::Invariant,
                    reified: false,
                    captured_from_enclosing: false,
                }],
                params: Vec::new(),
                ret: None,
                supers: Vec::new(),
            },
        );
        let mut ctx = plugin_context();
        ctx.class_annotations
            .insert(id, vec![type_name(SERIALIZABLE_FQ)]);
        run(&mut ir, &ctx);

        let ser_id = ir
            .generated_class(
                ir.classes[id as usize].fq_name_id(),
                roles::SerializationClass::Serializer,
            )
            .expect("generic serializer class");
        let serializer = ir.classes[ser_id as usize].fq_name_id();
        assert_eq!(
            ir.declared_class_self_type(serializer),
            Some(Ty::obj_args_name(
                serializer,
                &[Ty::ty_param("T", Ty::nullable(class_ty("kotlin/Any")))],
            )),
            "the generated declaration retains its full applied receiver type"
        );
        let tps_fid =
            GeneratedSerializerMembers::declared(&ir, ir.classes[ser_id as usize].fq_name_id())
                .type_parameter_serializers;
        let Some(IrExpr::Block { stmts, .. }) = ir.functions[tps_fid as usize]
            .body
            .map(|b| ir.expr(b).clone())
        else {
            panic!("typeParametersSerializers body is not a block");
        };
        let Some(IrExpr::Return(Some(arr))) = stmts.first().map(|&s| ir.expr(s).clone()) else {
            panic!("typeParametersSerializers does not return a value");
        };
        let IrExpr::Vararg { elements, .. } = ir.expr(arr) else {
            panic!("typeParametersSerializers return is not a vararg");
        };
        assert_eq!(elements.len(), 1);
        match ir.expr(elements[0]) {
            IrExpr::GetField { class, index, .. } => {
                assert_eq!(*class, ser_id);
                assert_eq!(*index, 1);
            }
            other => panic!("expected typeSerial0 field read, got {other:?}"),
        }
    }

    /// The number of `addElement` calls in the `$serializer`'s `<init>` (its descriptor's element
    /// count) — the real, runtime-meaningful "arity tracks the field list" (verified end-to-end by
    /// the encode round-trip in `serialization_roundtrip_e2e`).
    fn descriptor_add_element_count(ir: &IrFile, ser_fq: &str) -> usize {
        let ser = find_class(ir, ser_fq);
        let Some(init) = ser.init_body else {
            return 0;
        };
        let IrExpr::Block { stmts, .. } = ir.expr(init) else {
            panic!("init_body is not a block");
        };
        stmts
            .iter()
            .filter(|&&s| {
                matches!(ir.expr(s), IrExpr::Call { callee: call_callee, .. } if matches!(&**call_callee, Callee::External { target, .. } if *target == runtime_bindings::TEST_ADD_ELEMENT))
            })
            .count()
    }

    #[test]
    fn descriptor_element_count_tracks_field_count() {
        for fields in [
            &[][..],
            &["kotlin/Int"][..],
            &["kotlin/Int", "kotlin/String", "kotlin/Boolean"][..],
        ] {
            let (mut ir, ctx, _) = serializable_class("demo/C", fields);
            run(&mut ir, &ctx);
            assert_eq!(
                descriptor_add_element_count(&ir, "demo/C$$serializer"),
                fields.len(),
                "one descriptor element per field"
            );
        }
    }

    #[test]
    fn body_phase_fills_serialize_deserialize() {
        let (mut ir, ctx, _) = serializable_class("demo/Foo", &["kotlin/Int"]);
        declare_frontend_accessors(&mut ir, &ctx);
        let plugin = SerializationPlugin::default();
        plugin.generate_declarations(&mut ir, &ctx);
        let declared = |ir: &IrFile| {
            ir.functions
                .iter()
                .filter(|f| f.name == "serialize" || f.name == "deserialize")
                .map(|f| {
                    matches!(
                        f.body.map(|body| ir.expr(body)),
                        Some(IrExpr::PluginPlaceholder {
                            kind: GENERATED_BODY,
                            ..
                        })
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            declared(&ir),
            [true, true],
            "the declaration phase gives serialize/deserialize placeholder bodies"
        );

        plugin.complete_declarations(&mut ir, &ctx);
        plugin.transform_bodies(&mut ir, &ctx);
        assert_eq!(
            declared(&ir),
            [false, false],
            "the target phase realizes serialize/deserialize"
        );
    }

    #[test]
    fn multiple_serializable_classes_each_get_a_serializer() {
        let mut ir = IrFile::default();
        runtime_bindings::record_for_test(&mut ir);
        let mut ctx = plugin_context();
        for (name, n) in [("demo/A", 1usize), ("demo/B", 2)] {
            let mut c = synthetic_class(name);
            c.fields = (0..n)
                .map(|i| crate::ir::IrField::new(format!("f{i}"), class_ty("kotlin/Int")))
                .collect();
            let id = ir.add_class(c);
            ir.record_class_source_qualified_name(id, name.replace('/', "."));
            ctx.class_annotations
                .insert(id, vec![type_name(SERIALIZABLE_FQ)]);
        }
        run(&mut ir, &ctx);
        assert!(ir
            .classes
            .iter()
            .any(|c| c.fq_name_matches("demo/A$$serializer")));
        assert!(ir
            .classes
            .iter()
            .any(|c| c.fq_name_matches("demo/B$$serializer")));
    }

    #[test]
    fn a_non_jvm_target_associates_a_plain_class_with_its_generated_serializer() {
        use crate::compilation_target::CompilationTarget;
        let associated = |target| {
            let (mut ir, ctx, class_id) = serializable_class("demo/Foo", &["kotlin/Int"]);
            declare_frontend_accessors(&mut ir, &ctx);
            let plugin = SerializationPlugin::new(SerializationAbi::V1_6Plus, "app")
                .for_target(Some(target));
            plugin.generate_declarations(&mut ir, &ctx);
            plugin.complete_declarations(&mut ir, &ctx);
            ir.classes[class_id as usize]
                .applied_annotations
                .applications()
                .filter(|application| {
                    application.internal == type_name(associated_serializer::SERIALIZABLE_WITH_FQ)
                })
                .map(|application| application.values.clone())
                .collect::<Vec<_>>()
        };
        let serializer =
            crate::ir::AnnoValue::Class(Ty::obj_name(type_name("demo/Foo$$serializer")));
        for target in [
            CompilationTarget::Native,
            CompilationTarget::Js,
            CompilationTarget::WasmJs,
            CompilationTarget::WasmWasi,
        ] {
            assert_eq!(
                associated(target),
                vec![vec![("serializer".to_owned(), serializer.clone())]],
                "{target:?}"
            );
        }
        // The JVM finds a serializer by reflection and attaches nothing.
        assert!(associated(CompilationTarget::Jvm).is_empty());
    }

    #[test]
    fn write_self_name_follows_target_abi() {
        // The plugin generates per target runtime version: the write helper is unmangled on <1.6 and
        // module-mangled on >=1.6 — like krusty pinning a kotlinc version, codegen follows the target.
        // It is no declaration: kotlinc generates it in IR, so only the target's completion adds it.
        let methods = |ir: &IrFile, class_id: ClassId| {
            ir.classes[class_id as usize]
                .methods
                .iter()
                .map(|&f| ir.functions[f as usize].name.clone())
                .collect::<Vec<_>>()
        };
        let names = |abi| {
            let (mut ir, ctx, class_id) = serializable_class("demo/Foo", &["kotlin/Int"]);
            declare_frontend_accessors(&mut ir, &ctx);
            let plugin = SerializationPlugin::new(abi, "app");
            plugin.generate_declarations(&mut ir, &ctx);
            assert!(!methods(&ir, class_id)
                .iter()
                .any(|name| name.starts_with("write$Self")));
            plugin.complete_declarations(&mut ir, &ctx);
            methods(&ir, class_id)
        };
        assert!(names(SerializationAbi::V1_0).contains(&"write$Self".to_string()));
        assert!(names(SerializationAbi::V1_6Plus).contains(&"write$Self$app".to_string()));
        // The two versions produce different helper names.
        assert!(!names(SerializationAbi::V1_0).contains(&"write$Self$app".to_string()));
    }

    #[test]
    fn property_descriptor_uses_shared_jvm_mapping() {
        let ctx = plugin_context();
        assert_eq!(ty_descriptor(&ctx, &Ty::Int).as_deref(), Some("I"));
        assert_eq!(
            ty_descriptor(&ctx, &Ty::nullable(Ty::Int)).as_deref(),
            Some("Ljava/lang/Integer;")
        );
        assert_eq!(
            ty_descriptor(&ctx, &Ty::nullable(Ty::Long)).as_deref(),
            Some("Ljava/lang/Long;")
        );
        assert_eq!(
            ty_descriptor(&ctx, &Ty::nullable(Ty::Char)).as_deref(),
            Some("Ljava/lang/Character;")
        );
        assert_eq!(
            ty_descriptor(&ctx, &Ty::nullable(Ty::Boolean)).as_deref(),
            Some("Ljava/lang/Boolean;")
        );
        assert_eq!(
            ty_descriptor(&ctx, &Ty::String).as_deref(),
            Some("Ljava/lang/String;")
        );
        assert_eq!(
            ty_descriptor(&ctx, &Ty::obj("kotlin/collections/List")).as_deref(),
            Some("Ljava/util/List;")
        );
    }

    #[test]
    fn non_serializable_class_untouched() {
        let mut ir = IrFile::default();
        runtime_bindings::record_for_test(&mut ir);
        ir.add_class(synthetic_class("demo/Plain"));
        let before = ir.classes.len();
        run(&mut ir, &PluginContext::default());
        assert_eq!(ir.classes.len(), before, "no @Serializable → no synthesis");
    }

    /// A generic reified-serialization placeholder (what core lowering emits) is specialized by the
    /// plugin into the concrete `StringFormat` member call — the kotlinx descriptors live here.
    fn placeholder(kind: &'static str) -> (IrFile, u32, [u32; 3]) {
        let mut ir = IrFile::default();
        runtime_bindings::record_for_test(&mut ir);
        let recv = ir.add_expr(IrExpr::GetValue(0));
        let ser = ir.add_expr(IrExpr::GetValue(1));
        let arg = ir.add_expr(IrExpr::GetValue(2));
        let mid = ir.add_expr(IrExpr::PluginPlaceholder {
            plugin: "serialization",
            kind,
            exprs: vec![recv, ser, arg],
            data: vec![
                type_name("kotlinx/serialization/json/Json"),
                type_name("demo/Foo"),
            ],
            types: Vec::new(),
        });
        (ir, mid, [recv, ser, arg])
    }

    #[test]
    fn reified_encode_placeholder_specialized() {
        let (mut ir, mid, [recv, ser, arg]) = placeholder("encodeToString");
        specialize_expression_placeholders(&mut ir, &PluginContext::default());
        match &ir.exprs[mid as usize] {
            IrExpr::Call {
                callee: call_callee,
                dispatch_receiver,
                args,
            } if let Callee::Virtual {
                owner,
                name,
                descriptor,
                interface,
                ..
            } = &**call_callee =>
            {
                assert_eq!(owner, "kotlinx/serialization/json/Json");
                assert_eq!(name, "encodeToString");
                assert_eq!(descriptor, ENCODE_TO_STRING_DESC);
                assert!(!interface);
                assert_eq!(*dispatch_receiver, Some(recv));
                assert_eq!(args, &vec![ser, arg]);
            }
            other => panic!("expected encodeToString call, got {other:?}"),
        }
    }

    #[test]
    fn reified_decode_placeholder_specialized_with_checkcast() {
        let (mut ir, mid, [recv, ser, arg]) = placeholder("decodeFromString");
        specialize_expression_placeholders(&mut ir, &PluginContext::default());
        // The slot becomes a checkcast to the decoded class wrapping the decode member call.
        let inner = match &ir.exprs[mid as usize] {
            IrExpr::TypeOp {
                op: IrTypeOp::Cast,
                arg: inner,
                type_operand,
                ..
            } => {
                assert_eq!(*type_operand, Ty::obj("demo/Foo"));
                *inner
            }
            other => panic!("expected checkcast, got {other:?}"),
        };
        match &ir.exprs[inner as usize] {
            IrExpr::Call {
                callee: call_callee,
                dispatch_receiver,
                args,
            } if let Callee::Virtual {
                name, descriptor, ..
            } = &**call_callee =>
            {
                assert_eq!(name, "decodeFromString");
                assert_eq!(descriptor, DECODE_FROM_STRING_DESC);
                assert_eq!(*dispatch_receiver, Some(recv));
                assert_eq!(args, &vec![ser, arg]);
            }
            other => panic!("expected decodeFromString call, got {other:?}"),
        }
    }

    #[test]
    fn external_serializer_placeholder_becomes_the_recorded_singleton() {
        let mut ir = IrFile::default();
        runtime_bindings::record_for_test(&mut ir);
        let classifier = type_name("demo/Row");
        let serializer = type_name("demo/Row$$serializer");
        let marker = ir.add_expr(IrExpr::PluginPlaceholder {
            plugin: "serialization",
            kind: "serializer",
            exprs: Vec::new(),
            data: vec![classifier, type_name("demo/Row$Companion")],
            types: Vec::new(),
        });
        let ctx = PluginContext::default().with_external_serializers(
            [(classifier, ExternalSerializer::Singleton(serializer))]
                .into_iter()
                .collect(),
        );

        specialize_expression_placeholders(&mut ir, &ctx);

        match &ir.exprs[marker as usize] {
            IrExpr::Call {
                callee: call_callee,
                dispatch_receiver: Some(receiver),
                args,
            } if let Callee::Virtual { owner, name, .. } = &**call_callee => {
                assert_eq!(
                    (*owner, name.as_str()),
                    (type_name("demo/Row$Companion"), "serializer")
                );
                assert_eq!(args, &Vec::<ExprId>::new());
                match &ir.exprs[*receiver as usize] {
                    IrExpr::SingletonValue { classifier } => {
                        assert_eq!(*classifier, type_name("demo/Row$Companion"))
                    }
                    expression => panic!("expected exact companion singleton, got {expression:?}"),
                }
            }
            expression => {
                panic!("expected exact external serializer accessor, got {expression:?}")
            }
        }
    }

    #[test]
    fn surviving_placeholder_declines_emit() {
        // A placeholder that reaches the JVM emitter (plugin never ran) must make the file decline,
        // not miscompile. `run` here is a non-`@Serializable` no-op, so the marker survives.
        let (mut ir, _mid, _) = placeholder("encodeToString");
        assert!(
            !crate::jvm::emission_readiness::jvm_can_emit(&ir),
            "a surviving PluginPlaceholder must be declined by jvm_can_emit"
        );
        assert_eq!(
            crate::jvm::emission_readiness::first_residual(&ir),
            Some(
                "an unspecialized `serialization` plugin placeholder `encodeToString`".to_string()
            )
        );
        // After specialization the file is emittable again.
        specialize_expression_placeholders(&mut ir, &PluginContext::default());
        assert!(crate::jvm::emission_readiness::jvm_can_emit(&ir));
    }
}
