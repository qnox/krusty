//! A module function the plugin IR returns, as a KLIB IR function whose body the shared KLIB body
//! lowering consumes like any other.
//!
//! The function and its values are file-local declarations numbered from the slot the caller
//! gives. What the plugin IR carries beyond constants, values and returns is refused by what it is,
//! never approximated.

use krusty_plugin_api::ir::{
    ClassName, Classifier, Constant, ExpressionIr, ExpressionKind, FunctionIr, TypeIdentity,
    ValueId,
};

use crate::metadata::id_signature::KlibPublicIdSignature;
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrBody, KlibIrDeclarationBase, KlibIrExprId, KlibIrExprKind, KlibIrFunction,
    KlibIrNullability, KlibIrParameter, KlibIrStatement, KlibIrType, KlibIrTypeId, KlibIrVariable,
};
use crate::metadata::klib_ir::{KlibIrConstant, KlibIrSignature, KlibIrSymbol, KlibIrSymbolKind};
use crate::types::type_name;

use super::local_values::IS_VAR;

/// A function and the arena that holds its types, values and expressions.
pub struct KlibFunction {
    pub arena: KlibIrArena,
    pub function: KlibIrFunction,
}

/// `function` as a KLIB IR function of the `file`th file, whose own declaration is the file-local
/// signature at `slot`; its parameters and variables take the slots after it, in value order.
pub fn klib_function(function: &FunctionIr, file: u32, slot: u32) -> Result<KlibFunction, String> {
    let mut builder = Builder {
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

struct Builder {
    arena: KlibIrArena,
    file: u32,
    next_slot: u32,
    values: Vec<Value>,
}

impl Builder {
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
            ExpressionKind::Call(_) => Err("a call".to_string()),
        }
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
    use crate::metadata::klib_ir::tree::{KlibIrBody, KlibIrExprKind, KlibIrStatement};
    use crate::metadata::klib_ir::{KlibIrConstant, KlibIrSignature, KlibIrSymbolKind};
    use krusty_plugin_api::ir::{
        BodyIr, ClassName, Classifier, Constant, ExpressionIr, ExpressionKind, FunctionIr,
        ParameterIr, Span, StatementIr, TypeIdentity, ValueId, VariableIr, Visibility,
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
        let KlibFunction { arena, function } = klib_function(&function(), 0, 7).unwrap();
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
}
