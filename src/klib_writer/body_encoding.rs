//! The wire encoding of a [`super::body_tree`] body into one IR file's tables.
//!
//! Field numbers follow Kotlin 2.4's `KotlinIr.proto`, the layout [`crate::metadata::klib_ir`]
//! decodes: an `IrExpression` carries its type in field 2 and its operation in the field the
//! operation's kind owns.

use super::body_tree::{
    BodyCatch, BodyExprId, BodyKind, BodyLambda, BodyLoop, BodyStatement, BodyVariable, CallTarget,
    FunctionBody, InlinedCall, JumpKind, ValueRef, VariableName,
};
use super::ir_tables::{
    lattice, symbol, IrTables, ParameterNames, CLASS_SYMBOL, CONSTRUCTOR_SYMBOL, FIELD_SYMBOL,
    FUNCTION_SYMBOL, PROPERTY_SYMBOL, RETURNABLE_BLOCK_SYMBOL, VALUE_PARAMETER_SYMBOL,
};
use crate::fx_hash::HashMap;
use crate::ir::IrConst;
use crate::metadata::protobuf::Pb;
use crate::types::{Ty, TyKind};

const VARIABLE_SYMBOL: u64 = 8;
/// A local function's flags: `local` visibility, `final` modality.
const LOCAL_FUNCTION_FLAGS: u64 = 5 << 1;

/// Writes the bodies of one function into `tables`.
pub(super) struct BodyEncoder<'t> {
    pub(super) tables: &'t mut IrTables,
    /// The function's own symbol, which its `return`s target.
    pub(super) function: u64,
    /// The symbol of each physical parameter slot.
    pub(super) parameters: &'t [u64],
    /// The nearest declaration owning nested functions in a prepared file with file-local symbols.
    local_function_owner: Option<u32>,
    /// Each type parameter in scope with its symbol.
    pub(super) type_parameters: &'t [(Ty, u64)],
    locals: HashMap<u32, u64>,
    /// The file-wide id of each of the body's loops.
    loops: HashMap<u32, u32>,
    /// The symbol of each lambda's local function, and of each of its value parameters.
    lambdas: HashMap<u32, u64>,
    lambda_parameters: HashMap<(u32, u32), u64>,
    /// The `@ParameterName` of each lambda value parameter that a reference's function type names.
    lambda_parameter_names: HashMap<(u32, u32), String>,
    return_blocks: HashMap<u32, u64>,
    temporaries: u32,
}

impl<'t> BodyEncoder<'t> {
    pub(super) fn new(
        tables: &'t mut IrTables,
        function: u64,
        parameters: &'t [u64],
        type_parameters: &'t [(Ty, u64)],
    ) -> Self {
        let local_function_owner = tables.prepared_package.map(|_| (function >> 8) as u32);
        Self {
            tables,
            function,
            local_function_owner,
            parameters,
            type_parameters,
            locals: HashMap::default(),
            loops: HashMap::default(),
            lambdas: HashMap::default(),
            lambda_parameters: HashMap::default(),
            lambda_parameter_names: HashMap::default(),
            return_blocks: HashMap::default(),
            temporaries: 0,
        }
    }

    /// The constructor call `call` of `body`, written as the annotation application a declaration
    /// records: the call itself, with no expression around it.
    pub(super) fn annotation(&mut self, body: &FunctionBody, call: BodyExprId) -> Pb {
        let call = body.expr(call);
        debug_assert!(matches!(call.kind, BodyKind::ConstructorCall { .. }));
        let ty = self.ty(call.ty);
        self.operation(body, &call.kind, ty).1
    }

    /// The block body `body`, as an entry of the body table.
    pub(super) fn block_body(&mut self, body: &FunctionBody) -> u32 {
        self.statements_body(body, &body.statements)
    }

    /// A block body of `statements`, as an entry of the body table.
    fn statements_body(&mut self, body: &FunctionBody, statements: &[BodyStatement]) -> u32 {
        let mut block = Pb::new();
        for statement in statements {
            let statement = self.statement(body, statement);
            block.repeated_message(1, &statement);
        }
        let mut encoded = Pb::new();
        encoded.field_message(4, &block);
        self.tables.body(encoded.canonical().into_bytes())
    }

    /// The expression `expression` of `body`, as an entry of the body table.
    pub(super) fn expression_body(&mut self, body: &FunctionBody, expression: BodyExprId) -> u32 {
        let expression = self.expression(body, expression);
        self.tables.body(expression.canonical().into_bytes())
    }

    fn statement(&mut self, body: &FunctionBody, statement: &BodyStatement) -> Pb {
        let mut encoded = Pb::new();
        match statement {
            BodyStatement::Expression(expression) => {
                let expression = self.expression(body, *expression);
                encoded.field_message(3, &expression);
            }
            BodyStatement::Variable(variable) => {
                let variable = self.variable(body, variable);
                let mut declaration = Pb::new();
                declaration.field_message(9, &variable);
                encoded.field_message(2, &declaration);
            }
        }
        encoded
    }

    fn variable(&mut self, body: &FunctionBody, variable: &BodyVariable) -> Pb {
        let signature = self.tables.local_signature();
        let declared = symbol(signature, VARIABLE_SYMBOL);
        let initializer = variable
            .initializer
            .as_ref()
            .map(|initializer| self.expression(body, *initializer));
        // The initializer runs before the variable is in scope, so it is encoded first.
        self.locals.insert(variable.local, declared);
        let origin = variable.origin;
        let name = match &variable.name {
            VariableName::Source(name) => name.clone(),
            VariableName::InlineArgument(index) => format!("tmp{index}"),
            VariableName::Temporary(role) => {
                let number = self.temporaries;
                self.temporaries += 1;
                match role {
                    Some(role) => format!("tmp{number}_{role}"),
                    None => format!("tmp{number}"),
                }
            }
        };
        let mut base = Pb::new();
        base.field_varint(1, declared);
        base.field_varint(2, u64::from(self.tables.string(origin)));
        if variable.mutable {
            base.field_varint(4, crate::klib_lowering::local_values::IS_VAR);
        }
        let ty = self.ty(variable.ty);
        let name = self.tables.string(&name);
        let mut encoded = Pb::new();
        encoded.field_message(1, &base);
        encoded.field_varint(2, lattice(name, ty));
        if let Some(initializer) = initializer {
            encoded.field_message(3, &initializer);
        }
        encoded
    }

    fn expression(&mut self, body: &FunctionBody, expression: BodyExprId) -> Pb {
        let expression = body.expr(expression);
        let ty = match &expression.kind {
            // A callable reference's function type names the parameters of its declaration.
            BodyKind::Lambda(lambda) if lambda.parameter_names.iter().any(Option::is_some) => {
                let names = lambda
                    .parameter_names
                    .iter()
                    .map(|name| name.as_deref())
                    .collect::<Vec<_>>();
                self.ty_named(
                    expression.ty,
                    ParameterNames {
                        own: None,
                        arguments: &names,
                    },
                )
            }
            BodyKind::GetValue(ValueRef::LambdaParameter { lambda, index }) => {
                let name = self.lambda_parameter_names.get(&(*lambda, *index)).cloned();
                self.ty_named(
                    expression.ty,
                    ParameterNames {
                        own: name.as_deref(),
                        arguments: &[],
                    },
                )
            }
            _ => self.ty(expression.ty),
        };
        let mut encoded = Pb::new();
        encoded.field_varint(2, u64::from(ty));
        let (field, operation) = self.operation(body, &expression.kind, ty);
        encoded.field_message(field, &operation);
        encoded
    }

    fn operation(&mut self, body: &FunctionBody, kind: &BodyKind, ty: u32) -> (u32, Pb) {
        let mut operation = Pb::new();
        let field = match kind {
            BodyKind::Const(constant) => {
                self.constant(constant, &mut operation);
                5
            }
            BodyKind::GetValue(value) => {
                operation.field_varint(1, self.value(*value));
                6
            }
            BodyKind::GetFunctionValue(value) => {
                operation.field_varint(1, self.value(*value));
                let origin = self.tables.string("VARIABLE_AS_FUNCTION");
                operation.field_varint(2, u64::from(origin));
                6
            }
            BodyKind::SetValue { target, value } => {
                operation.field_varint(1, self.value(*target));
                let value = self.expression(body, *value);
                operation.field_message(2, &value);
                operation.field_varint(3, u64::from(self.tables.string("EQ")));
                7
            }
            BodyKind::Absent => 44,
            BodyKind::Call {
                target,
                type_arguments,
                arguments,
                origin,
            } => {
                operation.field_varint(1, self.callee(target, FUNCTION_SYMBOL));
                if let Some(origin) = origin {
                    operation.field_varint(4, u64::from(self.tables.string(origin)));
                }
                self.arguments(body, arguments, 5, &mut operation);
                self.type_arguments(type_arguments, 6, &mut operation);
                8
            }
            BodyKind::Block { statements, origin } => {
                for statement in statements {
                    let statement = self.statement(body, statement);
                    operation.repeated_message(1, &statement);
                }
                if let Some(origin) = origin {
                    operation.field_varint(2, u64::from(self.tables.string(origin)));
                }
                10
            }
            BodyKind::Return(value) => {
                operation.field_varint(1, self.function);
                let value = self.expression(body, *value);
                operation.field_message(2, &value);
                12
            }
            BodyKind::InlineReturn { block, value } => {
                operation.field_varint(1, self.return_blocks[block]);
                operation.field_message(2, &self.expression(body, *value));
                12
            }
            BodyKind::InlinedCall(expansion) => {
                return (10, self.inlined_call(body, ty, expansion))
            }
            BodyKind::When { branches, origin } => {
                for (condition, result) in branches {
                    let mut branch = Pb::new();
                    let condition = self.expression(body, *condition);
                    branch.field_message(1, &condition);
                    let result = self.expression(body, *result);
                    branch.field_message(2, &result);
                    let mut statement = Pb::new();
                    statement.field_message(5, &branch);
                    operation.repeated_message(1, &statement);
                }
                if let Some(origin) = origin {
                    operation.field_varint(2, u64::from(self.tables.string(origin)));
                }
                13
            }
            BodyKind::TypeOperator {
                operator,
                operand,
                argument,
            } => {
                operation.field_varint(1, *operator as u64);
                let operand = self.ty(*operand);
                operation.field_varint(2, u64::from(operand));
                let argument = self.expression(body, *argument);
                operation.field_message(3, &argument);
                14
            }
            BodyKind::GetObject(class) => {
                operation.field_varint(1, self.tables.class_symbol(*class));
                17
            }
            BodyKind::ClassReference { class, class_type } => {
                operation.field_varint(1, self.tables.class_symbol(*class));
                let class_type = self.ty(*class_type);
                operation.field_varint(2, u64::from(class_type));
                19
            }
            BodyKind::TypeParameterClassReference { parameter } => {
                let symbol = self
                    .tables
                    .type_parameter_symbol(*parameter, self.type_parameters);
                operation.field_varint(1, symbol);
                let class_type = self.ty(*parameter);
                operation.field_varint(2, u64::from(class_type));
                19
            }
            BodyKind::GetEnumValue { classifier, name } => {
                operation.field_varint(1, self.tables.enum_entry_symbol(*classifier, name));
                20
            }
            BodyKind::ConstructorCall {
                target,
                constructor_type_arguments,
                type_arguments,
                arguments,
                origin,
            } => {
                operation.field_varint(1, self.callee(target, CONSTRUCTOR_SYMBOL));
                operation.field_varint(2, u64::from(*constructor_type_arguments));
                if let Some(origin) = origin {
                    operation.field_varint(4, u64::from(self.tables.string(origin)));
                }
                self.arguments(body, arguments, 5, &mut operation);
                self.type_arguments(type_arguments, 6, &mut operation);
                9
            }
            BodyKind::DelegatingConstructorCall {
                target,
                type_arguments,
                arguments,
            } => {
                operation.field_varint(1, self.callee(target, CONSTRUCTOR_SYMBOL));
                self.arguments(body, arguments, 3, &mut operation);
                self.type_arguments(type_arguments, 4, &mut operation);
                26
            }
            BodyKind::EnumConstructorCall {
                target,
                type_arguments,
                arguments,
                omitted_arguments,
            } => {
                operation.field_varint(1, self.callee(target, CONSTRUCTOR_SYMBOL));
                self.arguments(body, arguments, 3, &mut operation);
                // An argument the call leaves out is an `IrMissingExpression`.
                for _ in 0..*omitted_arguments {
                    let mut missing = Pb::new();
                    missing.field_message(44, &Pb::new());
                    operation.repeated_message(3, &missing);
                }
                self.type_arguments(type_arguments, 4, &mut operation);
                27
            }
            BodyKind::InstanceInitializerCall(class) => {
                let signature =
                    crate::metadata::id_signature::KlibPublicIdSignature::classifier(*class);
                let class = self.tables.public_signature(&signature);
                operation.field_varint(1, symbol(class, CLASS_SYMBOL));
                28
            }
            BodyKind::GetField { property, receiver } => {
                let access = self.field_access(body, property, *receiver);
                operation.field_message(1, &access);
                15
            }
            BodyKind::SetField {
                property,
                receiver,
                value,
            } => {
                let access = self.field_access(body, property, *receiver);
                operation.field_message(1, &access);
                let value = self.expression(body, *value);
                operation.field_message(2, &value);
                16
            }
            BodyKind::StringConcat(parts) => {
                for part in parts {
                    let part = self.expression(body, *part);
                    operation.repeated_message(1, &part);
                }
                29
            }
            BodyKind::Loop(found) => {
                let encoded = self.loop_(body, found);
                operation.field_message(1, &encoded);
                if found.post_test {
                    25
                } else {
                    24
                }
            }
            BodyKind::Jump { kind, loop_id } => {
                operation.field_varint(1, u64::from(self.loops[loop_id]));
                match kind {
                    JumpKind::Break => 22,
                    JumpKind::Continue => 23,
                }
            }
            BodyKind::Vararg { element, elements } => {
                let element = self.ty(*element);
                operation.field_varint(1, u64::from(element));
                for (value, spread) in elements {
                    let value = self.expression(body, *value);
                    let mut encoded = Pb::new();
                    if *spread {
                        let mut spread = Pb::new();
                        spread.field_message(1, &value);
                        encoded.field_message(2, &spread);
                    } else {
                        encoded.field_message(1, &value);
                    }
                    operation.repeated_message(2, &encoded);
                }
                32
            }
            BodyKind::Lambda(lambda) => {
                let overridden = self.tables.public_signature(&lambda.overridden);
                if let Some(target) = &lambda.reflection_target {
                    let signature = self.tables.target_signature(target);
                    operation.field_varint(2, symbol(signature, FUNCTION_SYMBOL));
                }
                operation.field_varint(3, symbol(overridden, FUNCTION_SYMBOL));
                let invoke = self.local_function(body, lambda);
                operation.field_message(4, &invoke);
                if let Some(origin) = lambda.origin {
                    operation.field_varint(6, u64::from(self.tables.string(origin)));
                }
                41
            }
            BodyKind::DelegatedPropertyReference { property, getter } => {
                let signature = self.tables.public_signature(property);
                operation.field_varint(2, symbol(signature, PROPERTY_SYMBOL));
                let getter = self.local_function(body, getter);
                operation.field_message(3, &getter);
                let origin = self.tables.string("PROPERTY_REFERENCE_FOR_DELEGATE");
                operation.field_varint(5, u64::from(origin));
                42
            }
            BodyKind::LambdaReturn { lambda, value } => {
                operation.field_varint(1, self.lambdas[lambda]);
                let value = self.expression(body, *value);
                operation.field_message(2, &value);
                12
            }
            BodyKind::Throw(value) => {
                let value = self.expression(body, *value);
                operation.field_message(1, &value);
                30
            }
            BodyKind::Try {
                body: result,
                catches,
                finally,
            } => {
                let result = self.expression(body, *result);
                operation.field_message(1, &result);
                for catch in catches {
                    let catch = self.catch(body, catch);
                    let mut statement = Pb::new();
                    statement.field_message(6, &catch);
                    operation.repeated_message(2, &statement);
                }
                if let Some(finally) = finally {
                    let finally = self.expression(body, *finally);
                    operation.field_message(3, &finally);
                }
                31
            }
        };
        (field, operation)
    }

    fn inlined_call(&mut self, body: &FunctionBody, ty: u32, expansion: &InlinedCall) -> Pb {
        let mut arguments = Pb::new();
        for argument in &expansion.arguments {
            arguments.repeated_message(1, &self.statement(body, argument));
        }
        let origin = self.tables.string("INLINE_ARGS_CONTAINER");
        arguments.field_varint(2, u64::from(origin));

        let signature = self.tables.local_signature();
        let target = symbol(signature, RETURNABLE_BLOCK_SYMBOL);
        self.return_blocks.insert(expansion.return_block, target);
        // The copied body starts its own temporary numbering. Argument expressions belong
        // to the caller, so they have already consumed any caller temporaries they declare.
        let caller_temporaries = std::mem::take(&mut self.temporaries);
        let mut inlined_body = Pb::new();
        for statement in &expansion.statements {
            inlined_body.repeated_message(1, &self.statement(body, statement));
        }
        self.temporaries = caller_temporaries;
        self.return_blocks.remove(&expansion.return_block);

        let mut inlined = Pb::new();
        inlined.field_varint(1, self.callee(&expansion.target, FUNCTION_SYMBOL));
        inlined.field_message(3, &inlined_body);
        // The common body writer has no Kotlin source coordinates. Kotlin IR uses -1 for an
        // undefined offset, while the entry still names the source the inlined body came from.
        inlined.field_varint(4, u64::MAX);
        inlined.field_varint(5, u64::MAX);
        inlined.field_varint(6, u64::from(self.tables.source_file_entry(&expansion.file)));

        let mut return_body = Pb::new();
        return_body.repeated_message(1, &expression_statement(ty, 43, &inlined));
        let mut returnable = Pb::new();
        returnable.field_varint(1, target);
        returnable.field_message(2, &return_body);
        arguments.repeated_message(1, &expression_statement(ty, 11, &returnable));
        arguments
    }

    fn callee(&mut self, target: &CallTarget, kind: u64) -> u64 {
        let signature = self.tables.target_signature(target);
        symbol(signature, kind)
    }

    fn arguments(
        &mut self,
        body: &FunctionBody,
        arguments: &[BodyExprId],
        field: u32,
        into: &mut Pb,
    ) {
        for argument in arguments {
            let argument = self.expression(body, *argument);
            into.repeated_message(field, &argument);
        }
    }

    /// A call's type arguments. The argument a call binds to the capture of a projection is
    /// written as the type kotlinc approximates it by: `out T` is `T`, and a star is the bound of
    /// its type parameter.
    fn type_arguments(&mut self, type_arguments: &[Ty], field: u32, into: &mut Pb) {
        let type_arguments = type_arguments
            .iter()
            .map(|ty| match ty.kind() {
                TyKind::OutProjection(inner) | TyKind::StarProjection(inner) => {
                    u64::from(self.ty(inner))
                }
                _ => u64::from(self.ty(*ty)),
            })
            .collect::<Vec<_>>();
        into.field_packed_varints(field, &type_arguments);
    }

    /// `FieldAccessCommon`: the field's symbol and the instance it belongs to.
    fn field_access(
        &mut self,
        body: &FunctionBody,
        property: &crate::metadata::id_signature::KlibPublicIdSignature,
        receiver: Option<BodyExprId>,
    ) -> Pb {
        let field = self.tables.field_signature(property);
        let mut access = Pb::new();
        access.field_varint(1, symbol(field, FIELD_SYMBOL));
        if let Some(receiver) = receiver {
            let receiver = self.expression(body, receiver);
            access.field_message(3, &receiver);
        }
        access
    }

    /// `IrLoop`: its id, condition, body and origin. The condition is encoded after the body, whose
    /// variables a `do`-`while` condition reads.
    fn loop_(&mut self, body: &FunctionBody, found: &BodyLoop) -> Pb {
        let id = self.tables.loop_id();
        self.loops.insert(found.id, id);
        let loop_body = self.expression(body, found.body);
        let condition = self.expression(body, found.condition);
        let mut encoded = Pb::new();
        encoded.field_varint(1, u64::from(id));
        encoded.field_message(2, &condition);
        encoded.field_message(4, &loop_body);
        encoded.field_varint(5, u64::from(self.tables.string(found.origin)));
        encoded
    }

    /// The local function a lambda invokes: `IrFunction`, a local final function whose body
    /// returns to it.
    fn local_function(&mut self, body: &FunctionBody, lambda: &BodyLambda) -> Pb {
        let signature = match self.local_function_owner {
            Some(owner) => self.tables.file_local_signature(owner),
            None => self.tables.local_signature(),
        };
        let function = symbol(signature, FUNCTION_SYMBOL);
        self.lambdas.insert(lambda.id, function);
        let mut base = Pb::new();
        base.field_varint(1, function);
        base.field_varint(
            2,
            u64::from(self.tables.string("LOCAL_FUNCTION_FOR_LAMBDA")),
        );
        let suspend = u64::from(lambda.suspend)
            << crate::metadata::function_flags::IS_SUSPEND.trailing_zeros();
        base.field_varint(4, LOCAL_FUNCTION_FLAGS | suspend);
        let result = self.ty(lambda.result);
        let name = self.tables.string(&lambda.name);
        let mut function_base = Pb::new();
        function_base.field_message(1, &base);
        function_base.field_varint(2, lattice(name, result));
        for (index, (name, ty)) in (0u32..).zip(&lambda.parameters) {
            let parameter = symbol(self.tables.local_signature(), VALUE_PARAMETER_SYMBOL);
            self.lambda_parameters.insert((lambda.id, index), parameter);
            let mut base = Pb::new();
            base.field_varint(1, parameter);
            // Kotlin 2.5 marks the parameters of a callable reference's adapter.
            let origin = if lambda.reflection_target.is_some()
                && self.tables.marks_reference_adapter_parameters
            {
                "ADAPTER_PARAMETER_FOR_CALLABLE_REFERENCE"
            } else {
                "DEFINED"
            };
            base.field_varint(2, u64::from(self.tables.string(origin)));
            let parameter_name = lambda
                .parameter_names
                .get(index as usize)
                .and_then(Option::as_deref);
            if let Some(parameter_name) = parameter_name {
                self.lambda_parameter_names
                    .insert((lambda.id, index), parameter_name.to_owned());
            }
            let ty = self.ty_named(
                *ty,
                ParameterNames {
                    own: parameter_name,
                    arguments: &[],
                },
            );
            let name = self.tables.string(name);
            let mut encoded = Pb::new();
            encoded.field_message(1, &base);
            encoded.field_varint(2, lattice(name, ty));
            if index == 0 && lambda.extension_receiver {
                function_base.field_message(5, &encoded);
            } else {
                function_base.repeated_message(6, &encoded);
            }
        }
        let enclosing_declaration = self.local_function_owner;
        if enclosing_declaration.is_some() {
            self.local_function_owner = Some(signature);
        }
        let entry = self.statements_body(body, &lambda.statements);
        self.local_function_owner = enclosing_declaration;
        function_base.field_varint(7, u64::from(entry));
        let mut encoded = Pb::new();
        encoded.field_message(1, &function_base);
        encoded
    }

    /// `IrCatch`: the parameter, declared before the result that reads it.
    fn catch(&mut self, body: &FunctionBody, catch: &BodyCatch) -> Pb {
        let parameter = self.variable(body, &catch.parameter);
        let result = self.expression(body, catch.result);
        let mut encoded = Pb::new();
        encoded.field_message(1, &parameter);
        encoded.field_message(2, &result);
        encoded
    }

    fn constant(&mut self, constant: &IrConst, encoded: &mut Pb) {
        match constant {
            IrConst::Null => encoded.field_varint(1, 0),
            IrConst::Boolean(value) => encoded.field_varint(2, u64::from(*value)),
            IrConst::Char(value) => encoded.field_varint(3, u64::from(*value)),
            IrConst::Byte(value) => encoded.field_varint(4, i64::from(*value) as u64),
            IrConst::Short(value) => encoded.field_varint(5, i64::from(*value) as u64),
            IrConst::Float(value) => encoded.field_fixed32(8, value.to_bits()),
            IrConst::Int(value) => encoded.field_varint(6, i64::from(*value) as u64),
            IrConst::Long(value) => encoded.field_varint(7, *value as u64),
            IrConst::Double(value) => encoded.field_fixed64(9, value.to_bits()),
            IrConst::String(value) => {
                let index = self.tables.string(
                    value
                        .as_str()
                        .expect("the tree admits only well-formed strings"),
                );
                encoded.field_varint(10, u64::from(index));
            }
            _ => unreachable!("the tree admits no other constant"),
        }
    }

    fn value(&self, value: ValueRef) -> u64 {
        match value {
            ValueRef::Parameter(slot) => self.parameters[slot as usize],
            ValueRef::Local(local) => self.locals[&local],
            ValueRef::LambdaParameter { lambda, index } => self.lambda_parameters[&(lambda, index)],
        }
    }

    pub(super) fn ty(&mut self, ty: Ty) -> u32 {
        self.ty_named(ty, ParameterNames::default())
    }

    fn ty_named(&mut self, ty: Ty, names: ParameterNames<'_>) -> u32 {
        let ty = if ty == Ty::Null {
            Ty::nullable(Ty::Nothing)
        } else {
            ty
        };
        self.tables.ty_named(ty, self.type_parameters, &names)
    }
}

fn expression_statement(ty: u32, field: u32, operation: &Pb) -> Pb {
    let mut expression = Pb::new();
    expression.field_varint(2, u64::from(ty));
    expression.field_message(field, operation);
    let mut statement = Pb::new();
    statement.field_message(3, &expression);
    statement
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::id_signature::KlibPublicIdSignature;

    #[test]
    fn nested_prepared_functions_are_owned_by_the_enclosing_function() {
        let mut tables = IrTables::default();
        let package = tables.package_signature(&[]);
        tables.prepared_package = Some(package);
        let root = tables.file_local_signature(package);
        let function = symbol(root, FUNCTION_SYMBOL);
        let mut body = FunctionBody::default();
        let function_class =
            KlibPublicIdSignature::classifier(crate::types::TypeName::from("kotlin/Function0"));
        let lambda = |id, statements| BodyLambda {
            parameter_names: Vec::new(),
            id,
            name: "<anonymous>".to_string(),
            extension_receiver: false,
            parameters: Vec::new(),
            result: Ty::Unit,
            statements,
            overridden: function_class.member_function("invoke", "invoke(){}"),
            reflection_target: None,
            origin: None,
            suspend: false,
        };
        let nested = body.push(
            Ty::fun(Vec::new(), Ty::Unit),
            BodyKind::Lambda(Box::new(lambda(1, Vec::new()))),
        );
        let outer = lambda(0, vec![BodyStatement::Expression(nested)]);
        let mut encoder = BodyEncoder::new(&mut tables, function, &[], &[]);
        let _ = encoder.local_function(&body, &outer);

        let outer = (encoder.lambdas[&0] >> 8) as usize;
        let nested = (encoder.lambdas[&1] >> 8) as usize;
        assert_eq!(
            encoder.tables.signatures[outer],
            [0x12, 4, 8, root as u8, 16, 2],
        );
        assert_eq!(
            encoder.tables.signatures[nested],
            [0x12, 4, 8, outer as u8, 16, 3],
        );
        assert_eq!(encoder.local_function_owner, Some(root));
    }

    #[test]
    fn suspend_lambda_local_function_carries_is_suspend_flag() {
        fn take_varint(bytes: &[u8], cursor: &mut usize) -> u64 {
            let mut value = 0u64;
            for shift in (0..64).step_by(7) {
                let byte = bytes[*cursor];
                *cursor += 1;
                value |= u64::from(byte & 0x7f) << shift;
                if byte & 0x80 == 0 {
                    return value;
                }
            }
            panic!("oversized test varint")
        }

        fn message_field(bytes: &[u8], target: u64) -> &[u8] {
            let mut cursor = 0;
            while cursor < bytes.len() {
                let tag = take_varint(bytes, &mut cursor);
                let field = tag >> 3;
                match tag & 7 {
                    0 => {
                        take_varint(bytes, &mut cursor);
                    }
                    2 => {
                        let len = take_varint(bytes, &mut cursor) as usize;
                        let slice = &bytes[cursor..cursor + len];
                        cursor += len;
                        if field == target {
                            return slice;
                        }
                    }
                    other => panic!("unexpected wire type {other}"),
                }
            }
            panic!("missing message field {target}")
        }

        fn varint_field(bytes: &[u8], target: u64) -> u64 {
            let mut cursor = 0;
            while cursor < bytes.len() {
                let tag = take_varint(bytes, &mut cursor);
                let field = tag >> 3;
                match tag & 7 {
                    0 => {
                        let value = take_varint(bytes, &mut cursor);
                        if field == target {
                            return value;
                        }
                    }
                    2 => {
                        let len = take_varint(bytes, &mut cursor) as usize;
                        cursor += len;
                    }
                    other => panic!("unexpected wire type {other}"),
                }
            }
            panic!("missing varint field {target}")
        }

        let flags_for = |suspend: bool| -> u64 {
            let mut tables = IrTables::default();
            let function_class =
                KlibPublicIdSignature::classifier(crate::types::TypeName::from(if suspend {
                    "kotlin/coroutines/SuspendFunction0"
                } else {
                    "kotlin/Function0"
                }));
            let body = FunctionBody::default();
            let lambda = BodyLambda {
                parameter_names: Vec::new(),
                id: 0,
                name: "<anonymous>".to_string(),
                extension_receiver: false,
                parameters: Vec::new(),
                result: Ty::Unit,
                statements: Vec::new(),
                overridden: function_class.member_function("invoke", "invoke(){}"),
                reflection_target: None,
                origin: Some("LAMBDA"),
                suspend,
            };
            let root = symbol(tables.local_signature(), FUNCTION_SYMBOL);
            let mut encoder = BodyEncoder::new(&mut tables, root, &[], &[]);
            let encoded = encoder.local_function(&body, &lambda).into_bytes();
            let function_base = message_field(&encoded, 1);
            let decl_base = message_field(function_base, 1);
            varint_field(decl_base, 4)
        };

        let is_suspend = crate::metadata::function_flags::IS_SUSPEND;
        assert_eq!(flags_for(false) & is_suspend, 0);
        assert_ne!(flags_for(true) & is_suspend, 0);
    }
}
