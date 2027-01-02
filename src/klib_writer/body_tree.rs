//! A function body as Kotlin's serialized IR records it, built from checked common IR.
//!
//! The KLIB writer records target-neutral Kotlin bodies, so a body is translated before any target
//! preparation. Each node becomes the Kotlin IR form kotlinc's own serializer writes for it: a
//! primitive relation is a call to a compiler built-in operator (`kotlin.internal.ir/less`), an
//! equality is `EQEQ`, `!!` is `CHECK_NOT_NULL`, and every call names its callee by exact
//! signature. A body holding any node this writer does not translate yet has no tree, and its
//! declaration stays metadata-only.

use crate::fx_hash::{HashMap, HashSet};
use crate::ir::{
    Callee, EqualityMode, ExprId, IrBinOp, IrCheckedOperation, IrConst, IrExpr, IrFile,
    IrIntrinsic, IrPropertyDispatch, IrTypeOp, IrTypeParameter,
};
use crate::klib_lowering::ir_builtins::{BuiltinOperator, BuiltinRelation, IrBuiltinOperators};
use crate::metadata::id_signature::{
    callable_signature, CallableShape, ClassScope, DeclarationContainer, KlibAccessorIdSignature,
    KlibDeclarationSignature, KlibPublicIdSignature, Placement,
};
use crate::metadata::semantic::KotlinType;
use crate::types::{Ty, TyKind};

use super::inline_ir::DeclarationSignatures;

mod arrays;
mod closures;
mod inline_calls;
mod loops;
mod value_class_members;

use arrays::array_member;
pub(in crate::klib_writer) use closures::function_type_class;
pub(in crate::klib_writer) use inline_calls::InlinedCall;
use loops::{EnclosingLoop, RangeLoop};
pub(super) use value_class_members::{generated_members, ClassPath, GeneratedMembers, ValueClass};

/// What a body's nodes are translated against: the file, the identities its calls name, and the
/// declaring function's own parameters.
#[derive(Clone, Copy)]
pub(super) struct BodyScope<'a> {
    pub(super) ir: &'a IrFile,
    pub(super) declarations: &'a DeclarationSignatures,
    pub(super) callables: &'a crate::backend::CheckedBackendCallables,
    pub(super) builtins: &'a IrBuiltinOperators,
    /// The identities this file publishes for its classes, constructors and properties.
    pub(super) exports: &'a crate::backend::DependencyExportSignatures,
    pub(super) inline_file: Option<&'a str>,
    pub(super) dependency_inline_bodies:
        Option<&'a super::dependency_inline_bodies::DependencyInlineBodies<'a>>,
    /// The declared type of each physical parameter slot; the dispatch receiver is slot zero.
    pub(super) parameters: &'a [Ty],
    pub(super) type_parameters: &'a [IrTypeParameter],
}

/// An expression of a [`FunctionBody`], by its index in the body's expression arena.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct BodyExprId(u32);

/// One expression with its Kotlin type.
#[derive(Clone, Debug)]
pub(super) struct BodyExpr {
    pub(super) ty: Ty,
    pub(super) kind: BodyKind,
}

/// A function's block body: its statements, over the arena that holds every expression they
/// reach. A node names its operands by [`BodyExprId`].
#[derive(Clone, Debug, Default)]
pub(super) struct FunctionBody {
    exprs: Vec<BodyExpr>,
    pub(super) statements: Vec<BodyStatement>,
}

impl FunctionBody {
    /// Adds an expression whose operands are already in the arena.
    pub(super) fn push(&mut self, ty: Ty, kind: BodyKind) -> BodyExprId {
        let id = BodyExprId(u32::try_from(self.exprs.len()).expect("a body has under 2^32 nodes"));
        self.exprs.push(BodyExpr { ty, kind });
        id
    }

    /// Gives the call `id` the origin of the source form it realizes; `None` when `id` is no call.
    pub(super) fn set_call_origin(&mut self, id: BodyExprId, origin: &'static str) -> Option<()> {
        match &mut self.exprs[id.0 as usize].kind {
            BodyKind::Call { origin: slot, .. } => {
                *slot = Some(origin);
                Some(())
            }
            _ => None,
        }
    }

    pub(super) fn expr(&self, id: BodyExprId) -> &BodyExpr {
        &self.exprs[id.0 as usize]
    }

    /// Whether each call of a function another file of the module declares links to the
    /// signature that file publishes for it ([`module_signature`]).
    pub(super) fn links(&self, module: &ModuleFunctions) -> bool {
        self.exprs.iter().all(|expr| match &expr.kind {
            BodyKind::Call {
                target: CallTarget::Module { function, receiver },
                ..
            } => module_signature(module, *function, *receiver).is_some(),
            BodyKind::ConstructorCall {
                target:
                    CallTarget::ModuleConstructor {
                        class,
                        parameters,
                        vararg,
                    },
                ..
            } => module
                .constructor_signature(*class, parameters, *vararg)
                .is_some(),
            _ => true,
        })
    }

    /// Whether this body still names a function through the enclosing file's symbol.
    pub(super) fn has_file_private_reference(&self) -> bool {
        self.exprs.iter().any(|expr| match &expr.kind {
            BodyKind::Call { target, .. } => matches!(target, CallTarget::FilePrivate(_)),
            BodyKind::InlinedCall(expansion) => {
                matches!(expansion.target, CallTarget::FilePrivate(_))
            }
            BodyKind::Lambda(lambda) => {
                matches!(lambda.reflection_target, Some(CallTarget::FilePrivate(_)))
            }
            _ => false,
        })
    }

    fn ty(&self, id: BodyExprId) -> Ty {
        self.expr(id).ty
    }
}

/// The value a `GET_VAR` reads: a physical parameter slot, or a local variable.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ValueRef {
    Parameter(u32),
    Local(u32),
    /// A value parameter of the lambda with this body-local id.
    LambdaParameter {
        lambda: u32,
        index: u32,
    },
}

/// The signatures the files of a module publish for their non-generic functions, each with the
/// class declaring a member, by checked identity: what a call from another file of the module
/// links to.
#[derive(Debug, Default)]
pub(super) struct ModuleFunctions {
    functions: crate::fx_hash::HashMap<
        crate::fir::CallableId,
        (KlibPublicIdSignature, Option<crate::types::TypeName>),
    >,
    /// The signature each file of the module publishes for a class it declares, by the class.
    classes: crate::fx_hash::HashMap<crate::types::TypeName, KlibPublicIdSignature>,
}

impl ModuleFunctions {
    pub(super) fn insert(
        &mut self,
        function: crate::fir::CallableId,
        declared: (KlibPublicIdSignature, Option<crate::types::TypeName>),
    ) {
        self.functions.insert(function, declared);
    }

    pub(super) fn insert_class(
        &mut self,
        class: crate::types::TypeName,
        signature: KlibPublicIdSignature,
    ) {
        self.classes.insert(class, signature);
    }

    fn get(
        &self,
        function: &crate::fir::CallableId,
    ) -> Option<&(KlibPublicIdSignature, Option<crate::types::TypeName>)> {
        self.functions.get(function)
    }

    /// The signature of the primary constructor of `class`, a class of this module, over
    /// `parameters`.
    pub(super) fn constructor_signature(
        &self,
        class: crate::types::TypeName,
        parameters: &[crate::metadata::semantic::KotlinType],
        vararg: Option<usize>,
    ) -> Option<KlibPublicIdSignature> {
        Some(super::class_ir::constructor_signature_with_vararg(
            self.classes.get(&class)?,
            parameters,
            vararg,
        ))
    }
}

/// The signature the file declaring `function` publishes for it, called on a `receiver` of the
/// given class or on none. A member call links only to a member its receiver's own class
/// declares: an inherited one is called as the receiver class's fake override, which this writer
/// does not name across files.
pub(super) fn module_signature(
    module: &ModuleFunctions,
    function: crate::fir::CallableId,
    receiver: Option<crate::types::TypeName>,
) -> Option<&KlibPublicIdSignature> {
    let (signature, declaring) = module.get(&function)?;
    (*declaring == receiver).then_some(signature)
}

/// The callee a call names by exact signature.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum CallTarget {
    Public(KlibPublicIdSignature),
    /// A declaration in the enclosing IR file, signed beneath that file's identity.
    FilePrivate(KlibPublicIdSignature),
    Accessor(KlibAccessorIdSignature),
    /// A function another file of this module may declare, by its checked identity, and the
    /// class a member call's receiver has. It is written as the signature the declaring file
    /// publishes, known once every file is recorded; a body whose call does not link
    /// ([`FunctionBody::links`]) is not written.
    Module {
        function: crate::fir::CallableId,
        receiver: Option<crate::types::TypeName>,
    },
    /// The constructor of a class another file of this module may declare, over the given
    /// parameters, written as the signature that file publishes for the class.
    ModuleConstructor {
        class: crate::types::TypeName,
        parameters: Vec<crate::metadata::semantic::KotlinType>,
        vararg: Option<usize>,
    },
}

/// Kotlin's `IrTypeOperator`, as it is numbered on the wire.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum TypeOperator {
    Cast = 1,
    ImplicitCast = 2,
    ImplicitCoercionToUnit = 4,
    InstanceOf = 7,
    NotInstanceOf = 8,
}

#[derive(Clone, Debug)]
pub(super) enum BodyKind {
    Const(IrConst),
    GetValue(ValueRef),
    /// A value read as the function an `invoke` calls, which Kotlin IR marks
    /// `VARIABLE_AS_FUNCTION`.
    GetFunctionValue(ValueRef),
    /// An assignment to a local variable, or to a value parameter a rewritten body reassigns.
    SetValue {
        target: ValueRef,
        value: BodyExprId,
    },
    /// The value of the singleton class (`kotlin.Unit`).
    GetObject(crate::types::TypeName),
    /// `class::class` of the class `class`, `IrClassReference`, whose type is `class_type`.
    ClassReference {
        class: crate::types::TypeName,
        class_type: Ty,
    },
    /// `T::class` of the reified type parameter `parameter`, `IrClassReference` of its symbol,
    /// whose type is the parameter's own type.
    TypeParameterClassReference {
        parameter: Ty,
    },
    /// The constant `name` of the enum class `classifier`, `IrGetEnumValue`.
    GetEnumValue {
        classifier: crate::types::TypeName,
        name: Box<str>,
    },
    Block {
        statements: Vec<BodyStatement>,
        origin: Option<&'static str>,
    },
    Return(BodyExprId),
    InlineReturn {
        block: u32,
        value: BodyExprId,
    },
    InlinedCall(Box<InlinedCall>),
    When {
        branches: Vec<(BodyExprId, BodyExprId)>,
        origin: Option<&'static str>,
    },
    TypeOperator {
        operator: TypeOperator,
        operand: Ty,
        argument: BodyExprId,
    },
    /// `IrMissingExpression`: the place of an argument a call omits.
    Absent,
    Call {
        target: CallTarget,
        type_arguments: Vec<Ty>,
        arguments: Vec<BodyExprId>,
        origin: Option<&'static str>,
    },
    StringConcat(Vec<BodyExprId>),
    /// `while` or `do`-`while`, `IrWhile`/`IrDoWhileLoop`.
    Loop(Box<BodyLoop>),
    /// `break` out of, or `continue` of, the loop with this body-local id.
    Jump {
        kind: JumpKind,
        loop_id: u32,
    },
    Throw(BodyExprId),
    /// A lambda or callable reference, `IrRichFunctionReference`.
    Lambda(Box<BodyLambda>),
    /// A delegated property's `KProperty` reference: the property's identity and the local
    /// function that reads it, which Kotlin IR records as a rich property reference.
    DelegatedPropertyReference {
        property: KlibPublicIdSignature,
        getter: Box<BodyLambda>,
    },
    /// `return` from the lambda with this body-local id.
    LambdaReturn {
        lambda: u32,
        value: BodyExprId,
    },
    /// `CONSTRUCTOR_CALL`: a new instance of the constructed class, `type_arguments` holding the
    /// class's type arguments and then the constructor's own `constructor_type_arguments`.
    ConstructorCall {
        target: CallTarget,
        constructor_type_arguments: u32,
        type_arguments: Vec<Ty>,
        arguments: Vec<BodyExprId>,
        origin: Option<&'static str>,
    },
    /// A constructor's call of its superclass's or its own class's other constructor.
    DelegatingConstructorCall {
        target: CallTarget,
        type_arguments: Vec<Ty>,
        arguments: Vec<BodyExprId>,
    },
    /// An enum constructor's call of `kotlin.Enum`'s constructor, whose `omitted_arguments` (the
    /// name and ordinal) the target supplies, or an enum entry's call of its enum's constructor,
    /// `IrEnumConstructorCall`.
    EnumConstructorCall {
        target: CallTarget,
        type_arguments: Vec<Ty>,
        arguments: Vec<BodyExprId>,
        omitted_arguments: u32,
    },
    /// A primary constructor's run of its class's property initializers and `init` blocks.
    InstanceInitializerCall(crate::types::TypeName),
    /// A read of the backing field of the property `property` signs.
    GetField {
        property: KlibPublicIdSignature,
        receiver: Option<BodyExprId>,
    },
    /// A write of the backing field of the property `property` signs.
    SetField {
        property: KlibPublicIdSignature,
        receiver: Option<BodyExprId>,
        value: BodyExprId,
    },
    /// `IrVararg`: the elements a call passes to a `vararg` parameter, each listed or spread.
    Vararg {
        element: Ty,
        elements: Vec<(BodyExprId, bool)>,
    },
    Try {
        body: BodyExprId,
        catches: Vec<BodyCatch>,
        finally: Option<BodyExprId>,
    },
}

/// A loop of a body, numbered within the body as Kotlin IR numbers the loops its jumps target.
/// Common IR names a loop by a lowering label rather than the source one, and Kotlin IR targets a
/// jump by the loop's id, so the optional source label is not written.
#[derive(Clone, Debug)]
pub(super) struct BodyLoop {
    pub(super) id: u32,
    pub(super) post_test: bool,
    pub(super) condition: BodyExprId,
    pub(super) body: BodyExprId,
    pub(super) origin: &'static str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum JumpKind {
    Break,
    Continue,
}

/// A lambda as Kotlin IR records it: a function value whose `invoke` is a local function that
/// reads the values it captures where they are declared.
#[derive(Clone, Debug)]
pub(super) struct BodyLambda {
    pub(super) id: u32,
    /// The local function's name: `<anonymous>` for a lambda, the referenced function's for a
    /// callable reference.
    pub(super) name: String,
    pub(super) parameters: Vec<(String, Ty)>,
    /// Whether the first of `parameters` is the lambda's extension receiver (`T.() -> R`), which
    /// Kotlin IR declares as the local function's extension receiver, not a value parameter.
    pub(super) extension_receiver: bool,
    /// The `@ParameterName` each parameter's type carries, for a callable reference whose
    /// function type names the referenced declaration's parameters; empty for a lambda.
    pub(super) parameter_names: Vec<Option<String>>,
    pub(super) result: Ty,
    pub(super) statements: Vec<BodyStatement>,
    /// The function class's `invoke` the local function implements.
    pub(super) overridden: KlibPublicIdSignature,
    /// The function a callable reference names.
    pub(super) reflection_target: Option<CallTarget>,
    pub(super) origin: Option<&'static str>,
    pub(super) suspend: bool,
}

/// One `catch (parameter) result` clause of a `try`.
#[derive(Clone, Debug)]
pub(super) struct BodyCatch {
    pub(super) parameter: BodyVariable,
    pub(super) result: BodyExprId,
}

#[derive(Clone, Debug)]
pub(super) enum BodyStatement {
    Expression(BodyExprId),
    Variable(BodyVariable),
}

/// A local variable declaration, `IrVariable`.
#[derive(Clone, Debug)]
pub(super) struct BodyVariable {
    pub(super) local: u32,
    pub(super) name: VariableName,
    pub(super) ty: Ty,
    pub(super) mutable: bool,
    pub(super) initializer: Option<BodyExprId>,
    /// Kotlin's declaration origin: `DEFINED` for a source variable, `IR_TEMPORARY_VARIABLE` for a
    /// compiler temporary, `CATCH_PARAMETER` for a caught exception.
    pub(super) origin: &'static str,
}

/// How a local variable is named.
#[derive(Clone, Debug)]
pub(super) enum VariableName {
    /// The source name.
    Source(String),
    /// A compiler temporary, numbered within its body; kotlinc suffixes the number with the role
    /// the temporary plays, as in `tmp0_elvis_lhs`.
    Temporary(Option<&'static str>),
    /// An argument temporary numbered within one `INLINE_ARGS_CONTAINER`.
    InlineArgument(usize),
}

/// The block body of a function, or `None` when a node is not translated yet.
pub(super) fn function_body(scope: &BodyScope<'_>, body: ExprId) -> Option<FunctionBody> {
    function_body_shadowing(scope, body, &[])
}

/// [`function_body`] of a body that reassigns the parameters `shadowed`, each a slot and the
/// parameter's name. A value parameter is never assigned in Kotlin IR; a body a compiler plugin
/// rewrote assigns a local `var` of the parameter's name that starts as the parameter, as
/// kotlinc serializes it, and every later use of the parameter reads that variable.
pub(super) fn function_body_shadowing(
    scope: &BodyScope<'_>,
    body: ExprId,
    shadowed: &[(u32, String)],
) -> Option<FunctionBody> {
    let statements = function_statements(scope.ir, body)?;
    let mut translation = Translation::new(scope, assigned_locals(scope.ir, body));
    let mut shadows = Vec::with_capacity(shadowed.len());
    for (slot, name) in shadowed {
        let (parameter, ty) = *translation
            .frame
            .parameters
            .get(usize::try_from(*slot).ok()?)?;
        let initializer = translation.push(ty, BodyKind::GetValue(parameter))?;
        let local = translation.fresh_local();
        translation.frame.parameters[*slot as usize] = (ValueRef::Local(local), ty);
        shadows.push(BodyStatement::Variable(BodyVariable {
            local,
            name: VariableName::Source(name.clone()),
            ty,
            mutable: true,
            initializer: Some(initializer),
            origin: "DEFINED",
        }));
    }
    let mut statements = translation.statements(statements)?;
    shadows.append(&mut statements);
    let mut body = translation.body;
    body.statements = shadows;
    Some(body)
}

/// The throw `expression` is, directly or as the value its `return` or empty block yields.
fn thrown_by<'a>(ir: &'a IrFile, expression: &'a ExprId) -> Option<&'a ExprId> {
    match ir.expr(*expression) {
        IrExpr::Throw { .. } => Some(expression),
        IrExpr::Return(Some(value)) => thrown_by(ir, value),
        IrExpr::Block {
            stmts,
            value: Some(value),
        } if stmts.is_empty() => thrown_by(ir, value),
        _ => None,
    }
}

fn function_statements(ir: &IrFile, body: ExprId) -> Option<&[ExprId]> {
    // A source body is a block holding the written block; the outer one only groups it.
    let mut block = body;
    loop {
        let IrExpr::Block { stmts, value: None } = ir.expr(block) else {
            return None;
        };
        match stmts.as_slice() {
            [only] if matches!(ir.expr(*only), IrExpr::Block { value: None, .. }) => {
                block = *only;
            }
            // An expression body that throws is the throw itself: Nothing returns from it, and
            // kotlinc writes it without a `return` or a block around it.
            [only] => return Some(thrown_by(ir, only).map_or(stmts, std::slice::from_ref)),
            _ => return Some(stmts),
        }
    }
}

/// The single expression `expression`, such as a property's initializer, with the body that
/// holds its nodes. `None` when a node is not translated yet.
pub(super) fn expression_body(
    scope: &BodyScope<'_>,
    expression: ExprId,
) -> Option<(FunctionBody, BodyExprId)> {
    let mut translation = Translation::new(scope, assigned_locals(scope.ir, expression));
    let root = translation.expr(expression)?;
    Some((translation.body, root))
}

/// The default value `expression` of an annotation class's element, with the body that holds its
/// nodes. An array literal is the bare vararg kotlinc writes there. `None` when a node is not
/// translated yet.
pub(super) fn annotation_default_body(
    scope: &BodyScope<'_>,
    expression: ExprId,
) -> Option<(FunctionBody, BodyExprId)> {
    let mut translation = Translation::new(scope, assigned_locals(scope.ir, expression));
    let root = match scope.ir.expr(expression) {
        IrExpr::Vararg {
            array_type,
            spreads,
            elements,
            ..
        } => translation.annotation_array_literal(*array_type, spreads, elements)?,
        _ => translation.expr(expression)?,
    };
    Some((translation.body, root))
}

/// A constructor's block body: its delegation to `target` with `arguments`, then, for a primary
/// constructor, the run of `initialized`'s property initializers. `None` when an argument is not
/// translated yet.
pub(super) fn constructor_body(
    scope: &BodyScope<'_>,
    target: CallTarget,
    type_arguments: Vec<Ty>,
    arguments: &[ExprId],
    initialized: Option<crate::types::TypeName>,
) -> Option<FunctionBody> {
    let mut translation = Translation::new(scope, HashSet::default());
    let arguments = arguments
        .iter()
        .map(|argument| translation.expr(*argument))
        .collect::<Option<Vec<_>>>()?;
    let mut body = translation.body;
    let delegation = body.push(
        Ty::Unit,
        BodyKind::DelegatingConstructorCall {
            target,
            type_arguments,
            arguments,
        },
    );
    body.statements.push(BodyStatement::Expression(delegation));
    if let Some(class) = initialized {
        let initializer = body.push(Ty::Unit, BodyKind::InstanceInitializerCall(class));
        body.statements.push(BodyStatement::Expression(initializer));
    }
    Some(body)
}

/// An enum constructor's block body: its call of `kotlin.Enum<enum_type>`'s constructor, which
/// takes the constant's name and ordinal from the target, then the run of the enum's property
/// initializers.
pub(super) fn enum_constructor_body(
    enum_constructor: CallTarget,
    enum_type: Ty,
    initialized: crate::types::TypeName,
) -> FunctionBody {
    let mut body = FunctionBody::default();
    let delegation = body.push(
        Ty::Unit,
        BodyKind::EnumConstructorCall {
            target: enum_constructor,
            type_arguments: vec![enum_type],
            arguments: Vec::new(),
            omitted_arguments: 2,
        },
    );
    body.statements.push(BodyStatement::Expression(delegation));
    let initializer = body.push(Ty::Unit, BodyKind::InstanceInitializerCall(initialized));
    body.statements.push(BodyStatement::Expression(initializer));
    body
}

/// An enum constant's initializer: its call of `target`, the enum's constructor, with the
/// constant's `arguments`. `None` when an argument is not translated yet.
pub(super) fn enum_entry_initializer(
    scope: &BodyScope<'_>,
    target: CallTarget,
    enum_type: Ty,
    arguments: &[ExprId],
) -> Option<(FunctionBody, BodyExprId)> {
    let mut translation = Translation::new(scope, HashSet::default());
    let arguments = arguments
        .iter()
        .map(|argument| translation.expr(*argument))
        .collect::<Option<Vec<_>>>()?;
    let mut body = translation.body;
    let call = body.push(
        enum_type,
        BodyKind::EnumConstructorCall {
            target,
            type_arguments: Vec::new(),
            arguments,
            omitted_arguments: 0,
        },
    );
    Some((body, call))
}

/// Every local a `SET_VAR` in the body writes, which Kotlin declares `var`.
pub(super) fn assigned_locals(ir: &IrFile, root: ExprId) -> HashSet<u32> {
    let mut assigned = HashSet::default();
    let mut pending = vec![root];
    while let Some(expression) = pending.pop() {
        if let IrExpr::SetValue { var, .. } = ir.expr(expression) {
            assigned.insert(*var);
        }
        crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
    assigned
}

struct Translation<'a> {
    scope: BodyScope<'a>,
    body: FunctionBody,
    /// The common-IR function whose body is being translated: the declaring function, or a
    /// lambda's implementation inside it.
    frame: Frame,
    next_loop: u32,
    /// Local variables are numbered across the whole body, lambdas included, so a lambda's slot
    /// never names a variable of the function around it.
    next_local: u32,
    next_lambda: u32,
    next_inline_block: u32,
    active_inline_functions: HashSet<(bool, crate::ir::FunId)>,
    /// The declarations of the old value a postfix `++` or `--` expression keeps: checked lowering
    /// declares them like a source local, and they have no source name.
    postfix_temporaries: HashSet<ExprId>,
}

/// The values one common-IR function body reads by slot.
struct Frame {
    /// What each physical parameter slot reads, with its declared type.
    parameters: Vec<(ValueRef, Ty)>,
    /// The body-wide id and declared type of each local slot declared so far.
    locals: HashMap<u32, (u32, Ty)>,
    /// Slots bound by an enclosing spliced lambda frame rather than a local declaration.
    extra_values: HashMap<u32, (ValueRef, Ty)>,
    /// Every local slot a `SET_VAR` writes, which Kotlin declares `var`.
    assigned: HashSet<u32>,
    /// The loops enclosing the node being translated, innermost last.
    loops: Vec<EnclosingLoop>,
    /// The lambda whose body this is, which its `return`s leave; `None` for the declaring
    /// function.
    lambda: Option<u32>,
    /// The returnable block a copied function body's own returns leave.
    inline_return: Option<u32>,
}

impl<'a> Translation<'a> {
    /// A translation of a declaration's own body, which reads its parameters by slot and declares
    /// `var` each local slot in `assigned`.
    fn new(scope: &BodyScope<'a>, assigned: HashSet<u32>) -> Self {
        Translation {
            scope: *scope,
            body: FunctionBody::default(),
            frame: Frame {
                parameters: (0u32..)
                    .zip(scope.parameters)
                    .map(|(slot, ty)| (ValueRef::Parameter(slot), *ty))
                    .collect(),
                locals: HashMap::default(),
                extra_values: HashMap::default(),
                assigned,
                loops: Vec::new(),
                lambda: None,
                inline_return: None,
            },
            next_loop: 0,
            next_local: 0,
            next_lambda: 0,
            next_inline_block: 0,
            active_inline_functions: HashSet::default(),
            postfix_temporaries: HashSet::default(),
        }
    }
}

impl Translation<'_> {
    pub(super) fn statements(&mut self, statements: &[ExprId]) -> Option<Vec<BodyStatement>> {
        let mut translated = Vec::with_capacity(statements.len());
        for &statement in statements {
            if matches!(self.scope.ir.expr(statement), IrExpr::InlineFrameMarker) {
                continue;
            }
            translated.push(self.statement(statement)?);
        }
        Some(translated)
    }

    fn statement(&mut self, statement: ExprId) -> Option<BodyStatement> {
        if let IrExpr::Variable {
            index,
            ty,
            init,
            named,
        } = self.scope.ir.expr(statement)
        {
            if !self.supported(*ty) {
                return None;
            }
            let initializer = match init {
                Some(init) => Some(self.expr(*init)?),
                None => None,
            };
            // A variable a closure writes holds the box common IR records as its initializer;
            // Kotlin IR declares it of the box's type.
            let ty = match (init, initializer) {
                (Some(init), Some(initializer))
                    if matches!(self.scope.ir.expr(*init), IrExpr::RefNew { .. }) =>
                {
                    self.ty(initializer)
                }
                _ => *ty,
            };
            let name = if self.postfix_temporaries.contains(&statement) {
                VariableName::Temporary(None)
            } else if *named {
                VariableName::Source(self.scope.ir.value_names.get(&statement)?.clone())
            } else if self.scope.ir.elvis_temporaries.contains_key(&statement) {
                VariableName::Temporary(Some("elvis_lhs"))
            } else {
                VariableName::Temporary(None)
            };
            let mutable = self.frame.assigned.contains(index);
            let local = self.declare(*index, ty)?;
            return Some(BodyStatement::Variable(BodyVariable {
                local,
                name,
                ty,
                mutable,
                initializer,
                origin: if *named && !self.postfix_temporaries.contains(&statement) {
                    "DEFINED"
                } else {
                    "IR_TEMPORARY_VARIABLE"
                },
            }));
        }
        let value = self.expr(statement)?;
        // Kotlin IR coerces a statement's discarded value to `Unit`.
        let value = match self.ty(value).kind() {
            TyKind::Unit | TyKind::Nothing => value,
            _ => self.push(
                Ty::Unit,
                BodyKind::TypeOperator {
                    operator: TypeOperator::ImplicitCoercionToUnit,
                    operand: Ty::Unit,
                    argument: value,
                },
            )?,
        };
        Some(BodyStatement::Expression(value))
    }

    /// The implicit members of the enum class `classifier` this module declares.
    fn enum_members(
        &self,
        classifier: crate::types::TypeName,
    ) -> Option<&crate::metadata::id_signature::EnumClassMemberSignatures> {
        let class = self.scope.ir.class_id_by_name(classifier)?;
        self.scope.exports.enum_members(class)
    }

    /// The type of an implicit enum member's expression, when it is the one the member answers.
    fn enum_member_type(&self, expression: crate::ir::ExprId, answer: Ty) -> Option<Ty> {
        let logical = self.scope.ir.logical_type(expression)?;
        (logical == answer).then_some(logical)
    }

    fn push(&mut self, ty: Ty, kind: BodyKind) -> Option<BodyExprId> {
        Some(self.body.push(ty, kind))
    }

    fn ty(&self, expression: BodyExprId) -> Ty {
        self.body.ty(expression)
    }

    /// The supplied `args` with the place of each parameter `defaults` names as omitted between
    /// them, of the callee's `parameters`.
    fn arguments_with_absent(
        &mut self,
        args: &[ExprId],
        defaults: &[u32],
        parameters: &[Ty],
    ) -> Option<Vec<BodyExprId>> {
        if parameters.len() != args.len() + defaults.len() {
            return None;
        }
        let mut supplied = args.iter();
        let mut arguments = Vec::with_capacity(parameters.len());
        for (index, ty) in parameters.iter().enumerate() {
            let argument = if defaults.contains(&u32::try_from(index).ok()?) {
                self.absent(*ty)?
            } else {
                self.expr(*supplied.next()?)?
            };
            arguments.push(argument);
        }
        Some(arguments)
    }

    /// The place of an argument the call omits, of the parameter's type `ty`, whose default the
    /// callee evaluates.
    fn absent(&mut self, ty: Ty) -> Option<BodyExprId> {
        if !self.supported(ty) {
            return None;
        }
        self.push(ty, BodyKind::Absent)
    }

    fn expr(&mut self, expression: ExprId) -> Option<BodyExprId> {
        let ir = self.scope.ir;
        // A primitive lowering expanded in place is serialized as the call kotlinc writes.
        if let Some(kept) = ir
            .intrinsic_suspension_points
            .get(&expression)
            .and_then(|point| point.kept_call.as_deref())
        {
            return self.kept_suspension_call(expression, kept);
        }
        match ir.expr(expression) {
            IrExpr::Const(constant) => {
                self.push(constant_type(constant)?, BodyKind::Const(constant.clone()))
            }
            IrExpr::GetValue(slot) => {
                let (value, ty) = self.value(*slot)?;
                self.push(ty, BodyKind::GetValue(value))
            }
            IrExpr::SetValue { var, value } => {
                let (target, declared) = self.value(*var)?;
                let value = self.expr(*value)?;
                // A value of the declared type, or of its non-null form: `x = x.next()` assigns a
                // `T` to a `T?`.
                let assigned = self.ty(value);
                if assigned != declared
                    && assigned != declared.non_null()
                    && assigned != Ty::Nothing
                {
                    return None;
                }
                self.push(Ty::Unit, BodyKind::SetValue { target, value })
            }
            IrExpr::Return(value) => {
                let value = match value {
                    // A lambda's expression body is its result as it is: kotlinc wraps it in no
                    // block of its own.
                    Some(value) if self.frame.lambda.is_some() => {
                        self.expr(sole_value(ir, *value))?
                    }
                    Some(value) => self.expr(*value)?,
                    None => self.unit_value(),
                };
                match (self.frame.lambda, self.frame.inline_return) {
                    (Some(lambda), _) => {
                        self.push(Ty::Nothing, BodyKind::LambdaReturn { lambda, value })
                    }
                    (None, Some(block)) => {
                        self.push(Ty::Nothing, BodyKind::InlineReturn { block, value })
                    }
                    (None, None) => self.push(Ty::Nothing, BodyKind::Return(value)),
                }
            }
            IrExpr::Block { stmts, value } => {
                if ir.postfix_updates.contains(&expression) {
                    self.postfix_temporaries.extend(stmts.first().copied());
                }
                let mut statements = self.statements(stmts)?;
                let ty = match value {
                    // A statement block's `Unit` result is the block's own.
                    Some(value) if matches!(ir.expr(*value), IrExpr::UnitInstance) => Ty::Unit,
                    Some(value) => {
                        let value = self.expr(*value)?;
                        statements.push(BodyStatement::Expression(value));
                        self.ty(value)
                    }
                    None => match statements.last() {
                        Some(BodyStatement::Expression(last)) if self.ty(*last) == Ty::Nothing => {
                            Ty::Nothing
                        }
                        _ => Ty::Unit,
                    },
                };
                // The first local of a safe call, Elvis or subject `when` block holds the value its
                // conditional tests. This role survives a dependency round-trip without lines.
                let null_check = if ir.safe_calls.contains(&expression) {
                    Some(("SAFE_CALL", "safe_receiver"))
                } else if value.is_some_and(|value| ir.whens.elvises.contains_key(&value)) {
                    Some(("ELVIS", "elvis_lhs"))
                } else if value.is_some_and(|value| ir.whens.temporary_subjects.contains(&value)) {
                    Some(("WHEN", "subject"))
                } else {
                    None
                };
                if let (Some((_, role)), Some(BodyStatement::Variable(variable))) =
                    (null_check, statements.first_mut())
                {
                    if matches!(variable.name, VariableName::Temporary(_)) {
                        variable.name = VariableName::Temporary(Some(role));
                    }
                }
                self.push(
                    ty,
                    BodyKind::Block {
                        statements,
                        origin: null_check.map(|(origin, _)| origin),
                    },
                )
            }
            IrExpr::When { branches, origin } => self.when(expression, branches, *origin),
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                klib_operand_coercion: true,
                ..
            } => self.expr(*arg),
            IrExpr::TypeOp {
                op,
                arg,
                type_operand,
                ..
            } => self.type_operator(*op, *arg, *type_operand),
            IrExpr::Equality { op, mode, lhs, rhs } => self.equality(*op, Some(*mode), *lhs, *rhs),
            IrExpr::PrimitiveBinOp { op, lhs, rhs, .. } => self.binary(expression, *op, *lhs, *rhs),
            IrExpr::PrimitiveNeg { operand, ty } => {
                let operand = self.expr(*operand)?;
                if self.ty(operand) != *ty {
                    return None;
                }
                let target = member_signature(*ty, "unaryMinus", None)?;
                self.push(*ty, call(target, vec![operand], Some("UMINUS")))
            }
            IrExpr::NotNullAssert { operand, .. } => {
                let operand = self.expr(*operand)?;
                let ty = self.ty(operand).non_null();
                let target = self.builtin(BuiltinOperator::CheckNotNull)?;
                self.push(
                    ty,
                    BodyKind::Call {
                        target,
                        type_arguments: vec![ty],
                        arguments: vec![operand],
                        origin: Some("EXCLEXCL"),
                    },
                )
            }
            IrExpr::StringConcat(parts, form) => {
                let parts = parts
                    .iter()
                    .map(|part| self.expr(*part))
                    .collect::<Option<Vec<_>>>()?;
                match form {
                    crate::ir::IrConcatForm::Source(source) => self.concatenation(source, &parts),
                    // A shape common IR did not record is written as one template over the parts,
                    // which reads the same.
                    crate::ir::IrConcatForm::Template | crate::ir::IrConcatForm::Flattened => {
                        self.push(Ty::String, BodyKind::StringConcat(parts))
                    }
                }
            }
            IrExpr::Call {
                callee,
                dispatch_receiver,
                args,
            } => self.call(expression, callee, *dispatch_receiver, args),
            // A virtual call of a member this file's class declares.
            IrExpr::MethodCall {
                class,
                index,
                receiver,
                args,
                type_arguments,
            } => {
                let function = *ir
                    .classes
                    .get(*class as usize)?
                    .methods
                    .get(*index as usize)?;
                // An omitted argument takes the member's default.
                let defaults = (0..args.len())
                    .filter(|&index| args[index].is_none())
                    .map(u32::try_from)
                    .collect::<Result<Box<[u32]>, _>>()
                    .ok()?;
                let type_arguments = type_arguments.clone();
                let callee = if defaults.is_empty() {
                    Callee::Local {
                        function,
                        type_arguments,
                    }
                } else {
                    Callee::LocalWithDefaults {
                        function,
                        defaults,
                        type_arguments,
                    }
                };
                let args = args.iter().flatten().copied().collect::<Vec<_>>();
                self.call(expression, &callee, Some(*receiver), &args)
            }
            IrExpr::Checked(operation) => self.checked(expression, operation),
            IrExpr::New {
                internal,
                args,
                defaults,
                default_prefix_count: 0,
                external_target: None,
                ..
            } => self.construction(expression, *internal, args, defaults),
            IrExpr::UnitInstance => Some(self.unit_value()),
            // An `object` or companion read: Kotlin IR's `IrGetObjectValue` of the singleton's own
            // class.
            IrExpr::SingletonValue { classifier } => {
                let logical = ir.logical_type(expression)?;
                if !matches!(logical.kind(), TyKind::Obj(name, arguments) if name == *classifier && arguments.is_empty())
                {
                    return None;
                }
                self.push(logical, BodyKind::GetObject(*classifier))
            }
            // `T::class` of a reified parameter: Kotlin IR's `IrClassReference` of the parameter's
            // own symbol, which an expansion replaces with the call's type argument.
            IrExpr::KClassLiteral {
                classifier: Some(parameter),
                value: None,
                type_argument: true,
            } if self.is_reified_parameter(*parameter) => {
                let logical = ir.logical_type(expression)?;
                if !self.supported(*parameter) || !self.supported(logical) {
                    return None;
                }
                self.push(
                    logical,
                    BodyKind::TypeParameterClassReference {
                        parameter: *parameter,
                    },
                )
            }
            // An enum constant read: Kotlin IR's `IrGetEnumValue` of the entry's own symbol.
            IrExpr::EnumEntry {
                self_receiver: Some(receiver),
                ..
            } => self.expr(*receiver),
            IrExpr::EnumEntry {
                classifier,
                name,
                self_receiver: None,
            } => {
                let logical = ir.logical_type(expression)?;
                if !matches!(logical.kind(), TyKind::Obj(owner, arguments) if owner == *classifier && arguments.is_empty())
                {
                    return None;
                }
                self.push(
                    logical,
                    BodyKind::GetEnumValue {
                        classifier: *classifier,
                        name: name.clone(),
                    },
                )
            }
            // An enum class's implicit members are calls of the declarations its KLIB carries:
            // `values()`, `valueOf(name)` and the getter of `entries`.
            IrExpr::EnumValues { classifier } => {
                let members = self.enum_members(*classifier)?;
                let ty = self.enum_member_type(expression, Ty::array(Ty::obj_name(*classifier)))?;
                self.push(
                    ty,
                    call(CallTarget::Public(members.values.clone()), Vec::new(), None),
                )
            }
            IrExpr::EnumValueOf {
                classifier,
                arg,
                declaration: crate::ir::EnumValueOfDeclaration::Member,
            } => {
                let value_of = self.enum_members(*classifier)?.value_of.clone();
                let ty = self.enum_member_type(expression, Ty::obj_name(*classifier))?;
                let name = self.expr(*arg)?;
                self.push(ty, call(CallTarget::Public(value_of), vec![name], None))
            }
            IrExpr::EnumEntries { classifier } => {
                let members = self.enum_members(*classifier)?;
                let ty = self.enum_member_type(
                    expression,
                    Ty::obj_args("kotlin/enums/EnumEntries", &[Ty::obj_name(*classifier)]),
                )?;
                let getter = members.entries_getter.clone()?;
                self.push(
                    ty,
                    call(
                        CallTarget::Accessor(getter),
                        Vec::new(),
                        Some("GET_PROPERTY"),
                    ),
                )
            }
            IrExpr::While {
                cond,
                body,
                update,
                post_test,
                label,
                ..
            } => self.while_loop(*cond, *body, *update, *post_test, label.as_deref()),
            IrExpr::Break { label, .. } => self.jump(JumpKind::Break, label.as_deref()),
            IrExpr::Continue { label } => self.jump(JumpKind::Continue, label.as_deref()),
            IrExpr::Throw { operand } => self.throw(*operand),
            IrExpr::Lambda {
                impl_fn,
                arity,
                captures,
                sam: None,
                inline_body: _,
            } => self.lambda(expression, *impl_fn, *arity, captures),
            IrExpr::CallableReference(reference) => self.callable_reference(reference),
            IrExpr::InvokeFunction {
                func,
                args,
                params,
                ret,
                ..
            } => self.invoke_function(*func, args, params, *ret),
            IrExpr::RefNew {
                elem,
                init: Some(init),
            } => self.shared_box(*elem, *init),
            IrExpr::RefGet { holder, elem } => self.shared_read(*holder, *elem),
            IrExpr::RefSet {
                holder,
                elem,
                value,
            } => self.shared_write(*holder, *elem, *value),
            // Kotlin IR types a call that never returns `Nothing`; common IR records that the
            // target must not fall through after it.
            IrExpr::BottomValue {
                producer,
                completion: crate::ir::IrBottomValueCompletion::Diverge,
            } => {
                let producer = self.expr(*producer)?;
                (self.ty(producer) == Ty::Nothing).then_some(producer)
            }
            IrExpr::New {
                internal: _,
                args,
                ctor_params: _,
                declared_params: _,
                ctor_desc: None,
                external_target: Some(target),
                defaults,
                default_prefix_count: 0,
            } => self.constructor_call(expression, *target, args, defaults),
            IrExpr::GetField {
                receiver,
                class,
                index,
            } => self.delegate_field_read(*receiver, *class, *index),
            IrExpr::NewArray { array_type, size } => self.new_array(*array_type, *size),
            IrExpr::Vararg {
                array_type,
                spreads,
                elements,
                ..
            } => self.array_factory(*array_type, spreads, elements),
            IrExpr::Try {
                body,
                catches,
                finally,
                result,
            } => self.try_expression(*body, catches, *finally, *result),
            _ => None,
        }
    }

    /// A body-wide id for a new local variable.
    fn fresh_local(&mut self) -> u32 {
        let local = self.next_local;
        self.next_local += 1;
        local
    }

    /// Declares the common-IR local `slot` of the current frame, answering its body-wide id.
    fn declare(&mut self, slot: u32, ty: Ty) -> Option<u32> {
        if usize::try_from(slot).ok()? < self.frame.parameters.len()
            || self.frame.locals.contains_key(&slot)
            || self.frame.extra_values.contains_key(&slot)
        {
            return None;
        }
        let local = self.fresh_local();
        self.frame.locals.insert(slot, (local, ty));
        Some(local)
    }

    fn throw(&mut self, operand: ExprId) -> Option<BodyExprId> {
        let operand = self.expr(operand)?;
        if !self.supported(self.ty(operand)) {
            return None;
        }
        self.push(Ty::Nothing, BodyKind::Throw(operand))
    }

    /// `try`, its `catch` clauses with their parameters in scope, and its `finally` block.
    fn try_expression(
        &mut self,
        body: ExprId,
        catches: &[crate::ir::IrCatch],
        finally: Option<ExprId>,
        result: Ty,
    ) -> Option<BodyExprId> {
        if !self.supported(result) {
            return None;
        }
        let body = self.expr(body)?;
        let mut clauses = Vec::with_capacity(catches.len());
        for catch in catches {
            if !self.supported(catch.ty) {
                return None;
            }
            let local = self.declare(catch.var, catch.ty)?;
            let parameter = BodyVariable {
                local,
                name: VariableName::Source(catch.binding_name()?.to_owned()),
                ty: catch.ty,
                mutable: false,
                initializer: None,
                origin: "CATCH_PARAMETER",
            };
            let result = self.expr(catch.body)?;
            clauses.push(BodyCatch { parameter, result });
        }
        let finally = match finally {
            Some(finally) => Some(self.expr(finally)?),
            None => None,
        };
        self.push(
            result,
            BodyKind::Try {
                body,
                catches: clauses,
                finally,
            },
        )
    }

    /// The type of a common-IR operand not translated yet: its logical type, or a value's declared
    /// one.
    fn operand_type(&self, expression: ExprId) -> Option<Ty> {
        let ir = self.scope.ir;
        match ir.logical_type(expression) {
            Some(ty) => Some(ty),
            None => match ir.expr(expression) {
                IrExpr::GetValue(slot) => Some(self.value(*slot)?.1),
                _ => None,
            },
        }
    }

    fn value(&self, slot: u32) -> Option<(ValueRef, Ty)> {
        if let Some(value) = self.frame.extra_values.get(&slot) {
            return Some(*value);
        }
        match self.frame.parameters.get(usize::try_from(slot).ok()?) {
            Some(parameter) => Some(*parameter),
            None => {
                let (local, ty) = *self.frame.locals.get(&slot)?;
                Some((ValueRef::Local(local), ty))
            }
        }
    }

    fn when(
        &mut self,
        expression: ExprId,
        branches: &[(Option<ExprId>, ExprId)],
        origin: crate::ir::IrWhenOrigin,
    ) -> Option<BodyExprId> {
        let mut translated = Vec::with_capacity(branches.len());
        for (condition, result) in branches {
            let condition_is_else = condition.is_none();
            let condition = match condition {
                Some(condition) => self.expr(*condition)?,
                None => self
                    .body
                    .push(Ty::Boolean, BodyKind::Const(IrConst::Boolean(true))),
            };
            if self.ty(condition) != Ty::Boolean {
                return None;
            }
            // An elvis's left value is its non-null result as kotlinc reads it: the temporary,
            // with no cast to the elvis's type.
            let result = match self.scope.ir.expr(*result) {
                IrExpr::TypeOp {
                    op: IrTypeOp::Cast | IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } if condition_is_else
                    && self.scope.ir.whens.elvises.contains_key(&expression)
                    && matches!(self.scope.ir.expr(*arg), IrExpr::GetValue(_)) =>
                {
                    *arg
                }
                _ => *result,
            };
            let result = self.expr(result)?;
            translated.push((condition, result));
        }
        let ty = match self.scope.ir.logical_type(expression) {
            Some(ty) => ty,
            None => {
                let (_, first) = translated.first()?;
                self.ty(*first)
            }
        };
        if !self.supported(ty) {
            return None;
        }
        // A `when` proven exhaustive without an `else` gets the failure its fall-through is, as
        // kotlinc's `else -> noWhenBranchMatchedException()`.
        if branches.iter().all(|(condition, _)| condition.is_some())
            && self.scope.ir.whens.exhaustive.contains_key(&expression)
        {
            let condition = self
                .body
                .push(Ty::Boolean, BodyKind::Const(IrConst::Boolean(true)));
            let failure = call(
                self.builtin(BuiltinOperator::NoWhenBranchMatched)?,
                Vec::new(),
                None,
            );
            let failure = self.push(Ty::Nothing, failure)?;
            translated.push((condition, failure));
        }
        self.push(
            ty,
            BodyKind::When {
                branches: translated,
                origin: match origin {
                    crate::ir::IrWhenOrigin::If => Some("IF"),
                    crate::ir::IrWhenOrigin::When => Some("WHEN"),
                    crate::ir::IrWhenOrigin::Synthesized
                    | crate::ir::IrWhenOrigin::SafeCallGuard { .. }
                    | crate::ir::IrWhenOrigin::SafeCallEquality { .. } => None,
                },
            },
        )
    }

    /// Whether `ty` is a reified type parameter of the declaration being written.
    fn is_reified_parameter(&self, ty: Ty) -> bool {
        let TyKind::TyParam(name, _) = ty.non_null().kind() else {
            return false;
        };
        self.scope
            .type_parameters
            .iter()
            .any(|parameter| parameter.reified && parameter.semantic_name == name.as_str())
    }

    fn type_operator(&mut self, op: IrTypeOp, argument: ExprId, operand: Ty) -> Option<BodyExprId> {
        if !self.supported(operand) {
            return None;
        }
        let argument = self.expr(argument)?;
        let argument_ty = self.ty(argument);
        let (operator, ty) = match op {
            IrTypeOp::InstanceOf => (TypeOperator::InstanceOf, Ty::Boolean),
            IrTypeOp::NotInstanceOf => (TypeOperator::NotInstanceOf, Ty::Boolean),
            // A checked `as`, which throws on a value of another type.
            IrTypeOp::CastNonNull => (TypeOperator::Cast, operand),
            // An explicit `as T` to a reified parameter is a real cast, which the expansion checks
            // against the call's type argument. Smart casts to one write no operation at all.
            IrTypeOp::Cast if self.is_reified_parameter(operand) => (TypeOperator::Cast, operand),
            // A plain cast lets `null` pass: Kotlin's cast to the nullable target, or the smart
            // cast checking proved of a value that is not null.
            IrTypeOp::Cast if operand.is_nullable() => (TypeOperator::Cast, operand),
            IrTypeOp::Cast => (TypeOperator::ImplicitCast, operand),
            IrTypeOp::ImplicitCoercion if operand == Ty::Unit => {
                (TypeOperator::ImplicitCoercionToUnit, Ty::Unit)
            }
            // A coercion between two representations of one value; a conversion between two
            // primitive types is not one, and is not translated.
            IrTypeOp::ImplicitCoercion
                if argument_ty.non_null() == operand.non_null()
                    || !(argument_ty.non_null().is_numeric_or_char()
                        && operand.non_null().is_numeric_or_char()) =>
            {
                // A value is already one of its nullable type, which kotlinc writes no cast to.
                if argument_ty == operand
                    || (operand.is_nullable() && argument_ty == operand.non_null())
                {
                    return Some(argument);
                }
                (TypeOperator::ImplicitCast, operand)
            }
            _ => return None,
        };
        self.push(
            ty,
            BodyKind::TypeOperator {
                operator,
                operand,
                argument,
            },
        )
    }

    /// `==`, `!=`, `===` or `!==`: kotlinc's `EQEQ`, `ieee754equals` or `EQEQEQ`, negated by
    /// `Boolean.not`.
    fn equality(
        &mut self,
        op: IrBinOp,
        mode: Option<EqualityMode>,
        lhs: ExprId,
        rhs: ExprId,
    ) -> Option<BodyExprId> {
        let lhs = self.expr(lhs)?;
        let rhs = self.expr(rhs)?;
        let (operator, negated) = match op {
            IrBinOp::Eq | IrBinOp::Ne => {
                let operator = match mode {
                    Some(EqualityMode::Ieee754) => {
                        if self.ty(lhs) != self.ty(rhs) {
                            return None;
                        }
                        BuiltinOperator::Ieee754Equals {
                            operand: self.ty(lhs),
                        }
                    }
                    _ => BuiltinOperator::Equals,
                };
                (operator, op == IrBinOp::Ne)
            }
            IrBinOp::RefEq | IrBinOp::RefNe => (BuiltinOperator::Identical, op == IrBinOp::RefNe),
            _ => return None,
        };
        let origin = match (operator, negated) {
            (BuiltinOperator::Identical, false) => "EQEQEQ",
            (BuiltinOperator::Identical, true) => "EXCLEQEQ",
            (_, false) => "EQEQ",
            (_, true) => "EXCLEQ",
        };
        let target = self.builtin(operator)?;
        let equal = self.push(Ty::Boolean, call(target, vec![lhs, rhs], Some(origin)))?;
        if !negated {
            return Some(equal);
        }
        let not = self.builtin(BuiltinOperator::Not)?;
        self.push(Ty::Boolean, call(not, vec![equal], Some(origin)))
    }

    fn binary(
        &mut self,
        expression: ExprId,
        op: IrBinOp,
        lhs: ExprId,
        rhs: ExprId,
    ) -> Option<BodyExprId> {
        let ir = self.scope.ir;
        match op {
            IrBinOp::Eq | IrBinOp::Ne | IrBinOp::RefEq | IrBinOp::RefNe => {
                return self.equality(op, None, lhs, rhs);
            }
            IrBinOp::Lt | IrBinOp::Le | IrBinOp::Gt | IrBinOp::Ge => {
                // FIR's comparison `a < b` of two builtin scalars is the relation over `a` and `b`
                // itself, which common IR records as the compared result against zero.
                if let IrExpr::Call {
                    callee,
                    dispatch_receiver: Some(left),
                    args,
                } = ir.expr(lhs)
                {
                    if let Callee::Intrinsic {
                        operation:
                            IrIntrinsic::PrimitiveCompare {
                                operand,
                                relational_operator: true,
                            },
                        ..
                    } = &**callee
                    {
                        if matches!(ir.expr(rhs), IrExpr::Const(IrConst::Int(0))) {
                            let [right] = args.as_slice() else {
                                return None;
                            };
                            let left = self.expr(*left)?;
                            let right = self.expr(*right)?;
                            if self.ty(left) != *operand {
                                return None;
                            }
                            return self.relation(op, left, right);
                        }
                    }
                }
                let left = self.expr(lhs)?;
                // The `compareTo` convention call the operator selected carries its origin.
                if let IrExpr::Call { callee, .. } = ir.expr(lhs) {
                    if let Callee::External {
                        operator: Some(crate::ir::IrCallOperator::Relational),
                        ..
                    } = &**callee
                    {
                        self.body.set_call_origin(left, relation_origin(op))?;
                    }
                }
                let right = self.expr(rhs)?;
                return self.relation(op, left, right);
            }
            IrBinOp::And | IrBinOp::Or => return None,
            _ => {}
        }
        let left = self.expr(lhs)?;
        let right = self.expr(rhs)?;
        let name = match op {
            IrBinOp::Add => "plus",
            IrBinOp::Sub => "minus",
            IrBinOp::Mul => "times",
            IrBinOp::Div => "div",
            IrBinOp::Rem => "rem",
            IrBinOp::BitAnd => "and",
            IrBinOp::BitOr => "or",
            IrBinOp::BitXor => "xor",
            IrBinOp::Shl => "shl",
            IrBinOp::Shr => "shr",
            IrBinOp::Ushr => "ushr",
            _ => return None,
        };
        let origin = match op {
            IrBinOp::Add => Some("PLUS"),
            IrBinOp::Sub => Some("MINUS"),
            IrBinOp::Mul => Some("MUL"),
            IrBinOp::Div => Some("DIV"),
            IrBinOp::Rem => Some("PERC"),
            _ => None,
        };
        let ty = ir.logical_type(expression).unwrap_or(self.ty(left));
        if !ty.is_numeric_or_char() {
            return None;
        }
        let target = member_signature(self.ty(left), name, Some(self.ty(right)))?;
        self.push(ty, call(target, vec![left, right], origin))
    }

    /// The concatenation `steps` spell over `parts`: a template is kotlinc's
    /// `STRING_CONCATENATION`, a `String` addition its `String.plus` call (the `String?`
    /// extension for a nullable receiver), and an `Any?.toString()` operand its extension call.
    fn concatenation(
        &mut self,
        steps: &[crate::ir::IrConcatStep],
        parts: &[BodyExprId],
    ) -> Option<BodyExprId> {
        use crate::ir::IrConcatStep;
        let mut values = Vec::new();
        for step in steps {
            let value = match step {
                IrConcatStep::Part(index) => parts.get(*index as usize).copied()?,
                IrConcatStep::Constant(constant) => {
                    self.push(constant_type(constant)?, BodyKind::Const(constant.clone()))?
                }
                IrConcatStep::Template(count) => {
                    let start = values.len().checked_sub(*count as usize)?;
                    let entries = values.split_off(start);
                    self.push(Ty::String, BodyKind::StringConcat(entries))?
                }
                IrConcatStep::Plus {
                    operator,
                    nullable_receiver,
                    inline_dependency,
                } => {
                    let appended = values.pop()?;
                    let receiver = values.pop()?;
                    let receiver_ty = self.ty(receiver);
                    let target = if *nullable_receiver {
                        if receiver_ty.non_null() != Ty::String {
                            return None;
                        }
                        nullable_string_plus()?
                    } else {
                        if receiver_ty != Ty::String {
                            return None;
                        }
                        string_plus()?
                    };
                    self.string_operation(
                        target,
                        vec![receiver, appended],
                        operator.then_some("PLUS"),
                        *inline_dependency,
                    )?
                }
                IrConcatStep::NullableToString { inline_dependency } => {
                    let receiver = values.pop()?;
                    self.string_operation(
                        nullable_any_to_string()?,
                        vec![receiver],
                        None,
                        *inline_dependency,
                    )?
                }
            };
            values.push(value);
        }
        match values.as_slice() {
            [value] => Some(*value),
            _ => None,
        }
    }

    /// Serialize a string operation using the dependency selected before concatenation lowering.
    fn string_operation(
        &mut self,
        target: CallTarget,
        arguments: Vec<BodyExprId>,
        origin: Option<&'static str>,
        inline_dependency: Option<crate::fir::ExternalCallableId>,
    ) -> Option<BodyExprId> {
        if let Some(expansion) = inline_dependency.and_then(|identity| {
            self.inline_dependency_call(identity, &target, &arguments, Ty::String)
        }) {
            return Some(expansion);
        }
        self.push(Ty::String, call(target, arguments, origin))
    }

    /// The builtin relation `op` over two operands of one type.
    fn relation(&mut self, op: IrBinOp, left: BodyExprId, right: BodyExprId) -> Option<BodyExprId> {
        let operand = self.ty(left);
        if self.ty(right) != operand {
            return None;
        }
        let target = self.builtin(BuiltinOperator::Relation(BuiltinRelation {
            operator: op,
            operand,
        }))?;
        self.push(
            Ty::Boolean,
            call(target, vec![left, right], Some(relation_origin(op))),
        )
    }

    /// Serializes a spliced `suspendCoroutineUninterceptedOrReturn` expansion from its stored
    /// declaration/substitutions and its own spliced block, without relying on off-tree `ExprId`s.
    fn kept_suspension_call(
        &mut self,
        expression: ExprId,
        kept: &crate::ir::IrKeptSuspensionCall,
    ) -> Option<BodyExprId> {
        let ir = self.scope.ir;
        let IrExpr::Block {
            stmts,
            value: Some(body),
        } = ir.expr(expression)
        else {
            return None;
        };
        let fact = self.scope.callables.callable(kept.target)?;
        let type_arguments =
            self.external_type_arguments(kept.target, fact, &kept.substitutions)?;
        let raw_params = fact
            .generic_sig
            .as_deref()
            .map_or(fact.params.as_slice(), |sig| sig.params.as_slice());
        let [raw_block_ty] = raw_params else {
            return None;
        };
        let block_ty = match fact.generic_sig.as_deref() {
            Some(sig) => {
                let substitutions = sig
                    .formals
                    .iter()
                    .zip(type_arguments.iter().copied())
                    .map(|(formal, arg)| (formal.as_str().to_owned(), arg))
                    .collect::<crate::fx_hash::HashMap<_, _>>();
                crate::types::ty_subst(*raw_block_ty, &substitutions)
            }
            None => *raw_block_ty,
        };
        let target = call_target(fact)?;
        let ty = ir.logical_type(expression).unwrap_or(kept.ret);
        if !self.supported(ty) {
            return None;
        }
        let lambda = self.spliced_suspension_lambda(stmts, *body, block_ty)?;
        self.push(
            ty,
            BodyKind::Call {
                target,
                type_arguments,
                arguments: vec![lambda],
                origin: None,
            },
        )
    }

    fn call(
        &mut self,
        expression: ExprId,
        callee: &Callee,
        dispatch_receiver: Option<ExprId>,
        args: &[ExprId],
    ) -> Option<BodyExprId> {
        if let Callee::Intrinsic {
            operation:
                IrIntrinsic::NullableAnyToString {
                    inline_dependency: Some(identity),
                },
            ..
        } = callee
        {
            if !args.is_empty() {
                return None;
            }
            let receiver = self.expr(dispatch_receiver?)?;
            return self.string_operation(
                nullable_any_to_string()?,
                vec![receiver],
                None,
                Some(*identity),
            );
        }
        let ir = self.scope.ir;
        let mut local = false;
        // The parameter types of the callee, which an omitted argument's place takes.
        let mut omitted: (&[u32], Vec<Ty>) = (&[], Vec::new());
        let mut type_arguments = Vec::new();
        let (target, ty) = match callee {
            Callee::Local {
                function,
                type_arguments: local_type_arguments,
            }
            | Callee::LocalWithDefaults {
                function,
                type_arguments: local_type_arguments,
                ..
            } => {
                local = true;
                type_arguments = self.local_type_arguments(*function, local_type_arguments)?;
                let generic = ir.signatures.get(function);
                let bindings = generic
                    .filter(|_| !type_arguments.is_empty())
                    .map(|generic| {
                        let formals = generic
                            .declared_type_parameters()
                            .map(|formal| formal.semantic_name.clone())
                            .collect::<Vec<_>>();
                        let map = formals
                            .iter()
                            .cloned()
                            .zip(type_arguments.iter().copied())
                            .collect::<crate::fx_hash::HashMap<_, _>>();
                        (formals, map)
                    });
                if let Callee::LocalWithDefaults { defaults, .. } = callee {
                    let declared = ir.declared_parameters(*function);
                    // The ordinals of a receiver's or a context parameter's function do not count
                    // them; such a call is not written yet.
                    if ir.extension_receiver_fns.contains(function) || declared.context_count != 0 {
                        return None;
                    }
                    let parameters = match (&bindings, generic) {
                        (Some((formals, bindings)), Some(generic)) => generic
                            .params
                            .iter()
                            .map(|ty| crate::types::ty_subst_formals(*ty, formals, bindings))
                            .collect(),
                        _ => ir.functions.get(*function as usize)?.params.clone(),
                    };
                    omitted = (defaults, parameters);
                }
                let (signature, receiver) = self.scope.declarations.get(*function)?;
                // A member takes its dispatch receiver, and a top-level function takes none.
                if receiver.is_some() != dispatch_receiver.is_some() {
                    return None;
                }
                let fallback_ret = match (&bindings, generic.and_then(|generic| generic.ret)) {
                    (Some((formals, bindings)), Some(ret)) => {
                        crate::types::ty_subst_formals(ret, formals, bindings)
                    }
                    _ => ir.functions.get(*function as usize)?.ret,
                };
                (signature.clone(), fallback_ret)
            }
            Callee::External {
                target,
                default_provider: None,
                params,
                ret,
                substitutions,
                defaults,
                extension_receiver_parameter,
                ..
            } => {
                let fact = self.scope.callables.callable(*target)?;
                if params.len() != args.len() + defaults.len() {
                    return None;
                }
                type_arguments = self.external_type_arguments(*target, fact, substitutions)?;
                // The ordinals of a call leaving arguments out do not count a receiver or a
                // context parameter; such a call is not written yet.
                if !defaults.is_empty() {
                    if extension_receiver_parameter.is_some()
                        || fact.source_receiver.is_some()
                        || fact.context_count != 0
                    {
                        return None;
                    }
                    omitted = (defaults, params.clone());
                }
                (call_target(fact)?, *ret)
            }
            // Another file's function is linked once the module's files are recorded; a vararg
            // argument, which needs the callee's parameters, is not written yet.
            Callee::Module {
                target,
                params,
                ret,
                ..
            } if dispatch_receiver.is_none() && params.len() == args.len() => (
                CallTarget::Module {
                    function: *target,
                    receiver: None,
                },
                *ret,
            ),
            // The defaults a declaration other than the target provides are not written yet.
            Callee::ModuleWithDefaults {
                target,
                default_provider,
                params,
                ret,
                defaults,
                dispatch_receiver_ty: None,
                extension_receiver_parameter: None,
                ..
            } if dispatch_receiver.is_none()
                && params.len() == args.len() + defaults.len()
                && *default_provider
                    == crate::fir::ResolvedFunctionOverrideTarget::Module(*target) =>
            {
                omitted = (defaults, params.clone());
                (
                    CallTarget::Module {
                        function: *target,
                        receiver: None,
                    },
                    *ret,
                )
            }
            // A member of a class of this module called on a receiver of exactly that class.
            Callee::Virtual {
                owner,
                params: Some((params, ret)),
                module_target: Some(target),
                ..
            } if params.len() == args.len()
                && matches!(
                    ir.logical_type(dispatch_receiver?).map(|ty| ty.kind()),
                    Some(TyKind::Obj(class, arguments)) if class == *owner && arguments.is_empty()
                ) =>
            {
                (
                    CallTarget::Module {
                        function: *target,
                        receiver: Some(*owner),
                    },
                    *ret,
                )
            }
            Callee::Intrinsic {
                operation:
                    IrIntrinsic::PrimitiveCompare {
                        operand,
                        relational_operator: _,
                    },
                ret,
            } => {
                let [other] = args else {
                    return None;
                };
                let other = ir.logical_type(*other)?;
                (member_signature(*operand, "compareTo", Some(other))?, *ret)
            }
            Callee::Intrinsic {
                operation:
                    operation @ (IrIntrinsic::ArrayGet { .. }
                    | IrIntrinsic::ArraySet { .. }
                    | IrIntrinsic::ArraySize),
                ret,
            } => {
                let array = self.operand_type(dispatch_receiver?)?;
                (array_member(array, *operation)?, *ret)
            }
            // `enumValueOf<T>`, `enumValues<T>` and `enumEntries<T>` of a reified parameter are
            // written as the standard library's own call with that parameter as its one type
            // argument, which is what kotlinc serializes and what the reader specializes.
            Callee::Intrinsic { operation, ret }
                if let Some((classifier, identity)) = operation.enum_reflection_call() =>
            {
                let fact = self.scope.callables.callable(identity)?;
                if !self.supported(classifier) || !self.supported(*ret) {
                    return None;
                }
                type_arguments = vec![classifier];
                (call_target(fact)?, *ret)
            }
            _ => return None,
        };
        let vararg = match callee {
            Callee::Local { function, .. } | Callee::LocalWithDefaults { function, .. } => ir
                .declared_parameters(*function)
                .vararg
                .map(|vararg| vararg.index),
            Callee::External { target, .. } => {
                self.scope
                    .callables
                    .callable(*target)?
                    .klib_body_vararg_index
            }
            _ => None,
        };
        let ty = ir.logical_type(expression).unwrap_or(ty);
        if !self.supported(ty) {
            return None;
        }
        let (defaults, parameters) = omitted;
        let mut arguments = Vec::with_capacity(args.len() + defaults.len() + 1);
        if let Some(receiver) = dispatch_receiver {
            let receiver = self.expr(receiver)?;
            // A member is called on a value, never on `null`.
            let expected = self.ty(receiver).non_null();
            arguments.push(self.non_null_use(receiver, expected)?);
        }
        let external_parameters = match callee {
            Callee::External { params, .. } => Some(params),
            _ => None,
        };
        let mut supplied = args.iter();
        for index in 0..args.len() + defaults.len() {
            if defaults.contains(&u32::try_from(index).ok()?) {
                arguments.push(self.absent(*parameters.get(index)?)?);
                continue;
            }
            let mut argument = *supplied.next()?;
            if ir
                .declaration_argument_boundaries
                .get(&expression)
                .is_some_and(|boundaries| {
                    boundaries
                        .iter()
                        .any(|boundary| boundary.argument == argument && boundary.retarget_coercion)
                })
            {
                if let IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    arg,
                    ..
                } = ir.expr(argument)
                {
                    argument = *arg;
                }
            }
            let argument = match ir.expr(argument) {
                IrExpr::Vararg {
                    array_type,
                    spreads,
                    elements,
                    ..
                } if vararg == Some(index) => self.vararg(*array_type, spreads, elements)?,
                _ => self.expr(argument)?,
            };
            let argument = match external_parameters.and_then(|params| params.get(index)) {
                Some(expected) => self.non_null_use(argument, *expected)?,
                None => argument,
            };
            arguments.push(argument);
        }
        let target = match (local, dispatch_receiver) {
            (true, Some(_)) => self.received_on(target, arguments.first().copied())?,
            _ => target,
        };
        if let (Callee::Local { function, .. }, None) = (callee, dispatch_receiver) {
            // A generic call passes type arguments the inline expansion does not carry.
            if type_arguments.is_empty() {
                if let Some(expansion) = self.inline_local_call(*function, &target, &arguments, ty)
                {
                    return Some(expansion);
                }
            }
        }
        if let Callee::External {
            target: identity,
            defaults,
            ..
        } = callee
        {
            // A generic call passes type arguments the inline expansion does not carry.
            if defaults.is_empty() && type_arguments.is_empty() {
                // Template collection has checked the provider's receiver kind. Both source
                // extension calls and serialized extension calls now have the receiver in
                // their evaluated argument list.
                if let Some(expansion) =
                    self.inline_dependency_call(*identity, &target, &arguments, ty)
                {
                    return Some(expansion);
                }
            }
        }
        self.push(
            ty,
            BodyKind::Call {
                target,
                type_arguments,
                arguments,
                origin: None,
            },
        )
    }

    /// `value` where a non-null `expected` is used: a nullable value of that type is cast to it,
    /// as kotlinc writes the narrowing of a value its own checks proved non-null where it keeps
    /// no flow proof of it. A compiler plugin's generated code reads such a value (Compose's
    /// `$composer`, declared `Composer?` and used as the non-null composer it always is).
    pub(super) fn non_null_use(&mut self, value: BodyExprId, expected: Ty) -> Option<BodyExprId> {
        let actual = self.ty(value);
        if !(actual.is_nullable() && !expected.is_nullable() && actual.non_null() == expected) {
            return Some(value);
        }
        self.push(
            expected,
            BodyKind::TypeOperator {
                operator: TypeOperator::ImplicitCast,
                operand: expected,
                argument: value,
            },
        )
    }

    /// The type arguments a call of this file's `function` passes, in the order of its own type
    /// parameters. `None` unless the call records one supported non-reified type for every own
    /// formal parameter of `function`.
    fn local_type_arguments(&self, function: crate::ir::FunId, recorded: &[Ty]) -> Option<Vec<Ty>> {
        let formals = self
            .scope
            .ir
            .signatures
            .get(&function)
            .map(|signature| signature.declared_type_parameters().collect::<Vec<_>>())
            .unwrap_or_default();
        if formals.is_empty() {
            return recorded.is_empty().then(Vec::new);
        }
        if recorded.len() != formals.len()
            || formals.iter().any(|formal| formal.reified)
            || recorded.iter().any(|ty| !self.supported(*ty))
        {
            return None;
        }
        Some(recorded.to_vec())
    }

    /// The type arguments a call of the library function `callable` passes, in the order of the
    /// function's own type parameters. `None` unless the call's substitutions bind exactly those
    /// parameters, each to a type this writer can name: a call that leaves a parameter unbound, or
    /// binds one of an enclosing class or a reified parameter, is not written.
    fn external_type_arguments(
        &self,
        callable: crate::fir::ExternalCallableId,
        fact: &crate::backend::BackendCallableFact,
        substitutions: &[crate::ir::IrCheckedSubstitution],
    ) -> Option<Vec<Ty>> {
        let formals = fact
            .generic_sig
            .as_ref()
            .map_or(0, |signature| signature.formals.len());
        if substitutions.len() != formals {
            return None;
        }
        let mut arguments = vec![None; formals];
        for substitution in substitutions {
            let crate::fir::FirTypeParameterRef::External {
                callable: owner,
                ordinal,
            } = substitution.parameter
            else {
                return None;
            };
            let slot = arguments.get_mut(ordinal as usize)?;
            if owner != callable
                || substitution.reified
                || !substitution.additional_bounds.is_empty()
                || slot.is_some()
                || !self.supported(substitution.value)
            {
                return None;
            }
            *slot = Some(substitution.value);
        }
        arguments.into_iter().collect()
    }

    /// The member `target` of this file's classes as `receiver`'s class names it. A member a
    /// subclass inherits is called as that subclass's own (fake-override) member, which keeps the
    /// declaration's member ids under the subclass's paths, as kotlinc writes it. `None` when the
    /// receiver's class belongs to another module, whose identity this writer does not name.
    fn received_on(&self, target: CallTarget, receiver: Option<BodyExprId>) -> Option<CallTarget> {
        let Some(receiver) = receiver else {
            return Some(target);
        };
        let class = match self.ty(receiver).kind() {
            // A generic class names the same classifier at every application.
            TyKind::Obj(class, _) => class,
            // A type parameter's member is its bound's own: no class inherits it here.
            TyKind::TyParam(..) => return Some(target),
            _ => return None,
        };
        let class = &self
            .scope
            .exports
            .classifier(self.scope.ir.class_id_by_name(class)?)?
            .signature;
        let owner = match &target {
            CallTarget::Public(signature) => signature,
            CallTarget::Accessor(signature) => signature.property(),
            CallTarget::FilePrivate(_)
            | CallTarget::Module { .. }
            | CallTarget::ModuleConstructor { .. } => return None,
        };
        let declared_here = owner.package() == class.package()
            && owner.declaration().segments().split_last()?.1 == class.declaration().segments();
        if declared_here {
            return Some(target);
        }
        Some(match target {
            CallTarget::Public(signature) => CallTarget::Public(signature.as_member_of(class)?),
            CallTarget::Accessor(signature) => CallTarget::Accessor(signature.as_member_of(class)?),
            CallTarget::FilePrivate(_)
            | CallTarget::Module { .. }
            | CallTarget::ModuleConstructor { .. } => return None,
        })
    }

    /// A library class's constructor call, its class type arguments those of the built type.
    fn constructor_call(
        &mut self,
        expression: ExprId,
        target: crate::fir::ExternalCallableId,
        args: &[ExprId],
        defaults: &[u32],
    ) -> Option<BodyExprId> {
        let fact = self.scope.callables.callable(target)?;
        if generic(fact)
            || fact.params.len() != args.len() + defaults.len()
            || fact.klib_body_vararg_index.is_some()
            || fact.context_count != 0
        {
            return None;
        }
        let target = call_target(fact)?;
        let ty = self.scope.ir.logical_type(expression)?;
        let TyKind::Obj(_, type_arguments) = ty.kind() else {
            return None;
        };
        if !self.supported(ty) {
            return None;
        }
        let arguments = self.arguments_with_absent(args, defaults, &fact.params)?;
        self.push(
            ty,
            BodyKind::ConstructorCall {
                target,
                constructor_type_arguments: 0,
                type_arguments: type_arguments.to_vec(),
                arguments,
                origin: None,
            },
        )
    }

    fn checked(
        &mut self,
        expression: ExprId,
        operation: &IrCheckedOperation,
    ) -> Option<BodyExprId> {
        match operation {
            IrCheckedOperation::RangeLoop {
                variable,
                variable_name,
                destructuring_container: false,
                variable_ty,
                counter,
                source,
                unsigned_compare: None,
                body,
                label,
                with_index: None,
            } => self.range_loop(RangeLoop {
                variable: *variable,
                variable_name: variable_name.as_deref(),
                variable_ty: *variable_ty,
                counter: *counter,
                source,
                body: *body,
                label,
            }),
            IrCheckedOperation::PropertyRead {
                target,
                dispatch_receiver,
                extension_receiver: None,
                context_arguments,
                // A class's type arguments apply to the receiver's type; a getter call has none
                // of its own, and its result is the substituted type the expression already has.
                substitutions: _,
            } if context_arguments.is_empty() => {
                let ty = self.scope.ir.logical_type(expression)?;
                if !self.supported(ty) {
                    return None;
                }
                let getter = self.property_accessor(*target, false)?;
                let arguments = dispatch_receiver
                    .iter()
                    .map(|receiver| self.expr(*receiver))
                    .collect::<Option<Vec<_>>>()?;
                let getter = self.received_on(getter, arguments.first().copied())?;
                self.push(ty, call(getter, arguments, Some("GET_PROPERTY")))
            }
            IrCheckedOperation::PropertyWrite {
                target,
                dispatch_receiver,
                extension_receiver: None,
                context_arguments,
                value,
                substitutions,
            } if context_arguments.is_empty() && substitutions.is_empty() => {
                let setter = self.property_accessor(*target, true)?;
                let mut arguments = dispatch_receiver
                    .iter()
                    .map(|receiver| self.expr(*receiver))
                    .collect::<Option<Vec<_>>>()?;
                let setter = self.received_on(setter, arguments.first().copied())?;
                arguments.push(self.expr(*value)?);
                self.push(Ty::Unit, call(setter, arguments, Some("EQ")))
            }
            IrCheckedOperation::PropertyReference {
                target: crate::fir::FirPropertyReferenceTarget::Module(property),
                delegated: true,
                binding: crate::fir::FirCallableReferenceBinding::Unbound,
                dispatch_receiver: None,
                extension_receiver: None,
                context_arguments,
                mutable: false,
                substitutions,
                adaptation: None,
                function_type: Some(function_type),
            } if context_arguments.is_empty() && substitutions.is_empty() => {
                self.delegated_property_reference(*property, *function_type)
            }
            IrCheckedOperation::ExternalPropertyRead {
                target,
                dispatch: IrPropertyDispatch::Ordinary,
                receiver,
                arguments,
                parameters: _,
                result,
                substitutions,
                source_receiver: _,
            } if arguments.is_empty() && substitutions.is_empty() => {
                let property = self.scope.callables.property(*target)?;
                let getter = self.scope.callables.callable(property.getter)?;
                if generic(getter) {
                    return None;
                }
                let target = call_target(getter)?;
                if !self.supported(*result) {
                    return None;
                }
                let arguments = receiver
                    .iter()
                    .map(|receiver| self.expr(*receiver))
                    .collect::<Option<Vec<_>>>()?;
                self.push(*result, call(target, arguments, Some("GET_PROPERTY")))
            }
            _ => None,
        }
    }

    /// The identity of a property of this file's getter, or its setter.
    fn property_accessor(
        &self,
        property: crate::fir::PropertyId,
        setter: bool,
    ) -> Option<CallTarget> {
        property_accessor(
            self.scope.ir,
            self.scope.exports,
            self.scope.declarations,
            property,
            setter,
        )
    }

    /// `C(args)` of a class of this file, by the constructor checking selected.
    fn construction(
        &mut self,
        expression: ExprId,
        class: crate::types::TypeName,
        args: &[ExprId],
        defaults: &[u32],
    ) -> Option<BodyExprId> {
        let ir = self.scope.ir;
        let ty = ir.logical_type(expression)?;
        let TyKind::Obj(name, type_arguments) = ty.kind() else {
            return None;
        };
        if name != class || !self.supported(ty) {
            return None;
        }
        let selected = *ir.construction_targets.get(&expression)?;
        let target = constructor_target(&self.scope, class, selected)?;
        let declaration = ir.classes.get(ir.class_id_by_name(class)? as usize)?;
        let parameters = match selected.ordinal.checked_sub(1) {
            None => declaration
                .ctor_args
                .iter()
                .map(|argument| argument.ty)
                .collect(),
            Some(secondary) => declaration
                .secondary_ctors
                .get(secondary as usize)?
                .params
                .clone(),
        };
        let arguments = self.arguments_with_absent(args, defaults, &parameters)?;
        self.push(
            ty,
            BodyKind::ConstructorCall {
                target,
                constructor_type_arguments: 0,
                type_arguments: type_arguments.to_vec(),
                arguments,
                origin: None,
            },
        )
    }

    /// `return` without a value returns `kotlin.Unit`'s object.
    fn unit_value(&mut self) -> BodyExprId {
        self.body.push(
            Ty::Unit,
            BodyKind::GetObject(crate::types::TypeName::from("kotlin/Unit")),
        )
    }

    fn builtin(&self, operator: BuiltinOperator) -> Option<CallTarget> {
        self.scope
            .builtins
            .signature(operator)
            .cloned()
            .map(CallTarget::Public)
    }

    fn supported(&self, ty: Ty) -> bool {
        supported_type(ty, self.scope.type_parameters)
    }
}

/// The identity this file publishes for the constructor `target` of its class `class`.
/// The identity of a property of this file's getter, or its setter.
pub(super) fn property_accessor(
    ir: &IrFile,
    exports: &crate::backend::DependencyExportSignatures,
    declarations: &super::inline_ir::DeclarationSignatures,
    property: crate::fir::PropertyId,
    setter: bool,
) -> Option<CallTarget> {
    // A written accessor is the function its body was checked as.
    let written = match ir.local_property_layouts.get(&property)? {
        crate::ir::IrLocalPropertyLayout::Member {
            getter,
            setter: written_setter,
            ..
        }
        | crate::ir::IrLocalPropertyLayout::TopLevelStorage {
            getter,
            setter: written_setter,
            ..
        } => {
            if setter {
                *written_setter
            } else {
                *getter
            }
        }
        _ => return None,
    };
    let identity = match written {
        // An abstract getter has no body to export: the property's published identity is its own.
        Some(function) if !setter && ir.functions[function as usize].body.is_none() => {
            exports.property_declaration(property)?
        }
        Some(function) => exports.callable(function)?,
        None => {
            let operation = if setter {
                crate::backend::ExportedPropertyAccessor::Setter(property)
            } else {
                crate::backend::ExportedPropertyAccessor::Getter(property)
            };
            match exports
                .property_accessors()
                .iter()
                .find(|(exported, _)| *exported == operation)
            {
                Some((_, identity)) => identity,
                // A private property's accessor is declared by this file and exported by none.
                None => {
                    return declarations
                        .private_accessor(operation)
                        .map(|signature| CallTarget::Accessor(signature.clone()));
                }
            }
        }
    };
    match &identity.declaration {
        KlibDeclarationSignature::Accessor(signature) => {
            Some(CallTarget::Accessor(signature.clone()))
        }
        _ => None,
    }
}

pub(super) fn constructor_target(
    scope: &BodyScope<'_>,
    class: crate::types::TypeName,
    target: crate::ir::IrConstructorTarget,
) -> Option<CallTarget> {
    let class = scope.ir.class_id_by_name(class)?;
    let secondary = match target.ordinal {
        0 => None,
        ordinal => Some(usize::try_from(ordinal - 1).ok()?),
    };
    let wanted = crate::backend::ExportedConstructor { class, secondary };
    let exports = scope.exports;
    let (_, identity) = exports
        .constructors()
        .iter()
        .chain(exports.constructor_declarations())
        .find(|(constructor, _)| *constructor == wanted)?;
    match &identity.declaration {
        KlibDeclarationSignature::Public(signature) => Some(CallTarget::Public(signature.clone())),
        _ => None,
    }
}

fn call(target: CallTarget, arguments: Vec<BodyExprId>, origin: Option<&'static str>) -> BodyKind {
    BodyKind::Call {
        target,
        type_arguments: Vec::new(),
        arguments,
        origin,
    }
}

fn relation_origin(op: IrBinOp) -> &'static str {
    match op {
        IrBinOp::Lt => "LT",
        IrBinOp::Le => "LTEQ",
        IrBinOp::Gt => "GT",
        _ => "GTEQ",
    }
}

/// Whether a dependency callable declares type parameters, whose arguments a call of it passes.
fn generic(fact: &crate::backend::BackendCallableFact) -> bool {
    fact.generic_sig
        .as_ref()
        .is_some_and(|signature| !signature.formals.is_empty())
}

/// The KLIB identity a dependency callable's provider published for it.
fn call_target(fact: &crate::backend::BackendCallableFact) -> Option<CallTarget> {
    match &fact.dependency_callable.as_ref()?.declaration {
        KlibDeclarationSignature::Public(signature) => Some(CallTarget::Public(signature.clone())),
        KlibDeclarationSignature::Accessor(signature) => {
            Some(CallTarget::Accessor(signature.clone()))
        }
        KlibDeclarationSignature::FileLocal { .. } => None,
    }
}

/// The builtin scalar class's operator member `name` (`kotlin/Int.plus(kotlin.Int)`), which a
/// primitive operation of common IR realizes. Its identity is signed by the same mangler that
/// signs every library declaration.
fn member_signature(receiver: Ty, name: &str, parameter: Option<Ty>) -> Option<CallTarget> {
    if !receiver.is_numeric_or_char() || parameter.is_some_and(|ty| !ty.is_numeric_or_char()) {
        return None;
    }
    let class = receiver.obj_internal()?;
    if !class.package_matches("kotlin") {
        return None;
    }
    let package = ["kotlin".to_owned()];
    let classes = [ClassScope {
        name: class.segment_ref(),
        type_parameters: Vec::new(),
        expect: false,
    }];
    // Boundary conversion: the mangler signs the metadata class id.
    let parameter = match parameter {
        Some(ty) => Some(KotlinType::class(ty.obj_internal()?.render())),
        None => None,
    };
    let signature = callable_signature(
        DeclarationContainer::<KotlinType> {
            package: &package,
            classes: &classes,
            native_interop_library: false,
        },
        &CallableShape {
            name,
            contexts: Vec::new(),
            receiver: None,
            params: parameter.iter().collect(),
            vararg: None,
            type_parameters: Vec::new(),
            expect: false,
            placement: Placement::Ordinary,
        },
    )
    .ok()?;
    Some(CallTarget::Public(signature))
}

/// `kotlin.String.plus(Any?)`, the member a `String` addition calls.
fn nullable_any() -> KotlinType {
    KotlinType::Class {
        internal: "kotlin/Any".to_owned(),
        args: Vec::new(),
        nullable: true,
        shape: Default::default(),
    }
}

/// The public `kotlin` declaration `name`: the member of `class`, or a top-level extension of
/// `receiver`, over `params`.
fn kotlin_callable(
    class: Option<&str>,
    name: &str,
    receiver: Option<&KotlinType>,
    params: Vec<&KotlinType>,
) -> Option<CallTarget> {
    let package = ["kotlin".to_owned()];
    let classes = class
        .map(|class| ClassScope {
            name: crate::types::TypeName::from(class).segment_ref(),
            type_parameters: Vec::new(),
            expect: false,
        })
        .into_iter()
        .collect::<Vec<_>>();
    let signature = callable_signature(
        DeclarationContainer::<KotlinType> {
            package: &package,
            classes: &classes,
            native_interop_library: false,
        },
        &CallableShape {
            name,
            contexts: Vec::new(),
            receiver,
            params,
            vararg: None,
            type_parameters: Vec::new(),
            expect: false,
            placement: Placement::Ordinary,
        },
    )
    .ok()?;
    Some(CallTarget::Public(signature))
}

/// The public member `name` of the class declared at `classes` in `package`, over `params`: the
/// identity of a call dispatched on that class, whose own or inherited declaration it is.
fn member_callable(
    package: &[String],
    classes: &[String],
    name: &str,
    params: Vec<&KotlinType>,
) -> Option<CallTarget> {
    let classes = classes
        .iter()
        .map(|class| ClassScope {
            name: class.as_str(),
            type_parameters: Vec::new(),
            expect: false,
        })
        .collect::<Vec<_>>();
    let signature = callable_signature(
        DeclarationContainer::<KotlinType> {
            package,
            classes: &classes,
            native_interop_library: false,
        },
        &CallableShape {
            name,
            contexts: Vec::new(),
            receiver: None,
            params,
            vararg: None,
            type_parameters: Vec::new(),
            expect: false,
            placement: Placement::Ordinary,
        },
    )
    .ok()?;
    Some(CallTarget::Public(signature))
}

/// `kotlin.String.plus(Any?)`.
fn string_plus() -> Option<CallTarget> {
    kotlin_callable(Some("kotlin/String"), "plus", None, vec![&nullable_any()])
}

/// `kotlin.plus`, the `String?` extension `plus(Any?)`.
fn nullable_string_plus() -> Option<CallTarget> {
    let receiver = KotlinType::Class {
        internal: "kotlin/String".to_owned(),
        args: Vec::new(),
        nullable: true,
        shape: Default::default(),
    };
    kotlin_callable(None, "plus", Some(&receiver), vec![&nullable_any()])
}

/// `kotlin.toString`, the `Any?` extension.
fn nullable_any_to_string() -> Option<CallTarget> {
    kotlin_callable(None, "toString", Some(&nullable_any()), Vec::new())
}

fn constant_type(constant: &IrConst) -> Option<Ty> {
    Some(match constant {
        IrConst::Null => Ty::nullable(Ty::Nothing),
        IrConst::Boolean(_) => Ty::Boolean,
        IrConst::Byte(_) => Ty::Byte,
        IrConst::Short(_) => Ty::Short,
        IrConst::Float(_) => Ty::Float,
        IrConst::Int(_) => Ty::Int,
        IrConst::Long(_) => Ty::Long,
        IrConst::Double(_) => Ty::Double,
        IrConst::Char(_) => Ty::Char,
        // A string with a lone surrogate has no UTF-8 spelling in the string table.
        IrConst::String(value) if value.as_str().is_some() => Ty::String,
        _ => return None,
    })
}

/// Whether the type tables can write `ty`.
pub(super) fn supported_type(ty: Ty, parameters: &[IrTypeParameter]) -> bool {
    match ty.kind() {
        TyKind::Unit | TyKind::Nothing | TyKind::BOOLEAN => true,
        TyKind::Obj(_, arguments) => arguments.iter().all(|argument| match argument.kind() {
            TyKind::InProjection(inner)
            | TyKind::OutProjection(inner)
            | TyKind::StarProjection(inner) => supported_type(inner, parameters),
            _ => supported_type(*argument, parameters),
        }),
        TyKind::Nullable(inner) => supported_type(inner, parameters),
        TyKind::InProjection(_)
        | TyKind::OutProjection(_)
        | TyKind::StarProjection(_)
        | TyKind::RawProjection(_) => false,
        // A parameter is named by its identity: the bound an occurrence carries may be written
        // to a different depth than the declaration's (`T : Comparable<T>`).
        TyKind::TyParam(name, _) => parameters
            .iter()
            .any(|parameter| parameter.semantic_name == name.as_str()),
        TyKind::Fun(_) => {
            function_type_class(ty).is_some_and(|class| supported_type(class, parameters))
        }
        TyKind::Null
        | TyKind::Error
        | TyKind::Pending
        | TyKind::Var(..)
        | TyKind::DefinitelyNotNull(_)
        | TyKind::PlatformNullable(_)
        | TyKind::MutabilityFlexible(_)
        | TyKind::Captured(..)
        | TyKind::Intersection(_) => false,
    }
}

/// The value of an expression block that has no statement: the block adds nothing to it.
fn sole_value(ir: &crate::ir::IrFile, expression: crate::ir::ExprId) -> crate::ir::ExprId {
    match ir.expr(expression) {
        IrExpr::Block {
            stmts,
            value: Some(value),
        } if stmts.is_empty() => *value,
        _ => expression,
    }
}
