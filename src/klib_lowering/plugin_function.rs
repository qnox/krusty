//! A module function the plugin IR returns, as a KLIB IR function whose body the shared KLIB body
//! lowering consumes like any other.
//!
//! The function and its values are file-local declarations numbered from the slot the caller
//! gives. What the plugin IR carries beyond constants, values and returns is refused by what it is,
//! never approximated.

use krusty_plugin_api::ir::{
    CallIr, Callee, ClassName, Classifier, Constant, ExpressionIr, ExpressionKind, FunctionIr,
    TypeIdentity, ValueId,
};

use crate::metadata::id_signature::KlibPublicIdSignature;
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrArguments, KlibIrBody, KlibIrDeclarationBase, KlibIrExprId, KlibIrExprKind,
    KlibIrFunction, KlibIrMemberAccess, KlibIrNullability, KlibIrParameter, KlibIrStatement,
    KlibIrType, KlibIrTypeId, KlibIrVariable,
};
use crate::metadata::klib_ir::{KlibIrConstant, KlibIrSignature, KlibIrSymbol, KlibIrSymbolKind};
use crate::types::type_name;

use super::local_values::IS_VAR;
use super::plugin_callee::callee_signature;

/// A function and the arena that holds its types, values and expressions.
pub struct KlibFunction {
    pub arena: KlibIrArena,
    pub function: KlibIrFunction,
}

/// `function` as a KLIB IR function of the `file`th file, whose own declaration is the file-local
/// signature at `slot`; its parameters and variables take the slots after it, in value order.
///
/// A call to the module's own function links that function's file-local signature, which only the
/// caller knows: `callee_slot` gives the slot of the `function`th function of the `file`th file.
pub fn klib_function(
    function: &FunctionIr,
    file: u32,
    slot: u32,
    callee_slot: &dyn Fn(u32, u32) -> Option<u32>,
) -> Result<KlibFunction, String> {
    let mut builder = Builder {
        callee_slot,
        arena: KlibIrArena::default(),
        file,
        next_slot: slot,
        values: Vec::new(),
    };
    let symbol = builder.declare(KlibIrSymbolKind::Function);
    let return_type = builder.ty(&function.return_type)?;
    let mut regular_parameters = Vec::new();
    for parameter in &function.parameters {
        let ty = builder.ty(&parameter.ty)?;
        let base = builder.base(KlibIrSymbolKind::ValueParameter);
        builder.values.push(Value {
            symbol: base.symbol.clone(),
            ty,
        });
        regular_parameters.push(KlibIrParameter {
            base,
            name: parameter.name.clone(),
            ty,
            vararg_element_type: None,
            default_value: None,
        });
    }
    let mut statements = Vec::new();
    for statement in &function.body.statements {
        statements.push(builder.statement(statement, &symbol)?);
    }
    let Builder { arena, .. } = builder;
    Ok(KlibFunction {
        arena,
        function: KlibIrFunction {
            base: KlibIrDeclarationBase {
                symbol,
                origin: "DEFINED".to_string(),
                flags: 0,
                annotations: Vec::new(),
            },
            name: function.name.clone(),
            constructor: false,
            type_parameters: Vec::new(),
            dispatch_receiver: None,
            context_parameters: Vec::new(),
            extension_receiver: None,
            regular_parameters,
            return_type,
            overridden: Vec::new(),
            companion_extension_class: None,
            prepared_inline_file: None,
            body: Some(KlibIrBody::Block(statements)),
        },
    })
}

/// A parameter or variable the body names by its [`ValueId`]: its symbol and its declared type.
struct Value {
    symbol: KlibIrSymbol,
    ty: KlibIrTypeId,
}

struct Builder<'a> {
    callee_slot: &'a dyn Fn(u32, u32) -> Option<u32>,
    arena: KlibIrArena,
    file: u32,
    next_slot: u32,
    values: Vec<Value>,
}

impl Builder<'_> {
    /// The next file-local symbol, of `kind`.
    fn declare(&mut self, kind: KlibIrSymbolKind) -> KlibIrSymbol {
        let slot = self.next_slot;
        self.next_slot += 1;
        KlibIrSymbol {
            kind,
            signature: KlibIrSignature::FileLocal {
                file: self.file,
                slot,
            },
        }
    }

    fn base(&mut self, kind: KlibIrSymbolKind) -> KlibIrDeclarationBase {
        KlibIrDeclarationBase {
            symbol: self.declare(kind),
            origin: "DEFINED".to_string(),
            flags: 0,
            annotations: Vec::new(),
        }
    }

    /// `identity` as an arena type, or what the KLIB IR cannot spell for it yet.
    fn ty(&mut self, identity: &TypeIdentity) -> Result<KlibIrTypeId, String> {
        let Classifier::Class { class, arguments } = &identity.classifier else {
            return Err("a type parameter".to_string());
        };
        if !arguments.is_empty() || !identity.annotations.is_empty() {
            return Err("a type with arguments or annotations".to_string());
        }
        let ClassName { package, classes } = class;
        let [simple] = classes.as_slice() else {
            return Err("a nested class".to_string());
        };
        let internal = if package.is_empty() {
            simple.clone()
        } else {
            format!("{}/{simple}", package.replace('.', "/"))
        };
        Ok(self.arena.push_type(KlibIrType::Simple {
            classifier: KlibIrSymbol {
                kind: KlibIrSymbolKind::Class,
                signature: KlibIrSignature::Public(KlibPublicIdSignature::classifier(type_name(
                    &internal,
                ))),
            },
            nullability: if identity.nullable {
                KlibIrNullability::MarkedNullable
            } else {
                KlibIrNullability::NotSpecified
            },
            arguments: Vec::new(),
            annotations: Vec::new(),
            abbreviation: None,
        }))
    }

    fn statement(
        &mut self,
        statement: &krusty_plugin_api::ir::StatementIr,
        function: &KlibIrSymbol,
    ) -> Result<KlibIrStatement, String> {
        match statement {
            krusty_plugin_api::ir::StatementIr::Variable(variable) => {
                let ty = self.ty(&variable.ty)?;
                let initializer = variable
                    .initializer
                    .as_ref()
                    .map(|initializer| self.expression(initializer, function))
                    .transpose()?;
                let mut base = self.base(KlibIrSymbolKind::Variable);
                if variable.mutable {
                    base.flags |= IS_VAR;
                }
                self.values.push(Value {
                    symbol: base.symbol.clone(),
                    ty,
                });
                let id = self.arena.push_variable(KlibIrVariable {
                    base,
                    name: variable.name.clone(),
                    ty,
                    initializer,
                });
                Ok(KlibIrStatement::Variable(id))
            }
            krusty_plugin_api::ir::StatementIr::Expression(expression) => Ok(
                KlibIrStatement::Expression(self.expression(expression, function)?),
            ),
        }
    }

    fn value(&self, id: ValueId) -> Result<&Value, String> {
        self.values
            .get(id.0 as usize)
            .ok_or_else(|| format!("the value {} the function does not declare", id.0))
    }

    fn expression(
        &mut self,
        expression: &ExpressionIr,
        function: &KlibIrSymbol,
    ) -> Result<KlibIrExprId, String> {
        match &expression.kind {
            ExpressionKind::Constant(constant) => {
                let (ty, constant) = self.constant(constant)?;
                Ok(self
                    .arena
                    .push_expr(Some(ty), KlibIrExprKind::Const(constant)))
            }
            ExpressionKind::GetValue(id) => {
                let value = self.value(*id)?;
                let (symbol, ty) = (value.symbol.clone(), value.ty);
                Ok(self.arena.push_expr(
                    Some(ty),
                    KlibIrExprKind::GetValue {
                        symbol,
                        origin: None,
                    },
                ))
            }
            ExpressionKind::SetValue { value, to } => {
                let symbol = self.value(*value)?.symbol.clone();
                let to = self.expression(to, function)?;
                let unit = self.simple("kotlin/Unit");
                Ok(self.arena.push_expr(
                    Some(unit),
                    KlibIrExprKind::SetValue {
                        symbol,
                        value: to,
                        origin: None,
                    },
                ))
            }
            ExpressionKind::Return(returned) => {
                let value = self.expression(returned, function)?;
                let nothing = self.simple("kotlin/Nothing");
                Ok(self.arena.push_expr(
                    Some(nothing),
                    KlibIrExprKind::Return {
                        target: function.clone(),
                        value,
                    },
                ))
            }
            ExpressionKind::Call(call) => self.call(call, function),
        }
    }

    fn call(&mut self, call: &CallIr, function: &KlibIrSymbol) -> Result<KlibIrExprId, String> {
        let signature = match &call.callee {
            Callee::Module { file, function } => {
                let slot = (self.callee_slot)(*file, *function).ok_or_else(|| {
                    format!("the module function {function} of file {file}, which has no slot")
                })?;
                KlibIrSignature::FileLocal { file: *file, slot }
            }
            Callee::External(callee) => KlibIrSignature::Public(callee_signature(callee)?),
        };
        let ty = self.ty(&call.ty)?;
        let mut type_arguments = Vec::new();
        for argument in &call.type_arguments {
            type_arguments.push(Some(self.ty(argument)?));
        }
        let mut arguments = Vec::new();
        for argument in &call.arguments {
            arguments.push(
                argument
                    .as_ref()
                    .map(|argument| self.expression(argument, function))
                    .transpose()?,
            );
        }
        Ok(self.arena.push_expr(
            Some(ty),
            KlibIrExprKind::Call {
                access: KlibIrMemberAccess {
                    symbol: KlibIrSymbol {
                        kind: KlibIrSymbolKind::Function,
                        signature,
                    },
                    arguments: KlibIrArguments::Flat(arguments),
                    type_arguments,
                    origin: None,
                },
                super_qualifier: None,
            },
        ))
    }

    fn constant(&mut self, constant: &Constant) -> Result<(KlibIrTypeId, KlibIrConstant), String> {
        Ok(match constant {
            Constant::Boolean(value) => (
                self.simple("kotlin/Boolean"),
                KlibIrConstant::Boolean(*value),
            ),
            Constant::Int(value) => (self.simple("kotlin/Int"), KlibIrConstant::Int(*value)),
            Constant::Long(value) => (self.simple("kotlin/Long"), KlibIrConstant::Long(*value)),
            Constant::String(value) => (
                self.simple("kotlin/String"),
                KlibIrConstant::String(value.clone()),
            ),
            Constant::Null(ty) => (self.ty(ty)?, KlibIrConstant::Null),
        })
    }

    /// The non-null type of the class `internal`, which has no arguments.
    fn simple(&mut self, internal: &str) -> KlibIrTypeId {
        self.arena.push_type(KlibIrType::Simple {
            classifier: KlibIrSymbol {
                kind: KlibIrSymbolKind::Class,
                signature: KlibIrSignature::Public(KlibPublicIdSignature::classifier(type_name(
                    internal,
                ))),
            },
            nullability: KlibIrNullability::NotSpecified,
            arguments: Vec::new(),
            annotations: Vec::new(),
            abbreviation: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::klib_ir::tree::{
        KlibIrArguments, KlibIrBody, KlibIrExprKind, KlibIrStatement,
    };
    use crate::metadata::klib_ir::{KlibIrConstant, KlibIrSignature, KlibIrSymbolKind};
    use krusty_plugin_api::ir::{
        BodyIr, CallIr, CallableIdentity, CallableKind, Callee, ClassName, Classifier, Constant,
        ExpressionIr, ExpressionKind, FunctionIr, ParameterIr, Span, StatementIr, TypeIdentity,
        ValueId, VariableIr, Visibility,
    };

    fn kotlin(name: &str) -> TypeIdentity {
        TypeIdentity {
            classifier: Classifier::Class {
                class: ClassName {
                    package: "kotlin".to_string(),
                    classes: vec![name.to_string()],
                },
                arguments: Vec::new(),
            },
            nullable: false,
            annotations: Vec::new(),
        }
    }

    fn at(kind: ExpressionKind) -> ExpressionIr {
        ExpressionIr {
            span: Span { start: 0, end: 1 },
            kind,
        }
    }

    /// `fun f(a: Int): Int { var x = 1; x = a; return x }`
    fn function() -> FunctionIr {
        let span = Span { start: 0, end: 1 };
        FunctionIr {
            span,
            name: "f".to_string(),
            visibility: Visibility::Public,
            parameters: vec![ParameterIr {
                span,
                name: "a".to_string(),
                ty: kotlin("Int"),
            }],
            return_type: kotlin("Int"),
            body: BodyIr {
                span,
                statements: vec![
                    StatementIr::Variable(VariableIr {
                        span,
                        name: "x".to_string(),
                        ty: kotlin("Int"),
                        mutable: true,
                        initializer: Some(at(ExpressionKind::Constant(Constant::Int(1)))),
                    }),
                    StatementIr::Expression(at(ExpressionKind::SetValue {
                        value: ValueId(1),
                        to: Box::new(at(ExpressionKind::GetValue(ValueId(0)))),
                    })),
                    StatementIr::Expression(at(ExpressionKind::Return(Box::new(at(
                        ExpressionKind::GetValue(ValueId(1)),
                    ))))),
                ],
            },
        }
    }

    #[test]
    fn a_function_with_values_and_a_return_becomes_a_klib_function_with_a_block_body() {
        let KlibFunction { arena, function } =
            klib_function(&function(), 0, 7, &|_, _| None).unwrap();
        let parameter = &function.regular_parameters[0];
        assert_eq!(function.name, "f");
        assert_eq!(parameter.name, "a");
        assert_eq!(function.base.symbol.kind, KlibIrSymbolKind::Function);
        assert_eq!(
            function.base.symbol.signature,
            KlibIrSignature::FileLocal { file: 0, slot: 7 }
        );
        let Some(KlibIrBody::Block(statements)) = &function.body else {
            panic!("a block body: {:?}", function.body);
        };
        assert_eq!(statements.len(), 3);
        let KlibIrStatement::Variable(variable) = &statements[0] else {
            panic!("the variable first: {:?}", statements[0]);
        };
        let variable = arena.variable(*variable);
        assert_eq!(variable.name, "x");
        assert_eq!(
            variable.base.flags,
            crate::klib_lowering::local_values::IS_VAR
        );
        let initializer = arena.expr(variable.initializer.unwrap());
        assert_eq!(
            initializer.kind,
            KlibIrExprKind::Const(KlibIrConstant::Int(1))
        );
        let KlibIrStatement::Expression(assignment) = &statements[1] else {
            panic!("the assignment second: {:?}", statements[1]);
        };
        let KlibIrExprKind::SetValue { symbol, value, .. } = &arena.expr(*assignment).kind else {
            panic!("a set: {:?}", arena.expr(*assignment));
        };
        assert_eq!(symbol, &variable.base.symbol);
        let KlibIrExprKind::GetValue { symbol, .. } = &arena.expr(*value).kind else {
            panic!("a get: {:?}", arena.expr(*value));
        };
        assert_eq!(symbol, &parameter.base.symbol);
        let KlibIrStatement::Expression(returned) = &statements[2] else {
            panic!("the return last: {:?}", statements[2]);
        };
        let KlibIrExprKind::Return { target, value } = &arena.expr(*returned).kind else {
            panic!("a return: {:?}", arena.expr(*returned));
        };
        assert_eq!(target, &function.base.symbol);
        let KlibIrExprKind::GetValue { symbol, .. } = &arena.expr(*value).kind else {
            panic!("a get: {:?}", arena.expr(*value));
        };
        assert_eq!(symbol, &variable.base.symbol);
    }

    /// `fun g(): Int { return f(1) }` where the module's `f` has the file-local slot 7.
    fn caller(callee: Callee, arguments: Vec<Option<ExpressionIr>>) -> FunctionIr {
        let span = Span { start: 0, end: 1 };
        FunctionIr {
            span,
            name: "g".to_string(),
            visibility: Visibility::Public,
            parameters: Vec::new(),
            return_type: kotlin("Int"),
            body: BodyIr {
                span,
                statements: vec![StatementIr::Expression(at(ExpressionKind::Return(
                    Box::new(at(ExpressionKind::Call(Box::new(CallIr {
                        callee,
                        ty: kotlin("Int"),
                        type_arguments: Vec::new(),
                        arguments,
                    })))),
                )))],
            },
        }
    }

    #[test]
    fn a_call_to_a_module_function_links_the_callees_file_local_signature() {
        let call = caller(
            Callee::Module {
                file: 0,
                function: 3,
            },
            vec![Some(at(ExpressionKind::Constant(Constant::Int(1))))],
        );
        let KlibFunction { arena, function } = klib_function(&call, 0, 20, &|file, function| {
            (file == 0 && function == 3).then_some(7)
        })
        .unwrap();
        let Some(KlibIrBody::Block(statements)) = &function.body else {
            panic!("a block body: {:?}", function.body);
        };
        let KlibIrStatement::Expression(returned) = &statements[0] else {
            panic!("the return: {:?}", statements[0]);
        };
        let KlibIrExprKind::Return { value, .. } = &arena.expr(*returned).kind else {
            panic!("a return: {:?}", arena.expr(*returned));
        };
        let KlibIrExprKind::Call { access, .. } = &arena.expr(*value).kind else {
            panic!("a call: {:?}", arena.expr(*value));
        };
        assert_eq!(access.symbol.kind, KlibIrSymbolKind::Function);
        assert_eq!(
            access.symbol.signature,
            KlibIrSignature::FileLocal { file: 0, slot: 7 }
        );
        let KlibIrArguments::Flat(arguments) = &access.arguments else {
            panic!("flat arguments: {:?}", access.arguments);
        };
        let [Some(argument)] = arguments.as_slice() else {
            panic!("one supplied argument: {arguments:?}");
        };
        assert_eq!(
            arena.expr(*argument).kind,
            KlibIrExprKind::Const(KlibIrConstant::Int(1))
        );
    }

    #[test]
    fn a_call_to_a_function_the_module_does_not_number_is_refused() {
        let call = caller(
            Callee::Module {
                file: 0,
                function: 9,
            },
            Vec::new(),
        );
        let error = klib_function(&call, 0, 20, &|_, _| None).err().unwrap();
        assert_eq!(error, "the module function 9 of file 0, which has no slot");
    }

    fn classpath(type_parameters: u32) -> Callee {
        Callee::External(Box::new(CallableIdentity {
            kind: CallableKind::Function {
                name: "assert".to_string(),
            },
            package: "kotlin".to_string(),
            classes: Vec::new(),
            type_parameters,
            context_parameters: Vec::new(),
            extension_receiver: None,
            value_parameters: vec![kotlin("Boolean")],
        }))
    }

    #[test]
    fn a_call_to_a_classpath_function_links_its_public_signature() {
        let call = caller(
            classpath(0),
            vec![Some(at(ExpressionKind::Constant(Constant::Boolean(true))))],
        );
        let KlibFunction { arena, function } = klib_function(&call, 0, 20, &|_, _| None).unwrap();
        let Some(KlibIrBody::Block(statements)) = &function.body else {
            panic!("a block body: {:?}", function.body);
        };
        let KlibIrStatement::Expression(returned) = &statements[0] else {
            panic!("the return: {:?}", statements[0]);
        };
        let KlibIrExprKind::Return { value, .. } = &arena.expr(*returned).kind else {
            panic!("a return: {:?}", arena.expr(*returned));
        };
        let KlibIrExprKind::Call { access, .. } = &arena.expr(*value).kind else {
            panic!("a call: {:?}", arena.expr(*value));
        };
        let KlibIrSignature::Public(signature) = &access.symbol.signature else {
            panic!("a public signature: {:?}", access.symbol.signature);
        };
        assert_eq!(signature.declaration().segments(), ["assert"]);
        assert_eq!(signature.package().segments(), ["kotlin"]);
    }

    #[test]
    fn a_call_to_a_classpath_function_the_identity_cannot_sign_is_refused() {
        let call = caller(classpath(1), Vec::new());
        let error = klib_function(&call, 0, 20, &|_, _| None).err().unwrap();
        assert_eq!(error, "a call to a generic classpath function");
    }
}
