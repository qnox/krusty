//! Build the `@kotlin.Metadata` `d1` protobuf payload + `d2` string table for a file facade with
//! top-level functions. Schema/field numbers per `core/metadata/src/metadata.proto`; builtin type
//! names use `predefinedIndex` into `JvmNameResolverBase.PREDEFINED_STRINGS` (see METADATA_NOTES.md).

use super::class_builder::AnnotationSite;
use super::version_requirements::{
    needs_definitely_non_null_type, needs_inline_parameter_null_check,
    spelling_contains_definitely_non_null_type, VersionRequirementTable,
    INLINE_PARAMETER_NULL_CHECK, NESTED_TYPE_ALIAS,
};
use crate::kotlin_version::{Quirk, ReferenceProfile};
use crate::metadata::local_properties::{
    local_property_pb, LocalPropertyMeta, LOCAL_VARIABLE_FIELD,
};
use crate::metadata::type_encoder::{
    declared_nullability_of_recorded, encode_declared_type, encode_metadata_type_parameter,
    encode_type, encode_type_parameter, ty_contains_definitely_non_null, DeclaredNullability,
    MetadataTypeLookups, MetadataTypeParameter, StringTable, TypeParameterRef, TypeParameters,
};
use crate::metadata::{property_flags, protobuf::Pb};
use crate::types::Ty;

#[cfg(test)]
mod constant_values_tests;

/// One top-level function to describe in the package metadata.
pub struct FnMeta {
    pub name: String,
    pub params: Vec<(String, Ty)>,
    pub ret: Ty,
    /// Position of the declaration in the FILE (see [`PropMeta::decl_order`]).
    pub decl_order: usize,
    /// The function's annotations: the `HAS_ANNOTATIONS` flag and the BINARY/RUNTIME-retained
    /// `Function.annotation` (field 12) records with their frontend-checked element values.
    pub annotations: crate::metadata::MetadataAnnotations,
    /// Extension-receiver type (`Function.receiver_type` = 5), `Some` for an extension function. Recorded
    /// SEPARATELY from `params` (the LOGICAL value params, receiver excluded), so a reader recovers the
    /// extension's true source arity — `fun T.f(a)` is one value param, not two. `None` for a plain fn.
    pub receiver: Option<Ty>,
    /// What each parameter declared (parallel to `params`; a short/empty vec declares nothing for
    /// the rest). `DECLARES_DEFAULT_VALUE` lets a cross-module caller OMIT a defaulted argument (the
    /// reader's `metadata_param_defaults` recovers it).
    pub param_modifiers: Vec<crate::metadata::DeclaredValueParameter>,
    /// `suspend fun` — sets `Function.flags` `IS_SUSPEND` (bit 13). Its `params`/`ret` are the LOGICAL
    /// signature (no `Continuation`, the source return), exactly as kotlinc records in `@Metadata`.
    pub suspend: bool,
    /// The PHYSICAL JVM method descriptor (`(…,Lkotlin/coroutines/Continuation;)Ljava/lang/Object;` for
    /// a suspend fn) recorded as the `JvmMethodSignature` extension, so a kotlinc reader maps the
    /// metadata function to its bytecode method. `None` omits the extension.
    pub jvm_desc: Option<String>,
    /// The PHYSICAL JVM method NAME (`JvmMethodSignature.name`, f1) when it differs from the Kotlin
    /// one — a value-class-parametered function's mangled `taggedOnly-rnqsQGE`. `None` ⇒ omitted
    /// (the name defaults to the function's), kotlinc's usual shape.
    pub jvm_name: Option<String>,
    /// `inline fun` — sets `Function.flags` `IS_INLINE` (bit 10) so a reader resolves the function
    /// as inline (splice candidate), not a plain callable.
    pub inline: bool,
    /// The checker's fact that a value parameter (context parameters excluded) or the extension
    /// receiver has a function type.
    pub has_function_typed_parameter: bool,
    /// `operator fun` — sets `Function.flags` `IS_OPERATOR` (bit 8). The declaration flag exists only
    /// in metadata; omitting it makes a consuming Kotlin module reject indexed/call conventions even
    /// though the facade's JVM method is present.
    pub operator: bool,
    /// `infix fun` — sets `Function.flags` `IS_INFIX` (bit 9). Same metadata-only story as
    /// `operator`: without it a consumer rejects the `a then b` call form.
    pub infix: bool,
    /// `tailrec fun` — sets `Function.flags` `IS_TAILREC` (bit 11).
    pub tailrec: bool,
    /// Whether a caller must use the result (`Function.flags` bits 16-17), as kotlinc records the
    /// status its checker resolved for the declaration.
    pub return_value_status: crate::types::ReturnValueStatus,
    /// Companion-associated (`companion fun C.name`) — sets `Function.flags` bit 18.
    pub companion: bool,
    /// Declared type parameters in order `(name, reified)` — emitted as the `Function.type_parameter`
    /// table (field 4); their indices are the `Type.type_parameter` ids used by generic
    /// receiver/parameter/return types and `is`-conclusions in the contract.
    pub type_params: Vec<(String, bool)>,
    /// Semantic identities parallel to `type_params`.
    pub semantic_type_params: Vec<String>,
    /// Declared upper bounds, parallel to `type_params`.
    pub type_param_bounds: Vec<Vec<Ty>>,
    /// The function's decoded contract, emitted as `Function.contract` (field 32) so a separate
    /// compilation applies its effects at call sites. `None` when the function declares none.
    pub contract: Option<std::sync::Arc<crate::contracts::Contract>>,
    /// Number of LEADING entries in `params` that are context parameters (`context(a: A) fun f()`).
    /// kotlinc lowers them to leading value parameters; in metadata they ride
    /// `Function.context_parameter` (field 13) so a caller fills them implicitly from the
    /// enclosing context instead of positionally.
    pub context_count: usize,
    /// Exact source role of each leading context entry in `params`.
    pub context_parameter_kinds: Vec<crate::types::ContextParameterKind>,
    /// Index into `params` of a `vararg` parameter. Emits `ValueParameter.vararg_element_type`
    /// (field 4) carrying the ELEMENT type next to the declared array type — the only place
    /// vararg-ness survives (`ACC_VARARGS` is not part of `@Metadata`), so a reader admits
    /// element-form and spread arguments instead of demanding one literal array.
    pub vararg_index: Option<usize>,
    /// Declaration visibility — `Function.flags` visibility bits (INTERNAL=0, PRIVATE=1,
    /// PUBLIC=3); an `internal fun`'s flags word differs from the omitted public-final default (6),
    /// so it is written explicitly and a consuming module enforces the boundary.
    pub visibility: crate::types::Visibility,
    /// How SOURCE spelled each declared type above. A `typealias` named in the return type, a
    /// parameter, the receiver, or a type-parameter bound is recorded as `Type.abbreviated_type`
    /// (field 13) next to its expanded classifier — `Ty` is expanded and cannot carry it. Default
    /// (everything empty) for a declaration that names no alias, which is nearly all of them.
    pub spellings: crate::spelling::DeclaredSpellings,
    /// User annotations on each value parameter (`fun f(@Mark a: Int)`), parallel to `params`. A short
    /// or empty vec leaves the remaining parameters unannotated.
    pub param_annotations: Vec<crate::metadata::MetadataAnnotations>,
    /// Kotlin type-use inference policy, parallel to `params`.
    pub no_infer_params: Vec<bool>,
}

#[cfg(test)]
impl FnMeta {
    /// A plain top-level function: every field at the value a declaration that states nothing extra
    /// carries. The byte fixtures below build on this with `..FnMeta::plain(..)` and name only the
    /// fields their case is about, so a field added to `FnMeta` no longer breaks a fixture that does
    /// not use it.
    pub(crate) fn plain(name: &str, params: Vec<(String, Ty)>, ret: Ty) -> Self {
        Self {
            name: name.into(),
            params,
            ret,
            decl_order: 0,
            annotations: Default::default(),
            receiver: None,
            param_modifiers: Vec::new(),
            suspend: false,
            jvm_desc: None,
            jvm_name: None,
            inline: false,
            has_function_typed_parameter: false,
            operator: false,
            infix: false,
            tailrec: false,
            return_value_status: crate::types::ReturnValueStatus::Unspecified,
            companion: false,
            type_params: Vec::new(),
            semantic_type_params: Vec::new(),
            type_param_bounds: Vec::new(),
            contract: None,
            context_count: 0,
            context_parameter_kinds: Vec::new(),
            vararg_index: None,
            visibility: crate::types::Visibility::Public,
            spellings: crate::spelling::DeclaredSpellings::default(),
            param_annotations: Vec::new(),
            no_infer_params: Vec::new(),
        }
    }
}

/// A `Type` message for `t`, resolving type-parameter NAMES to their `Function.type_parameter`
/// table ids via `tps`. Handles generic class arguments (`Type.argument` = 2), nullability
/// (`Type.nullable` = 3), class types (`Type.class_name` = 6), and type parameters
/// (`Type.type_parameter` = 7).
fn type_pb_generic(st: &mut StringTable<'_>, t: Ty, tps: &TypeParameters) -> Pb {
    encode_type(st, t, tps).unwrap_or_else(|error| panic!("invalid emitted metadata type: {error}"))
}

/// [`type_pb_generic`] for a DECLARED type, carrying how source spelled it so a `typealias`
/// becomes `Type.abbreviated_type` (field 13).
fn type_pb_declared(
    st: &mut StringTable<'_>,
    t: Ty,
    spelled: &crate::spelling::Spelled,
    tps: &TypeParameters,
) -> Pb {
    encode_declared_type(st, t, spelled, tps)
        .unwrap_or_else(|error| panic!("invalid emitted metadata type: {error}"))
}

/// The containing declaration's `TypeTable` (`Package.type_table` / `Class.type_table` = 30). kotlinc
/// writes a contract's `is` type here and refers to it by index (`Expression.is_instance_type_id`)
/// instead of inlining it; an equal type is written once.
#[derive(Default)]
pub(crate) struct ContractTypeTable {
    types: Vec<Pb>,
}

impl ContractTypeTable {
    fn id(&mut self, ty: Pb) -> u64 {
        let index = match self
            .types
            .iter()
            .position(|known| known.as_bytes() == ty.as_bytes())
        {
            Some(index) => index,
            None => {
                self.types.push(ty);
                self.types.len() - 1
            }
        };
        index as u64
    }

    /// The `TypeTable` message (`repeated Type type` = 1), or `None` when no contract needed it.
    pub(crate) fn encode(&self) -> Option<Pb> {
        (!self.types.is_empty()).then(|| {
            let mut table = Pb::new();
            for ty in &self.types {
                table.repeated_message(1, ty);
            }
            table
        })
    }
}

/// Serialize a decoded contract as a `Contract` message (`repeated Effect effect` = 1), the exact
/// mirror of the reader in `src/jvm/metadata.rs`. `tps` maps the function's type-parameter names
/// to their table ids (for an `is R` conclusion).
pub(crate) fn contract_pb(
    st: &mut StringTable<'_>,
    types: &mut ContractTypeTable,
    contract: &crate::contracts::Contract,
    tps: &TypeParameters,
) -> Pb {
    let mut p = Pb::new();
    for e in &contract.effects {
        p.repeated_message(1, &effect_pb(st, types, e, tps));
    }
    p
}

fn effect_pb(
    st: &mut StringTable<'_>,
    types: &mut ContractTypeTable,
    e: &crate::contracts::Effect,
    tps: &TypeParameters,
) -> Pb {
    use crate::contracts::Effect;
    let mut p = Pb::new();
    match e {
        Effect::CallsInPlace { param, kind } => {
            p.field_varint(1, 1); // Effect.effect_type = CALLS
            let arg = expression_param_ref_pb(*param);
            p.repeated_message(2, &arg); // Effect.effect_constructor_argument
                                         // `Unknown` has no wire form — emit OMITS the kind.
            if let Some(k) = kind.to_wire() {
                p.field_varint(4, k); // Effect.kind
            }
        }
        Effect::Returns(rv) => write_returns_effect(&mut p, st, types, rv, None, tps),
        Effect::ConditionalReturns {
            returns,
            conclusion,
        } => write_returns_effect(&mut p, st, types, returns, Some(conclusion), tps),
        // kotlinc writes no effect type for `<condition> holdsIn lambda`.
        Effect::HoldsIn { condition, lambda } => {
            p.repeated_message(2, &expression_param_ref_pb(*lambda)); // Effect.effect_constructor_argument
            let cb = condition_pb(st, types, condition, tps);
            p.field_message(3, &cb); // Effect.conclusion_of_conditional_effect
            p.field_varint(5, 2); // Effect.condition_kind = HOLDSIN_CONDITION
        }
        Effect::ReturnsResultOf { lambda } => {
            p.field_varint(1, 3); // Effect.effect_type = RETURNS_RESULT_OF
            p.repeated_message(2, &expression_param_ref_pb(*lambda)); // Effect.effect_constructor_argument
        }
        Effect::ReturnsParameter { param } => {
            p.field_varint(1, 4); // Effect.effect_type = RETURNS_PARAMETER
            p.repeated_message(2, &expression_param_ref_pb(*param)); // Effect.effect_constructor_argument
        }
    }
    p
}

fn write_returns_effect(
    p: &mut Pb,
    st: &mut StringTable<'_>,
    types: &mut ContractTypeTable,
    rv: &crate::contracts::ReturnsValue,
    conclusion: Option<&crate::contracts::Condition>,
    tps: &TypeParameters,
) {
    use crate::contracts::ReturnsValue;
    match rv {
        ReturnsValue::NotNull => {
            p.field_varint(1, 2); // Effect.effect_type = RETURNS_NOT_NULL
        }
        rv => {
            p.field_varint(1, 0); // Effect.effect_type = RETURNS_CONSTANT
            let constant = match rv {
                ReturnsValue::Bool(b) => Some(if *b { 0 } else { 1 }),
                ReturnsValue::Null => Some(2),
                _ => None,
            };
            if let Some(cv) = constant {
                let mut arg = Pb::new();
                arg.field_varint(3, cv); // Expression.constant_value
                p.repeated_message(2, &arg);
            }
        }
    }
    if let Some(c) = conclusion {
        let cb = condition_pb(st, types, c, tps);
        p.field_message(3, &cb); // Effect.conclusion_of_conditional_effect
    }
}

/// An `Expression` naming a parameter: `value_parameter_reference` (the wire convention lives
/// on [`crate::contracts::ParamRef`]).
fn expression_param_ref_pb(param: crate::contracts::ParamRef) -> Pb {
    let mut p = Pb::new();
    p.field_varint(2, param.to_wire());
    p
}

fn condition_pb(
    st: &mut StringTable<'_>,
    types: &mut ContractTypeTable,
    c: &crate::contracts::Condition,
    tps: &TypeParameters,
) -> Pb {
    condition_expression(st, types, c, tps).pb
}

/// One `Expression` message being built, with which repeated operand fields it already carries.
struct ConditionExpression {
    pb: Pb,
    has_and: bool,
    has_or: bool,
}

/// kotlinc's `ContractSerializer`: a conjunction reuses its left operand's message and appends the
/// right operand as an `and_argument` (field 6), a disjunction likewise with `or_argument` (field
/// 7). The left message is nested as the first argument instead only when it already carries the
/// other connective's arguments, which would otherwise change its meaning.
fn condition_expression(
    st: &mut StringTable<'_>,
    types: &mut ContractTypeTable,
    c: &crate::contracts::Condition,
    tps: &TypeParameters,
) -> ConditionExpression {
    use crate::contracts::{Condition, ConditionType};
    let mut p = Pb::new();
    match c {
        Condition::IsNull { param, negated } => {
            p.field_varint(1, 2 | u64::from(*negated)); // flags: null-check predicate | negated
            p.field_varint(2, param.to_wire());
        }
        Condition::IsType { param, ty, negated } => {
            if *negated {
                p.field_varint(1, 1);
            }
            p.field_varint(2, param.to_wire());
            let ConditionType::Metadata(ty) = ty else {
                panic!("unresolved source type reached metadata contract emission");
            };
            let it = type_pb_generic(st, *ty, tps);
            // A KLIB has one type table per container, which the contract shares.
            let id = st.type_id(&it).map_or_else(|| types.id(it), u64::from);
            p.field_varint(5, id); // Expression.is_instance_type_id
        }
        Condition::BoolParam { param, negated } => {
            if *negated {
                p.field_varint(1, 1); // flags: negated
            }
            p.field_varint(2, param.to_wire());
        }
        Condition::Const(b) => {
            p.field_varint(3, if *b { 0 } else { 1 }); // Expression.constant_value TRUE/FALSE
        }
        Condition::And(left, right) | Condition::Or(left, right) => {
            let and = matches!(c, Condition::And(..));
            let left = condition_expression(st, types, left, tps);
            let mut combined = if (and && left.has_or) || (!and && left.has_and) {
                let mut nested = Pb::new();
                nested.repeated_message(if and { 6 } else { 7 }, &left.pb);
                ConditionExpression {
                    pb: nested,
                    has_and: and,
                    has_or: !and,
                }
            } else {
                left
            };
            let right = condition_expression(st, types, right, tps);
            combined
                .pb
                .repeated_message(if and { 6 } else { 7 }, &right.pb);
            if and {
                combined.has_and = true;
            } else {
                combined.has_or = true;
            }
            return combined;
        }
    }
    ConditionExpression {
        pb: p,
        has_and: false,
        has_or: false,
    }
}

fn zigzag_i64(value: i64) -> u64 {
    ((value as u64) << 1) ^ ((value >> 63) as u64)
}

/// A constant as an `Annotation.Argument.Value`, the message a KLIB `const val` records its value in.
pub(crate) fn constant_value_pb(st: &mut StringTable<'_>, constant: &crate::ir::IrConst) -> Pb {
    annotation_value_pb(st, &crate::ir::AnnoValue::Const(constant.clone()))
}

pub(super) fn annotation_value_pb(st: &mut StringTable<'_>, value: &crate::ir::AnnoValue) -> Pb {
    use crate::ir::{AnnoValue, IrConst};
    let mut out = Pb::new();
    match value {
        AnnoValue::Const(constant) => match constant {
            // Unsigned constants retain their signed carrier kind and payload; the value's
            // IS_UNSIGNED flag below distinguishes their declared interpretation.
            IrConst::UByte(value) => {
                out.field_varint(1, 0);
                out.field_varint(2, zigzag_i64(i64::from(*value as i8)));
            }
            IrConst::UShort(value) => {
                out.field_varint(1, 2);
                out.field_varint(2, zigzag_i64(i64::from(*value as i16)));
            }
            IrConst::UInt(value) => {
                out.field_varint(1, 3);
                out.field_varint(2, zigzag_i64(i64::from(*value as i32)));
            }
            IrConst::ULong(value) => {
                out.field_varint(1, 4);
                out.field_varint(2, zigzag_i64(*value as i64));
            }
            IrConst::Byte(value) => {
                out.field_varint(1, 0);
                out.field_varint(2, zigzag_i64(i64::from(*value)));
            }
            IrConst::Char(value) => {
                out.field_varint(1, 1);
                out.field_varint(2, zigzag_i64(i64::from(*value)));
            }
            IrConst::Short(value) => {
                out.field_varint(1, 2);
                out.field_varint(2, zigzag_i64(i64::from(*value)));
            }
            IrConst::Int(value) => {
                out.field_varint(1, 3);
                out.field_varint(2, zigzag_i64(i64::from(*value)));
            }
            IrConst::Long(value) => {
                out.field_varint(1, 4);
                out.field_varint(2, zigzag_i64(*value));
            }
            IrConst::Float(value) => {
                out.field_varint(1, 5);
                out.field_fixed32(3, value.to_bits());
            }
            IrConst::Double(value) => {
                out.field_varint(1, 6);
                out.field_fixed64(4, value.to_bits());
            }
            // `int_value` is a `sint64` for every integral kind, a boolean included.
            IrConst::Boolean(value) => {
                out.field_varint(1, 7);
                out.field_varint(2, zigzag_i64(i64::from(*value)));
            }
            IrConst::String(value) => {
                out.field_varint(1, 8);
                out.field_varint(5, u64::from(st.local(&value.to_lossy())));
            }
            IrConst::Null => panic!("null is not a valid metadata annotation value"),
        },
        AnnoValue::Class(ty) => {
            let mut represented = *ty;
            let mut dimensions = 0_u64;
            // Unsigned array value classes and boxed arrays both carry a metadata dimension.
            // Signed specialized arrays keep their own classifier.
            while represented.is_reference_array() || represented.is_unsigned_array() {
                let Some(element) = represented
                    .array_elem()
                    .filter(|ty| !ty.is_star_projection())
                else {
                    break;
                };
                dimensions += 1;
                represented = element.projection_inner().unwrap_or(element);
            }
            // `Unit::class` names the class `kotlin.Unit`.
            let internal = crate::types::stored_value_ty(represented)
                .kotlin_class_internal()
                .expect("a checked class literal has a classifier");
            out.field_varint(1, 9);
            out.field_varint(6, u64::from(st.class_id(internal)));
            if dimensions != 0 {
                out.field_varint(11, dimensions);
            }
        }
        AnnoValue::Enum {
            classifier,
            name,
            metadata_classifier,
        } => {
            out.field_varint(1, 10);
            out.field_varint(
                6,
                u64::from(st.class_id(metadata_classifier.unwrap_or(*classifier))),
            );
            out.field_varint(7, u64::from(st.local(name)));
        }
        AnnoValue::Annotation(annotation) => {
            out.field_varint(1, 11);
            out.field_message(8, &annotation_pb(st, annotation));
        }
        AnnoValue::Array(values) => {
            out.field_varint(1, 12);
            for value in values {
                out.repeated_message(9, &annotation_value_pb(st, value));
            }
        }
    }
    if matches!(
        value,
        AnnoValue::Const(
            IrConst::UByte(_) | IrConst::UShort(_) | IrConst::UInt(_) | IrConst::ULong(_)
        )
    ) {
        out.field_varint(10, 1); // IS_UNSIGNED
    }
    out
}

pub(crate) fn annotation_pb(
    st: &mut StringTable<'_>,
    annotation: &crate::ir::AppliedAnnotation,
) -> Pb {
    let mut out = Pb::new();
    out.field_varint(1, u64::from(st.class_id(annotation.internal)));
    let written = annotation.written_order.as_deref().unwrap_or_default();
    let supplied = written
        .iter()
        .map(|ordinal| &annotation.values[usize::from(*ordinal)]);
    let unwritten = annotation
        .values
        .iter()
        .enumerate()
        .filter(|(ordinal, _)| {
            !written
                .iter()
                .any(|written| usize::from(*written) == *ordinal)
        })
        .map(|(_, value)| value);
    for (name, value) in supplied.chain(unwritten) {
        let mut argument = Pb::new();
        argument.field_varint(1, u64::from(st.local(name)));
        argument.field_message(2, &annotation_value_pb(st, value));
        out.repeated_message(2, &argument);
    }
    out
}

fn function_pb(
    st: &mut StringTable<'_>,
    f: &FnMeta,
    tables: &mut MemberTables<'_>,
    param_assertions: bool,
    annotations_in_metadata: bool,
    legacy_companion_extension: bool,
    extensions: &mut dyn FnMut(&mut StringTable<'_>, &mut Pb),
) -> Pb {
    let MemberTables {
        requirements,
        contract_types,
    } = tables;
    let mut p = Pb::new();
    let companion_receiver = f.companion && f.receiver.is_some() && !legacy_companion_extension;
    // Function.flags = 9 — emitted only when non-default (`6` = public final is the proto default).
    // Bit 13 = IS_SUSPEND, bit 10 = IS_INLINE, bit 9 = IS_INFIX, bit 8 = IS_OPERATOR; the
    // visibility bits ride along (final modality = 0).
    // The field is elided at the public-final default (6) — an `internal fun`'s 0 is explicit.
    let vis: u64 = match f.visibility {
        crate::types::Visibility::Internal => 0,
        crate::types::Visibility::Private => 1,
        crate::types::Visibility::Protected => 2,
        crate::types::Visibility::Public => 3,
        crate::types::Visibility::PackagePrivate => {
            unreachable!(
                "package-private is a Java classpath visibility, never emitted to Kotlin metadata"
            )
        }
    };
    let flags = u64::from(f.annotations.declares_annotations())
        | (vis << 1)
        | (u64::from(f.suspend) << 13)
        | (u64::from(f.tailrec) << 11)
        | (u64::from(f.inline) << 10)
        | (u64::from(f.infix) << 9)
        | (u64::from(f.operator) << 8)
        | (f.return_value_status.metadata_value()
            << crate::metadata::function_flags::RETURN_VALUE_STATUS_SHIFT)
        | if f.companion && !companion_receiver {
            crate::metadata::function_flags::IS_STATIC
        } else {
            0
        };
    p.field_varint(2, st.local(&f.name) as u64); // Function.name = 2
                                                 // The function's type-parameter table (Function.type_parameter = 4): indices are the
                                                 // `Type.type_parameter` ids generic types and contract conclusions reference.
    assert_eq!(
        f.semantic_type_params.len(),
        f.type_params.len(),
        "metadata function type parameters require semantic identities"
    );
    let semantic_names = f
        .semantic_type_params
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>();
    let mut tps = TypeParameters::new();
    tps.extend_named_with_nullability(
        f.type_params
            .iter()
            .map(|(name, _)| name.as_str())
            .zip(semantic_names.iter().copied())
            .enumerate()
            .map(|(index, (name, semantic))| {
                (
                    name,
                    semantic,
                    declared_nullability_of_recorded(f.type_param_bounds.get(index)),
                )
            }),
    );
    let ret = type_pb_declared(st, f.ret, &f.spellings.ret, &tps);
    st.put_type(&mut p, 3, 7, &ret); // Function.return_type(_id) = 3 / 7
    for (id, (tp_name, reified)) in f.type_params.iter().enumerate() {
        let tp = encode_metadata_type_parameter(
            st,
            id,
            &MetadataTypeParameter {
                name: tp_name.clone(),
                reified: *reified,
                variance: crate::types::TypeVariance::Invariant,
                upper_bounds: f.type_param_bounds.get(id).cloned().unwrap_or_default(),
                upper_bound_spellings: f
                    .spellings
                    .type_param_bounds
                    .get(id)
                    .cloned()
                    .unwrap_or_default(),
            },
            &tps,
        )
        .unwrap_or_else(|error| panic!("invalid emitted metadata type parameter: {error}"));
        p.repeated_message(4, &tp); // Function.type_parameter = 4
    }
    // Function.receiver_type = 5 (extension functions only) — between return_type and value_parameter,
    // matching kotlinc's ascending field order. Its presence marks the function an extension.
    // kotlinc interns the context parameters' strings before the receiver's, so the receiver is
    // encoded after them while its bytes still precede theirs: the three parts are assembled in
    // field order once the parameters are done.
    let mut receiver_pb = Pb::new();
    let mut context_pb = Pb::new();
    let mut receiver_done = false;
    let encode_receiver = |st: &mut StringTable<'_>, out: &mut Pb| {
        if let Some(recv) = f.receiver {
            let rt = type_pb_declared(st, recv, &f.spellings.receiver, &tps);
            let (field, id) = if companion_receiver { (14, 15) } else { (5, 8) };
            st.put_type(out, field, id, &rt);
        }
    };
    assert_eq!(
        f.context_parameter_kinds.len(),
        f.context_count,
        "metadata function context roles must match the leading parameter prefix"
    );
    let mut context_receiver_ids = Vec::new();
    let mut value_parameters_pb = Pb::new();
    for (i, (pname, pty)) in f.params.iter().enumerate() {
        if i == f.context_count && !receiver_done {
            encode_receiver(st, &mut receiver_pb);
            receiver_done = true;
        }
        let context_kind = f.context_parameter_kinds.get(i);
        if context_kind.is_some() {
            // Kotlin keeps the type-only compatibility list for named context parameters too.
            let ty = type_pb_declared(st, *pty, f.spellings.param(i), &tps);
            match st.type_id(&ty) {
                Some(id) => context_receiver_ids.push(u64::from(id)),
                None => context_pb.repeated_message(10, &ty), // Function.context_receiver_type = 10
            }
        }
        if context_kind == Some(&crate::types::ContextParameterKind::LegacyReceiver) {
            continue;
        }
        let mut vp = Pb::new();
        let annotations = f.param_annotations.get(i);
        // ValueParameter.flags = 1 (before name, matching kotlinc's field order): what the
        // parameter declared, plus bit 0 = HAS_ANNOTATIONS when it carries annotations — the bit
        // stays set when the source feature is disabled; the `annotation` records are gated
        // separately.
        let flags = f
            .param_modifiers
            .get(i)
            .copied()
            .unwrap_or_default()
            .flags()
            | crate::metadata::class_builder::param_annotation_flags(annotations);
        if flags != 0 {
            vp.field_varint(1, flags);
        }
        let recorded_name = context_kind.map_or(pname.as_str(), |&kind| {
            super::declaration_records::context_parameter_name(kind, pname)
        });
        vp.field_varint(2, st.local(recorded_name) as u64); // ValueParameter.name = 2
                                                            // A `vararg` parameter is SPELLED as its element (`vararg xs: Cargo`) but RECORDED as the
                                                            // array, so the element's spelling has to be lifted under the array rather than applied to
                                                            // it — otherwise the record claims `Array` itself was written as the alias.
        let (declared_ty, declared_spelling) = if f.vararg_index == Some(i) {
            super::vararg_recorded_declaration(*pty, f.spellings.param(i))
        } else {
            (*pty, f.spellings.param(i).clone())
        };
        let ty = type_pb_declared(st, declared_ty, &declared_spelling, &tps);
        st.put_type(&mut vp, 3, 5, &ty); // ValueParameter.type(_id) = 3 / 5
                                         // A `vararg` parameter records its ELEMENT type as `vararg_element_type` (field 4) —
                                         // kotlinc's declared type stays the array.
        if f.vararg_index == Some(i) {
            let elem = pty
                .array_elem()
                .or_else(|| pty.type_args().first().copied());
            if let Some(elem) = elem {
                let et = type_pb_declared(st, elem, f.spellings.param(i), &tps);
                st.put_type(&mut vp, 4, 6, &et); // ValueParameter.vararg_element_type(_id) = 4 / 6
            }
        }
        // ValueParameter.annotation = 7, or `KlibMetadataProtoBuf.parameterAnnotation` = 170.
        let annotation_field =
            AnnotationSite::ValueParameter.field(st.uses_legacy_klib_annotation_fields());
        crate::metadata::class_builder::append_param_annotations(
            st,
            &mut vp,
            annotations,
            annotations_in_metadata,
            annotation_field,
        );
        if i < f.context_count {
            // Leading context parameters → Function.context_parameter = 13 (filled implicitly
            // by callers), NOT the positional value_parameter list.
            context_pb.repeated_message(13, &vp);
        } else {
            value_parameters_pb.repeated_message(6, &vp); // Function.value_parameter = 6
        }
    }
    if !receiver_done {
        encode_receiver(st, &mut receiver_pb);
    }
    p.append(&receiver_pb);
    p.append(&context_pb);
    p.append(&value_parameters_pb);
    // Function.context_receiver_type_id = 11, packed.
    p.field_packed_varints(11, &context_receiver_ids);
    // Function.flags = 9 — in kotlinc's ASCENDING field order (after name/types/params), emitted
    // only when non-default (`6` = public final is the proto default; an `internal fun`'s 0 is
    // explicit). Bit 13 = IS_SUSPEND, bit 10 = IS_INLINE; visibility bits ride along.
    if flags != 0x06 {
        p.field_varint(9, flags);
    }
    // The `JvmMethodSignature` extension (f100) INTERNS its strings before the annotations even
    // though it SERIALIZES after them — kotlinc's serializer writes the extension first, so an
    // ANNOTATED suspend function's CPS descriptor precedes `Lp/Mark;` in d2. Interning it early only
    // when annotations exist leaves every unannotated function's string table exactly where it was.
    let mut signature = (!f.annotations.records().is_empty())
        .then(|| method_signature_pb(st, f))
        .flatten();
    extensions(st, &mut p);
    // Applied annotations (Function.annotation = 12): `Annotation.id` (field 1) referencing the class
    // through the string table's DESC_TO_CLASS_ID form, exactly as kotlinc records e.g.
    // `@LowPriorityInOverloadResolution`. kotlinc's `LanguageFeature.AnnotationsInMetadata` (since
    // language level 2.4) gates the records, not the flags: an older source-language configuration
    // keeps the `HAS_ANNOTATIONS` bit above and writes nothing here.
    if annotations_in_metadata {
        // Function.annotation = 12, or `KlibMetadataProtoBuf.functionAnnotation` = 170.
        let field = AnnotationSite::Function.field(st.uses_legacy_klib_annotation_fields());
        for annotation in f.annotations.records() {
            p.repeated_message(field, &annotation_pb(st, annotation));
        }
    }
    // Function.version_requirement = 31: an index into the package's requirement table.
    if needs_inline_parameter_null_check(flags, f.has_function_typed_parameter, param_assertions) {
        p.field_varint(31, requirements.index(INLINE_PARAMETER_NULL_CHECK));
    }
    requirements.write_definitely_non_null(
        &mut p,
        needs_definitely_non_null_type(&f.spellings)
            || ty_contains_definitely_non_null(f.ret, &tps)
            || f.receiver
                .is_some_and(|receiver| ty_contains_definitely_non_null(receiver, &tps))
            || f.params
                .iter()
                .any(|param| ty_contains_definitely_non_null(param.1, &tps)),
    );
    // The declared contract (Function.contract = 32) — `returns(…) implies …` / `callsInPlace`
    // effects a separate compilation applies at call sites.
    if let Some(contract) = &f.contract {
        let cb = contract_pb(st, contract_types, contract, &tps);
        p.field_message(32, &cb);
    }
    // JvmProtoBuf.methodSignature extension (Function field 100): each part a reader cannot derive.
    signature = signature.or_else(|| method_signature_pb(st, f));
    if let Some(sig) = &signature {
        p.field_message(100, sig); // Function.methodSignature = 100
    }
    p
}

/// The function's `JvmMethodSignature` message, or `None` when it records no physical handle.
///
/// kotlinc records the physical name whenever it differs from the Kotlin one and the descriptor
/// whenever a reader cannot rebuild it from the declared types, each independently of the other: a
/// mangled function whose descriptor is derivable (`f-6FUe0Y4(LNX;)V` over `f(NX?)`) records its
/// name alone.
fn method_signature_pb(st: &mut StringTable<'_>, f: &FnMeta) -> Option<Pb> {
    if f.jvm_name.is_none() && f.jvm_desc.is_none() {
        return None;
    }
    let mut sig = Pb::new();
    if let Some(name) = &f.jvm_name {
        sig.field_varint(1, st.local(name) as u64); // JvmMethodSignature.name = 1 (mangled)
    }
    if let Some(desc) = &f.jvm_desc {
        sig.field_varint(2, st.local(desc) as u64); // JvmMethodSignature.desc = 2
    }
    Some(sig)
}

/// A top-level property for the package metadata (`Package.property` = field 4).
pub struct PropMeta {
    pub name: String,
    pub ty: Ty,
    pub is_var: bool,
    /// The property's declared type parameters (`val <T> C<T>.value: T`). Their indices are the
    /// `Type.type_parameter` ids used by the receiver and return type.
    pub type_params: Vec<String>,
    /// Stable semantic identities parallel to `type_params`.
    pub semantic_type_params: Vec<String>,
    /// Declared upper bounds, parallel to `type_params`.
    pub type_param_bounds: Vec<Vec<Ty>>,
    /// Extension-receiver type (`Property.receiver_type` = 10), `Some` for an extension property —
    /// the same separation from the accessor's JVM parameters as [`FnMeta::receiver`].
    pub receiver: Option<Ty>,
    /// Resolved context-parameter labels and types in declaration order. Legacy context receivers
    /// use `_` as their non-value label; both forms occupy the accessor's leading semantic slots.
    pub context_params: Vec<(String, crate::types::ContextParameterKind, Ty)>,
    /// The accessors the facade declares, by JVM name and descriptor. A private property with
    /// default accessors has none, and its `JvmPropertySignature` names neither.
    pub getter: Option<(String, String)>,
    pub setter: Option<(String, String)>,
    /// Exact source identity of an explicitly named custom setter parameter. An implicit setter
    /// has no source parameter declaration and leaves `Property.setter_value_parameter` (field 6)
    /// absent unless its value parameter carries checked annotations.
    pub setter_parameter_name: Option<String>,
    /// A `const val`: kotlinc sets the CONST flag bit and records a field-only
    /// `JvmPropertySignature` (no accessor exists — reads inline the `ConstantValue`).
    pub is_const: bool,
    /// The initializer is a COMPILE-TIME CONSTANT (a non-null literal) — kotlinc's `hasConstant`
    /// property flag. A constructor-call or `null` initializer does not qualify; `is_const` implies it.
    pub has_constant: bool,
    /// Position of the declaration in the FILE (across kinds) — kotlinc interns package-member
    /// strings in SOURCE DECLARATION order even though the proto groups functions before
    /// properties, so the d2 indices only match when the string table is built in this order.
    pub decl_order: usize,
    /// Declaration visibility — `Property.flags` visibility bits (INTERNAL=0, PRIVATE=1, PUBLIC=3).
    /// An `internal val`'s public JVM getter must not leak the property: a consuming module reads
    /// the metadata visibility (kotlinc: `internal val` flags `8704` vs public `8710`).
    pub visibility: crate::types::Visibility,
    /// How SOURCE spelled the declared type and receiver — see [`FnMeta::spellings`].
    pub spellings: crate::spelling::DeclaredSpellings,
    /// Whether the property owns a BACKING FIELD. A computed property (`val d get() = 5L`) and
    /// every extension property have none, and kotlinc then omits the `JvmPropertySignature.field`
    /// entry entirely rather than recording an empty (derived) one.
    pub has_backing_field: bool,
    /// How the accessors are declared. kotlinc writes an accessor's flags word (`getter_flags` f7,
    /// `setter_flags` f8) only when it differs from the default one derived from the property: a
    /// declared or delegated accessor sets `isNotDefault`.
    pub modifiers: crate::ir::IrPropertyModifiers,
    /// The setter's own visibility; one narrower than the property's (`internal set`,
    /// `private set`) makes the setter's word non-default.
    pub setter_visibility: crate::types::Visibility,
    /// Checked property annotation records and the independent declaration flag. Suppressed
    /// SOURCE provenance may retain a target marker without setting metadata's annotation bit.
    pub annotations: crate::metadata::MetadataAnnotations,
    /// JVM-only synthetic annotation marker selected by facade realization.
    pub annotation_method: Option<(String, String)>,
    /// Checked backing-field applications; they remain separate from the property's own records.
    pub field_annotations: crate::metadata::MetadataAnnotations,
    /// Companion-associated (`companion val C.name`) — sets `Property.flags` bit 19.
    pub companion: bool,
    /// The accessors' own annotations (`@A get`, `@A set`, `set(@A v)`): each accessor word's
    /// `HAS_ANNOTATIONS` bit and the `getter_annotation`/`setter_annotation` records (f15/f16).
    pub accessor_annotations: crate::metadata::AccessorMetadataAnnotations,
    /// A delegated property's name for the static field holding its delegate, which kotlinc
    /// records explicitly after the accessors' signatures.
    pub field_name: Option<String>,
    /// The field's descriptor, when a reader cannot rebuild it by mapping the property type's class
    /// id (kotlinc's `requiresSignature`): a value class's carrier (`UInt` stored as `I`), a boxed
    /// `Int?`, a reference array, or a delegate.
    pub field_desc: Option<String>,
    /// `(name, descriptor)` of the `get<Name>$delegate` method returning a delegate the JVM
    /// evaluates in place instead of storing (a singleton or a constant).
    pub delegate_method: Option<(String, String)>,
}

/// A source typealias declaration in package or classifier metadata.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TypeAliasFormalMeta {
    /// Name written by the declaration and displayed in Kotlin metadata.
    pub source_name: String,
    /// Stable frontend identity used by the resolved expansion.
    pub semantic_name: String,
}

pub struct TypeAliasMeta {
    pub name: String,
    /// The alias's own type parameters, in declaration order — `TypeAlias.typeParameter`.
    pub formals: Vec<TypeAliasFormalMeta>,
    /// The target applied to its own arguments, with [`Self::formals`] as `Ty::TyParam`
    /// (`typealias Box<S, A> = PBox<S, S, A, A>`). Frontend resolution must supply this exact
    /// semantic type; emission never retries with a bare classifier.
    pub expansion: Ty,
    /// Declared visibility — `TypeAlias.flags` (f1) carries it; elided at the public default so an
    /// `internal typealias` writes an explicit 0 and stays module-bound for consumers.
    pub visibility: crate::types::Visibility,
    /// How the right-hand side was SPELLED, which decides `underlying_type` (f4) and abbreviates
    /// `expanded_type` (f6) — see [`crate::spelling`].
    pub expansion_spelling: crate::spelling::Spelled,
    /// Position of the declaration in the FILE (see [`PropMeta::decl_order`]). kotlinc interns
    /// package-member strings in SOURCE DECLARATION order across kinds, so a `typealias` declared
    /// above a function interns before it even though `Package.type_alias` (f5) is written last.
    pub decl_order: usize,
    /// Declared in a classifier. Nested aliases are a language 2.3 metadata shape.
    pub nested: bool,
    /// The alias's own checked annotations (`TypeAlias.annotation`, with `HAS_ANNOTATIONS` in its
    /// flags).
    pub annotations: crate::metadata::MetadataAnnotations,
}

/// A declaration's visibility as the flag words' bits 1-3 hold it (before the shift).
fn visibility_bits(visibility: crate::types::Visibility) -> u64 {
    match visibility {
        crate::types::Visibility::Internal => 0,
        crate::types::Visibility::Private => 1,
        crate::types::Visibility::Protected => 2,
        crate::types::Visibility::Public => 3,
        crate::types::Visibility::PackagePrivate => {
            unreachable!(
                "package-private is a Java classpath visibility, never emitted to Kotlin metadata"
            )
        }
    }
}

pub(crate) fn type_alias_pb(
    st: &mut StringTable<'_>,
    alias: &TypeAliasMeta,
    first_type_parameter: usize,
    requirements: &mut VersionRequirementTable,
) -> Pb {
    let mut p = Pb::new();
    let vis = visibility_bits(alias.visibility);
    let flags = (vis << 1) | u64::from(alias.annotations.declares_annotations());
    if flags != 3 << 1 {
        p.field_varint(1, flags); // TypeAlias.flags = 1 (elided at the public default 6)
    }
    p.field_varint(2, st.local(&alias.name) as u64); // TypeAlias.name = 2

    // The alias's own parameters, and the target applied to its arguments over them. Without both,
    // a consumer reading this record back sees only the target CLASSIFIER and cannot place a use
    // site's arguments — `Box<String, Int>` would become `PBox<String, Int>`, an arity that type
    // does not have. kotlinc references an alias's own parameters BY NAME.
    let mut tps = TypeParameters::new();
    for formal in &alias.formals {
        let reference = TypeParameterRef::Named(formal.source_name.clone());
        tps.insert_with_nullability(
            formal.source_name.clone(),
            reference.clone(),
            DeclaredNullability::NullableBound,
        );
        tps.insert_with_nullability(
            formal.semantic_name.clone(),
            reference,
            DeclaredNullability::NullableBound,
        );
    }
    for (index, formal) in alias.formals.iter().enumerate() {
        p.repeated_message(
            3,
            &encode_type_parameter(st, first_type_parameter + index, &formal.source_name, false),
        );
        // TypeAlias.type_parameter = 3
    }
    // `underlying_type` (f4) is the right-hand side AS WRITTEN and `expanded_type` (f6) is that
    // side fully expanded. They coincide only when the right-hand side names a CLASS. When it names
    // another alias (`typealias Chain = Cargo`), kotlinc writes f4 as a bare
    // `Type{type_alias_name = Cargo}` — no `class_name` at all — and gives f6 the expanded class
    // with `Cargo` as its `abbreviated_type`.
    let underlying = crate::metadata::type_encoder::encode_spelled_type(
        st,
        alias.expansion,
        &alias.expansion_spelling,
        &tps,
    )
    .unwrap_or_else(|error| panic!("invalid emitted metadata type: {error}"));
    st.put_type(&mut p, 4, 5, &underlying); // TypeAlias.underlying_type(_id) = 4 / 5
    let expanded = type_pb_declared(st, alias.expansion, &alias.expansion_spelling, &tps);
    st.put_type(&mut p, 6, 7, &expanded); // TypeAlias.expanded_type(_id) = 6 / 7
                                          // TypeAlias.annotation = 8, interned after the alias's types. It is a core field, so every
                                          // language level writes it, unlike the declaration annotations `AnnotationsInMetadata` added.
    let field = AnnotationSite::TypeAlias.field(st.uses_legacy_klib_annotation_fields());
    for annotation in alias.annotations.records() {
        p.repeated_message(field, &annotation_pb(st, annotation));
    }
    requirements.write_definitely_non_null(
        &mut p,
        spelling_contains_definitely_non_null_type(&alias.expansion_spelling),
    );
    if alias.nested {
        p.field_varint(31, requirements.index(NESTED_TYPE_ALIAS));
    }
    p
}

/// A package property's accessor flag words (`getter_flags` f7, `setter_flags` f8), each `None`
/// when it equals the default word the property implies: its visibility, final modality. A
/// declared or delegated accessor sets `isNotDefault`, and a `private set` narrows the setter, so a
/// private property's declared getter writes 66 and a public one's 70.
struct AccessorWords {
    getter: Option<u64>,
    setter: Option<u64>,
    setter_not_default: bool,
}

impl AccessorWords {
    fn of(m: &PropMeta) -> Self {
        let shared = visibility_bits(m.visibility) << 1;
        let default_word = shared | u64::from(m.annotations.declares_annotations());
        let not_default = |declared: bool| {
            if declared {
                property_flags::ACCESSOR_IS_NOT_DEFAULT
            } else {
                0
            }
        };
        let accessors = &m.accessor_annotations;
        let getter = shared
            | not_default(m.modifiers.declared_getter || m.modifiers.delegated)
            | (u64::from(m.modifiers.getter_inline) * property_flags::ACCESSOR_IS_INLINE)
            | u64::from(accessors.getter.declares_annotations());
        let narrowed = m.setter_visibility != m.visibility;
        let setter_not_default = m.is_var
            && (m.modifiers.declared_setter
                || m.modifiers.delegated
                || narrowed
                || accessors.setter_parameter.declares_annotations());
        let setter = m.is_var.then(|| {
            (visibility_bits(m.setter_visibility) << 1)
                | not_default(setter_not_default)
                | (u64::from(m.modifiers.setter_inline) * property_flags::ACCESSOR_IS_INLINE)
                | u64::from(accessors.setter.declares_annotations())
        });
        Self {
            getter: (getter != default_word).then_some(getter),
            setter: setter.filter(|&word| word != default_word),
            setter_not_default,
        }
    }
}

/// Package properties use the same schema word as class properties. A `var` adds mutability and a
/// setter; a `val` gains `HAS_CONSTANT` only when its initializer is a compile-time constant
/// (kotlinc: `val counter = 7` yes; a constructor call or the `null` literal no).
const PKG_VAL_FLAGS: u64 = property_flags::DEFAULT;
const PKG_VAR_FLAGS: u64 =
    property_flags::DEFAULT | property_flags::IS_VAR | property_flags::HAS_SETTER;

fn jvm_method_sig(st: &mut StringTable<'_>, name: &str, desc: &str) -> Pb {
    let mut p = Pb::new();
    p.field_varint(1, st.local(name) as u64); // JvmMethodSignature.name = 1
    p.field_varint(2, st.local(desc) as u64); // JvmMethodSignature.desc = 2
    p
}

fn property_pb(
    st: &mut StringTable<'_>,
    m: &PropMeta,
    requirements: &mut VersionRequirementTable,
    annotations_in_metadata: bool,
    legacy_companion_extension: bool,
    extensions: &mut dyn FnMut(&mut StringTable<'_>, &mut Pb),
) -> Pb {
    let mut p = Pb::new();
    let companion_receiver = m.companion && m.receiver.is_some() && !legacy_companion_extension;
    assert_eq!(
        m.semantic_type_params.len(),
        m.type_params.len(),
        "metadata property type parameters require semantic identities"
    );
    let mut tps = TypeParameters::new();
    tps.extend_named_with_nullability(
        m.type_params
            .iter()
            .map(String::as_str)
            .zip(m.semantic_type_params.iter().map(String::as_str))
            .enumerate()
            .map(|(index, (name, semantic))| {
                (
                    name,
                    semantic,
                    declared_nullability_of_recorded(m.type_param_bounds.get(index)),
                )
            }),
    );
    let words = AccessorWords::of(m);
    // The setter is a declaration of its own: the property's type parameters are not its own, so
    // its value parameter addresses them by table id, like a class property's setter.
    let (mut setter_tps, _) = tps.member(0);
    for (index, (name, semantic)) in m
        .type_params
        .iter()
        .zip(&m.semantic_type_params)
        .enumerate()
    {
        let admits_null = declared_nullability_of_recorded(m.type_param_bounds.get(index));
        let id = TypeParameterRef::Id(index as u64);
        setter_tps.insert_with_nullability(name.clone(), id.clone(), admits_null);
        setter_tps.insert_with_nullability(semantic.clone(), id, admits_null);
    }
    // kotlinc records the setter's value parameter exactly when the setter is not the default one,
    // and serializes it before the property's own name, so its strings come first in `d2`. An
    // unnamed parameter is `value` on a source-declared setter (`private set`) and `<set-?>` on a
    // delegated property's generated one.
    let setter_parameter = words.setter_not_default.then(|| {
        let name = m
            .setter_parameter_name
            .as_deref()
            .unwrap_or(if m.modifiers.delegated {
                "<set-?>"
            } else {
                "value"
            });
        let annotations = Some(&m.accessor_annotations.setter_parameter);
        let mut parameter = Pb::new();
        let flags = crate::metadata::class_builder::param_annotation_flags(annotations);
        if flags != 0 {
            parameter.field_varint(1, flags); // ValueParameter.flags = 1
        }
        parameter.field_varint(2, st.local(name) as u64); // ValueParameter.name = 2
        let ty = type_pb_declared(st, m.ty, &m.spellings.ret, &setter_tps);
        st.put_type(&mut parameter, 3, 5, &ty); // ValueParameter.type(_id) = 3 / 5
                                                // ValueParameter.annotation = 7, or `KlibMetadataProtoBuf.parameterAnnotation` = 170.
        let annotation_field =
            AnnotationSite::ValueParameter.field(st.uses_legacy_klib_annotation_fields());
        crate::metadata::class_builder::append_param_annotations(
            st,
            &mut parameter,
            annotations,
            annotations_in_metadata,
            annotation_field,
        );
        parameter
    });
    p.field_varint(2, st.local(&m.name) as u64); // Property.name = 2
    let ret = type_pb_declared(st, m.ty, &m.spellings.ret, &tps);
    st.put_type(&mut p, 3, 9, &ret); // Property.return_type(_id) = 3 / 9
    for (id, name) in m.type_params.iter().enumerate() {
        let tp = encode_metadata_type_parameter(
            st,
            id,
            &MetadataTypeParameter {
                name: name.clone(),
                reified: false,
                variance: crate::types::TypeVariance::Invariant,
                upper_bounds: m.type_param_bounds.get(id).cloned().unwrap_or_default(),
                upper_bound_spellings: m
                    .spellings
                    .type_param_bounds
                    .get(id)
                    .cloned()
                    .unwrap_or_default(),
            },
            &tps,
        )
        .unwrap_or_else(|error| panic!("invalid emitted property type parameter: {error}"));
        p.repeated_message(4, &tp); // Property.type_parameter = 4
    }
    // kotlinc interns the context parameters' strings before the extension receiver's. The
    // receiver field still precedes the context fields, so the two parts are assembled in field
    // order after the parameters have been interned.
    let mut receiver_pb = Pb::new();
    let mut context_pb = Pb::new();
    let mut context_receiver_ids = Vec::new();
    for (index, (name, kind, ty)) in m.context_params.iter().enumerate() {
        // Kotlin keeps the type-only compatibility list for every context entry, including a
        // named context parameter that is also published below as `context_parameter`.
        let ty = type_pb_declared(st, *ty, m.spellings.param(index), &tps);
        match st.type_id(&ty) {
            Some(id) => context_receiver_ids.push(u64::from(id)),
            None => context_pb.repeated_message(12, &ty), // Property.context_receiver_type = 12
        }
        if *kind == crate::types::ContextParameterKind::LegacyReceiver {
            continue;
        }
        let name = super::declaration_records::context_parameter_name(*kind, name);
        let mut parameter = Pb::new();
        parameter.field_varint(2, st.local(name) as u64); // ValueParameter.name = 2
        st.put_type(&mut parameter, 3, 5, &ty); // ValueParameter.type(_id) = 3 / 5
        context_pb.repeated_message(17, &parameter); // Property.context_parameter = 17
    }
    if let Some(recv) = m.receiver {
        let rt = type_pb_declared(st, recv, &m.spellings.receiver, &tps);
        let (field, id) = if companion_receiver {
            (18, 19)
        } else {
            (5, 10)
        };
        st.put_type(&mut receiver_pb, field, id, &rt);
    }
    p.append(&receiver_pb);
    if let Some(parameter) = &setter_parameter {
        p.field_message(6, parameter); // Property.setter_value_parameter = 6
    }
    p.append(&context_pb);
    // Property.context_receiver_type_id = 13, packed.
    p.field_packed_varints(13, &context_receiver_ids);
    let vis = visibility_bits(m.visibility);
    let base = if m.is_var {
        PKG_VAR_FLAGS
    } else {
        PKG_VAL_FLAGS
            | if m.has_constant || m.is_const {
                property_flags::HAS_CONSTANT
            } else {
                0
            }
    };
    // A `const val` sets the CONST flag bit (kotlinc: public const `10758` = `8710 | 2048`).
    let const_bit = if m.is_const { 1 << 11 } else { 0 };
    let companion_bit = if m.companion && !companion_receiver {
        property_flags::IS_STATIC
    } else {
        0
    };
    let lateinit_bit = if m.modifiers.lateinit {
        property_flags::IS_LATEINIT
    } else {
        0
    };
    let delegated_bit = if m.modifiers.delegated {
        property_flags::IS_DELEGATED
    } else {
        0
    };
    let pflags = (base & !property_flags::VISIBILITY_MASK)
        | (vis << 1)
        | u64::from(m.annotations.declares_annotations())
        | const_bit
        | companion_bit
        | lateinit_bit
        | delegated_bit;
    // protobuf omits an optional field at its declared default — a plain `public val` with a
    // non-constant initializer records NO flags word, exactly like a class property.
    if pflags != property_flags::DEFAULT {
        p.field_varint(11, pflags); // Property.flags = 11
    }
    if let Some(getter_flags) = words.getter {
        p.field_varint(7, getter_flags); // Property.getter_flags = 7
    }
    if let Some(setter_flags) = words.setter {
        p.field_varint(8, setter_flags); // Property.setter_flags = 8
    }
    requirements.write_definitely_non_null(
        &mut p,
        needs_definitely_non_null_type(&m.spellings)
            || ty_contains_definitely_non_null(m.ty, &tps)
            || m.receiver
                .is_some_and(|receiver| ty_contains_definitely_non_null(receiver, &tps)),
    );
    if !st.is_klib() {
        jvm_property_signature(st, &mut p, m);
    }
    extensions(st, &mut p);

    // The accessors' records intern after the JVM signature, the getter's first.
    if annotations_in_metadata {
        let accessors = &m.accessor_annotations;
        let records = [&accessors.getter, &accessors.setter].map(|annotations| {
            annotations
                .records()
                .iter()
                .map(|annotation| annotation_pb(st, annotation))
                .collect::<Vec<_>>()
        });
        // Accessor strings intern first, but the property's own records serialize first.
        let property_field =
            AnnotationSite::Property.field(st.uses_legacy_klib_annotation_fields());
        for annotation in m.annotations.records() {
            p.repeated_message(property_field, &annotation_pb(st, annotation));
        }
        // Property.getter_annotation / setter_annotation = 15 / 16, or the KLIB extensions
        // `propertyGetterAnnotation` / `propertySetterAnnotation` = 177 / 178.
        let fields = [AnnotationSite::Getter, AnnotationSite::Setter]
            .map(|site| site.field(st.uses_legacy_klib_annotation_fields()));
        for (field, records) in fields.into_iter().zip(records) {
            for annotation in records {
                p.repeated_message(field, &annotation);
            }
        }
        let backing_field =
            AnnotationSite::BackingField.field(st.uses_legacy_klib_annotation_fields());
        for annotation in m.field_annotations.records() {
            p.repeated_message(backing_field, &annotation_pb(st, annotation));
        }
    }
    p
}

/// `JvmProtoBuf.propertySignature` (f100): the field and accessors a JVM facade realizes the
/// property with.
fn jvm_property_signature(st: &mut StringTable<'_>, p: &mut Pb, m: &PropMeta) {
    // kotlinc interns the annotation marker and delegate method before either accessor, even though
    // the field (f1) is serialized first below. Build every nested method record in that visit
    // order so the package string table matches the class-metadata builder.
    let annotation_method = m
        .annotation_method
        .as_ref()
        .map(|(name, descriptor)| jvm_method_sig(st, name, descriptor));
    let delegate_method = m
        .delegate_method
        .as_ref()
        .map(|(name, desc)| jvm_method_sig(st, name, desc));
    // A `const val` has NO accessor — reads inline the `ConstantValue`; kotlinc records the field
    // entry alone.
    let (getter, setter) = if m.is_const {
        (None, None)
    } else {
        let getter = m.getter.as_ref().map(|(gn, gd)| jvm_method_sig(st, gn, gd));
        let setter = m.setter.as_ref().map(|(sn, sd)| jvm_method_sig(st, sn, sd));
        (getter, setter)
    };
    let mut jvm = Pb::new();
    // `field` only when a field EXISTS (a delegate's storage included): a computed or extension
    // property has none, and kotlinc omits the entry rather than recording an empty one. Its
    // strings intern after the accessors'.
    if m.has_backing_field || m.field_name.is_some() {
        let mut field = Pb::new();
        if let Some(name) = &m.field_name {
            field.field_varint(1, st.local(name) as u64); // JvmFieldSignature.name = 1
        }
        if let Some(descriptor) = &m.field_desc {
            field.field_varint(2, st.local(descriptor) as u64); // JvmFieldSignature.desc = 2
        }
        jvm.field_message(1, &field);
    }
    if let Some(annotation_method) = &annotation_method {
        jvm.field_message(2, annotation_method);
    }
    if let Some(getter) = &getter {
        jvm.field_message(3, getter);
    }
    if let Some(setter) = &setter {
        jvm.field_message(4, setter);
    }
    if let Some(delegate_method) = &delegate_method {
        jvm.field_message(5, delegate_method); // JvmPropertySignature.delegateMethod = 5
    }
    // kotlinc records no signature for a property with neither storage nor accessors.
    if !jvm.is_empty() {
        p.field_message(100, &jvm); // JvmProtoBuf.propertySignature = 100
    }
}

/// The top-level declarations of one file, as package metadata records them.
pub(crate) struct PackageMembers<'a> {
    pub(crate) functions: &'a [FnMeta],
    pub(crate) properties: &'a [PropMeta],
    pub(crate) aliases: &'a [TypeAliasMeta],
}

/// One package member, for a carrier that appends its own fields after the shared ones.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum PackageMember {
    // Ordering within one `decl_order` slot: a `typealias` carries the index of the declaration it
    // PRECEDES (it is not itself an entry in the file's declaration arena), so on a tie it interns
    // first — which is what source order means.
    Alias(usize),
    Function(usize),
    Property(usize),
}

/// The container-wide tables a member's record indexes into.
pub(crate) struct MemberTables<'a> {
    pub(crate) requirements: &'a mut VersionRequirementTable,
    pub(crate) contract_types: &'a mut ContractTypeTable,
}

/// Write `members` into `package` (`function` = 3, `property` = 4, `type_alias` = 5).
///
/// STRINGS INTERN IN SOURCE DECLARATION ORDER across kinds (a `const val` before a `fun` interns
/// first), while the proto still writes functions before properties — so the string indices match
/// kotlinc's. Each record is built in declaration order and emitted by field. Carrier extensions
/// intern before declaration annotations; trailing values (a KLIB constant) intern after them.
pub(crate) fn write_package_members(
    package: &mut Pb,
    st: &mut StringTable<'_>,
    members: PackageMembers<'_>,
    tables: &mut MemberTables<'_>,
    (param_assertions, annotations_in_metadata, reference): (bool, bool, ReferenceProfile),
    extensions: &mut dyn FnMut(&mut StringTable<'_>, PackageMember, &mut Pb),
    finish: &mut dyn FnMut(&mut StringTable<'_>, PackageMember, &mut Pb),
) {
    let legacy_companion_extension = reference.has(Quirk::CompanionExtensionMetadataUsesStaticFlag);
    let mut build_order: Vec<(usize, PackageMember)> = members
        .functions
        .iter()
        .enumerate()
        .map(|(index, f)| (f.decl_order, PackageMember::Function(index)))
        .chain(
            members
                .properties
                .iter()
                .enumerate()
                .map(|(index, m)| (m.decl_order, PackageMember::Property(index))),
        )
        .chain(
            members
                .aliases
                .iter()
                .enumerate()
                .map(|(index, a)| (a.decl_order, PackageMember::Alias(index))),
        )
        .collect();
    build_order.sort();
    let mut fn_pbs: Vec<Option<Pb>> = (0..members.functions.len()).map(|_| None).collect();
    let mut prop_pbs: Vec<Option<Pb>> = (0..members.properties.len()).map(|_| None).collect();
    let mut alias_pbs: Vec<Option<Pb>> = (0..members.aliases.len()).map(|_| None).collect();
    for (_, member) in build_order {
        let (slot, mut record) = match member {
            PackageMember::Function(index) => (
                &mut fn_pbs[index],
                function_pb(
                    st,
                    &members.functions[index],
                    tables,
                    param_assertions,
                    annotations_in_metadata,
                    legacy_companion_extension,
                    &mut |st, record| extensions(st, member, record),
                ),
            ),
            PackageMember::Property(index) => (
                &mut prop_pbs[index],
                property_pb(
                    st,
                    &members.properties[index],
                    tables.requirements,
                    annotations_in_metadata,
                    legacy_companion_extension,
                    &mut |st, record| extensions(st, member, record),
                ),
            ),
            PackageMember::Alias(index) => (
                &mut alias_pbs[index],
                type_alias_pb(st, &members.aliases[index], 0, tables.requirements),
            ),
        };
        finish(st, member, &mut record);
        *slot = Some(record);
    }
    for fp in fn_pbs.iter().flatten() {
        package.repeated_message(3, fp); // Package.function = 3
    }
    for pp in prop_pbs.iter().flatten() {
        package.repeated_message(4, pp); // Package.property = 4
    }
    for ap in alias_pbs.iter().flatten() {
        package.repeated_message(5, ap); // Package.type_alias = 5
    }
}

/// Build `(d1 bytes, d2 strings)` for a file facade. `d1 = delimited(StringTableTypes) + Package`.
pub fn build_package(
    funcs: &[FnMeta],
    props: &[PropMeta],
    aliases: &[TypeAliasMeta],
    (module_name, locals): (Option<&str>, &[LocalPropertyMeta]),
    param_assertions: bool,
) -> (Vec<u8>, Vec<String>) {
    build_package_with_intersection_approximation(
        funcs,
        props,
        aliases,
        (module_name, locals),
        (param_assertions, true),
        MetadataTypeLookups::default(),
        ReferenceProfile::default(),
    )
}

pub fn build_package_with_intersection_approximation(
    funcs: &[FnMeta],
    props: &[PropMeta],
    aliases: &[TypeAliasMeta],
    (module_name, locals): (Option<&str>, &[LocalPropertyMeta]),
    // kotlinc's `LanguageFeature.AnnotationsInMetadata` (since 2.4): `false` keeps every
    // `HAS_ANNOTATIONS` flag bit but writes no annotation records. Selected from the finalized
    // source-language feature set.
    (param_assertions, annotations_in_metadata): (bool, bool),
    lookups: MetadataTypeLookups<'_>,
    reference: ReferenceProfile,
) -> (Vec<u8>, Vec<String>) {
    let mut st = StringTable::with_local_classifiers(
        &lookups.local_classifiers,
        &lookups.enum_entry_bodies,
        &lookups.anonymous_classifiers,
        lookups.intersection_approximation,
        lookups.classifier_applications,
    );
    st.declaration_names = lookups.declaration_names;
    let mut requirements = VersionRequirementTable::for_reference(reference);
    let mut contract_types = ContractTypeTable::default();
    let mut package = Pb::new();
    write_package_members(
        &mut package,
        &mut st,
        PackageMembers {
            functions: funcs,
            properties: props,
            aliases,
        },
        &mut MemberTables {
            requirements: &mut requirements,
            contract_types: &mut contract_types,
        },
        (param_assertions, annotations_in_metadata, reference),
        &mut |_, _, _| {},
        &mut |_, _, _| {},
    );
    if let Some(table) = contract_types.encode() {
        package.field_message(30, &table); // Package.type_table = 30
    }
    if let Some(table) = requirements.encode() {
        package.field_message(32, &table); // Package.version_requirement_table = 32
    }
    // The `-module-name` value → `JvmProtoBuf.packageModuleName` (f101). kotlinc interns it LAST
    // (the end of d2) and omits the field for the default module `main` (callers pass `None` then).
    if let Some(module) = module_name {
        let module_idx = st.local(module);
        package.field_varint(101, module_idx as u64);
    }
    // Local delegated properties (f102) intern after the module name.
    for local in locals {
        let record = local_property_pb(&mut st, local, &TypeParameters::new());
        package.repeated_message(LOCAL_VARIABLE_FIELD, &record); // packageLocalVariable
    }
    let stt = st.serialize_types();

    // Empirically required leading byte (kotlinc emits it and reads its own output): the metadata
    // payload begins with 0x00 before the delimited StringTableTypes. (Confirmed via the round-trip
    // test — without it kotlinc reports "unresolved reference" for the functions.)
    let mut bytes = vec![0x00u8];
    let mut d1 = Pb::new();
    d1.varint(stt.as_bytes().len() as u64); // writeDelimitedTo: length prefix
    bytes.extend_from_slice(&d1.into_bytes());
    bytes.extend_from_slice(stt.as_bytes());
    bytes.extend_from_slice(package.canonical().as_bytes());
    (bytes, st.into_strings())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reference bytes kotlinc 1.9.24 emits for `fun f(a: Int): Int = a` (METADATA_NOTES.md),
    /// minus the leading `0x00` (an artifact — kotlinc's own reader does parseDelimitedFrom first,
    /// so a real length-0 prefix would make it unreadable). We must match the rest exactly.
    /// Exact bytes kotlinc 1.9.24 emits for `fun f(a: Int): Int = a` (incl. the leading 0x00).
    const REF: &[u8] = &[
        0x00, 0x08, 0x0a, 0x00, 0x0a, 0x02, 0x10, 0x08, 0x0a, 0x00, 0x1a, 0x0e, 0x10, 0x00, 0x1a,
        0x02, 0x30, 0x01, 0x32, 0x06, 0x10, 0x02, 0x1a, 0x02, 0x30, 0x01,
    ];

    #[test]
    fn matches_kotlinc_reference_for_f_int_int() {
        let (d1, d2) = build_package(
            &[FnMeta::plain("f", vec![("a".into(), Ty::Int)], Ty::Int)],
            &[],
            &[],
            (None, &[]),
            true,
        );
        assert_eq!(d2, vec!["f".to_string(), "".to_string(), "a".to_string()]);
        assert_eq!(d1, REF, "\n got: {:02x?}\n ref: {:02x?}", d1, REF);
    }

    /// Exact bytes kotlinc 2.4.10 emits for `fun f(a: Int): Int = a` under `-module-name mymod`:
    /// the same package payload plus `packageModuleName` (f101) = the module name, interned last.
    const REF_MODULE_NAME: &[u8] = &[
        0x00, 0x0a, 0x0a, 0x00, 0x0a, 0x02, 0x10, 0x08, 0x0a, 0x02, 0x08, 0x02, 0x1a, 0x0e, 0x10,
        0x00, 0x1a, 0x02, 0x30, 0x01, 0x32, 0x06, 0x10, 0x02, 0x1a, 0x02, 0x30, 0x01, 0xa8, 0x06,
        0x03,
    ];

    #[test]
    fn package_module_name_metadata_byte_matches_kotlinc() {
        let (d1, d2) = build_package(
            &[FnMeta::plain("f", vec![("a".into(), Ty::Int)], Ty::Int)],
            &[],
            &[],
            (Some("mymod"), &[]),
            true,
        );
        assert_eq!(
            d2,
            vec![
                "f".to_string(),
                "".to_string(),
                "a".to_string(),
                "mymod".to_string()
            ]
        );
        assert_eq!(
            d1, REF_MODULE_NAME,
            "\n got: {:02x?}\n ref: {:02x?}",
            d1, REF_MODULE_NAME
        );
    }

    #[test]
    fn package_property_constant_flag_follows_checked_initializer_fact() {
        fn property(has_constant: bool) -> PropMeta {
            PropMeta {
                spellings: crate::spelling::DeclaredSpellings::default(),
                visibility: crate::types::Visibility::Public,
                name: "answer".into(),
                ty: Ty::Int,
                is_var: false,
                type_params: Vec::new(),
                semantic_type_params: Vec::new(),
                type_param_bounds: Vec::new(),
                receiver: None,
                context_params: Vec::new(),
                getter: Some(("getAnswer".into(), "()I".into())),
                setter: None,
                setter_parameter_name: None,
                is_const: false,
                has_constant,
                has_backing_field: true,
                modifiers: crate::ir::IrPropertyModifiers::default(),
                setter_visibility: crate::types::Visibility::Public,
                annotations: Default::default(),
                annotation_method: None,
                field_annotations: Default::default(),
                companion: false,
                accessor_annotations: Default::default(),
                field_name: None,
                delegate_method: None,
                field_desc: None,
                decl_order: 0,
            }
        }

        let mut strings = StringTable::default();
        let mut requirements = VersionRequirementTable::default();
        let plain = property_pb(
            &mut strings,
            &property(false),
            &mut requirements,
            true,
            false,
            &mut |_, _| {},
        );
        assert!(
            !plain.as_bytes().contains(&0x58),
            "a plain val must omit Property.flags at the protobuf default"
        );

        let mut strings = StringTable::default();
        let mut requirements = VersionRequirementTable::default();
        let constant = property_pb(
            &mut strings,
            &property(true),
            &mut requirements,
            true,
            false,
            &mut |_, _| {},
        );
        assert!(
            constant
                .as_bytes()
                .windows(3)
                .any(|bytes| bytes == [0x58, 0x86, 0x44]),
            "a literal-backed val must record kotlinc flags 8710"
        );
    }

    // An EXTENSION property's receiver must survive a write→read round trip through krusty's own
    // metadata reader (`Property.receiver_type = 5`): the accessor's JVM descriptor cannot mark
    // receiver-ness, so a separate compilation resolves `"s".doubled` from this record alone.
    #[test]
    fn extension_property_receiver_round_trips() {
        let (d1, d2) = build_package(
            &[],
            &[PropMeta {
                spellings: crate::spelling::DeclaredSpellings::default(),
                visibility: crate::types::Visibility::Public,
                name: "doubled".into(),
                ty: Ty::String,
                is_var: false,
                type_params: Vec::new(),
                semantic_type_params: Vec::new(),
                type_param_bounds: Vec::new(),
                receiver: Some(Ty::String),
                context_params: Vec::new(),
                getter: Some((
                    "getDoubled".into(),
                    "(Ljava/lang/String;)Ljava/lang/String;".into(),
                )),
                setter: None,
                setter_parameter_name: None,
                is_const: false,
                has_backing_field: false,
                modifiers: crate::ir::IrPropertyModifiers {
                    declared_getter: true,
                    ..Default::default()
                },
                setter_visibility: crate::types::Visibility::Public,
                annotations: Default::default(),
                annotation_method: None,
                field_annotations: Default::default(),
                companion: false,
                accessor_annotations: Default::default(),
                field_name: None,
                delegate_method: None,
                field_desc: None,
                has_constant: false,
                decl_order: 0,
            }],
            &[],
            (None, &[]),
            true,
        );
        let d1s: String = d1.iter().map(|&b| b as char).collect();
        let meta = crate::jvm::metadata::decode_metadata(&[d1s], &d2, Some(2), "dep/Lib1Kt", None)
            .expect("decode generated metadata");
        let members = meta
            .members
            .decode(&[], &meta.type_parameter_scope)
            .expect("decode generated members");
        let props = members.package_properties.clone();
        assert_eq!(props.len(), 1);
        assert_eq!(props[0].name, "doubled");
        assert!(
            props[0]
                .receiver_class
                .is_some_and(|r| r.matches("kotlin/String")),
            "receiver_class = {:?}",
            props[0].receiver_class
        );
        assert_eq!(
            props[0].getter.as_ref().map(|g| g.name.as_str()),
            Some("getDoubled")
        );
    }

    #[test]
    fn package_context_property_round_trips() {
        let (d1, d2) = build_package(
            &[],
            &[PropMeta {
                spellings: crate::spelling::DeclaredSpellings::default(),
                visibility: crate::types::Visibility::Public,
                name: "answer".into(),
                ty: Ty::Int,
                is_var: false,
                type_params: Vec::new(),
                semantic_type_params: Vec::new(),
                type_param_bounds: Vec::new(),
                receiver: None,
                context_params: vec![(
                    String::new(),
                    crate::types::ContextParameterKind::LegacyReceiver,
                    Ty::Int,
                )],
                getter: Some(("getAnswer".into(), "(I)I".into())),
                setter: None,
                setter_parameter_name: None,
                is_const: false,
                has_backing_field: false,
                modifiers: crate::ir::IrPropertyModifiers {
                    declared_getter: true,
                    ..Default::default()
                },
                setter_visibility: crate::types::Visibility::Public,
                annotations: Default::default(),
                annotation_method: None,
                field_annotations: Default::default(),
                companion: false,
                accessor_annotations: Default::default(),
                field_name: None,
                delegate_method: None,
                field_desc: None,
                has_constant: false,
                decl_order: 0,
            }],
            &[],
            (None, &[]),
            true,
        );
        let d1 = String::from_iter(d1.into_iter().map(char::from));
        let metadata =
            crate::jvm::metadata::decode_metadata(&[d1], &d2, Some(2), "sample/ContextKt", None)
                .expect("decode generated metadata");
        let members = metadata
            .members
            .decode(&[], &metadata.type_parameter_scope)
            .expect("decode generated members");
        let [property] = members.package_properties.as_ref() else {
            panic!("context property metadata must retain one declaration")
        };
        assert_eq!(property.context_params.len(), 1);
        assert_eq!(property.context_params[0].name, "");
        assert_eq!(
            property
                .generic_sig
                .as_ref()
                .map(|signature| signature.params.as_slice()),
            Some([Ty::Int].as_slice()),
        );
    }

    #[test]
    fn inferred_generic_property_type_round_trips_without_declared_spelling() {
        let value = Ty::obj("sample/S");
        let property_ref = Ty::obj_args("kotlin/reflect/KProperty0", &[value]);
        let (d1, d2) = build_package(
            &[],
            &[PropMeta {
                spellings: crate::spelling::DeclaredSpellings::default(),
                visibility: crate::types::Visibility::Public,
                name: "ref".into(),
                ty: property_ref,
                is_var: false,
                type_params: Vec::new(),
                semantic_type_params: Vec::new(),
                type_param_bounds: Vec::new(),
                receiver: None,
                context_params: Vec::new(),
                getter: Some(("getRef".into(), "()Lkotlin/reflect/KProperty0;".into())),
                setter: None,
                setter_parameter_name: None,
                is_const: false,
                has_backing_field: true,
                modifiers: crate::ir::IrPropertyModifiers::default(),
                setter_visibility: crate::types::Visibility::Public,
                annotations: Default::default(),
                annotation_method: None,
                field_annotations: Default::default(),
                companion: false,
                accessor_annotations: Default::default(),
                field_name: None,
                delegate_method: None,
                field_desc: None,
                has_constant: false,
                decl_order: 0,
            }],
            &[],
            (None, &[]),
            true,
        );
        let d1s: String = d1.iter().map(|&b| b as char).collect();
        let meta = crate::jvm::metadata::decode_metadata(&[d1s], &d2, Some(2), "dep/LibKt", None)
            .expect("decode generated metadata");
        let members = meta
            .members
            .decode(&[], &meta.type_parameter_scope)
            .expect("decode generated members");
        let signature = members.package_properties[0]
            .generic_sig
            .as_ref()
            .expect("generic property signature");
        assert_eq!(signature.ret, property_ref);
    }

    #[test]
    fn generic_mutable_extension_property_round_trips() {
        let semantic = crate::types::declaration_type_parameter(7, 0, 12, 0, "T");
        let t = Ty::ty_param(semantic, Ty::nullable(Ty::obj("kotlin/Any")));
        let receiver = Ty::obj_args("sample/C", &[t]);
        let (d1, d2) = build_package(
            &[],
            &[PropMeta {
                spellings: crate::spelling::DeclaredSpellings::default(),
                visibility: crate::types::Visibility::Public,
                name: "live".into(),
                ty: t,
                is_var: true,
                type_params: vec!["T".into()],
                semantic_type_params: vec![semantic.into()],
                type_param_bounds: vec![Vec::new()],
                receiver: Some(receiver),
                context_params: Vec::new(),
                getter: Some(("getLive".into(), "(Lsample/C;)Ljava/lang/Object;".into())),
                setter: Some(("setLive".into(), "(Lsample/C;Ljava/lang/Object;)V".into())),
                setter_parameter_name: Some("replacement".into()),
                is_const: false,
                has_constant: false,
                has_backing_field: false,
                modifiers: crate::ir::IrPropertyModifiers {
                    declared_getter: true,
                    declared_setter: true,
                    ..Default::default()
                },
                setter_visibility: crate::types::Visibility::Public,
                annotations: Default::default(),
                annotation_method: None,
                field_annotations: Default::default(),
                companion: false,
                accessor_annotations: Default::default(),
                field_name: None,
                delegate_method: None,
                field_desc: None,
                decl_order: 0,
            }],
            &[],
            (None, &[]),
            true,
        );
        let d1s: String = d1.iter().map(|&b| b as char).collect();
        let meta = crate::jvm::metadata::decode_metadata(&[d1s], &d2, Some(2), "dep/LibKt", None)
            .expect("decode generated metadata");
        let members = meta
            .members
            .decode(&[], &meta.type_parameter_scope)
            .expect("decode generated members");
        let property = &members.package_properties[0];
        let signature = property
            .generic_sig
            .as_ref()
            .expect("generic property signature");
        let decoded_t = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        let decoded_receiver = Ty::obj_args("sample/C", &[decoded_t]);
        assert_eq!(signature.formals, ["T"]);
        assert_eq!(signature.receiver, Some(decoded_receiver));
        assert_eq!(signature.ret, decoded_t);
        assert_eq!(
            property.getter.as_ref().map(|it| it.name.as_str()),
            Some("getLive")
        );
        assert_eq!(
            property.setter.as_ref().map(|it| it.name.as_str()),
            Some("setLive")
        );
        assert_eq!(
            property.setter_parameter_name.as_deref(),
            Some("replacement")
        );
    }

    // A declared contract must survive a write→read round trip through krusty's own metadata
    // reader (`Function.contract` = 32), including a type-parameter is-conclusion (`value is R`)
    // and the inline/type-parameter tables it depends on.
    #[test]
    fn contract_round_trips_through_metadata() {
        use crate::contracts::{
            Condition, ConditionType, Contract, Effect, ParamRef, ReturnsValue,
        };
        let bound = Ty::nullable(Ty::obj("kotlin/Any"));
        let contract = Contract {
            effects: vec![Effect::ConditionalReturns {
                returns: ReturnsValue::Any,
                conclusion: Condition::IsType {
                    param: ParamRef::Param(0),
                    ty: ConditionType::Metadata(Ty::ty_param("R", bound)),
                    negated: false,
                },
            }],
        };
        let (d1, d2) = build_package(
            &[FnMeta {
                receiver: Some(Ty::obj_args(
                    "Refinement",
                    &[Ty::ty_param("T", bound), Ty::ty_param("R", bound)],
                )),
                jvm_desc: Some("(LRefinement;Ljava/lang/Object;)Z".into()),
                inline: true,
                type_params: vec![("T".into(), false), ("R".into(), true)],
                semantic_type_params: vec!["T".into(), "R".into()],
                contract: Some(std::sync::Arc::new(contract.clone())),
                ..FnMeta::plain(
                    "validate",
                    vec![("value".into(), Ty::obj("kotlin/Any"))],
                    Ty::Boolean,
                )
            }],
            &[],
            &[],
            (None, &[]),
            true,
        );
        let d1s: String = d1.iter().map(|&b| b as char).collect();
        let meta = crate::jvm::metadata::decode_metadata(&[d1s], &d2, Some(2), "dep/LibKt", None)
            .expect("decode generated metadata");
        let members = meta
            .members
            .decode(&[], &meta.type_parameter_scope)
            .expect("decode generated members");
        let mf = members
            .package_functions
            .iter()
            .find(|f| f.kotlin_name == "validate")
            .expect("validate in package functions");
        assert!(mf.is_inline());
        assert_eq!(mf.contract.as_deref(), Some(&contract));
    }

    /// arrow-core 2.x's `getOrElse` shape: `callsInPlace(default, AT_MOST_ONCE)` and
    /// `(this is Left) holdsIn default` on an extension, read back through the JVM reader.
    #[test]
    fn holds_in_contract_round_trips_through_metadata() {
        use crate::contracts::{
            Condition, ConditionType, Contract, Effect, InvocationKind, ParamRef,
        };
        let contract = Contract {
            effects: vec![
                Effect::CallsInPlace {
                    param: ParamRef::Param(0),
                    kind: InvocationKind::AtMostOnce,
                },
                Effect::HoldsIn {
                    condition: Condition::IsType {
                        param: ParamRef::Receiver,
                        ty: ConditionType::Metadata(Ty::obj("kotlin/String")),
                        negated: false,
                    },
                    lambda: ParamRef::Param(0),
                },
            ],
        };
        let (d1, d2) = build_package(
            &[FnMeta {
                receiver: Some(Ty::obj("kotlin/Any")),
                jvm_desc: Some("(Ljava/lang/Object;Lkotlin/jvm/functions/Function0;)V".into()),
                inline: true,
                contract: Some(std::sync::Arc::new(contract.clone())),
                ..FnMeta::plain(
                    "whenString",
                    vec![(
                        "block".into(),
                        Ty::obj_args("kotlin/Function0", &[Ty::Unit]),
                    )],
                    Ty::Unit,
                )
            }],
            &[],
            &[],
            (None, &[]),
            true,
        );
        let d1s: String = d1.iter().map(|&b| b as char).collect();
        let meta = crate::jvm::metadata::decode_metadata(&[d1s], &d2, Some(2), "dep/LibKt", None)
            .expect("decode generated metadata");
        let members = meta
            .members
            .decode(&[], &meta.type_parameter_scope)
            .expect("decode generated members");
        let function = members
            .package_functions
            .iter()
            .find(|f| f.kotlin_name == "whenString")
            .expect("whenString in package functions");
        assert_eq!(function.contract.as_deref(), Some(&contract));
    }

    /// kotlinc 2.5's return-value-checker effects, `returnsResultOf(block)` and
    /// `returnsParameter(this)`, read back through the JVM reader.
    #[test]
    fn returns_result_contracts_round_trip_through_metadata() {
        use crate::contracts::{Contract, Effect, InvocationKind, ParamRef};
        let contract = Contract {
            effects: vec![
                Effect::CallsInPlace {
                    param: ParamRef::Param(0),
                    kind: InvocationKind::ExactlyOnce,
                },
                Effect::ReturnsResultOf {
                    lambda: ParamRef::Param(0),
                },
                Effect::ReturnsParameter {
                    param: ParamRef::Receiver,
                },
            ],
        };
        let (d1, d2) = build_package(
            &[FnMeta {
                receiver: Some(Ty::obj("kotlin/Any")),
                jvm_desc: Some(
                    "(Ljava/lang/Object;Lkotlin/jvm/functions/Function0;)Ljava/lang/Object;".into(),
                ),
                inline: true,
                contract: Some(std::sync::Arc::new(contract.clone())),
                ..FnMeta::plain(
                    "either",
                    vec![(
                        "block".into(),
                        Ty::obj_args("kotlin/Function0", &[Ty::obj("kotlin/Any")]),
                    )],
                    Ty::obj("kotlin/Any"),
                )
            }],
            &[],
            &[],
            (None, &[]),
            true,
        );
        let d1s: String = d1.iter().map(|&b| b as char).collect();
        let meta = crate::jvm::metadata::decode_metadata(&[d1s], &d2, Some(2), "dep/LibKt", None)
            .expect("decode generated metadata");
        let members = meta
            .members
            .decode(&[], &meta.type_parameter_scope)
            .expect("decode generated members");
        let function = members
            .package_functions
            .iter()
            .find(|f| f.kotlin_name == "either")
            .expect("either in package functions");
        assert_eq!(function.contract.as_deref(), Some(&contract));
    }

    #[test]
    fn dedups_builtin_types() {
        // return Int + param Int must share one string-table entry (index 1).
        let (_d1, d2) = build_package(
            &[FnMeta {
                ..FnMeta::plain("g", vec![("x".into(), Ty::Int)], Ty::Int)
            }],
            &[],
            &[],
            (None, &[]),
            true,
        );
        assert_eq!(d2.iter().filter(|s| s.is_empty()).count(), 1);
    }

    #[test]
    fn package_function_preserves_nested_occurrence_flexibility_from_declaration_spelling() {
        let element = Ty::String;
        let list = Ty::obj_args("kotlin/collections/List", &[element]);
        let mut spelling = crate::spelling::DeclaredSpellings::default();
        spelling.ret.flexible_upper_bound = Some(list);
        spelling.ret.args = vec![crate::spelling::Spelled {
            // Provider normalization may retain the classifier form while the selected semantic
            // argument uses Ty's canonical builtin variant. Both name the exact same classifier;
            // the explicit occurrence interval must still survive package construction.
            flexible_upper_bound: Some(Ty::obj("kotlin/String")),
            ..crate::spelling::Spelled::default()
        }];
        let (d1, d2) = build_package(
            &[FnMeta {
                spellings: spelling,
                ..FnMeta::plain("nested", Vec::new(), Ty::platform_nullable(list))
            }],
            &[],
            &[],
            (None, &[]),
            true,
        );
        let d1 = String::from_iter(d1.into_iter().map(char::from));
        let metadata =
            crate::jvm::metadata::decode_metadata(&[d1], &d2, Some(2), "sample/NestedKt", None)
                .expect("decode generated package metadata");
        let members = metadata
            .members
            .decode(&[], &metadata.type_parameter_scope)
            .expect("decode generated members");
        let function = members
            .package_functions
            .iter()
            .find(|function| function.kotlin_name == "nested")
            .expect("nested package function");

        assert_eq!(
            function.generic_sig.as_ref().map(|signature| signature.ret),
            Some(Ty::platform_nullable(Ty::obj_args(
                "kotlin/collections/List",
                &[Ty::platform_nullable(Ty::String)],
            )))
        );
    }
}
