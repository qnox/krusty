//! A module function the plugin IR returns, as a KLIB IR function whose body the shared KLIB body
//! lowering consumes like any other.
//!
//! The function is the public declaration the caller names; its values are file-local declarations
//! numbered from the slot the caller gives. What the plugin IR carries beyond what is lowered here
//! is refused by what it is, never approximated.

use krusty_plugin_api::ir::{
    CallIr, CallableIdentity, Callee, ClassName, Classifier, Constant, ExpressionIr,
    ExpressionKind, FunctionIr, TypeIdentity, ValueId,
};

use crate::metadata::id_signature::KlibPublicIdSignature;
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrArguments, KlibIrBody, KlibIrDeclarationBase, KlibIrExprId, KlibIrExprKind,
    KlibIrFunction, KlibIrMemberAccess, KlibIrNullability, KlibIrParameter, KlibIrStatement,
    KlibIrType, KlibIrTypeId, KlibIrVariable,
};
use crate::metadata::klib_ir::{KlibIrConstant, KlibIrSignature, KlibIrSymbol, KlibIrSymbolKind};
use crate::types::type_name;

mod module_signature;

pub use module_signature::module_function_signature;

use super::local_values::IS_VAR;

/// The symbol each external callee of a plugin function was bound to before lowering. Lowering
/// only reads it; the binding runs at the plugin boundary.
#[derive(Debug, Default)]
pub struct ExternalCallees(Vec<(CallableIdentity, KlibIrSymbol)>);

impl ExternalCallees {
    /// The table of a function that calls nothing outside the module.
    pub fn none() -> Self {
        Self::default()
    }

    /// Record the symbol `callee` is bound to.
    pub fn insert(&mut self, callee: CallableIdentity, symbol: KlibIrSymbol) {
        self.0.push((callee, symbol));
    }

    /// The symbol `callee` was bound to.
    pub fn symbol(&self, callee: &CallableIdentity) -> Option<&KlibIrSymbol> {
        self.0
            .iter()
            .find_map(|(bound, symbol)| (bound == callee).then_some(symbol))
    }
}

/// A function and the arena that holds its types, values and expressions.
pub struct KlibFunction {
    pub arena: KlibIrArena,
    pub function: KlibIrFunction,
}

/// `function` as the KLIB IR function the `signature` names: the public signature of a function
/// that is not private, a file-local one for a private function, which two files may each declare. Its parameters and variables
/// are declarations local to the `file`th file, numbered from `slot` in value order.
///
/// A call to the module's own function links that function's public signature, which only the
/// caller knows: `module_function` gives its signature for the `function`th function of the `file`th file.
/// A call to a classpath declaration links the symbol the plugin boundary bound it to in
/// `callees`; an identity the table does not hold is refused.
pub fn klib_function(
    function: &FunctionIr,
    signature: KlibIrSignature,
    file: u32,
    slot: u32,
    module_function: &dyn Fn(u32, u32) -> Option<KlibIrSignature>,
    callees: &ExternalCallees,
) -> Result<KlibFunction, String> {
    let mut builder = Builder {
        module_function,
        callees,
        arena: KlibIrArena::default(),
        file,
        next_slot: slot,
        values: Vec::new(),
    };
    let symbol = KlibIrSymbol {
        kind: KlibIrSymbolKind::Function,
        signature,
    };
    let annotated = !function.annotations.is_empty()
        || function
            .parameters
            .iter()
            .any(|parameter| !parameter.annotations.is_empty());
    if annotated {
        return Err("an annotated declaration".to_string());
    }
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
    if function.is_operator || function.is_infix {
        return Err("an operator or infix function".to_string());
    }
    let Some(body) = &function.body else {
        return Err("an abstract function".to_string());
    };
    for statement in &body.statements {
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
    module_function: &'a dyn Fn(u32, u32) -> Option<KlibIrSignature>,
    callees: &'a ExternalCallees,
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
            ExpressionKind::GetInitializerParameter(_) => {
                Err("a property initialized from a constructor parameter in a function body".into())
            }
            ExpressionKind::GetValue(id)
            | ExpressionKind::GetImplicitArgument(id)
            | ExpressionKind::GetUpdatedValue(id, _) => {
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
            ExpressionKind::SetValue { value, to, .. } => {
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
            ExpressionKind::DelegatingConstructorCall(_)
            | ExpressionKind::InstanceInitializerCall => {
                Err("a constructor's delegation in a function body".into())
            }
            ExpressionKind::Block(_)
            | ExpressionKind::StringConcatenation(_)
            | ExpressionKind::FunctionExpression(_)
            | ExpressionKind::When(_)
            | ExpressionKind::Throw(_)
            | ExpressionKind::Try(_)
            | ExpressionKind::GetObject(_)
            | ExpressionKind::GetEnumValue { .. }
            | ExpressionKind::SetField(_)
            | ExpressionKind::TypeOperator(_)
            | ExpressionKind::Loop(_)
            | ExpressionKind::Break(_)
            | ExpressionKind::Continue(_) => Err(
                "krusty's KLIB plugin function lowering does not cover this expression yet".into(),
            ),
        }
    }

    fn call(&mut self, call: &CallIr, function: &KlibIrSymbol) -> Result<KlibIrExprId, String> {
        let symbol = match &call.callee {
            Callee::Module { file, function } => {
                let signature = (self.module_function)(*file, *function).ok_or_else(|| {
                    format!("the module function {function} of file {file}, which has no signature")
                })?;
                KlibIrSymbol {
                    kind: KlibIrSymbolKind::Function,
                    signature,
                }
            }
            Callee::External(callee) => self
                .callees
                .symbol(callee)
                .cloned()
                .ok_or("a call to a classpath declaration the plugin boundary did not bind")?,
            Callee::ModuleMember { .. }
            | Callee::ModuleAccessor { .. }
            | Callee::ModuleConstructor { .. } => {
                return Err(
                    "krusty's KLIB plugin function lowering does not cover module member calls yet"
                        .into(),
                );
            }
        };
        let constructor = symbol.kind == KlibIrSymbolKind::Constructor;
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
        let access = KlibIrMemberAccess {
            symbol,
            arguments: KlibIrArguments::Flat(arguments),
            type_arguments,
            origin: None,
        };
        // A Kotlin constructor declares no type parameters of its own: every type argument of
        // the call is the class's.
        let kind = if constructor {
            KlibIrExprKind::ConstructorCall {
                access,
                constructor_type_arguments: 0,
            }
        } else {
            KlibIrExprKind::Call {
                access,
                super_qualifier: None,
            }
        };
        Ok(self.arena.push_expr(Some(ty), kind))
    }

    fn constant(&mut self, constant: &Constant) -> Result<(KlibIrTypeId, KlibIrConstant), String> {
        Ok(match constant {
            Constant::Boolean(value) => (
                self.simple("kotlin/Boolean"),
                KlibIrConstant::Boolean(*value),
            ),
            Constant::Byte(value) => (self.simple("kotlin/Byte"), KlibIrConstant::Byte(*value)),
            Constant::Short(value) => (self.simple("kotlin/Short"), KlibIrConstant::Short(*value)),
            Constant::Int(value) => (self.simple("kotlin/Int"), KlibIrConstant::Int(*value)),
            Constant::Long(value) => (self.simple("kotlin/Long"), KlibIrConstant::Long(*value)),
            Constant::FloatBits(bits) => (
                self.simple("kotlin/Float"),
                KlibIrConstant::Float(f32::from_bits(*bits)),
            ),
            Constant::DoubleBits(bits) => (
                self.simple("kotlin/Double"),
                KlibIrConstant::Double(f64::from_bits(*bits)),
            ),
            Constant::Char(value) => (self.simple("kotlin/Char"), KlibIrConstant::Char(*value)),
            Constant::String(value) => (
                self.simple("kotlin/String"),
                KlibIrConstant::String(value.clone()),
            ),
            // As kotlinc writes them: the signed carrier's constant with the unsigned type.
            Constant::UByte(value) => (
                self.simple("kotlin/UByte"),
                KlibIrConstant::Byte(*value as i8),
            ),
            Constant::UShort(value) => (
                self.simple("kotlin/UShort"),
                KlibIrConstant::Short(*value as i16),
            ),
            Constant::UInt(value) => (
                self.simple("kotlin/UInt"),
                KlibIrConstant::Int(*value as i32),
            ),
            Constant::ULong(value) => (
                self.simple("kotlin/ULong"),
                KlibIrConstant::Long(*value as i64),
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
    use crate::plugin_callee_binding::fixture::Fixture;
    use crate::plugin_callee_binding::{bind_external_callees, ClasspathPackages, PackageFragment};
    use krusty_plugin_api::ir::{
        AnnotationIr, BodyIr, CallIr, CallableIdentity, CallableKind, Callee, ClassName,
        Classifier, Constant, ExpressionIr, ExpressionKind, FunctionIr, Modality, ParameterIr,
        Span, StatementIr, TypeIdentity, TypeParameterOwner, ValueId, VariableIr, Visibility,
    };

    struct NoClasspath;

    impl ClasspathPackages for NoClasspath {
        fn fragments(&self, _: &[String]) -> Vec<PackageFragment<'_>> {
            Vec::new()
        }
    }

    fn public(name: &str) -> KlibPublicIdSignature {
        KlibPublicIdSignature::classifier(type_name(&format!("demo/{name}")))
    }

    fn bound(call: &FunctionIr) -> ExternalCallees {
        bind_external_callees(call, &Fixture::open()).unwrap()
    }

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
            modality: Modality::Final,
            is_operator: false,
            is_infix: false,
            generated_by: None,
            parameters: vec![ParameterIr {
                span,
                name: "a".to_string(),
                ty: kotlin("Int"),
                annotations: Vec::new(),
                default: None,
            }],
            return_type: kotlin("Int"),
            annotations: Vec::new(),
            body: Some(BodyIr {
                span,
                statements: vec![
                    StatementIr::Variable(VariableIr {
                        span,
                        name: "x".to_string(),
                        ty: kotlin("Int"),
                        mutable: true,
                        temporary: false,
                        initializer: Some(at(ExpressionKind::Constant(Constant::Int(1)))),
                    }),
                    StatementIr::Expression(at(ExpressionKind::SetValue {
                        value: ValueId(1),
                        to: Box::new(at(ExpressionKind::GetValue(ValueId(0)))),
                        origin: None,
                    })),
                    StatementIr::Expression(at(ExpressionKind::Return(Box::new(at(
                        ExpressionKind::GetValue(ValueId(1)),
                    ))))),
                ],
            }),
        }
    }

    #[test]
    fn a_function_with_values_and_a_return_becomes_a_klib_function_with_a_block_body() {
        let KlibFunction { arena, function } = klib_function(
            &function(),
            KlibIrSignature::Public(public("f")),
            0,
            7,
            &|_, _| None,
            &ExternalCallees::none(),
        )
        .unwrap();
        let parameter = &function.regular_parameters[0];
        assert_eq!(function.name, "f");
        assert_eq!(parameter.name, "a");
        assert_eq!(function.base.symbol.kind, KlibIrSymbolKind::Function);
        assert_eq!(
            function.base.symbol.signature,
            KlibIrSignature::Public(public("f"))
        );
        assert_eq!(
            parameter.base.symbol.signature,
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

    /// `fun g(): Int { return f(1) }` calling the module's `f`.
    fn caller(callee: Callee, arguments: Vec<Option<ExpressionIr>>) -> FunctionIr {
        let span = Span { start: 0, end: 1 };
        FunctionIr {
            span,
            name: "g".to_string(),
            visibility: Visibility::Public,
            modality: Modality::Final,
            is_operator: false,
            is_infix: false,
            generated_by: None,
            parameters: Vec::new(),
            return_type: kotlin("Int"),
            annotations: Vec::new(),
            body: Some(BodyIr {
                span,
                statements: vec![StatementIr::Expression(at(ExpressionKind::Return(
                    Box::new(at(ExpressionKind::Call(Box::new(CallIr {
                        callee,
                        origin: krusty_plugin_api::ir::CallOrigin::None,
                        ty: kotlin("Int"),
                        type_arguments: Vec::new(),
                        arguments,
                    })))),
                )))],
            }),
        }
    }

    #[test]
    fn a_private_function_and_its_callers_use_file_local_signatures() {
        let call = caller(
            Callee::Module {
                file: 1,
                function: 0,
            },
            vec![Some(at(ExpressionKind::Constant(Constant::Int(1))))],
        );
        let own = KlibIrSignature::FileLocal { file: 1, slot: 5 };
        let callee = KlibIrSignature::FileLocal { file: 1, slot: 9 };
        let KlibFunction { arena, function } = klib_function(
            &call,
            own.clone(),
            1,
            20,
            &|file, function| (file == 1 && function == 0).then(|| callee.clone()),
            &ExternalCallees::none(),
        )
        .unwrap();
        assert_eq!(function.base.symbol.signature, own);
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
        assert_eq!(access.symbol.signature, callee);
    }

    #[test]
    fn a_call_to_a_module_function_links_the_callees_public_signature() {
        let call = caller(
            Callee::Module {
                file: 0,
                function: 3,
            },
            vec![Some(at(ExpressionKind::Constant(Constant::Int(1))))],
        );
        let KlibFunction { arena, function } = klib_function(
            &call,
            KlibIrSignature::Public(public("g")),
            0,
            20,
            &|file, function| {
                (file == 0 && function == 3).then(|| KlibIrSignature::Public(public("f")))
            },
            &ExternalCallees::none(),
        )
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
            KlibIrSignature::Public(public("f"))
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
    fn a_call_to_a_function_the_module_does_not_sign_is_refused() {
        let call = caller(
            Callee::Module {
                file: 0,
                function: 9,
            },
            Vec::new(),
        );
        let error = klib_function(
            &call,
            KlibIrSignature::Public(public("g")),
            0,
            20,
            &|_, _| None,
            &ExternalCallees::none(),
        )
        .err()
        .unwrap();
        assert_eq!(
            error,
            "the module function 9 of file 0, which has no signature"
        );
    }

    #[test]
    fn an_annotated_declaration_is_refused() {
        let mut function = caller(
            Callee::Module {
                file: 0,
                function: 0,
            },
            Vec::new(),
        );
        function.annotations.push(AnnotationIr {
            class: ClassName {
                package: "kotlin".into(),
                classes: vec!["Deprecated".into()],
            },
            arguments: Vec::new(),
        });
        let error = klib_function(
            &function,
            KlibIrSignature::Public(public("g")),
            0,
            20,
            &|_, _| None,
            &ExternalCallees::none(),
        )
        .err()
        .unwrap();
        assert_eq!(error, "an annotated declaration");
    }

    fn bounded() -> Callee {
        let parameter = || TypeIdentity {
            classifier: Classifier::TypeParameter {
                owner: TypeParameterOwner::Callable,
                index: 0,
                definitely_non_null: false,
            },
            nullable: false,
            annotations: Vec::new(),
        };
        Callee::External(Box::new(CallableIdentity {
            kind: CallableKind::Function {
                name: "bounded".to_string(),
            },
            package: "fixture.signatures".to_string(),
            classes: Vec::new(),
            type_parameters: 1,
            context_parameters: Vec::new(),
            extension_receiver: None,
            value_parameters: vec![parameter(), parameter()],
        }))
    }

    fn only_expression(function: &KlibFunction) -> &KlibIrExprKind {
        let Some(KlibIrBody::Block(statements)) = &function.function.body else {
            panic!("a block body: {:?}", function.function.body);
        };
        let KlibIrStatement::Expression(returned) = &statements[0] else {
            panic!("the return: {:?}", statements[0]);
        };
        let KlibIrExprKind::Return { value, .. } = &function.arena.expr(*returned).kind else {
            panic!("a return: {:?}", function.arena.expr(*returned));
        };
        &function.arena.expr(*value).kind
    }

    #[test]
    fn a_call_to_a_generic_classpath_function_links_its_public_signature() {
        let call = caller(
            bounded(),
            vec![
                Some(at(ExpressionKind::Constant(Constant::Int(1)))),
                Some(at(ExpressionKind::Constant(Constant::Int(2)))),
            ],
        );
        let lowered = klib_function(
            &call,
            KlibIrSignature::Public(public("g")),
            0,
            20,
            &|_, _| None,
            &bound(&call),
        )
        .unwrap();
        let KlibIrExprKind::Call { access, .. } = only_expression(&lowered) else {
            panic!("a call: {:?}", only_expression(&lowered));
        };
        let KlibIrSignature::Public(signature) = &access.symbol.signature else {
            panic!("a public signature: {:?}", access.symbol.signature);
        };
        assert_eq!(signature.declaration().segments(), ["bounded"]);
        assert_eq!(signature.package().segments(), ["fixture", "signatures"]);
    }

    #[test]
    fn a_call_to_a_classpath_constructor_is_a_constructor_call() {
        let callee = Callee::External(Box::new(CallableIdentity {
            kind: CallableKind::Constructor,
            package: "fixture.signatures".to_string(),
            classes: vec!["Derived".to_string()],
            type_parameters: 0,
            context_parameters: Vec::new(),
            extension_receiver: None,
            value_parameters: vec![kotlin("String")],
        }));
        let call = caller(
            callee,
            vec![Some(at(ExpressionKind::Constant(Constant::Int(1))))],
        );
        let lowered = klib_function(
            &call,
            KlibIrSignature::Public(public("g")),
            0,
            20,
            &|_, _| None,
            &bound(&call),
        )
        .unwrap();
        let KlibIrExprKind::ConstructorCall {
            access,
            constructor_type_arguments,
        } = only_expression(&lowered)
        else {
            panic!("a constructor call: {:?}", only_expression(&lowered));
        };
        assert_eq!(access.symbol.kind, KlibIrSymbolKind::Constructor);
        assert_eq!(*constructor_type_arguments, 0);
    }

    #[test]
    fn a_call_to_a_classpath_function_no_metadata_declares_is_refused_when_it_is_bound() {
        let call = caller(bounded(), Vec::new());
        let error = bind_external_callees(&call, &NoClasspath).unwrap_err();
        assert_eq!(
            error,
            "a call to a classpath declaration `fixture.signatures.bounded` that no metadata declares"
        );
    }

    #[test]
    fn a_call_the_boundary_did_not_bind_is_refused_without_a_lookup() {
        let call = caller(bounded(), Vec::new());
        let error = klib_function(
            &call,
            KlibIrSignature::Public(public("g")),
            0,
            20,
            &|_, _| None,
            &ExternalCallees::none(),
        )
        .err()
        .unwrap();
        assert_eq!(
            error,
            "a call to a classpath declaration the plugin boundary did not bind"
        );
    }
}
