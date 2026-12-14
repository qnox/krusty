//! The runtime declarations the generated serialization code calls.
//!
//! The plugin names each one by its declaring classifier and exact signature. The handoff selects
//! it among the provider's declarations once, and the generated code calls the selected identity,
//! so no JVM owner, descriptor or physical name crosses into the common IR.

use crate::ir::{Callee, ExprId, IrExpr, IrFile};
use crate::plugins::runtime_declarations::{
    record_requirements, BoundRuntimeFunction, PluginRuntime, RuntimeDeclaration, RuntimeFunction,
    RuntimeRequirement, CONSTRUCTOR_NAME,
};
use crate::types::{type_name, Ty};

const INTERNAL_PACKAGE: &str = "kotlinx/serialization/internal";
const SERIAL_DESCRIPTOR: &str = "kotlinx/serialization/descriptors/SerialDescriptor";

pub(super) const PLUGIN_GENERATED_DESCRIPTOR: &str =
    "kotlinx/serialization/internal/PluginGeneratedSerialDescriptor";
pub(super) const INLINE_CLASS_DESCRIPTOR: &str =
    "kotlinx/serialization/internal/InlineClassDescriptor";
pub(super) const GENERATED_SERIALIZER: &str = "kotlinx/serialization/internal/GeneratedSerializer";

/// The descriptor members a file's generated serializers call, bound once for the file.
#[derive(Clone, Debug)]
pub(super) struct SerializationRuntime {
    /// `PluginGeneratedSerialDescriptor(serialName, generatedSerializer, elementsCount)`.
    pub(super) descriptor: BoundRuntimeFunction,
    /// `InlineClassDescriptor(name, generatedSerializer)`, a value class's descriptor.
    pub(super) inline_descriptor: BoundRuntimeFunction,
    /// `PluginGeneratedSerialDescriptor.addElement(name, isOptional)`.
    pub(super) add_element: BoundRuntimeFunction,
    /// `throwMissingFieldException(seen, goldenMask, descriptor)`.
    pub(super) missing_field: BoundRuntimeFunction,
    /// `throwArrayMissingFieldException(seenArray, goldenMaskArray, descriptor)`.
    pub(super) array_missing_field: BoundRuntimeFunction,
    /// `GeneratedSerializer.typeParametersSerializers()`, the interface default a non-generic
    /// serializer inherits.
    pub(super) type_parameters_serializers: BoundRuntimeFunction,
    /// `KSerializer.descriptor`'s getter.
    pub(super) serializer_descriptor: BoundRuntimeFunction,
    /// `SerializationStrategy.serialize(encoder, value)`.
    pub(super) strategy_serialize: BoundRuntimeFunction,
    /// `DeserializationStrategy.deserialize(decoder)`.
    pub(super) strategy_deserialize: BoundRuntimeFunction,
    /// `GeneratedSerializer.childSerializers()`.
    pub(super) child_serializers: BoundRuntimeFunction,
    /// `UnknownFieldException(index)`.
    pub(super) unknown_field: BoundRuntimeFunction,
    /// `SerializationException(message)`.
    pub(super) serialization_exception: BoundRuntimeFunction,
    /// `lazy(LazyThreadSafetyMode, () -> T)`, the cache a serializer's child serializers and
    /// companion `serializer()` read through.
    pub(super) lazy: BoundRuntimeFunction,
    /// `createSimpleEnumSerializer(serialName, values)`.
    pub(super) enum_simple: BoundRuntimeFunction,
    /// `createAnnotatedEnumSerializer(serialName, values, names, entryAnnotations,
    /// classAnnotations)`.
    pub(super) enum_annotated: BoundRuntimeFunction,
    /// `Lazy<T>.value`'s getter.
    pub(super) lazy_value: BoundRuntimeFunction,
    /// The encoder and decoder members the generated `serialize` and `deserialize` call, by the
    /// interface that declares each and its name.
    codec: Vec<CodecFunction>,
}

/// One bound `Encoder`, `CompositeEncoder`, `Decoder` or `CompositeDecoder` member.
#[derive(Clone, Debug)]
struct CodecFunction {
    owner: &'static str,
    name: &'static str,
    function: BoundRuntimeFunction,
}

pub(super) const LAZY: &str = "kotlin/Lazy";
pub(super) const LAZY_THREAD_SAFETY_MODE: &str = "kotlin/LazyThreadSafetyMode";
pub(super) const UNKNOWN_FIELD_EXCEPTION: &str = "kotlinx/serialization/UnknownFieldException";
pub(super) const SERIALIZATION_EXCEPTION: &str = "kotlinx/serialization/SerializationException";
pub(super) const KSERIALIZER: &str = "kotlinx/serialization/KSerializer";
pub(super) const SERIALIZATION_STRATEGY: &str = "kotlinx/serialization/SerializationStrategy";
pub(super) const DESERIALIZATION_STRATEGY: &str = "kotlinx/serialization/DeserializationStrategy";
pub(super) const ENCODER: &str = "kotlinx/serialization/encoding/Encoder";
pub(super) const COMPOSITE_ENCODER: &str = "kotlinx/serialization/encoding/CompositeEncoder";
pub(super) const DECODER: &str = "kotlinx/serialization/encoding/Decoder";
pub(super) const COMPOSITE_DECODER: &str = "kotlinx/serialization/encoding/CompositeDecoder";

/// The primitives `encode<T>Element` and `decode<T>Element` take and return directly, with the
/// two member names.
fn element_primitives() -> [(&'static str, &'static str, Ty); 6] {
    [
        ("encodeIntElement", "decodeIntElement", Ty::Int),
        ("encodeLongElement", "decodeLongElement", Ty::Long),
        ("encodeBooleanElement", "decodeBooleanElement", Ty::Boolean),
        ("encodeDoubleElement", "decodeDoubleElement", Ty::Double),
        ("encodeFloatElement", "decodeFloatElement", Ty::Float),
        ("encodeStringElement", "decodeStringElement", Ty::String),
    ]
}

/// Every encoder and decoder member bound for a file: its declaring interface, name, exact
/// signature and result.
fn codec_signatures() -> Vec<(&'static str, &'static str, Vec<Ty>, Ty)> {
    let descriptor = || Ty::obj(SERIAL_DESCRIPTOR);
    let mut signatures = vec![
        (
            ENCODER,
            "beginStructure",
            vec![descriptor()],
            Ty::obj(COMPOSITE_ENCODER),
        ),
        (
            COMPOSITE_ENCODER,
            "endStructure",
            vec![descriptor()],
            Ty::Unit,
        ),
        (
            COMPOSITE_ENCODER,
            "shouldEncodeElementDefault",
            vec![descriptor(), Ty::Int],
            Ty::Boolean,
        ),
        (
            DECODER,
            "beginStructure",
            vec![descriptor()],
            Ty::obj(COMPOSITE_DECODER),
        ),
        (
            COMPOSITE_DECODER,
            "endStructure",
            vec![descriptor()],
            Ty::Unit,
        ),
        (
            COMPOSITE_DECODER,
            "decodeElementIndex",
            vec![descriptor()],
            Ty::Int,
        ),
        (
            COMPOSITE_DECODER,
            "decodeSequentially",
            Vec::new(),
            Ty::Boolean,
        ),
    ];
    for (encode, decode, ty) in element_primitives() {
        signatures.push((
            COMPOSITE_ENCODER,
            encode,
            vec![descriptor(), Ty::Int, ty],
            Ty::Unit,
        ));
        signatures.push((COMPOSITE_DECODER, decode, vec![descriptor(), Ty::Int], ty));
    }
    signatures
}

impl SerializationRuntime {
    /// Select the descriptor members, or say which one the classpath lacks.
    pub(super) fn bind(runtime: &mut dyn PluginRuntime) -> Result<Self, String> {
        let descriptor = type_name(PLUGIN_GENERATED_DESCRIPTOR);
        let inline = type_name(INLINE_CLASS_DESCRIPTOR);
        // `GeneratedSerializer<*>?` for the plugin-generated descriptor and `GeneratedSerializer<*>`
        // for the inline one, as the runtime's Kotlin metadata declares the parameters.
        let star = Ty::star_projection(Ty::nullable(Ty::obj("kotlin/Any")));
        let generated = Ty::obj_args(GENERATED_SERIALIZER, &[star]);
        let serializer = Ty::nullable(generated);
        Ok(Self {
            descriptor: runtime.function(&RuntimeFunction {
                declaration: RuntimeDeclaration::Constructor(descriptor),
                name: CONSTRUCTOR_NAME,
                params: vec![Ty::String, serializer, Ty::Int],
                ret: Ty::obj_name(descriptor),
                appended: Vec::new(),
            })?,
            inline_descriptor: runtime.function(&RuntimeFunction {
                declaration: RuntimeDeclaration::Constructor(inline),
                name: CONSTRUCTOR_NAME,
                params: vec![Ty::String, generated],
                ret: Ty::obj_name(inline),
                appended: Vec::new(),
            })?,
            add_element: runtime.function(&RuntimeFunction {
                declaration: RuntimeDeclaration::Member(descriptor),
                name: "addElement",
                params: vec![Ty::String, Ty::Boolean],
                ret: Ty::Unit,
                appended: Vec::new(),
            })?,
            missing_field: runtime.function(&RuntimeFunction {
                declaration: RuntimeDeclaration::Package(type_name(INTERNAL_PACKAGE)),
                name: "throwMissingFieldException",
                params: vec![Ty::Int, Ty::Int, Ty::obj(SERIAL_DESCRIPTOR)],
                ret: Ty::Unit,
                appended: Vec::new(),
            })?,
            array_missing_field: runtime.function(&RuntimeFunction {
                declaration: RuntimeDeclaration::Package(type_name(INTERNAL_PACKAGE)),
                name: "throwArrayMissingFieldException",
                params: vec![
                    Ty::obj("kotlin/IntArray"),
                    Ty::obj("kotlin/IntArray"),
                    Ty::obj(SERIAL_DESCRIPTOR),
                ],
                ret: Ty::Unit,
                appended: Vec::new(),
            })?,
            type_parameters_serializers: runtime.function(&RuntimeFunction {
                declaration: RuntimeDeclaration::Member(type_name(GENERATED_SERIALIZER)),
                name: "typeParametersSerializers",
                params: Vec::new(),
                ret: super::generated_serializer_member_shapes(Ty::obj("kotlin/Any"))[2].result,
                appended: Vec::new(),
            })?,
            serializer_descriptor: runtime.function(&RuntimeFunction {
                declaration: RuntimeDeclaration::MemberGetter(type_name(KSERIALIZER)),
                name: "descriptor",
                params: Vec::new(),
                ret: Ty::obj(SERIAL_DESCRIPTOR),
                appended: Vec::new(),
            })?,
            strategy_serialize: runtime.function(&RuntimeFunction {
                declaration: RuntimeDeclaration::Member(type_name(SERIALIZATION_STRATEGY)),
                name: "serialize",
                params: vec![Ty::obj(ENCODER), strategy_type_variable()],
                ret: Ty::Unit,
                appended: Vec::new(),
            })?,
            strategy_deserialize: runtime.function(&RuntimeFunction {
                declaration: RuntimeDeclaration::Member(type_name(DESERIALIZATION_STRATEGY)),
                name: "deserialize",
                params: vec![Ty::obj(DECODER)],
                ret: strategy_type_variable(),
                appended: Vec::new(),
            })?,
            child_serializers: runtime.function(&RuntimeFunction {
                declaration: RuntimeDeclaration::Member(type_name(GENERATED_SERIALIZER)),
                name: "childSerializers",
                params: Vec::new(),
                ret: super::generated_serializer_member_shapes(Ty::obj("kotlin/Any"))[2].result,
                appended: Vec::new(),
            })?,
            unknown_field: runtime.function(&RuntimeFunction {
                declaration: RuntimeDeclaration::Constructor(type_name(UNKNOWN_FIELD_EXCEPTION)),
                name: CONSTRUCTOR_NAME,
                params: vec![Ty::Int],
                ret: Ty::obj(UNKNOWN_FIELD_EXCEPTION),
                appended: Vec::new(),
            })?,
            serialization_exception: runtime.function(&RuntimeFunction {
                declaration: RuntimeDeclaration::Constructor(type_name(SERIALIZATION_EXCEPTION)),
                name: CONSTRUCTOR_NAME,
                params: vec![Ty::nullable(Ty::String)],
                ret: Ty::obj(SERIALIZATION_EXCEPTION),
                appended: Vec::new(),
            })?,
            lazy: runtime.function(&RuntimeFunction {
                declaration: RuntimeDeclaration::Package(type_name("kotlin")),
                name: "lazy",
                params: vec![
                    Ty::obj(LAZY_THREAD_SAFETY_MODE),
                    Ty::fun(Vec::new(), strategy_type_variable()),
                ],
                ret: Ty::obj_args(LAZY, &[strategy_type_variable()]),
                appended: Vec::new(),
            })?,
            enum_simple: runtime.function(&RuntimeFunction {
                declaration: RuntimeDeclaration::Package(type_name(INTERNAL_PACKAGE)),
                name: "createSimpleEnumSerializer",
                params: vec![
                    Ty::String,
                    Ty::obj_args("kotlin/Array", &[enum_type_variable()]),
                ],
                ret: Ty::obj_args(KSERIALIZER, &[enum_type_variable()]),
                appended: Vec::new(),
            })?,
            enum_annotated: runtime.function(&RuntimeFunction {
                declaration: RuntimeDeclaration::Package(type_name(INTERNAL_PACKAGE)),
                name: "createAnnotatedEnumSerializer",
                params: vec![
                    Ty::String,
                    Ty::obj_args("kotlin/Array", &[enum_type_variable()]),
                    Ty::obj_args("kotlin/Array", &[Ty::nullable(Ty::String)]),
                    Ty::obj_args(
                        "kotlin/Array",
                        &[Ty::nullable(Ty::obj_args(
                            "kotlin/Array",
                            &[Ty::obj("kotlin/Annotation")],
                        ))],
                    ),
                    Ty::nullable(Ty::obj_args(
                        "kotlin/Array",
                        &[Ty::obj("kotlin/Annotation")],
                    )),
                ],
                ret: Ty::obj_args(KSERIALIZER, &[enum_type_variable()]),
                appended: Vec::new(),
            })?,
            lazy_value: runtime.function(&RuntimeFunction {
                declaration: RuntimeDeclaration::MemberGetter(type_name(LAZY)),
                name: "value",
                params: Vec::new(),
                ret: strategy_type_variable(),
                appended: Vec::new(),
            })?,
            codec: codec_signatures()
                .into_iter()
                .map(|(owner, name, params, ret)| {
                    Ok(CodecFunction {
                        owner,
                        name,
                        function: runtime.function(&RuntimeFunction {
                            declaration: RuntimeDeclaration::Member(type_name(owner)),
                            name,
                            params,
                            ret,
                            appended: Vec::new(),
                        })?,
                    })
                })
                .collect::<Result<_, String>>()?,
        })
    }

    /// The bindings recorded for the file.
    pub(super) fn of(ir: &IrFile) -> Self {
        ir.plugin_facts
            .get::<Self>()
            .cloned()
            .expect("a file with a serializable class binds its runtime at the handoff")
    }

    /// A call of the bound top-level or member function `function`.
    pub(super) fn call(
        ir: &mut IrFile,
        function: &BoundRuntimeFunction,
        receiver: Option<ExprId>,
        args: Vec<ExprId>,
    ) -> ExprId {
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::External {
                target: function.target,
                default_provider: None,
                params: function.params.clone(),
                ret: function.ret,
                substitutions: Vec::new(),
                defaults: Vec::new(),
                extension_receiver_parameter: None,
                operator: None,
            }),
            dispatch_receiver: receiver,
            args,
        });
        ir.set_logical_type(call, function.ret);
        call
    }

    /// A call of the bound member `name` of the encoding interface `owner` on `receiver`.
    pub(super) fn codec_call(
        &self,
        ir: &mut IrFile,
        owner: &str,
        name: &str,
        receiver: ExprId,
        args: Vec<ExprId>,
    ) -> ExprId {
        let function = self
            .codec
            .iter()
            .find(|entry| entry.owner == owner && entry.name == name)
            .unwrap_or_else(|| panic!("`{owner}.{name}` is not a bound codec member"));
        let call = Self::call(ir, &function.function, Some(receiver), args);
        // The interface the member is declared on is the one the call dispatches through.
        ir.dispatch_classes.insert(call, type_name(owner));
        call
    }

    /// `new <classifier>(arguments…)` of the bound constructor `constructor`.
    pub(super) fn construct(
        ir: &mut IrFile,
        classifier: crate::types::TypeName,
        constructor: &BoundRuntimeFunction,
        arguments: Vec<ExprId>,
    ) -> ExprId {
        let expression = ir.add_expr(IrExpr::New {
            internal: classifier,
            args: arguments,
            ctor_params: Some(constructor.params.clone()),
            declared_params: Some(constructor.params.clone().into_boxed_slice()),
            ctor_desc: None,
            external_target: Some(constructor.target),
            defaults: Box::new([]),
            default_prefix_count: 0,
        });
        ir.set_logical_type(expression, constructor.ret);
        expression
    }

    /// `receiver.addElement(name, isOptional)`, called on a `receiver_class` instance: kotlinc
    /// dispatches through the receiver's own class, not the one that declares `addElement`.
    pub(super) fn add_element_call(
        &self,
        ir: &mut IrFile,
        receiver_class: crate::types::TypeName,
        receiver: ExprId,
        name: ExprId,
        optional: ExprId,
    ) -> ExprId {
        let call = Self::call(ir, &self.add_element, Some(receiver), vec![name, optional]);
        ir.dispatch_classes.insert(call, receiver_class);
        call
    }
}

/// The `T : Enum<T>` of `createSimpleEnumSerializer` and `createAnnotatedEnumSerializer`.
fn enum_type_variable() -> Ty {
    Ty::ty_param(
        "T",
        Ty::obj_args(
            "kotlin/Enum",
            &[Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")))],
        ),
    )
}

/// The `T` of `SerializationStrategy<T>` and `DeserializationStrategy<T>`.
fn strategy_type_variable() -> Ty {
    Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")))
}

/// Every runtime function [`SerializationRuntime::bind`] may select.
pub(super) fn requirements() -> Vec<RuntimeRequirement> {
    record_requirements(|runtime| SerializationRuntime::bind(runtime).map(drop))
}

/// Bind the descriptor members for a file that declares a serializable class; the file's
/// generated serializers read the selection back from its facts.
pub(super) fn record(
    ir: &mut IrFile,
    source: &crate::plugins::PluginSourceView<'_>,
    runtime: &mut dyn PluginRuntime,
    rejections: &mut Vec<crate::plugins::PluginRejection>,
) {
    let serializable = type_name(super::SERIALIZABLE_FQ);
    let Some(first) = ir.classes.iter().find(|class| {
        class
            .applied_annotations
            .applications()
            .any(|annotation| annotation.internal == serializable)
    }) else {
        return;
    };
    match SerializationRuntime::bind(runtime) {
        Ok(bound) => ir.plugin_facts.record(bound),
        Err(why) => {
            let start = crate::plugins::line_start(source.text, first.decl_line);
            rejections.push(crate::plugins::PluginRejection {
                refusal: false,
                span: crate::diag::Span::new(start, start),
                message: why,
            });
        }
    }
}

/// The identity the fixtures' `addElement` carries.
#[cfg(test)]
pub(super) const TEST_ADD_ELEMENT: crate::ir::ExternalCallableId =
    crate::ir::ExternalCallableId::from_raw(3);

#[cfg(test)]
impl SerializationRuntime {
    /// The bound target of the codec function `name`, for fixtures that look a call up by name.
    pub(super) fn codec_target(&self, name: &str) -> Option<crate::ir::ExternalCallableId> {
        self.codec
            .iter()
            .find(|function| function.name == name)
            .map(|function| function.function.target)
    }
}

/// A file's facts as the handoff would record them, for fixtures that build IR directly.
#[cfg(test)]
pub(super) fn record_for_test(ir: &mut IrFile) {
    let bound = |ret: Ty, params: Vec<Ty>, raw| BoundRuntimeFunction {
        target: crate::ir::ExternalCallableId::from_raw(raw),
        params,
        ret,
    };
    let descriptor = Ty::obj(PLUGIN_GENERATED_DESCRIPTOR);
    ir.plugin_facts.record(SerializationRuntime {
        descriptor: bound(descriptor, vec![Ty::String, Ty::Null, Ty::Int], 1),
        inline_descriptor: bound(
            Ty::obj(INLINE_CLASS_DESCRIPTOR),
            vec![Ty::String, Ty::Null],
            2,
        ),
        add_element: BoundRuntimeFunction {
            target: TEST_ADD_ELEMENT,
            params: vec![Ty::String, Ty::Boolean],
            ret: Ty::Unit,
        },
        type_parameters_serializers: bound(
            super::generated_serializer_member_shapes(Ty::obj("kotlin/Any"))[2].result,
            Vec::new(),
            8,
        ),
        serializer_descriptor: bound(Ty::obj(SERIAL_DESCRIPTOR), Vec::new(), 9),
        strategy_serialize: bound(
            Ty::Unit,
            vec![Ty::obj(ENCODER), strategy_type_variable()],
            10,
        ),
        strategy_deserialize: bound(strategy_type_variable(), vec![Ty::obj(DECODER)], 11),
        child_serializers: bound(
            super::generated_serializer_member_shapes(Ty::obj("kotlin/Any"))[2].result,
            Vec::new(),
            12,
        ),
        unknown_field: bound(Ty::obj(UNKNOWN_FIELD_EXCEPTION), vec![Ty::Int], 6),
        serialization_exception: bound(Ty::obj(SERIALIZATION_EXCEPTION), vec![Ty::String], 7),
        lazy: bound(
            Ty::obj(LAZY),
            vec![
                Ty::obj(LAZY_THREAD_SAFETY_MODE),
                Ty::fun(Vec::new(), strategy_type_variable()),
            ],
            13,
        ),
        lazy_value: bound(strategy_type_variable(), Vec::new(), 14),
        enum_simple: bound(
            Ty::obj(KSERIALIZER),
            vec![Ty::String, Ty::obj("kotlin/Array")],
            15,
        ),
        enum_annotated: bound(
            Ty::obj(KSERIALIZER),
            vec![Ty::String, Ty::obj("kotlin/Array")],
            16,
        ),
        codec: codec_signatures()
            .into_iter()
            .enumerate()
            .map(|(index, (owner, name, params, ret))| CodecFunction {
                owner,
                name,
                function: bound(ret, params, 100 + index as u32),
            })
            .collect(),
        missing_field: bound(Ty::Unit, vec![Ty::Int, Ty::Int, Ty::Null], 4),
        array_missing_field: bound(
            Ty::Unit,
            vec![
                Ty::obj("kotlin/IntArray"),
                Ty::obj("kotlin/IntArray"),
                Ty::Null,
            ],
            5,
        ),
    });
}

#[cfg(test)]
mod lazy_requirement_tests {
    use super::*;

    #[test]
    fn the_cache_reads_through_the_kotlin_lazy_declarations() {
        let required = requirements();
        assert_eq!(
            required
                .iter()
                .filter(|requirement| requirement.name == "lazy" || requirement.name == "value")
                .map(|requirement| (requirement.declaration, requirement.name))
                .collect::<Vec<_>>(),
            vec![
                (RuntimeDeclaration::Package(type_name("kotlin")), "lazy"),
                (RuntimeDeclaration::MemberGetter(type_name(LAZY)), "value"),
            ]
        );
    }

    #[test]
    fn an_enum_serializer_is_built_by_the_runtimes_factory_declarations() {
        let factories = requirements()
            .iter()
            .filter(|requirement| requirement.name.ends_with("EnumSerializer"))
            .map(|requirement| {
                (
                    requirement.declaration,
                    requirement.name,
                    requirement.params.len(),
                )
            })
            .collect::<Vec<_>>();
        let package = RuntimeDeclaration::Package(type_name(INTERNAL_PACKAGE));
        assert_eq!(
            factories,
            vec![
                (package, "createSimpleEnumSerializer", 2),
                (package, "createAnnotatedEnumSerializer", 5),
            ]
        );
    }
}
