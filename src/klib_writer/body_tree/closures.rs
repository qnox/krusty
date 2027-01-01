//! Lambdas, callable references, function-value calls, and the boxes of variables closures
//! write, as kotlinc's serialized IR records them.

use super::{
    assigned_locals, call, BodyExprId, BodyKind, BodyLambda, CallTarget, Frame, Translation,
    ValueRef,
};
use crate::fx_hash::HashMap;
use crate::ir::{ExprId, IrExpr};
use crate::metadata::id_signature::{
    accessor_signature, callable_signature, Accessor, CallableShape, ClassScope,
    DeclarationContainer, KlibPublicIdSignature, Placement, PropertyShape, TypeParameterShape,
};
use crate::metadata::semantic::KotlinType;
use crate::types::{Ty, TyKind};

impl Translation<'_> {
    /// A lambda: its implementation function's body translated as the body of a local function,
    /// whose leading parameters read the values the lambda captures where they are declared.
    pub(super) fn lambda(
        &mut self,
        expression: ExprId,
        implementation: crate::ir::FunId,
        arity: u8,
        captures: &[ExprId],
    ) -> Option<BodyExprId> {
        let ir = self.scope.ir;
        // A lambda's value is a function of its implementation's own parameters.
        let function = ir.functions.get(implementation as usize)?;
        let suspend = ir.suspend_funs.contains(&implementation);
        let source_arity = usize::from(arity).checked_sub(usize::from(suspend))?;
        let ty = match ir.logical_type(expression) {
            Some(ty) if matches!(ty.kind(), TyKind::Fun(shape) if shape.suspend != suspend) => {
                return None;
            }
            // A lambda with a receiver keeps its function type, which the type tables write as
            // the function class marked `@ExtensionFunctionType`.
            Some(ty) if matches!(ty.kind(), TyKind::Fun(shape) if shape.has_receiver) => {
                function_class(ty)?;
                ty
            }
            Some(ty) => function_class(ty)?,
            None => {
                let family = if suspend {
                    "kotlin/coroutines/SuspendFunction"
                } else {
                    "kotlin/Function"
                };
                Ty::obj_args_name(
                    crate::types::TypeName::from(format!("{family}{source_arity}").as_str()),
                    &function
                        .params
                        .get(captures.len()..)?
                        .iter()
                        .copied()
                        .chain(std::iter::once(function.ret))
                        .collect::<Vec<_>>(),
                )
            }
        };
        let captured = captures
            .iter()
            .map(|capture| match ir.expr(*capture) {
                IrExpr::GetValue(slot) => self.value(*slot),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        self.local_function(LocalFunction {
            implementation,
            arity: source_arity,
            captured,
            ty,
            name: "<anonymous>".to_owned(),
            extension_receiver: matches!(ty.kind(), TyKind::Fun(shape) if shape.has_receiver),
            overridden_class: if suspend {
                "kotlin/coroutines/SuspendFunction"
            } else {
                "kotlin/Function"
            },
            reflection_target: None,
            origin: Some("LAMBDA"),
            parameter_names: Vec::new(),
            suspend,
        })
    }

    /// `::function`: the reference's adapter translated as the local function a reflective
    /// function value invokes, naming the referenced function as its reflection target.
    pub(super) fn callable_reference(
        &mut self,
        reference: &crate::ir::IrCallableReference,
    ) -> Option<BodyExprId> {
        let ir = self.scope.ir;
        let crate::ir::IrCallableReferenceTarget::Module(callable) = reference.target else {
            return None;
        };
        if !reference.captures.is_empty()
            || reference.bound_contexts != 0
            || reference.bound_receiver.is_some()
            || reference.adaptation.is_some()
            || reference.declaration_suspend
        {
            return None;
        }
        let function = *ir.checked_callable_functions.get(&callable)?;
        let (signature, _) = self.scope.declarations.get(function)?;
        let TyKind::Fun(shape) = reference.function_type.kind() else {
            return None;
        };
        // A reference's value is a `KFunctionN` of the function type's parameters and result.
        let arguments = shape
            .params
            .iter()
            .copied()
            .chain(std::iter::once(shape.ret))
            .collect::<Vec<_>>();
        let ty = Ty::obj_args_name(
            crate::types::TypeName::from(
                format!("kotlin/reflect/KFunction{}", shape.params.len()).as_str(),
            ),
            &arguments,
        );
        // kotlinc types the reference's parameters after the declaration's: a value parameter
        // keeps its name, a receiver has none.
        let identities = ir.function_parameter_identities(function)?;
        let declared = ir.functions.get(function as usize)?;
        let leading = usize::from(declared.dispatch_receiver.is_some());
        let parameter_names = std::iter::repeat_n(None, leading)
            .chain(identities.iter().map(|identity| {
                matches!(identity.role, crate::ir::IrParameterRole::Value)
                    .then(|| identity.source_name.clone())
                    .flatten()
            }))
            .collect::<Vec<_>>();
        if parameter_names.len() != shape.params.len() {
            return None;
        }
        self.local_function(LocalFunction {
            implementation: reference.adapter,
            arity: shape.params.len(),
            captured: Vec::new(),
            ty,
            name: ir.facts(function).source_name.as_ref()?.clone(),
            extension_receiver: false,
            overridden_class: "kotlin/reflect/KFunction",
            reflection_target: Some(signature.clone()),
            origin: None,
            parameter_names,
            suspend: false,
        })
    }

    /// The `KProperty1` a delegated member property hands its delegate: Kotlin IR writes it as a
    /// rich property reference to the property, whose getter is a local function reading the
    /// property through its accessor.
    pub(super) fn delegated_property_reference(
        &mut self,
        property: crate::fir::PropertyId,
        function_type: Ty,
    ) -> Option<BodyExprId> {
        let TyKind::Fun(shape) = function_type.kind() else {
            return None;
        };
        let [owner] = shape.params.as_slice() else {
            return None;
        };
        let (owner, value) = (*owner, shape.ret);
        if !self.supported(owner) || !self.supported(value) {
            return None;
        }
        let getter = self.property_accessor(property, false)?;
        let CallTarget::Accessor(accessor) = &getter else {
            return None;
        };
        let signature = accessor.property().clone();
        let name = member_property_name(self.scope.ir, property)?;
        let id = self.next_lambda;
        self.next_lambda += 1;
        let parameter = self.push(
            owner,
            BodyKind::GetValue(super::ValueRef::LambdaParameter {
                lambda: id,
                index: 0,
            }),
        )?;
        let read = self.push(value, call(getter.clone(), vec![parameter], None))?;
        let returned = self.push(
            Ty::Nothing,
            BodyKind::LambdaReturn {
                lambda: id,
                value: read,
            },
        )?;
        let class =
            KlibPublicIdSignature::classifier(crate::types::TypeName::from("kotlin/Function1"));
        let reference = Ty::obj_args_name(
            crate::types::TypeName::from("kotlin/reflect/KProperty1"),
            &[owner, value],
        );
        self.push(
            reference,
            BodyKind::DelegatedPropertyReference {
                property: signature,
                getter: Box::new(BodyLambda {
                    id,
                    name,
                    extension_receiver: false,
                    parameters: vec![("p0".to_owned(), owner)],
                    parameter_names: Vec::new(),
                    result: value,
                    statements: vec![super::BodyStatement::Expression(returned)],
                    overridden: class.member_function("invoke", "invoke(1:0){}"),
                    reflection_target: Some(getter),
                    origin: None,
                    suspend: false,
                }),
            },
        )
    }

    /// The read of the `$delegate` field of a delegated member property of `class`.
    pub(super) fn delegate_field_read(
        &mut self,
        receiver: ExprId,
        class: crate::ir::ClassId,
        index: u32,
    ) -> Option<BodyExprId> {
        let ir = self.scope.ir;
        let owner = ir.classes.get(class as usize)?;
        let at = owner
            .properties
            .iter()
            .position(|property| property.delegate_field == Some(index))?;
        let id = ir
            .local_property_layouts
            .iter()
            .find_map(|(id, layout)| match layout {
                crate::ir::IrLocalPropertyLayout::Member {
                    owner: layout_owner,
                    property: layout_at,
                    ..
                } if *layout_owner == owner.fq_name && *layout_at as usize == at => Some(*id),
                _ => None,
            })?;
        let CallTarget::Accessor(accessor) = self.property_accessor(id, false)? else {
            return None;
        };
        let ty = owner.fields.get(index as usize)?.ty;
        if !self.supported(ty) {
            return None;
        }
        let receiver = self.expr(receiver)?;
        self.push(
            ty,
            BodyKind::GetField {
                property: accessor.property().clone(),
                receiver: Some(receiver),
            },
        )
    }

    pub(super) fn local_function(&mut self, found: LocalFunction) -> Option<BodyExprId> {
        let ir = self.scope.ir;
        let function = ir.functions.get(found.implementation as usize)?;
        let captures = found.captured.len();
        if function.dispatch_receiver.is_some()
            || function.params.len() != captures + found.arity
            || !self.supported(found.ty)
            || !self.supported(function.ret)
            || ir.suspend_funs.contains(&found.implementation) != found.suspend
        {
            return None;
        }
        let TyKind::Obj(class, arguments) = function_class(found.ty)?.kind() else {
            return None;
        };
        let classifier = crate::libraries::function_classifiers::classifier(class)?;
        // Function and function-value classes take each parameter, then the result.
        if classifier.is_suspend() != found.suspend
            || classifier.arity() != found.arity
            || arguments.len() != found.arity + 1
        {
            return None;
        }
        let id = self.next_lambda;
        self.next_lambda += 1;
        let names = ir.function_parameter_identities(found.implementation);
        let parameters = function.params[captures..]
            .iter()
            .enumerate()
            .map(|(index, ty)| {
                let name = names
                    .and_then(|names| names.get(captures + index))
                    .and_then(|identity| identity.source_name.clone())
                    .unwrap_or_else(|| format!("p{index}"));
                self.supported(*ty).then_some((name, *ty))
            })
            .collect::<Option<Vec<_>>>()?;
        let body = function.body?;
        let frame =
            Frame {
                parameters: found
                    .captured
                    .into_iter()
                    .chain((0u32..).zip(&parameters).map(|(index, (_, ty))| {
                        (ValueRef::LambdaParameter { lambda: id, index }, *ty)
                    }))
                    .collect(),
                locals: HashMap::default(),
                extra_values: HashMap::default(),
                assigned: assigned_locals(ir, body),
                loops: Vec::new(),
                lambda: Some(id),
                inline_return: None,
            };
        let enclosing = std::mem::replace(&mut self.frame, frame);
        let statements = match ir.expr(body) {
            IrExpr::Block { stmts, value: None } => self.statements(stmts),
            _ => None,
        };
        self.frame = enclosing;
        let operands = (0..found.arity)
            .map(|index| format!("1:{index}"))
            .collect::<Vec<_>>()
            .join(";");
        let class = KlibPublicIdSignature::classifier(crate::types::TypeName::from(
            format!("{}{}", found.overridden_class, found.arity).as_str(),
        ));
        self.push(
            found.ty,
            BodyKind::Lambda(Box::new(BodyLambda {
                id,
                name: found.name,
                extension_receiver: found.extension_receiver,
                parameters,
                result: function.ret,
                statements: statements?,
                overridden: class.member_function("invoke", &format!("invoke({operands}){{}}")),
                reflection_target: found.reflection_target,
                parameter_names: found.parameter_names,
                origin: found.origin,
                suspend: found.suspend,
            })),
        )
    }

    /// Rebuilds the continuation lambda for a spliced `suspendCoroutineUninterceptedOrReturn`
    /// expansion from the kept declaration's block parameter type, continuation binding, and
    /// rehomed body.
    pub(super) fn spliced_suspension_lambda(
        &mut self,
        stmts: &[ExprId],
        body: ExprId,
        block_ty: Ty,
    ) -> Option<BodyExprId> {
        if matches!(block_ty.kind(), TyKind::Fun(shape) if shape.has_receiver || shape.suspend) {
            return None;
        }
        let lambda_ty = function_class(block_ty)?;
        let TyKind::Obj(class_name, arguments) = lambda_ty.kind() else {
            return None;
        };
        let (&lambda_ret, param_tys) = arguments.split_last()?;
        let arity = param_tys.len();
        if arity != 1 {
            return None;
        }
        let ir = self.scope.ir;
        let mut continuation_binding = None;
        let mut implementation = None;
        for &stmt in stmts {
            match ir.expr(stmt) {
                IrExpr::Variable {
                    index,
                    ty,
                    init: Some(init),
                    named: _,
                } if matches!(ir.expr(*init), IrExpr::CurrentContinuation) => {
                    if continuation_binding.is_some() {
                        return None;
                    }
                    continuation_binding = Some((stmt, *index, *ty));
                }
                IrExpr::InlineFrameMarker => {
                    if let Some(crate::ir::IrDebugLocalProvenance::LambdaFrameMarker {
                        implementation: marker_fn,
                        ..
                    }) = ir.debug_local_provenance(stmt)
                    {
                        implementation = Some(marker_fn);
                    }
                }
                _ => return None,
            }
        }
        let (cont_stmt, cont_slot, cont_ty) = continuation_binding?;
        if !self.supported(cont_ty) || !self.supported(lambda_ret) || !self.supported(lambda_ty) {
            return None;
        }
        let cont_name = ir.value_names.get(&cont_stmt).cloned().or_else(|| {
            implementation
                .and_then(|fid| ir.function_parameter_identities(fid))
                .and_then(|names| {
                    names
                        .last()
                        .and_then(|identity| identity.source_name.clone())
                })
        })?;
        let id = self.next_lambda;
        self.next_lambda += 1;
        let mut extra_values = self.frame.extra_values.clone();
        extra_values.insert(
            cont_slot,
            (
                ValueRef::LambdaParameter {
                    lambda: id,
                    index: 0,
                },
                cont_ty,
            ),
        );
        let frame = Frame {
            parameters: self.frame.parameters.clone(),
            locals: self.frame.locals.clone(),
            extra_values,
            assigned: assigned_locals(ir, body),
            loops: Vec::new(),
            lambda: Some(id),
            inline_return: None,
        };
        let enclosing = std::mem::replace(&mut self.frame, frame);
        let statements = match ir.expr(body) {
            IrExpr::Block { stmts, value: None } => self.statements(stmts),
            IrExpr::Block {
                stmts,
                value: Some(value),
            } => self.statements(stmts).and_then(|mut statements| {
                let value = self.expr(*value)?;
                let returned =
                    self.push(Ty::Nothing, BodyKind::LambdaReturn { lambda: id, value })?;
                statements.push(super::BodyStatement::Expression(returned));
                Some(statements)
            }),
            _ => self.expr(body).and_then(|value| {
                let returned =
                    self.push(Ty::Nothing, BodyKind::LambdaReturn { lambda: id, value })?;
                Some(vec![super::BodyStatement::Expression(returned)])
            }),
        };
        self.frame = enclosing;
        let operands = (0..arity)
            .map(|index| format!("1:{index}"))
            .collect::<Vec<_>>()
            .join(";");
        let class = KlibPublicIdSignature::classifier(class_name);
        self.push(
            lambda_ty,
            BodyKind::Lambda(Box::new(BodyLambda {
                id,
                name: "<anonymous>".to_owned(),
                extension_receiver: false,
                parameters: vec![(cont_name, cont_ty)],
                result: lambda_ret,
                statements: statements?,
                overridden: class.member_function("invoke", &format!("invoke({operands}){{}}")),
                reflection_target: None,
                parameter_names: Vec::new(),
                origin: Some("LAMBDA"),
                suspend: false,
            })),
        )
    }

    /// A call of a function value, `FunctionN.invoke` or `SuspendFunctionN.invoke`, over the value
    /// and its arguments.
    pub(super) fn invoke_function(
        &mut self,
        function: ExprId,
        args: &[ExprId],
        params: &[Ty],
        ret: Ty,
    ) -> Option<BodyExprId> {
        if params.len() != args.len() || !self.supported(ret) {
            return None;
        }
        let function = match self.scope.ir.expr(function) {
            IrExpr::GetValue(slot) => {
                let (value, ty) = self.value(*slot)?;
                self.push(ty, BodyKind::GetFunctionValue(value))?
            }
            _ => self.expr(function)?,
        };
        let TyKind::Obj(class, _) = function_class(self.ty(function))?.kind() else {
            return None;
        };
        let operands = (0..args.len())
            .map(|index| format!("1:{index}"))
            .collect::<Vec<_>>()
            .join(";");
        let target = KlibPublicIdSignature::classifier(class)
            .member_function("invoke", &format!("invoke({operands}){{}}"));
        let mut arguments = vec![function];
        for (argument, expected) in args.iter().zip(params) {
            let argument = self.expr(*argument)?;
            arguments.push(self.non_null_use(argument, *expected)?);
        }
        let suspend = crate::libraries::function_classifiers::classifier(class)
            .is_some_and(crate::libraries::function_classifiers::FunctionClassifier::is_suspend);
        let origin = (!suspend).then_some("INVOKE");
        self.push(ret, call(CallTarget::Public(target), arguments, origin))
    }

    /// A variable a closure writes, boxed as kotlinc boxes it: in a `SharedVariableBox<T>`.
    pub(super) fn shared_box(&mut self, element: Ty, init: ExprId) -> Option<BodyExprId> {
        let init = self.expr(init)?;
        if !self.supported(element) {
            return None;
        }
        let ty = shared_box_type(element);
        self.push(
            ty,
            BodyKind::ConstructorCall {
                target: shared_box_member(SharedBoxMember::Constructor)?,
                constructor_type_arguments: 0,
                type_arguments: vec![element],
                arguments: vec![init],
                origin: None,
            },
        )
    }

    pub(super) fn shared_read(&mut self, holder: ExprId, element: Ty) -> Option<BodyExprId> {
        let holder = self.expr(holder)?;
        if self.ty(holder) != shared_box_type(element) {
            return None;
        }
        let target = shared_box_member(SharedBoxMember::Getter)?;
        self.push(element, call(target, vec![holder], None))
    }

    pub(super) fn shared_write(
        &mut self,
        holder: ExprId,
        element: Ty,
        value: ExprId,
    ) -> Option<BodyExprId> {
        let holder = self.expr(holder)?;
        if self.ty(holder) != shared_box_type(element) {
            return None;
        }
        let value = self.expr(value)?;
        let target = shared_box_member(SharedBoxMember::Setter)?;
        self.push(Ty::Unit, call(target, vec![holder, value], Some("EQ")))
    }
}

/// A common-IR function a lambda or callable reference invokes, with the values it captures.
pub(super) struct LocalFunction {
    implementation: crate::ir::FunId,
    arity: usize,
    captured: Vec<(ValueRef, Ty)>,
    /// The function value's Kotlin class type.
    ty: Ty,
    name: String,
    /// Whether the implementation's first non-captured parameter is the lambda's extension receiver.
    extension_receiver: bool,
    /// The function class family whose `invoke` the local function implements, without arity.
    overridden_class: &'static str,
    reflection_target: Option<CallTarget>,
    origin: Option<&'static str>,
    /// The `@ParameterName` of each parameter's type; empty for a lambda.
    parameter_names: Vec<Option<String>>,
    suspend: bool,
}

/// The Kotlin class of a function value's type: `kotlin.FunctionN` or
/// `kotlin.coroutines.SuspendFunctionN` for a function type, or the class it already is
/// (`KFunctionN`).
pub(super) fn function_class(ty: Ty) -> Option<Ty> {
    match ty.kind() {
        TyKind::Fun(_) => function_type_class(ty),
        TyKind::Obj(..) => Some(ty),
        _ => None,
    }
}

/// `(P1, …, Pn) -> R` as `kotlin.FunctionN<P1, …, Pn, R>` and `suspend (P1, …, Pn) -> R` as
/// `kotlin.coroutines.SuspendFunctionN<P1, …, Pn, R>` Kotlin IR writes. A receiver is the class's
/// first argument, and the type tables mark the class `@ExtensionFunctionType`. `None` for a
/// function type with context parameters, which carry more than the class.
pub(in crate::klib_writer) fn function_type_class(ty: Ty) -> Option<Ty> {
    let TyKind::Fun(shape) = ty.kind() else {
        return None;
    };
    if shape.context_count != 0 {
        return None;
    }
    let family = if shape.suspend {
        "kotlin/coroutines/SuspendFunction"
    } else {
        "kotlin/Function"
    };
    let arguments = shape
        .params
        .iter()
        .copied()
        .chain(std::iter::once(shape.ret))
        .collect::<Vec<_>>();
    Some(Ty::obj_args_name(
        crate::types::TypeName::from(format!("{family}{}", shape.params.len()).as_str()),
        &arguments,
    ))
}

/// `kotlin.internal.SharedVariableBox<T>`, the box kotlinc's serialized IR keeps a variable a
/// closure writes in.
pub(super) fn shared_box_type(element: Ty) -> Ty {
    Ty::obj_args_name(
        crate::types::TypeName::from("kotlin/internal/SharedVariableBox"),
        &[element],
    )
}

#[derive(Clone, Copy)]
pub(super) enum SharedBoxMember {
    Constructor,
    Getter,
    Setter,
}

/// The constructor or an accessor of `SharedVariableBox.element`, over the box's own type
/// parameter.
pub(super) fn shared_box_member(member: SharedBoxMember) -> Option<CallTarget> {
    let id = crate::metadata::semantic::KotlinTypeParameterId(0);
    let element = KotlinType::Param {
        name: "T".to_owned(),
        id,
        nullable: false,
        type_annotations: Box::default(),
    };
    let package = ["kotlin".to_owned(), "internal".to_owned()];
    let classes = [ClassScope {
        name: "SharedVariableBox",
        type_parameters: vec![TypeParameterShape {
            id,
            bounds: Vec::new(),
        }],
        expect: false,
    }];
    let container = DeclarationContainer::<KotlinType> {
        package: &package,
        classes: &classes,
        native_interop_library: false,
    };
    let property = PropertyShape::<KotlinType> {
        name: "element",
        contexts: Vec::new(),
        receiver: None,
        type_parameters: Vec::new(),
        expect: false,
        placement: Placement::Ordinary,
    };
    Some(match member {
        SharedBoxMember::Constructor => CallTarget::Public(
            callable_signature(
                container,
                &CallableShape {
                    name: "<init>",
                    contexts: Vec::new(),
                    receiver: None,
                    params: vec![&element],
                    vararg: None,
                    type_parameters: Vec::new(),
                    expect: false,
                    placement: Placement::Ordinary,
                },
            )
            .ok()?,
        ),
        SharedBoxMember::Getter => {
            CallTarget::Accessor(accessor_signature(container, &property, Accessor::Getter).ok()?)
        }
        SharedBoxMember::Setter => CallTarget::Accessor(
            accessor_signature(container, &property, Accessor::Setter { value: &element }).ok()?,
        ),
    })
}

/// The name of the member property `property` of a class of this file.
fn member_property_name(
    ir: &crate::ir::IrFile,
    property: crate::fir::PropertyId,
) -> Option<String> {
    let crate::ir::IrLocalPropertyLayout::Member {
        owner,
        property: at,
        ..
    } = ir.local_property_layouts.get(&property)?
    else {
        return None;
    };
    let class = ir.classes.iter().find(|class| class.fq_name == *owner)?;
    Some(class.properties.get(*at as usize)?.name.clone())
}
