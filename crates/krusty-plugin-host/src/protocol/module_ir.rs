//! How a [`ModuleIr`] is framed between krusty and the host: each element's offsets, then its fields
//! in declaration order. The host reads krusty's module in `adapter/ModuleIr.kt` and frames the
//! module its plugins leave the same way in `adapter/ModuleOutput.kt`.

use std::io;

use super::{
    malformed, put_callable, put_class_name, put_list, put_str, put_type, read_callable,
    read_class_name, read_type, Payload,
};
use krusty_plugin_api::ir::{
    AnnotationArgumentIr, AnnotationIr, AnnotationValueIr, AnnotationValueKind, BlockIr,
    BlockOrigin, BodyIr, BranchIr, CallIr, CallOrigin, Callee, CatchIr, ClassIr, ClassKind,
    Constant, ConstructorIr, ExpressionIr, ExpressionKind, FieldWriteIr, FileIr,
    FunctionExpressionIr, FunctionIr, InitializerIr, LoopBodyIr, LoopIr, Modality, ModuleIr,
    ParameterIr, PropertyIr, SecondaryConstructorIr, Span, StatementIr, TryIr, TypeOperator,
    TypeOperatorIr, UpdateOrigin, ValueId, VariableIr, Visibility, WhenIr, WhenOrigin,
};

pub(super) fn put_module(payload: &mut Vec<u8>, module: &ModuleIr) {
    put_list(payload, &module.files, put_file);
}

fn put_file(payload: &mut Vec<u8>, file: &FileIr) {
    put_str(payload, &file.path);
    put_str(payload, &file.package);
    put_str(payload, &file.text);
    put_list(payload, &file.functions, put_function);
    put_list(payload, &file.properties, put_property);
    put_list(payload, &file.classes, put_class);
}

fn put_visibility(payload: &mut Vec<u8>, visibility: Visibility) {
    payload.push(match visibility {
        Visibility::Public => 0,
        Visibility::Internal => 1,
        Visibility::Private => 2,
        Visibility::Protected => 3,
    });
}

fn put_modality(payload: &mut Vec<u8>, modality: Modality) {
    payload.push(match modality {
        Modality::Final => 0,
        Modality::Open => 1,
        Modality::Abstract => 2,
    });
}

fn put_class(payload: &mut Vec<u8>, class: &ClassIr) {
    put_span(payload, class.span);
    put_str(payload, &class.name);
    // An `i32` of -1 is a top-level class.
    put_u32(payload, class.outer.unwrap_or(u32::MAX));
    payload.push(u8::from(class.companion));
    payload.push(match class.kind {
        ClassKind::Class => 0,
        ClassKind::Interface => 1,
        ClassKind::Object => 2,
        ClassKind::FunInterface => 3,
    });
    put_visibility(payload, class.visibility);
    put_modality(payload, class.modality);
    put_list(payload, &class.super_types, put_type);
    put_list(payload, &class.annotations, put_annotation);
    payload.push(u8::from(class.constructor.is_some()));
    if let Some(constructor) = &class.constructor {
        put_constructor(payload, constructor);
    }
    put_list(
        payload,
        &class.secondary_constructors,
        |payload, secondary| {
            put_constructor(payload, &secondary.constructor);
            put_body(payload, &secondary.body);
        },
    );
    put_list(payload, &class.initializers, |payload, initializer| {
        put_span(payload, initializer.span);
        put_body(payload, &initializer.body);
    });
    put_list(payload, &class.functions, put_function);
    put_list(payload, &class.properties, put_property);
}

fn put_field_write(payload: &mut Vec<u8>, write: &FieldWriteIr) {
    payload.extend_from_slice(&write.file.to_be_bytes());
    payload.push(u8::from(write.class.is_some()));
    if let Some(class) = write.class {
        payload.extend_from_slice(&class.to_be_bytes());
    }
    payload.extend_from_slice(&write.property.to_be_bytes());
    payload.push(u8::from(write.receiver.is_some()));
    if let Some(receiver) = &write.receiver {
        put_expression(payload, receiver);
    }
    put_expression(payload, &write.value);
    payload.push(u8::from(write.qualified));
}

fn put_property(payload: &mut Vec<u8>, property: &PropertyIr) {
    put_span(payload, property.span);
    put_span(payload, property.accessors);
    put_str(payload, &property.name);
    put_visibility(payload, property.visibility);
    put_modality(payload, property.modality);
    payload.push(u8::from(property.mutable));
    payload.push(u8::from(property.constant));
    put_type(payload, &property.ty);
    put_optional_expression(payload, &property.initializer);
    put_list(payload, &property.annotations, put_annotation);
    put_list(payload, &property.field_annotations, put_annotation);
    put_list(payload, &property.getter_annotations, put_annotation);
    put_list(payload, &property.setter_annotations, put_annotation);
}

fn put_function(payload: &mut Vec<u8>, function: &FunctionIr) {
    put_span(payload, function.span);
    put_str(payload, &function.name);
    put_visibility(payload, function.visibility);
    put_modality(payload, function.modality);
    payload.push(u8::from(function.is_operator));
    payload.push(u8::from(function.is_infix));
    payload.push(u8::from(function.generated_by.is_some()));
    if let Some(key) = &function.generated_by {
        put_str(payload, key);
    }
    put_list(payload, &function.parameters, put_parameter);
    put_type(payload, &function.return_type);
    put_list(payload, &function.annotations, put_annotation);
    payload.push(u8::from(function.body.is_some()));
    if let Some(body) = &function.body {
        put_body(payload, body);
    }
}

fn put_annotation(payload: &mut Vec<u8>, annotation: &AnnotationIr) {
    put_class_name(payload, &annotation.class);
    put_list(payload, &annotation.arguments, |payload, argument| {
        put_str(payload, &argument.name);
        put_annotation_value(payload, &argument.value);
    });
}

fn put_annotation_value(payload: &mut Vec<u8>, value: &AnnotationValueIr) {
    put_span(payload, value.span);
    match &value.kind {
        AnnotationValueKind::Constant(constant) => {
            payload.push(0);
            put_constant(payload, constant);
        }
        AnnotationValueKind::Class(class) => {
            payload.push(1);
            put_type(payload, class);
        }
        AnnotationValueKind::EnumEntry { class, entry } => {
            payload.push(2);
            put_class_name(payload, class);
            put_str(payload, entry);
        }
        AnnotationValueKind::Annotation(annotation) => {
            payload.push(3);
            put_annotation(payload, annotation);
        }
        AnnotationValueKind::Array(elements) => {
            payload.push(4);
            put_list(payload, elements, put_annotation_value);
        }
    }
}

fn put_constructor(payload: &mut Vec<u8>, constructor: &ConstructorIr) {
    put_span(payload, constructor.span);
    put_visibility(payload, constructor.visibility);
    put_list(payload, &constructor.parameters, put_parameter);
    put_list(payload, &constructor.annotations, put_annotation);
}

fn put_parameter(payload: &mut Vec<u8>, parameter: &ParameterIr) {
    put_span(payload, parameter.span);
    put_str(payload, &parameter.name);
    put_type(payload, &parameter.ty);
    put_list(payload, &parameter.annotations, put_annotation);
    put_optional_expression(payload, &parameter.default);
}

fn put_body(payload: &mut Vec<u8>, body: &BodyIr) {
    put_span(payload, body.span);
    put_list(payload, &body.statements, put_statement);
}

fn put_statement(payload: &mut Vec<u8>, statement: &StatementIr) {
    match statement {
        StatementIr::Variable(variable) => {
            payload.push(0);
            put_variable(payload, variable);
        }
        StatementIr::Expression(expression) => {
            payload.push(1);
            put_expression(payload, expression);
        }
    }
}

fn put_variable(payload: &mut Vec<u8>, variable: &VariableIr) {
    put_span(payload, variable.span);
    put_str(payload, &variable.name);
    put_type(payload, &variable.ty);
    payload.push(u8::from(variable.mutable));
    payload.push(u8::from(variable.temporary));
    put_optional_expression(payload, &variable.initializer);
}

fn put_heir(payload: &mut Vec<u8>, inherited_by: Option<(u32, u32)>) {
    payload.push(u8::from(inherited_by.is_some()));
    if let Some((file, class)) = inherited_by {
        put_u32(payload, file);
        put_u32(payload, class);
    }
}

fn put_optional_expression(payload: &mut Vec<u8>, expression: &Option<ExpressionIr>) {
    match expression {
        Some(expression) => {
            payload.push(1);
            put_expression(payload, expression);
        }
        None => payload.push(0),
    }
}

fn put_call(payload: &mut Vec<u8>, call: &CallIr) {
    match &call.callee {
        Callee::Module { file, function } => {
            payload.push(0);
            put_u32(payload, *file);
            put_u32(payload, *function);
        }
        Callee::External(identity) => {
            payload.push(1);
            put_callable(payload, identity);
        }
        Callee::ModuleMember {
            file,
            class,
            function,
            inherited_by,
        } => {
            payload.push(2);
            put_u32(payload, *file);
            put_u32(payload, *class);
            put_u32(payload, *function);
            put_heir(payload, *inherited_by);
        }
        Callee::ModuleAccessor {
            file,
            class,
            property,
            setter,
            inherited_by,
        } => {
            payload.push(3);
            put_u32(payload, *file);
            payload.push(u8::from(class.is_some()));
            if let Some(class) = class {
                put_u32(payload, *class);
            }
            put_u32(payload, *property);
            payload.push(u8::from(*setter));
            put_heir(payload, *inherited_by);
        }
        Callee::ModuleConstructor {
            file,
            class,
            secondary,
        } => {
            payload.push(4);
            put_u32(payload, *file);
            put_u32(payload, *class);
            put_u32(payload, secondary.map_or(0, |secondary| secondary + 1));
        }
    }
    payload.push(call_origin_tag(call.origin));
    put_type(payload, &call.ty);
    put_list(payload, &call.type_arguments, put_type);
    put_list(payload, &call.arguments, put_optional_expression);
}

fn put_expression(payload: &mut Vec<u8>, expression: &ExpressionIr) {
    put_span(payload, expression.span);
    match &expression.kind {
        ExpressionKind::Constant(constant) => {
            payload.push(0);
            put_constant(payload, constant);
        }
        ExpressionKind::GetValue(value) => {
            payload.push(1);
            put_u32(payload, value.0);
        }
        ExpressionKind::GetImplicitArgument(value) => {
            payload.push(12);
            put_u32(payload, value.0);
        }
        ExpressionKind::GetInitializerParameter(value) => {
            payload.push(13);
            put_u32(payload, value.0);
        }
        ExpressionKind::GetUpdatedValue(value, origin) => {
            payload.push(22);
            put_u32(payload, value.0);
            payload.push(update_origin_tag(*origin));
        }
        ExpressionKind::SetValue { value, to, origin } => {
            payload.push(2);
            put_u32(payload, value.0);
            payload.push(origin.map_or(0, update_origin_tag));
            put_expression(payload, to);
        }
        ExpressionKind::Return(value) => {
            payload.push(3);
            put_expression(payload, value);
        }
        ExpressionKind::Call(call) => {
            payload.push(4);
            put_call(payload, call);
        }
        ExpressionKind::DelegatingConstructorCall(call) => {
            payload.push(15);
            put_call(payload, call);
        }
        ExpressionKind::InstanceInitializerCall => payload.push(16),
        ExpressionKind::GetEnumValue { class, entry } => {
            payload.push(17);
            put_class_name(payload, class);
            put_str(payload, entry);
        }
        ExpressionKind::SetField(write) => {
            payload.push(18);
            put_field_write(payload, write);
        }
        ExpressionKind::Block(block) => {
            payload.push(5);
            put_type(payload, &block.ty);
            payload.push(match block.origin {
                BlockOrigin::None => 0,
                BlockOrigin::When => 1,
                BlockOrigin::Update(origin) => 1 + update_origin_tag(origin),
            });
            put_list(payload, &block.statements, put_statement);
        }
        ExpressionKind::StringConcatenation(parts) => {
            payload.push(6);
            put_list(payload, parts, put_expression);
        }
        ExpressionKind::FunctionExpression(lambda) => {
            payload.push(7);
            put_type(payload, &lambda.ty);
            put_span(payload, lambda.function_span);
            put_list(payload, &lambda.parameters, put_parameter);
            put_type(payload, &lambda.return_type);
            put_body(payload, &lambda.body);
        }
        ExpressionKind::When(when) => {
            payload.push(8);
            put_type(payload, &when.ty);
            payload.push(when_origin_tag(when.origin));
            put_list(payload, &when.branches, |payload, branch| {
                put_span(payload, branch.span);
                put_expression(payload, &branch.condition);
                put_expression(payload, &branch.result);
            });
        }
        ExpressionKind::Loop(loop_ir) => {
            payload.push(19);
            payload.push(u8::from(loop_ir.post_test));
            match &loop_ir.label {
                Some(label) => {
                    payload.push(1);
                    put_str(payload, label);
                }
                None => payload.push(0),
            }
            // In evaluation order, which is the order the names are declared in.
            if !loop_ir.post_test {
                put_expression(payload, &loop_ir.condition);
            }
            match &loop_ir.body {
                LoopBodyIr::Empty => payload.push(0),
                LoopBodyIr::Expression(body) => {
                    payload.push(1);
                    put_expression(payload, body);
                }
                LoopBodyIr::Braced { span, statements } => {
                    payload.push(2);
                    put_span(payload, *span);
                    put_list(payload, statements, put_statement);
                }
            }
            if loop_ir.post_test {
                put_expression(payload, &loop_ir.condition);
            }
        }
        ExpressionKind::Break(depth) => {
            payload.push(20);
            put_u32(payload, *depth);
        }
        ExpressionKind::Continue(depth) => {
            payload.push(21);
            put_u32(payload, *depth);
        }
        ExpressionKind::Throw(value) => {
            payload.push(9);
            put_expression(payload, value);
        }
        ExpressionKind::Try(try_expr) => {
            payload.push(10);
            put_type(payload, &try_expr.ty);
            put_expression(payload, &try_expr.try_result);
            put_list(payload, &try_expr.catches, |payload, catch| {
                put_span(payload, catch.span);
                put_variable(payload, &catch.parameter);
                put_expression(payload, &catch.result);
            });
            match &try_expr.finally {
                Some(finally) => {
                    payload.push(1);
                    put_expression(payload, finally);
                }
                None => payload.push(0),
            }
        }
        ExpressionKind::TypeOperator(operation) => {
            payload.push(14);
            payload.push(match operation.operator {
                TypeOperator::InstanceOf => 0,
                TypeOperator::NotInstanceOf => 1,
                TypeOperator::Cast => 2,
                TypeOperator::SafeCast => 3,
                TypeOperator::ImplicitCast => 4,
                TypeOperator::ImplicitNotNull => 5,
                TypeOperator::ImplicitCoercionToUnit => 6,
            });
            put_type(payload, &operation.type_operand);
            put_type(payload, &operation.ty);
            put_expression(payload, &operation.argument);
        }
        ExpressionKind::GetObject(class) => {
            payload.push(11);
            put_class_name(payload, class);
        }
    }
}

fn call_origin_tag(origin: CallOrigin) -> u8 {
    match origin {
        CallOrigin::None => 0,
        CallOrigin::Eqeq => 1,
        CallOrigin::Excleq => 2,
        CallOrigin::Eqeqeq => 3,
        CallOrigin::Excleqeq => 4,
        CallOrigin::Lt => 5,
        CallOrigin::Lteq => 6,
        CallOrigin::Gt => 7,
        CallOrigin::Gteq => 8,
        CallOrigin::GetProperty => 9,
        CallOrigin::Plus => 10,
        CallOrigin::Minus => 11,
        CallOrigin::Mul => 12,
        CallOrigin::Div => 13,
        CallOrigin::Perc => 14,
        CallOrigin::In => 15,
        CallOrigin::NotIn => 16,
        CallOrigin::Range => 17,
        CallOrigin::RangeUntil => 18,
        CallOrigin::Update(origin) => 18 + update_origin_tag(origin),
    }
}

/// The updates, in the order of their tags, which start at 1.
const UPDATE_ORIGINS: [UpdateOrigin; 9] = [
    UpdateOrigin::PrefixIncrement,
    UpdateOrigin::PrefixDecrement,
    UpdateOrigin::PostfixIncrement,
    UpdateOrigin::PostfixDecrement,
    UpdateOrigin::PlusAssign,
    UpdateOrigin::MinusAssign,
    UpdateOrigin::TimesAssign,
    UpdateOrigin::DivideAssign,
    UpdateOrigin::RemainderAssign,
];

fn update_origin_tag(origin: UpdateOrigin) -> u8 {
    match origin {
        UpdateOrigin::PrefixIncrement => 1,
        UpdateOrigin::PrefixDecrement => 2,
        UpdateOrigin::PostfixIncrement => 3,
        UpdateOrigin::PostfixDecrement => 4,
        UpdateOrigin::PlusAssign => 5,
        UpdateOrigin::MinusAssign => 6,
        UpdateOrigin::TimesAssign => 7,
        UpdateOrigin::DivideAssign => 8,
        UpdateOrigin::RemainderAssign => 9,
    }
}

fn update_origin(tag: u8) -> io::Result<UpdateOrigin> {
    tag.checked_sub(1)
        .and_then(|index| UPDATE_ORIGINS.get(usize::from(index)).copied())
        .ok_or_else(|| malformed(format!("unknown update origin {tag}")))
}

fn when_origin_tag(origin: WhenOrigin) -> u8 {
    match origin {
        WhenOrigin::None => 0,
        WhenOrigin::If => 1,
        WhenOrigin::When => 2,
        WhenOrigin::AndAnd => 3,
        WhenOrigin::OrOr => 4,
    }
}

fn put_constant(payload: &mut Vec<u8>, constant: &Constant) {
    match constant {
        Constant::Boolean(value) => {
            payload.push(0);
            payload.push(u8::from(*value));
        }
        Constant::Int(value) => {
            payload.push(1);
            payload.extend_from_slice(&value.to_be_bytes());
        }
        Constant::Long(value) => {
            payload.push(2);
            payload.extend_from_slice(&value.to_be_bytes());
        }
        Constant::String(value) => {
            payload.push(3);
            put_str(payload, value);
        }
        Constant::Null(ty) => {
            payload.push(4);
            put_type(payload, ty);
        }
        Constant::Byte(value) => {
            payload.push(5);
            payload.push(*value as u8);
        }
        Constant::Short(value) => {
            payload.push(6);
            payload.extend_from_slice(&value.to_be_bytes());
        }
        Constant::Char(value) => {
            payload.push(7);
            payload.extend_from_slice(&value.to_be_bytes());
        }
        Constant::FloatBits(bits) => {
            payload.push(8);
            payload.extend_from_slice(&bits.to_be_bytes());
        }
        Constant::DoubleBits(bits) => {
            payload.push(9);
            payload.extend_from_slice(&bits.to_be_bytes());
        }
        Constant::UByte(value) => {
            payload.push(10);
            payload.push(*value);
        }
        Constant::UShort(value) => {
            payload.push(11);
            payload.extend_from_slice(&value.to_be_bytes());
        }
        Constant::UInt(value) => {
            payload.push(12);
            payload.extend_from_slice(&value.to_be_bytes());
        }
        Constant::ULong(value) => {
            payload.push(13);
            payload.extend_from_slice(&value.to_be_bytes());
        }
    }
}

fn put_span(payload: &mut Vec<u8>, span: Span) {
    payload.extend_from_slice(&span.start.to_be_bytes());
    payload.extend_from_slice(&span.end.to_be_bytes());
}

pub(super) fn read_module(payload: &mut Payload) -> io::Result<ModuleIr> {
    Ok(ModuleIr {
        files: payload.list(read_file)?,
    })
}

fn read_file(payload: &mut Payload) -> io::Result<FileIr> {
    Ok(FileIr {
        path: payload.string()?,
        package: payload.string()?,
        text: payload.string()?,
        functions: payload.list(read_function)?,
        properties: payload.list(read_property)?,
        classes: payload.list(read_class)?,
    })
}

fn read_visibility(payload: &mut Payload) -> io::Result<Visibility> {
    Ok(match payload.byte()? {
        0 => Visibility::Public,
        1 => Visibility::Internal,
        2 => Visibility::Private,
        3 => Visibility::Protected,
        tag => return Err(malformed(format!("unknown visibility {tag}"))),
    })
}

fn read_modality(payload: &mut Payload) -> io::Result<Modality> {
    Ok(match payload.byte()? {
        0 => Modality::Final,
        1 => Modality::Open,
        2 => Modality::Abstract,
        tag => return Err(malformed(format!("unknown modality {tag}"))),
    })
}

fn read_class(payload: &mut Payload) -> io::Result<ClassIr> {
    Ok(ClassIr {
        span: read_span(payload)?,
        name: payload.string()?,
        outer: u32::try_from(payload.i32()?).ok(),
        companion: payload.byte()? != 0,
        kind: match payload.byte()? {
            0 => ClassKind::Class,
            1 => ClassKind::Interface,
            2 => ClassKind::Object,
            3 => ClassKind::FunInterface,
            tag => return Err(malformed(format!("unknown class kind {tag}"))),
        },
        visibility: read_visibility(payload)?,
        modality: read_modality(payload)?,
        super_types: payload.list(read_type)?,
        annotations: payload.list(read_annotation)?,
        constructor: match payload.byte()? {
            0 => None,
            _ => Some(read_constructor(payload)?),
        },
        secondary_constructors: payload.list(|payload| {
            Ok(SecondaryConstructorIr {
                constructor: read_constructor(payload)?,
                body: read_body(payload)?,
            })
        })?,
        initializers: payload.list(|payload| {
            Ok(InitializerIr {
                span: read_span(payload)?,
                body: read_body(payload)?,
            })
        })?,
        functions: payload.list(read_function)?,
        properties: payload.list(read_property)?,
    })
}

fn read_constructor(payload: &mut Payload) -> io::Result<ConstructorIr> {
    Ok(ConstructorIr {
        span: read_span(payload)?,
        visibility: read_visibility(payload)?,
        parameters: payload.list(read_parameter)?,
        annotations: payload.list(read_annotation)?,
    })
}

fn read_call(payload: &mut Payload) -> io::Result<CallIr> {
    let callee = match payload.byte()? {
        0 => Callee::Module {
            file: payload.u32()?,
            function: payload.u32()?,
        },
        1 => Callee::External(Box::new(read_callable(payload)?)),
        2 => Callee::ModuleMember {
            file: payload.u32()?,
            class: payload.u32()?,
            function: payload.u32()?,
            inherited_by: read_heir(payload)?,
        },
        3 => Callee::ModuleAccessor {
            file: payload.u32()?,
            class: match payload.byte()? {
                0 => None,
                _ => Some(payload.u32()?),
            },
            property: payload.u32()?,
            setter: payload.byte()? != 0,
            inherited_by: read_heir(payload)?,
        },
        4 => Callee::ModuleConstructor {
            file: payload.u32()?,
            class: payload.u32()?,
            secondary: payload.u32()?.checked_sub(1),
        },
        tag => return Err(malformed(format!("unknown callee kind {tag}"))),
    };
    Ok(CallIr {
        callee,
        origin: read_call_origin(payload.byte()?)?,
        ty: read_type(payload)?,
        type_arguments: payload.list(read_type)?,
        arguments: payload.list(read_optional_expression)?,
    })
}

fn read_property(payload: &mut Payload) -> io::Result<PropertyIr> {
    Ok(PropertyIr {
        span: read_span(payload)?,
        accessors: read_span(payload)?,
        name: payload.string()?,
        visibility: read_visibility(payload)?,
        modality: read_modality(payload)?,
        mutable: payload.byte()? != 0,
        constant: payload.byte()? != 0,
        ty: read_type(payload)?,
        initializer: read_optional_expression(payload)?,
        annotations: payload.list(read_annotation)?,
        field_annotations: payload.list(read_annotation)?,
        getter_annotations: payload.list(read_annotation)?,
        setter_annotations: payload.list(read_annotation)?,
    })
}

fn read_parameter(payload: &mut Payload) -> io::Result<ParameterIr> {
    Ok(ParameterIr {
        span: read_span(payload)?,
        name: payload.string()?,
        ty: read_type(payload)?,
        annotations: payload.list(read_annotation)?,
        default: read_optional_expression(payload)?,
    })
}

fn read_body(payload: &mut Payload) -> io::Result<BodyIr> {
    Ok(BodyIr {
        span: read_span(payload)?,
        statements: payload.list(read_statement)?,
    })
}

fn read_variable(payload: &mut Payload) -> io::Result<VariableIr> {
    Ok(VariableIr {
        span: read_span(payload)?,
        name: payload.string()?,
        ty: read_type(payload)?,
        mutable: payload.byte()? != 0,
        temporary: payload.byte()? != 0,
        initializer: read_optional_expression(payload)?,
    })
}

fn read_function(payload: &mut Payload) -> io::Result<FunctionIr> {
    Ok(FunctionIr {
        span: read_span(payload)?,
        name: payload.string()?,
        visibility: read_visibility(payload)?,
        modality: read_modality(payload)?,
        is_operator: payload.byte()? != 0,
        is_infix: payload.byte()? != 0,
        generated_by: match payload.byte()? {
            0 => None,
            _ => Some(payload.string()?),
        },
        parameters: payload.list(read_parameter)?,
        return_type: read_type(payload)?,
        annotations: payload.list(read_annotation)?,
        body: match payload.byte()? {
            0 => None,
            _ => Some(read_body(payload)?),
        },
    })
}

fn read_annotation(payload: &mut Payload) -> io::Result<AnnotationIr> {
    Ok(AnnotationIr {
        class: read_class_name(payload)?,
        arguments: payload.list(|payload| {
            Ok(AnnotationArgumentIr {
                name: payload.string()?,
                value: read_annotation_value(payload)?,
            })
        })?,
    })
}

fn read_annotation_value(payload: &mut Payload) -> io::Result<AnnotationValueIr> {
    Ok(AnnotationValueIr {
        span: read_span(payload)?,
        kind: match payload.byte()? {
            0 => AnnotationValueKind::Constant(read_constant(payload)?),
            1 => AnnotationValueKind::Class(read_type(payload)?),
            2 => AnnotationValueKind::EnumEntry {
                class: read_class_name(payload)?,
                entry: payload.string()?,
            },
            3 => AnnotationValueKind::Annotation(read_annotation(payload)?),
            4 => AnnotationValueKind::Array(payload.list(read_annotation_value)?),
            tag => return Err(malformed(format!("unknown annotation value kind {tag}"))),
        },
    })
}

fn read_statement(payload: &mut Payload) -> io::Result<StatementIr> {
    Ok(match payload.byte()? {
        0 => StatementIr::Variable(read_variable(payload)?),
        1 => StatementIr::Expression(read_expression(payload)?),
        tag => return Err(malformed(format!("unknown statement kind {tag}"))),
    })
}

fn read_heir(payload: &mut Payload) -> io::Result<Option<(u32, u32)>> {
    Ok(match payload.byte()? {
        0 => None,
        _ => Some((payload.u32()?, payload.u32()?)),
    })
}

fn read_optional_expression(payload: &mut Payload) -> io::Result<Option<ExpressionIr>> {
    match payload.byte()? {
        0 => Ok(None),
        _ => read_expression(payload).map(Some),
    }
}

fn read_expression(payload: &mut Payload) -> io::Result<ExpressionIr> {
    let span = read_span(payload)?;
    let kind = match payload.byte()? {
        0 => ExpressionKind::Constant(read_constant(payload)?),
        1 => ExpressionKind::GetValue(ValueId(payload.u32()?)),
        2 => {
            let value = ValueId(payload.u32()?);
            let origin = match payload.byte()? {
                0 => None,
                tag => Some(update_origin(tag)?),
            };
            ExpressionKind::SetValue {
                value,
                to: Box::new(read_expression(payload)?),
                origin,
            }
        }
        3 => ExpressionKind::Return(Box::new(read_expression(payload)?)),
        4 => ExpressionKind::Call(Box::new(read_call(payload)?)),
        15 => ExpressionKind::DelegatingConstructorCall(Box::new(read_call(payload)?)),
        16 => ExpressionKind::InstanceInitializerCall,
        17 => ExpressionKind::GetEnumValue {
            class: read_class_name(payload)?,
            entry: payload.string()?,
        },
        5 => ExpressionKind::Block(Box::new(BlockIr {
            ty: read_type(payload)?,
            origin: match payload.byte()? {
                0 => BlockOrigin::None,
                1 => BlockOrigin::When,
                tag => BlockOrigin::Update(update_origin(tag - 1)?),
            },
            statements: payload.list(read_statement)?,
        })),
        6 => ExpressionKind::StringConcatenation(payload.list(read_expression)?),
        7 => ExpressionKind::FunctionExpression(Box::new(FunctionExpressionIr {
            ty: read_type(payload)?,
            function_span: read_span(payload)?,
            parameters: payload.list(read_parameter)?,
            return_type: read_type(payload)?,
            body: read_body(payload)?,
        })),
        8 => ExpressionKind::When(Box::new(WhenIr {
            ty: read_type(payload)?,
            origin: read_when_origin(payload.byte()?)?,
            branches: payload.list(|payload| {
                Ok(BranchIr {
                    span: read_span(payload)?,
                    condition: read_expression(payload)?,
                    result: read_expression(payload)?,
                })
            })?,
        })),
        9 => ExpressionKind::Throw(Box::new(read_expression(payload)?)),
        10 => ExpressionKind::Try(Box::new(TryIr {
            ty: read_type(payload)?,
            try_result: Box::new(read_expression(payload)?),
            catches: payload.list(|payload| {
                Ok(CatchIr {
                    span: read_span(payload)?,
                    parameter: read_variable(payload)?,
                    result: read_expression(payload)?,
                })
            })?,
            finally: read_optional_expression(payload)?.map(Box::new),
        })),
        11 => ExpressionKind::GetObject(read_class_name(payload)?),
        19 => ExpressionKind::Loop(Box::new(read_loop(payload)?)),
        20 => ExpressionKind::Break(payload.u32()?),
        21 => ExpressionKind::Continue(payload.u32()?),
        18 => ExpressionKind::SetField(Box::new(FieldWriteIr {
            file: payload.u32()?,
            class: match payload.byte()? {
                0 => None,
                _ => Some(payload.u32()?),
            },
            property: payload.u32()?,
            receiver: read_optional_expression(payload)?,
            value: read_expression(payload)?,
            qualified: payload.byte()? != 0,
        })),
        14 => ExpressionKind::TypeOperator(Box::new(TypeOperatorIr {
            operator: match payload.byte()? {
                0 => TypeOperator::InstanceOf,
                1 => TypeOperator::NotInstanceOf,
                2 => TypeOperator::Cast,
                3 => TypeOperator::SafeCast,
                4 => TypeOperator::ImplicitCast,
                5 => TypeOperator::ImplicitNotNull,
                6 => TypeOperator::ImplicitCoercionToUnit,
                tag => return Err(malformed(format!("unknown type operator {tag}"))),
            },
            type_operand: read_type(payload)?,
            ty: read_type(payload)?,
            argument: read_expression(payload)?,
        })),
        12 => ExpressionKind::GetImplicitArgument(ValueId(payload.u32()?)),
        13 => ExpressionKind::GetInitializerParameter(ValueId(payload.u32()?)),
        22 => ExpressionKind::GetUpdatedValue(
            ValueId(payload.u32()?),
            update_origin(payload.byte()?)?,
        ),
        tag => return Err(malformed(format!("unknown expression kind {tag}"))),
    };
    Ok(ExpressionIr { span, kind })
}

fn read_loop(payload: &mut Payload) -> io::Result<LoopIr> {
    let post_test = payload.byte()? != 0;
    let label = match payload.byte()? {
        0 => None,
        _ => Some(payload.string()?),
    };
    let leading = (!post_test).then(|| read_expression(payload)).transpose()?;
    let body = match payload.byte()? {
        0 => LoopBodyIr::Empty,
        1 => LoopBodyIr::Expression(read_expression(payload)?),
        2 => LoopBodyIr::Braced {
            span: read_span(payload)?,
            statements: payload.list(read_statement)?,
        },
        tag => return Err(malformed(format!("unknown loop body {tag}"))),
    };
    let condition = match leading {
        Some(condition) => condition,
        None => read_expression(payload)?,
    };
    Ok(LoopIr {
        post_test,
        label,
        condition,
        body,
    })
}

fn read_call_origin(tag: u8) -> io::Result<CallOrigin> {
    Ok(match tag {
        0 => CallOrigin::None,
        1 => CallOrigin::Eqeq,
        2 => CallOrigin::Excleq,
        3 => CallOrigin::Eqeqeq,
        4 => CallOrigin::Excleqeq,
        5 => CallOrigin::Lt,
        6 => CallOrigin::Lteq,
        7 => CallOrigin::Gt,
        8 => CallOrigin::Gteq,
        9 => CallOrigin::GetProperty,
        10 => CallOrigin::Plus,
        11 => CallOrigin::Minus,
        12 => CallOrigin::Mul,
        13 => CallOrigin::Div,
        14 => CallOrigin::Perc,
        15 => CallOrigin::In,
        16 => CallOrigin::NotIn,
        17 => CallOrigin::Range,
        18 => CallOrigin::RangeUntil,
        _ => CallOrigin::Update(update_origin(tag - 18)?),
    })
}

fn read_when_origin(tag: u8) -> io::Result<WhenOrigin> {
    Ok(match tag {
        0 => WhenOrigin::None,
        1 => WhenOrigin::If,
        2 => WhenOrigin::When,
        3 => WhenOrigin::AndAnd,
        4 => WhenOrigin::OrOr,
        _ => return Err(malformed(format!("unknown when origin {tag}"))),
    })
}

fn read_constant(payload: &mut Payload) -> io::Result<Constant> {
    Ok(match payload.byte()? {
        0 => Constant::Boolean(payload.byte()? != 0),
        1 => Constant::Int(payload.i32()?),
        2 => Constant::Long(payload.i64()?),
        3 => Constant::String(payload.string()?),
        4 => Constant::Null(read_type(payload)?),
        5 => Constant::Byte(payload.byte()? as i8),
        6 => Constant::Short(payload.i16()?),
        7 => Constant::Char(payload.u16()?),
        8 => Constant::FloatBits(payload.u32()?),
        9 => Constant::DoubleBits(payload.u64()?),
        10 => Constant::UByte(payload.byte()?),
        11 => Constant::UShort(payload.u16()?),
        12 => Constant::UInt(payload.u32()?),
        13 => Constant::ULong(payload.u64()?),
        tag => return Err(malformed(format!("unknown constant kind {tag}"))),
    })
}

fn read_span(payload: &mut Payload) -> io::Result<Span> {
    Ok(Span {
        start: payload.i32()?,
        end: payload.i32()?,
    })
}

fn put_u32(payload: &mut Vec<u8>, value: u32) {
    payload.extend_from_slice(&value.to_be_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty_plugin_api::ir::{ClassName, Classifier, TypeIdentity};

    fn int() -> TypeIdentity {
        TypeIdentity {
            classifier: Classifier::Class {
                class: ClassName {
                    package: "kotlin".into(),
                    classes: vec!["Int".into()],
                },
                arguments: Vec::new(),
            },
            nullable: false,
            annotations: Vec::new(),
        }
    }

    /// `fun f() = 7`, private.
    fn module() -> ModuleIr {
        ModuleIr {
            files: vec![FileIr {
                path: "/a.kt".into(),
                package: String::new(),
                text: "fun f() = 7".into(),
                properties: Vec::new(),
                functions: vec![FunctionIr {
                    span: Span { start: 0, end: 11 },
                    name: "f".into(),
                    visibility: Visibility::Private,
                    modality: Modality::Final,
                    is_operator: false,
                    is_infix: false,
                    generated_by: None,
                    parameters: Vec::new(),
                    return_type: int(),
                    annotations: Vec::new(),
                    body: Some(BodyIr {
                        span: Span { start: 10, end: 11 },
                        statements: vec![StatementIr::Expression(ExpressionIr {
                            span: Span { start: 11, end: 11 },
                            kind: ExpressionKind::Return(Box::new(ExpressionIr {
                                span: Span { start: 10, end: 11 },
                                kind: ExpressionKind::Constant(Constant::Int(7)),
                            })),
                        })],
                    }),
                }],
                classes: Vec::new(),
            }],
        }
    }

    #[test]
    fn a_module_is_framed_file_by_file_with_each_elements_offsets_first() {
        let int = int();
        let mut payload = Vec::new();
        put_module(&mut payload, &module());
        let mut expected = vec![0, 0, 0, 1];
        put_str(&mut expected, "/a.kt");
        put_str(&mut expected, "");
        put_str(&mut expected, "fun f() = 7");
        // One function, its offsets, its name, private, final, neither operator nor infix, not
        // generated, no parameters.
        expected.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 11]);
        put_str(&mut expected, "f");
        expected.extend_from_slice(&[2, 0, 0, 0, 0, 0, 0, 0, 0]);
        put_type(&mut expected, &int);
        // No annotations.
        expected.extend_from_slice(&[0, 0, 0, 0]);
        // A body, its offsets and one statement: an expression returning the constant 7.
        expected.extend_from_slice(&[1, 0, 0, 0, 10, 0, 0, 0, 11, 0, 0, 0, 1]);
        expected.extend_from_slice(&[1, 0, 0, 0, 11, 0, 0, 0, 11, 3]);
        expected.extend_from_slice(&[0, 0, 0, 10, 0, 0, 0, 11, 0, 1, 0, 0, 0, 7]);
        // No properties.
        expected.extend_from_slice(&[0, 0, 0, 0]);
        // No classes.
        expected.extend_from_slice(&[0, 0, 0, 0]);
        assert_eq!(payload, expected);
    }

    /// The host frames the module its plugins leave as krusty frames the module it sends, with
    /// kotlinc's offsets for elements a plugin made without a source position.
    #[test]
    fn a_framed_module_reads_back_with_offsets_kotlinc_leaves_undefined() {
        let mut module = module();
        let function = &mut module.files[0].functions[0];
        function.body.as_mut().unwrap().statements.insert(
            0,
            StatementIr::Variable(VariableIr {
                span: Span::UNDEFINED,
                name: "tmp0".into(),
                ty: int(),
                mutable: true,
                temporary: false,
                initializer: Some(ExpressionIr {
                    span: Span::SYNTHETIC,
                    kind: ExpressionKind::Constant(Constant::Long(-1 << 40)),
                }),
            }),
        );
        function
            .body
            .as_mut()
            .unwrap()
            .statements
            .push(StatementIr::Expression(ExpressionIr {
                span: Span::UNDEFINED,
                kind: ExpressionKind::Call(Box::new(CallIr {
                    callee: Callee::Module {
                        file: 0,
                        function: 0,
                    },
                    origin: CallOrigin::Eqeq,
                    ty: int(),
                    type_arguments: vec![int()],
                    arguments: vec![
                        None,
                        Some(ExpressionIr {
                            span: Span { start: 3, end: 4 },
                            kind: ExpressionKind::Constant(Constant::Int(-7)),
                        }),
                    ],
                })),
            }));
        function.body.as_mut().unwrap().statements.extend([
            StatementIr::Expression(ExpressionIr {
                span: Span::UNDEFINED,
                kind: ExpressionKind::Block(Box::new(BlockIr {
                    ty: int(),
                    origin: BlockOrigin::None,
                    statements: vec![StatementIr::Expression(ExpressionIr {
                        span: Span::UNDEFINED,
                        kind: ExpressionKind::StringConcatenation(vec![
                            ExpressionIr {
                                span: Span::UNDEFINED,
                                kind: ExpressionKind::Constant(Constant::String("a".into())),
                            },
                            ExpressionIr {
                                span: Span::UNDEFINED,
                                kind: ExpressionKind::GetValue(ValueId(0)),
                            },
                        ]),
                    })],
                })),
            }),
            StatementIr::Expression(ExpressionIr {
                span: Span::UNDEFINED,
                kind: ExpressionKind::FunctionExpression(Box::new(FunctionExpressionIr {
                    ty: int(),
                    function_span: Span::UNDEFINED,
                    parameters: vec![ParameterIr {
                        span: Span::UNDEFINED,
                        name: "p".into(),
                        ty: int(),
                        annotations: Vec::new(),
                        default: None,
                    }],
                    return_type: int(),
                    body: BodyIr {
                        span: Span::UNDEFINED,
                        statements: vec![StatementIr::Expression(ExpressionIr {
                            span: Span::UNDEFINED,
                            kind: ExpressionKind::Return(Box::new(ExpressionIr {
                                span: Span::UNDEFINED,
                                kind: ExpressionKind::GetValue(ValueId(1)),
                            })),
                        })],
                    },
                })),
            }),
            StatementIr::Expression(ExpressionIr {
                span: Span::UNDEFINED,
                kind: ExpressionKind::When(Box::new(WhenIr {
                    ty: int(),
                    origin: WhenOrigin::AndAnd,
                    branches: vec![BranchIr {
                        span: Span::UNDEFINED,
                        condition: ExpressionIr {
                            span: Span::UNDEFINED,
                            kind: ExpressionKind::Constant(Constant::Boolean(true)),
                        },
                        result: ExpressionIr {
                            span: Span::UNDEFINED,
                            kind: ExpressionKind::Throw(Box::new(ExpressionIr {
                                span: Span::UNDEFINED,
                                kind: ExpressionKind::Constant(Constant::Int(1)),
                            })),
                        },
                    }],
                })),
            }),
            StatementIr::Expression(ExpressionIr {
                span: Span::UNDEFINED,
                kind: ExpressionKind::Try(Box::new(TryIr {
                    ty: int(),
                    try_result: Box::new(ExpressionIr {
                        span: Span::UNDEFINED,
                        kind: ExpressionKind::Constant(Constant::Int(2)),
                    }),
                    catches: vec![CatchIr {
                        span: Span::UNDEFINED,
                        parameter: VariableIr {
                            span: Span::UNDEFINED,
                            name: "e".into(),
                            ty: int(),
                            mutable: false,
                            temporary: false,
                            initializer: None,
                        },
                        result: ExpressionIr {
                            span: Span::UNDEFINED,
                            kind: ExpressionKind::Constant(Constant::Int(3)),
                        },
                    }],
                    finally: Some(Box::new(ExpressionIr {
                        span: Span::UNDEFINED,
                        kind: ExpressionKind::Constant(Constant::Int(4)),
                    })),
                })),
            }),
        ]);
        let mut framed = Vec::new();
        put_module(&mut framed, &module);
        let mut payload = Payload(&framed);
        assert_eq!(read_module(&mut payload).unwrap(), module);
        assert!(payload.0.is_empty());
    }

    #[test]
    fn primitive_scalar_constants_round_trip_exact_values_and_bits() {
        let constants = [
            Constant::Byte(-128),
            Constant::Byte(127),
            Constant::Short(-32768),
            Constant::Short(32767),
            Constant::Char(b'Z' as u16),
            Constant::Char(0xD800),
            Constant::FloatBits((-0.0f32).to_bits()),
            Constant::FloatBits(f32::NAN.to_bits()),
            Constant::DoubleBits((-0.0f64).to_bits()),
            Constant::DoubleBits(f64::NAN.to_bits()),
            Constant::UByte(u8::MAX),
            Constant::UShort(u16::MAX),
            Constant::UInt(u32::MAX),
            Constant::ULong(u64::MAX),
        ];
        for constant in constants {
            let mut framed = Vec::new();
            put_constant(&mut framed, &constant);
            let mut payload = Payload(&framed);
            assert_eq!(read_constant(&mut payload).unwrap(), constant);
            assert!(payload.0.is_empty());
        }
    }

    #[test]
    fn classes_member_calls_and_get_object_round_trip() {
        let int = int();
        let mut module = module();
        let property = PropertyIr {
            span: Span { start: 3, end: 12 },
            accessors: Span { start: 3, end: 8 },
            name: "count".into(),
            visibility: Visibility::Private,
            modality: Modality::Final,
            mutable: true,
            constant: false,
            ty: int.clone(),
            initializer: Some(ExpressionIr {
                span: Span { start: 11, end: 12 },
                kind: ExpressionKind::Constant(Constant::Int(1)),
            }),
            annotations: Vec::new(),
            field_annotations: Vec::new(),
            getter_annotations: Vec::new(),
            setter_annotations: Vec::new(),
        };
        module.files[0].properties.push(property.clone());
        module.files[0].classes.push(ClassIr {
            properties: vec![property],
            span: Span { start: 0, end: 20 },
            name: "Boxer".into(),
            outer: None,
            companion: false,
            kind: ClassKind::Class,
            visibility: Visibility::Internal,
            modality: Modality::Open,
            super_types: vec![TypeIdentity {
                classifier: Classifier::Class {
                    class: ClassName {
                        package: "kotlin".into(),
                        classes: vec!["Any".into()],
                    },
                    arguments: Vec::new(),
                },
                nullable: false,
                annotations: Vec::new(),
            }],
            annotations: Vec::new(),
            constructor: Some(ConstructorIr {
                span: Span { start: 6, end: 9 },
                annotations: Vec::new(),
                visibility: Visibility::Private,
                parameters: vec![ParameterIr {
                    span: Span { start: 7, end: 8 },
                    name: "held".into(),
                    ty: int.clone(),
                    annotations: Vec::new(),
                    default: None,
                }],
            }),
            secondary_constructors: Vec::new(),
            initializers: Vec::new(),
            functions: vec![FunctionIr {
                span: Span { start: 2, end: 18 },
                name: "helper".into(),
                visibility: Visibility::Protected,
                modality: Modality::Final,
                is_operator: false,
                is_infix: false,
                generated_by: None,
                parameters: Vec::new(),
                return_type: int.clone(),
                annotations: Vec::new(),
                body: Some(BodyIr {
                    span: Span { start: 10, end: 18 },
                    statements: vec![
                        StatementIr::Expression(ExpressionIr {
                            span: Span::UNDEFINED,
                            kind: ExpressionKind::GetObject(ClassName {
                                package: "pkg".into(),
                                classes: vec!["Obj".into()],
                            }),
                        }),
                        StatementIr::Expression(ExpressionIr {
                            span: Span::UNDEFINED,
                            kind: ExpressionKind::Call(Box::new(CallIr {
                                callee: Callee::ModuleMember {
                                    file: 0,
                                    class: 0,
                                    function: 0,
                                    inherited_by: None,
                                },
                                origin: CallOrigin::None,
                                ty: int,
                                type_arguments: Vec::new(),
                                arguments: vec![Some(ExpressionIr {
                                    span: Span::UNDEFINED,
                                    kind: ExpressionKind::GetImplicitArgument(ValueId(0)),
                                })],
                            })),
                        }),
                    ],
                }),
            }],
        });
        module.files[0].classes.push(ClassIr {
            span: Span { start: 12, end: 19 },
            name: "Companion".into(),
            outer: Some(0),
            companion: true,
            kind: ClassKind::Object,
            visibility: Visibility::Public,
            modality: Modality::Final,
            super_types: Vec::new(),
            annotations: Vec::new(),
            constructor: None,
            secondary_constructors: Vec::new(),
            initializers: Vec::new(),
            functions: Vec::new(),
            properties: Vec::new(),
        });
        let mut framed = Vec::new();
        put_module(&mut framed, &module);
        let mut payload = Payload(&framed);
        assert_eq!(read_module(&mut payload).unwrap(), module);
        assert!(payload.0.is_empty());
    }
}
