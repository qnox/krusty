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
use crate::types::{type_name, Ty, TypeName};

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
    /// `SerializationStrategy.descriptor`'s getter, which `KSerializer.descriptor` overrides.
    pub(super) serialization_strategy_descriptor: BoundRuntimeFunction,
    /// `DeserializationStrategy.descriptor`'s getter, which `KSerializer.descriptor` overrides.
    pub(super) deserialization_strategy_descriptor: BoundRuntimeFunction,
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
    /// `kotlin.lazy(mode, initializer)`, which builds each cached child serializer.
    pub(super) lazy: BoundRuntimeFunction,
    /// The getter of the `KSerializer<T>.nullable` extension property.
    pub(super) nullable_serializer: BoundRuntimeFunction,
    /// `createSimpleEnumSerializer(serialName, values)`.
    pub(super) enum_simple: BoundRuntimeFunction,
    /// `createAnnotatedEnumSerializer(serialName, values, names, entryAnnotations,
    /// classAnnotations)`.
    pub(super) enum_annotated: BoundRuntimeFunction,
    /// `Lazy.value`'s getter.
    pub(super) lazy_value: BoundRuntimeFunction,
    /// The encoder and decoder members the generated `serialize` and `deserialize` call, by the
    /// interface that declares each and its name.
    codec: Vec<CodecFunction>,
    /// The constructors of the runtime serializers a file constructs over its element serializers.
    standard_constructors: Vec<StandardConstructor>,
    /// The stdlib comparisons `write$Self` makes between an array element and its default.
    content_equals: Vec<ContentEquals>,
}

/// One bound runtime serializer constructor.
#[derive(Clone, Debug)]
struct StandardConstructor {
    class: TypeName,
    /// The constructor's own parameter count, which selects among a class's constructors.
    operands: usize,
    function: BoundRuntimeFunction,
}

/// One bound `Encoder`, `CompositeEncoder`, `Decoder` or `CompositeDecoder` member.
#[derive(Clone, Debug)]
struct CodecFunction {
    owner: &'static str,
    name: &'static str,
    function: BoundRuntimeFunction,
}

const BUILTINS_PACKAGE: &str = "kotlinx/serialization/builtins";
const COLLECTIONS_PACKAGE: &str = "kotlin/collections";

/// The array classifiers whose values compare by content, apart from `Array<T>` itself.
const SPECIALIZED_ARRAYS: [&str; 12] = [
    "kotlin/ByteArray",
    "kotlin/ShortArray",
    "kotlin/IntArray",
    "kotlin/LongArray",
    "kotlin/FloatArray",
    "kotlin/DoubleArray",
    "kotlin/BooleanArray",
    "kotlin/CharArray",
    "kotlin/UByteArray",
    "kotlin/UShortArray",
    "kotlin/UIntArray",
    "kotlin/ULongArray",
];

/// The stdlib equality of one array classifier's contents.
#[derive(Clone, Debug)]
struct ContentEquals {
    array: TypeName,
    function: BoundRuntimeFunction,
}

/// `Array<T>?.contentDeepEquals(other)` and `<Primitive>Array?.contentEquals(other)`.
fn content_equals_signatures() -> Vec<(&'static str, &'static str, Ty)> {
    let element = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
    let reference = Ty::obj_args("kotlin/Array", &[Ty::out_projection(element)]);
    std::iter::once(("kotlin/Array", "contentDeepEquals", reference))
        .chain(
            SPECIALIZED_ARRAYS
                .into_iter()
                .map(|array| (array, "contentEquals", Ty::obj(array))),
        )
        .map(|(array, name, operand)| (array, name, Ty::nullable(operand)))
        .collect()
}

/// `KSerializer<T>` of `val <T : Any> KSerializer<T>.nullable`.
fn nullable_receiver() -> Ty {
    Ty::obj_args(KSERIALIZER, &[Ty::ty_param("T", Ty::obj("kotlin/Any"))])
}

/// `KSerializer<T?>`, the result of that property.
fn nullable_result() -> Ty {
    Ty::obj_args(
        KSERIALIZER,
        &[Ty::nullable(Ty::ty_param("T", Ty::obj("kotlin/Any")))],
    )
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

pub(super) const REFERENCE_ARRAY_SERIALIZER: &str =
    "kotlinx/serialization/internal/ReferenceArraySerializer";
pub(super) const OBJECT_SERIALIZER: &str = "kotlinx/serialization/internal/ObjectSerializer";
pub(super) const POLYMORPHIC_SERIALIZER: &str = "kotlinx/serialization/PolymorphicSerializer";
pub(super) const SEALED_CLASS_SERIALIZER: &str = "kotlinx/serialization/SealedClassSerializer";

pub(super) const CONTEXTUAL_SERIALIZER: &str = "kotlinx/serialization/ContextualSerializer";

/// The runtime serializers constructed over the serializers of a type's arguments, with how many
/// `KSerializer` operands each constructor takes.
const STANDARD_SERIALIZER_CONSTRUCTORS: [(&str, usize); 6] = [
    ("kotlinx/serialization/internal/ArrayListSerializer", 1),
    ("kotlinx/serialization/internal/LinkedHashSetSerializer", 1),
    ("kotlinx/serialization/internal/LinkedHashMapSerializer", 2),
    ("kotlinx/serialization/internal/PairSerializer", 2),
    ("kotlinx/serialization/internal/TripleSerializer", 3),
    ("kotlinx/serialization/internal/MapEntrySerializer", 2),
];

/// The constructor requirements for every runtime serializer a file may construct.
fn standard_constructor_signatures() -> Vec<(&'static str, Vec<Ty>)> {
    let any = Ty::nullable(Ty::obj("kotlin/Any"));
    let serializer_of = |name: &str| Ty::obj_args(KSERIALIZER, &[Ty::ty_param(name, any)]);
    let mut signatures: Vec<_> = STANDARD_SERIALIZER_CONSTRUCTORS
        .into_iter()
        .map(|(class, arity)| {
            let operands = ["A", "B", "C"][..arity]
                .iter()
                .map(|name| serializer_of(name))
                .collect();
            (class, operands)
        })
        .collect();
    // `ReferenceArraySerializer<T : Any, E : T?>(KClass<T>, KSerializer<E>)`.
    let element_class = Ty::ty_param("T", Ty::obj("kotlin/Any"));
    let element = Ty::ty_param("E", Ty::nullable(element_class));
    signatures.push((
        REFERENCE_ARRAY_SERIALIZER,
        vec![
            Ty::obj_args("kotlin/reflect/KClass", &[element_class]),
            Ty::obj_args(KSERIALIZER, &[element]),
        ],
    ));
    // `ContextualSerializer<T : Any>(KClass<T>)` and
    // `ContextualSerializer<T : Any>(KClass<T>, KSerializer<T>?, Array<KSerializer<*>>)`.
    let contextual_class = Ty::ty_param("T", Ty::obj("kotlin/Any"));
    let class_of = || Ty::obj_args("kotlin/reflect/KClass", &[contextual_class]);
    let star = Ty::star_projection(Ty::nullable(Ty::obj("kotlin/Any")));
    signatures.push((CONTEXTUAL_SERIALIZER, vec![class_of()]));
    signatures.push((
        CONTEXTUAL_SERIALIZER,
        vec![
            class_of(),
            Ty::nullable(Ty::obj_args(KSERIALIZER, &[contextual_class])),
            Ty::obj_args("kotlin/Array", &[Ty::obj_args(KSERIALIZER, &[star])]),
        ],
    ));
    // `PolymorphicSerializer<T : Any>(KClass<T>, Array<Annotation>)`, the constructor the plugin
    // calls with the class's serial-info annotations.
    let base_class = Ty::ty_param("T", Ty::obj("kotlin/Any"));
    signatures.push((
        POLYMORPHIC_SERIALIZER,
        vec![
            Ty::obj_args("kotlin/reflect/KClass", &[base_class]),
            Ty::obj_args("kotlin/Array", &[Ty::obj("kotlin/Annotation")]),
        ],
    ));
    // The constructors that also take the class's serial-info annotations: `ObjectSerializer<T :
    // Any>(String, T, Array<Annotation>)` and `SealedClassSerializer<T : Any>(String, KClass<T>,
    // Array<KClass<out T>>, Array<KSerializer<out T>>, Array<Annotation>)`.
    let base = Ty::ty_param("T", Ty::obj("kotlin/Any"));
    let base_class = Ty::obj_args("kotlin/reflect/KClass", &[base]);
    let annotations = Ty::obj_args("kotlin/Array", &[Ty::obj("kotlin/Annotation")]);
    signatures.push((OBJECT_SERIALIZER, vec![Ty::String, base, annotations]));
    signatures.push((
        SEALED_CLASS_SERIALIZER,
        vec![
            Ty::String,
            base_class,
            Ty::obj_args(
                "kotlin/Array",
                &[Ty::obj_args(
                    "kotlin/reflect/KClass",
                    &[Ty::out_projection(base)],
                )],
            ),
            Ty::obj_args(
                "kotlin/Array",
                &[Ty::obj_args(KSERIALIZER, &[Ty::out_projection(base)])],
            ),
            annotations,
        ],
    ));
    signatures
}

/// The primitives `encode<T>Element` and `decode<T>Element` take and return directly, with the
/// two member names.
fn element_primitives() -> [(&'static str, &'static str, Ty); 9] {
    [
        ("encodeByteElement", "decodeByteElement", Ty::Byte),
        ("encodeShortElement", "decodeShortElement", Ty::Short),
        ("encodeCharElement", "decodeCharElement", Ty::Char),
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
    let element = strategy_type_variable();
    let bounded = Ty::ty_param("T", Ty::obj("kotlin/Any"));
    let strategy = |name: &str, argument: Ty| Ty::obj_args(name, &[argument]);
    signatures.extend([
        (
            COMPOSITE_ENCODER,
            "encodeSerializableElement",
            vec![
                descriptor(),
                Ty::Int,
                strategy(SERIALIZATION_STRATEGY, element),
                element,
            ],
            Ty::Unit,
        ),
        (
            COMPOSITE_ENCODER,
            "encodeNullableSerializableElement",
            vec![
                descriptor(),
                Ty::Int,
                strategy(SERIALIZATION_STRATEGY, bounded),
                Ty::nullable(bounded),
            ],
            Ty::Unit,
        ),
        (
            COMPOSITE_DECODER,
            "decodeSerializableElement",
            vec![
                descriptor(),
                Ty::Int,
                strategy(DESERIALIZATION_STRATEGY, element),
                Ty::nullable(element),
            ],
            element,
        ),
        (
            COMPOSITE_DECODER,
            "decodeNullableSerializableElement",
            vec![
                descriptor(),
                Ty::Int,
                strategy(DESERIALIZATION_STRATEGY, Ty::nullable(bounded)),
                Ty::nullable(bounded),
            ],
            Ty::nullable(bounded),
        ),
    ]);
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
            serialization_strategy_descriptor: runtime.function(&RuntimeFunction {
                declaration: RuntimeDeclaration::MemberGetter(type_name(SERIALIZATION_STRATEGY)),
                name: "descriptor",
                params: Vec::new(),
                ret: Ty::obj(SERIAL_DESCRIPTOR),
                appended: Vec::new(),
            })?,
            deserialization_strategy_descriptor: runtime.function(&RuntimeFunction {
                declaration: RuntimeDeclaration::MemberGetter(type_name(DESERIALIZATION_STRATEGY)),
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
            nullable_serializer: runtime.function(&RuntimeFunction {
                declaration: RuntimeDeclaration::PackageExtensionGetter(type_name(
                    BUILTINS_PACKAGE,
                )),
                name: "nullable",
                params: vec![nullable_receiver()],
                ret: nullable_result(),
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
            content_equals: content_equals_signatures()
                .into_iter()
                .map(|(array, name, operand)| {
                    Ok(ContentEquals {
                        array: type_name(array),
                        function: runtime.function(&RuntimeFunction {
                            declaration: RuntimeDeclaration::PackageExtension(type_name(
                                COLLECTIONS_PACKAGE,
                            )),
                            name,
                            params: vec![operand, operand],
                            ret: Ty::Boolean,
                            appended: Vec::new(),
                        })?,
                    })
                })
                .collect::<Result<_, String>>()?,
            standard_constructors: standard_constructor_signatures()
                .into_iter()
                .map(|(class, params)| {
                    let class = type_name(class);
                    Ok(StandardConstructor {
                        class,
                        operands: params.len(),
                        function: runtime.function(&RuntimeFunction {
                            declaration: RuntimeDeclaration::Constructor(class),
                            name: CONSTRUCTOR_NAME,
                            params,
                            ret: Ty::obj_name(class),
                            appended: Vec::new(),
                        })?,
                    })
                })
                .collect::<Result<_, String>>()?,
        })
    }

    /// The bound constructor of the runtime serializer `class` taking `operands` parameters.
    pub(super) fn standard_constructor(
        &self,
        class: TypeName,
        operands: usize,
    ) -> &BoundRuntimeFunction {
        self.standard_constructors
            .iter()
            .find(|constructor| constructor.class == class && constructor.operands == operands)
            .map(|constructor| &constructor.function)
            .unwrap_or_else(|| {
                panic!(
                    "`{class}` has no bound runtime serializer constructor of {operands} operands"
                )
            })
    }

    /// Whether values of `ty` are compared by content, which every array is.
    pub(super) fn compares_by_content(ir: &IrFile, ty: Ty) -> bool {
        Self::content_comparison(ir, ty).is_some()
    }

    fn content_comparison(ir: &IrFile, ty: Ty) -> Option<BoundRuntimeFunction> {
        if ir.reproduces_array_default_compared_by_reference() {
            return None;
        }
        let array = ty.non_null().kotlin_class_internal()?;
        Self::of(ir)
            .content_equals
            .iter()
            .find(|comparison| comparison.array == array)
            .map(|comparison| comparison.function.clone())
    }

    /// The call that compares two values of `ty` by content, when `ty` is an array: kotlinc
    /// omits an array element whose contents equal the default's.
    pub(super) fn content_equals(
        ir: &mut IrFile,
        ty: Ty,
        value: ExprId,
        default: ExprId,
    ) -> Option<ExprId> {
        let function = Self::content_comparison(ir, ty)?;
        let mut params = function.params.clone();
        params.remove(function.extension_receiver_position.unwrap_or(0) as usize);
        let call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::External {
                delegated_forwarder: None,
                target: function.target,
                default_provider: None,
                params,
                ret: function.ret,
                substitutions: Vec::new(),
                defaults: Vec::new(),
                extension_receiver_parameter: None,
                operator: None,
            }),
            dispatch_receiver: Some(value),
            args: vec![default],
        });
        ir.set_logical_type(call, function.ret);
        if let [element] = ty.non_null().type_args() {
            let element = element.projection_inner().unwrap_or(*element);
            Self::with_type_arguments(ir, call, &function, &[element]);
        }
        Some(call)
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
                delegated_forwarder: None,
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

    /// Pass the checked type arguments `arguments` to `call`, a call of a generic bound
    /// declaration, in the declaration's own formal order.
    pub(super) fn with_type_arguments(
        ir: &mut IrFile,
        call: ExprId,
        function: &BoundRuntimeFunction,
        arguments: &[Ty],
    ) -> ExprId {
        let IrExpr::Call { callee, .. } = &mut ir.exprs[call as usize] else {
            unreachable!("a generic runtime call is a call")
        };
        let Callee::External {
            target,
            params,
            ret,
            substitutions,
            ..
        } = &mut **callee
        else {
            unreachable!("a bound runtime call has an external callee")
        };
        let target = *target;
        // The checked call carries the declaration's signature at the type arguments it passes,
        // each bound to the declaration's type parameter at its position.
        let bindings: crate::fx_hash::HashMap<String, Ty> = function
            .type_parameters
            .iter()
            .zip(arguments)
            .map(|(formal, &value)| (formal.as_str().to_owned(), value))
            .collect();
        let declared_params: Box<[Ty]> = params.as_slice().into();
        let declared_ret = *ret;
        let instantiate = |ty: Ty| crate::types::ty_subst_applied_arguments(ty, &bindings);
        for parameter in params.iter_mut() {
            *parameter = instantiate(*parameter);
        }
        *ret = instantiate(*ret);
        let result = *ret;
        *substitutions = arguments
            .iter()
            .enumerate()
            .map(|(ordinal, &value)| {
                crate::ir::IrCheckedSubstitution::dependency_argument(target, ordinal as u32, value)
            })
            .collect();
        ir.set_logical_type(call, result);
        // The declaration's own, uninstantiated signature is what a target passes and returns: a
        // value-class argument stays boxed in a type-variable slot and its result is unboxed
        // only after the call.
        ir.call_declared_params.insert(call, declared_params);
        if !declared_ret.is_nullable() {
            ir.call_declared_ret.insert(call, declared_ret);
        }
        call
    }

    /// A call of the bound extension `function` on `receiver`, which is the declaration's first
    /// parameter, carried as the call's receiver like a checked call of an extension.
    pub(super) fn extension_call(
        ir: &mut IrFile,
        function: &BoundRuntimeFunction,
        receiver: ExprId,
    ) -> ExprId {
        let call = Self::call(ir, function, Some(receiver), Vec::new());
        let IrExpr::Call { callee, .. } = &mut ir.exprs[call as usize] else {
            unreachable!("`call` builds a call")
        };
        let Callee::External { params, .. } = &mut **callee else {
            unreachable!("`call` builds an external callee")
        };
        // A checked source call of an extension carries its receiver as the dispatch receiver and
        // lists the parameters after it.
        params.remove(0);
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
    let declares_serializable = ir.classes.iter().find(|class| {
        class
            .applied_annotations
            .applications()
            .any(|annotation| annotation.internal == serializable)
    });
    match (SerializationRuntime::bind(runtime), declares_serializable) {
        (Ok(bound), _) => ir.plugin_facts.record(bound),
        (Err(why), Some(first)) => {
            let start = crate::plugins::line_start(source.text, first.decl_line);
            rejections.push(crate::plugins::PluginRejection {
                refusal: false,
                span: crate::diag::Span::new(start, start),
                message: why,
            });
        }
        // A file that declares no serializable class generates no serializer of its own. When the
        // runtime is absent it cannot call it either, so there is nothing to refuse.
        (Err(_), None) => {}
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
        type_parameters: Vec::new(),
        params,
        ret,
        extension_receiver_position: None,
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
            type_parameters: Vec::new(),
            params: vec![Ty::String, Ty::Boolean],
            ret: Ty::Unit,
            extension_receiver_position: None,
        },
        type_parameters_serializers: bound(
            super::generated_serializer_member_shapes(Ty::obj("kotlin/Any"))[2].result,
            Vec::new(),
            8,
        ),
        serializer_descriptor: bound(Ty::obj(SERIAL_DESCRIPTOR), Vec::new(), 9),
        serialization_strategy_descriptor: bound(Ty::obj(SERIAL_DESCRIPTOR), Vec::new(), 40),
        deserialization_strategy_descriptor: bound(Ty::obj(SERIAL_DESCRIPTOR), Vec::new(), 41),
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
            Ty::obj_args(LAZY, &[strategy_type_variable()]),
            vec![
                Ty::obj(LAZY_THREAD_SAFETY_MODE),
                Ty::fun(Vec::new(), strategy_type_variable()),
            ],
            13,
        ),
        lazy_value: bound(strategy_type_variable(), Vec::new(), 14),
        nullable_serializer: bound(nullable_result(), vec![nullable_receiver()], 15),
        enum_simple: bound(
            Ty::obj(KSERIALIZER),
            vec![Ty::String, Ty::obj("kotlin/Array")],
            16,
        ),
        enum_annotated: bound(
            Ty::obj(KSERIALIZER),
            vec![Ty::String, Ty::obj("kotlin/Array")],
            17,
        ),
        content_equals: Vec::new(),
        codec: codec_signatures()
            .into_iter()
            .enumerate()
            .map(|(index, (owner, name, params, ret))| CodecFunction {
                owner,
                name,
                function: bound(ret, params, 100 + index as u32),
            })
            .collect(),
        standard_constructors: standard_constructor_signatures()
            .into_iter()
            .enumerate()
            .map(|(index, (class, params))| StandardConstructor {
                class: type_name(class),
                operands: params.len(),
                function: bound(Ty::obj(class), params, 200 + index as u32),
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
mod enum_factory_requirement_tests {
    use super::*;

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
