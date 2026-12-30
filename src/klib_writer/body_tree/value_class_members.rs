//! The `toString`, `hashCode` and `equals` kotlinc's frontend generates for a value class, which
//! its serialized IR carries as `GENERATED_INLINE_CLASS_MEMBER` declarations with bodies over the
//! class's one backing field.

use super::{
    call, kotlin_callable, member_callable, nullable_any, BodyExprId, BodyKind, BodyStatement,
    BodyVariable, CallTarget, FunctionBody, TypeOperator, ValueRef, VariableName,
};
use crate::ir::IrConst;
use crate::klib_lowering::ir_builtins::{BuiltinOperator, IrBuiltinOperators};
use crate::klib_writer::inline_ir::{PreparedFunction, PreparedParameter};
use crate::metadata::id_signature::{
    callable_signature, CallableShape, ClassScope, DeclarationContainer, KlibPublicIdSignature,
    Placement,
};
use crate::metadata::semantic::KotlinType;
use crate::types::Ty;

/// Kotlin IR's flags of the generated `toString` and `hashCode`: public, open.
const MEMBER_FLAGS: u64 = (3 << 1) | (1 << 4);
/// The generated `equals` is also an operator.
const EQUALS_FLAGS: u64 = MEMBER_FLAGS | (1 << 8);
const ORIGIN: &str = "GENERATED_INLINE_CLASS_MEMBER";

/// The package and the nested class names a classifier's declaration is addressed by.
pub(in crate::klib_writer) struct ClassPath {
    pub(in crate::klib_writer) package: Vec<String>,
    pub(in crate::klib_writer) classes: Vec<String>,
}

impl ClassPath {
    /// The path of the class `name`: the identity its own compilation exported when it is a class
    /// of this file, else the path its name tree records, enclosing classes included.
    pub(in crate::klib_writer) fn of(
        ir: &crate::ir::IrFile,
        exports: &crate::backend::DependencyExportSignatures,
        name: crate::types::TypeName,
    ) -> Option<Self> {
        if let Some(class) = ir.class_id_by_name(name) {
            let signature = &exports.classifier(class)?.signature;
            return Some(Self {
                package: signature.package().segments().to_vec(),
                classes: signature.declaration().segments().to_vec(),
            });
        }
        let signature = KlibPublicIdSignature::classifier(name);
        Some(Self {
            package: signature.package().segments().to_vec(),
            classes: signature.declaration().segments().to_vec(),
        })
    }
}

/// The value class a member is generated for.
pub(in crate::klib_writer) struct ValueClass<'a> {
    pub(in crate::klib_writer) signature: &'a KlibPublicIdSignature,
    pub(in crate::klib_writer) name: &'a str,
    pub(in crate::klib_writer) file_name: &'a str,
    pub(in crate::klib_writer) self_type: Ty,
    /// The identity of the backing field's property.
    pub(in crate::klib_writer) property: &'a KlibPublicIdSignature,
    pub(in crate::klib_writer) property_name: &'a str,
    pub(in crate::klib_writer) property_type: Ty,
    /// The class of the backing field's type, whose `hashCode` the generated one calls.
    pub(in crate::klib_writer) underlying: Option<ClassPath>,
    /// Which members the class generates: one the class declares itself is written as declared.
    pub(in crate::klib_writer) generates: GeneratedMembers,
}

#[derive(Clone, Copy)]
pub(in crate::klib_writer) struct GeneratedMembers {
    pub(in crate::klib_writer) to_string: bool,
    pub(in crate::klib_writer) hash_code: bool,
    pub(in crate::klib_writer) equals: bool,
}

/// The generated members of `class`, in the order kotlinc writes them: `toString`, `hashCode`,
/// `equals`. `None` when the underlying type's hash code has no member this writer names.
pub(in crate::klib_writer) fn generated_members(
    builtins: &IrBuiltinOperators,
    class: &ValueClass<'_>,
) -> Option<Vec<PreparedFunction>> {
    let mut members = Vec::new();
    if class.generates.to_string {
        members.push(to_string(class)?);
    }
    if class.generates.hash_code {
        members.push(hash_code(builtins, class)?);
    }
    if class.generates.equals {
        members.push(equals(builtins, class)?);
    }
    Some(members)
}

fn to_string(class: &ValueClass<'_>) -> Option<PreparedFunction> {
    let mut body = FunctionBody::default();
    let field = backing_field(&mut body, class, ValueRef::Parameter(0));
    let head = text(&mut body, &format!("{}(", class.name));
    let label = text(&mut body, &format!("{}=", class.property_name));
    let tail = text(&mut body, ")");
    let concatenation = body.push(
        Ty::String,
        BodyKind::StringConcat(vec![head, label, field, tail]),
    );
    returned(&mut body, concatenation);
    member(
        class,
        "toString",
        Ty::String,
        Vec::new(),
        MEMBER_FLAGS,
        body,
    )
}

fn hash_code(builtins: &IrBuiltinOperators, class: &ValueClass<'_>) -> Option<PreparedFunction> {
    let mut body = FunctionBody::default();
    let field = backing_field(&mut body, class, ValueRef::Parameter(0));
    let underlying = class.underlying.as_ref()?;
    let hash = member_callable(
        &underlying.package,
        &underlying.classes,
        "hashCode",
        Vec::new(),
    )?;
    let hashed = body.push(Ty::Int, call(hash, vec![field], None));
    let result = if class.property_type.is_nullable() {
        // A nullable value hashes to zero.
        let absent = backing_field(&mut body, class, ValueRef::Parameter(0));
        let null = body.push(Ty::nullable(Ty::Nothing), BodyKind::Const(IrConst::Null));
        let eqeq = builtins
            .signature(BuiltinOperator::Equals)
            .cloned()
            .map(CallTarget::Public)?;
        let is_null = body.push(Ty::Boolean, call(eqeq, vec![absent, null], Some("EQEQ")));
        let zero = body.push(Ty::Int, BodyKind::Const(IrConst::Int(0)));
        let always = body.push(Ty::Boolean, BodyKind::Const(IrConst::Boolean(true)));
        body.push(
            Ty::Int,
            BodyKind::When {
                branches: vec![(is_null, zero), (always, hashed)],
                origin: None,
            },
        )
    } else {
        hashed
    };
    returned(&mut body, result);
    member(class, "hashCode", Ty::Int, Vec::new(), MEMBER_FLAGS, body)
}

fn equals(builtins: &IrBuiltinOperators, class: &ValueClass<'_>) -> Option<PreparedFunction> {
    let any = Ty::nullable(Ty::obj("kotlin/Any"));
    let eqeq = builtins
        .signature(BuiltinOperator::Equals)
        .cloned()
        .map(CallTarget::Public)?;
    let not = builtins
        .signature(BuiltinOperator::Not)
        .cloned()
        .map(CallTarget::Public)?;
    let mut body = FunctionBody::default();
    // `if (other !is Class) return false`
    let other = body.push(any, BodyKind::GetValue(ValueRef::Parameter(1)));
    let foreign = body.push(
        Ty::Boolean,
        BodyKind::TypeOperator {
            operator: TypeOperator::NotInstanceOf,
            operand: class.self_type,
            argument: other,
        },
    );
    let refusal = returned_constant(&mut body, false);
    let guard = body.push(
        Ty::Unit,
        BodyKind::When {
            branches: vec![(foreign, refusal)],
            origin: None,
        },
    );
    body.statements.push(BodyStatement::Expression(guard));
    // `val tmp0_other_with_cast = other as Class`
    let other = body.push(any, BodyKind::GetValue(ValueRef::Parameter(1)));
    let cast = body.push(
        class.self_type,
        BodyKind::TypeOperator {
            operator: TypeOperator::ImplicitCast,
            operand: class.self_type,
            argument: other,
        },
    );
    body.statements.push(BodyStatement::Variable(BodyVariable {
        local: 0,
        name: VariableName::Temporary(Some("other_with_cast")),
        ty: class.self_type,
        mutable: false,
        initializer: Some(cast),
        origin: "IR_TEMPORARY_VARIABLE",
    }));
    // `if (this.field != other.field) return false`
    let ours = backing_field(&mut body, class, ValueRef::Parameter(0));
    let theirs = backing_field(&mut body, class, ValueRef::Local(0));
    let equal = body.push(Ty::Boolean, call(eqeq, vec![ours, theirs], Some("EXCLEQ")));
    let different = body.push(Ty::Boolean, call(not, vec![equal], Some("EXCLEQ")));
    let refusal = returned_constant(&mut body, false);
    let comparison = body.push(
        Ty::Unit,
        BodyKind::When {
            branches: vec![(different, refusal)],
            origin: None,
        },
    );
    body.statements.push(BodyStatement::Expression(comparison));
    let accepted = returned_constant(&mut body, true);
    body.statements.push(BodyStatement::Expression(accepted));
    member(
        class,
        "equals",
        Ty::Boolean,
        vec![PreparedParameter {
            origin: "DEFINED",
            name: "other".to_owned(),
            ty: any,
            default: None,
            vararg_element: None,
            inline_modifier: crate::types::InlineParameterModifier::None,
            assignable: false,
            annotations: Vec::new(),
        }],
        EQUALS_FLAGS,
        body,
    )
}

fn text(body: &mut FunctionBody, value: &str) -> BodyExprId {
    body.push(Ty::String, BodyKind::Const(IrConst::String(value.into())))
}

fn backing_field(
    body: &mut FunctionBody,
    class: &ValueClass<'_>,
    receiver: ValueRef,
) -> BodyExprId {
    let receiver = body.push(class.self_type, BodyKind::GetValue(receiver));
    body.push(
        class.property_type,
        BodyKind::GetField {
            property: class.property.clone(),
            receiver: Some(receiver),
        },
    )
}

fn returned(body: &mut FunctionBody, value: BodyExprId) {
    let value = body.push(Ty::Nothing, BodyKind::Return(value));
    body.statements.push(BodyStatement::Expression(value));
}

fn returned_constant(body: &mut FunctionBody, value: bool) -> BodyExprId {
    let constant = body.push(Ty::Boolean, BodyKind::Const(IrConst::Boolean(value)));
    body.push(Ty::Nothing, BodyKind::Return(constant))
}

fn member(
    class: &ValueClass<'_>,
    name: &str,
    result: Ty,
    parameters: Vec<PreparedParameter>,
    flags: u64,
    body: FunctionBody,
) -> Option<PreparedFunction> {
    // The declaration's whole path: a nested value class is a member of its enclosing classes.
    let classes = class
        .signature
        .declaration()
        .segments()
        .iter()
        .map(|name| ClassScope::<KotlinType> {
            name,
            type_parameters: Vec::new(),
            expect: false,
        })
        .collect::<Vec<_>>();
    let any = nullable_any();
    let shape_parameters = if parameters.is_empty() {
        Vec::new()
    } else {
        vec![&any]
    };
    let signature = callable_signature(
        DeclarationContainer {
            package: class.signature.package().segments(),
            classes: &classes,
            native_interop_library: false,
        },
        &CallableShape::<KotlinType> {
            name,
            contexts: Vec::new(),
            receiver: None,
            params: shape_parameters.clone(),
            vararg: None,
            type_parameters: Vec::new(),
            expect: false,
            placement: Placement::Ordinary,
        },
    )
    .ok()?;
    let overridden = kotlin_callable(Some("kotlin/Any"), name, None, shape_parameters)?;
    Some(PreparedFunction {
        signature: CallTarget::Public(signature),
        name: name.to_owned(),
        origin: ORIGIN,
        file_name: class.file_name.to_owned(),
        flags,
        inline_only: false,
        prepared: None,
        dispatch_receiver: Some(class.self_type),
        parameters,
        context_count: 0,
        extension_parameter: None,
        result,
        type_parameters: Vec::new(),
        overridden: vec![overridden],
        source_order: None,
        annotations: Vec::new(),
        body: Some(body),
    })
}
