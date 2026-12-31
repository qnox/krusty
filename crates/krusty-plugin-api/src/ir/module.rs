//! A module's own declarations as kotlinc's IR spells them, which the host builds in the session for
//! IR plugins to run over, and reads back from the module they leave. Offsets are UTF-16 code-unit offsets into the file's text, as kotlinc's
//! are; every element carries the offsets kotlinc gives the same source.

use super::identity::{CallableIdentity, ClassName, TypeIdentity};

/// Every source file of the module, in the order kotlinc reads them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleIr {
    pub files: Vec<FileIr>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileIr {
    /// The file's path as kotlinc names it, which plugins read the file's text through.
    pub path: String,
    /// Dot-separated; empty for the root package.
    pub package: String,
    /// The file's whole text as kotlinc reads it, with every line break a `\n`. Its line starts and
    /// offsets are measured in it.
    pub text: String,
    pub functions: Vec<FunctionIr>,
    pub properties: Vec<PropertyIr>,
    pub classes: Vec<ClassIr>,
}

/// UTF-16 offsets into the file's text, start inclusive and end exclusive, as kotlinc's IR keeps
/// them: an element a plugin made without a source position has [`Span::UNDEFINED`] or
/// [`Span::SYNTHETIC`] offsets instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: i32,
    pub end: i32,
}

impl Span {
    /// kotlinc's `UNDEFINED_OFFSET`, which an element without a source position has.
    pub const UNDEFINED_OFFSET: i32 = -1;
    /// kotlinc's `SYNTHETIC_OFFSET`, which an element the compiler synthesized for its file has.
    pub const SYNTHETIC_OFFSET: i32 = -2;
    pub const UNDEFINED: Span = Span {
        start: Self::UNDEFINED_OFFSET,
        end: Self::UNDEFINED_OFFSET,
    };
    pub const SYNTHETIC: Span = Span {
        start: Self::SYNTHETIC_OFFSET,
        end: Self::SYNTHETIC_OFFSET,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visibility {
    Public,
    Internal,
    Private,
    Protected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClassKind {
    Class,
    Interface,
    Object,
    /// An interface declared with the Kotlin functional interface modifier.
    FunInterface,
}

impl ClassKind {
    pub fn is_interface(self) -> bool {
        matches!(self, Self::Interface | Self::FunInterface)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modality {
    Final,
    Open,
    Abstract,
}

/// A class, object, or interface declaration, top-level or nested in another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassIr {
    pub span: Span,
    /// The simple name.
    pub name: String,
    /// The index, among the file's classes, of the class this one is declared in. A file's classes
    /// are in pre-order, so it is lower than this class's own.
    pub outer: Option<u32>,
    /// Whether this is its enclosing class's companion object.
    pub companion: bool,
    pub kind: ClassKind,
    pub visibility: Visibility,
    pub modality: Modality,
    pub super_types: Vec<TypeIdentity>,
    /// In source order.
    pub annotations: Vec<AnnotationIr>,
    /// The primary constructor, which a class or an object has whether or not it declares one.
    pub constructor: Option<ConstructorIr>,
    /// In source order.
    pub secondary_constructors: Vec<SecondaryConstructorIr>,
    /// The `init` blocks, in source order.
    pub initializers: Vec<InitializerIr>,
    pub functions: Vec<FunctionIr>,
    pub properties: Vec<PropertyIr>,
}

/// An annotation of a declaration: its class and the arguments it wrote, by parameter name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnnotationIr {
    pub class: ClassName,
    pub arguments: Vec<AnnotationArgumentIr>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnnotationArgumentIr {
    pub name: String,
    pub value: AnnotationValueIr,
}

/// An annotation argument, or an element of an array one, with the offsets of its expression.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnnotationValueIr {
    pub span: Span,
    pub kind: AnnotationValueKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AnnotationValueKind {
    Constant(Constant),
    /// A class literal, `T::class`, with the class type it names.
    Class(TypeIdentity),
    EnumEntry {
        class: ClassName,
        entry: String,
    },
    Annotation(AnnotationIr),
    /// An array or vararg argument. The annotation's parameter says the element type.
    Array(Vec<AnnotationValueIr>),
}

/// A secondary constructor. Its body starts with the constructor call it delegates to; one that
/// delegates to the superclass runs the class's initializers next. Both read its parameters by
/// `ValueId`, after the class's `this` at slot 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecondaryConstructorIr {
    pub constructor: ConstructorIr,
    pub body: BodyIr,
}

/// An `init` block. It runs among the class's property initializers in source order, and reads the
/// class's `this` at slot 0, then the primary constructor's parameters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InitializerIr {
    /// From `init` to the closing brace.
    pub span: Span,
    pub body: BodyIr,
}

/// A write to the backing field of the `property`th property of the `file`th file, or of its
/// `class`th class, as a `val`'s initialization in an `init` block or a constructor is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldWriteIr {
    pub file: u32,
    pub class: Option<u32>,
    pub property: u32,
    /// The instance whose field it is, for a class's property.
    pub receiver: Option<ExpressionIr>,
    pub value: ExpressionIr,
    /// Whether the write names the field's class as its super qualifier, as kotlinc's does in a
    /// secondary constructor.
    pub qualified: bool,
}

/// A primary constructor: it calls `Any`'s and runs the class's initializers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConstructorIr {
    pub span: Span,
    pub visibility: Visibility,
    pub parameters: Vec<ParameterIr>,
    /// In source order.
    pub annotations: Vec<AnnotationIr>,
}

/// A `val` or `var` with a backing field and the default accessors over it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PropertyIr {
    pub span: Span,
    /// The declaration without its initializer, which kotlinc gives the default accessors.
    pub accessors: Span,
    pub name: String,
    pub visibility: Visibility,
    pub modality: Modality,
    pub mutable: bool,
    /// A `const val`.
    pub constant: bool,
    pub ty: TypeIdentity,
    /// The backing field's initializer. `None` for an abstract property, which has no field, and
    /// for one an `init` block or a constructor assigns.
    pub initializer: Option<ExpressionIr>,
    /// The annotations on the property, its backing field, its getter and its setter, each in
    /// source order.
    pub annotations: Vec<AnnotationIr>,
    pub field_annotations: Vec<AnnotationIr>,
    pub getter_annotations: Vec<AnnotationIr>,
    pub setter_annotations: Vec<AnnotationIr>,
}

/// A top-level function with a body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionIr {
    pub span: Span,
    pub name: String,
    pub visibility: Visibility,
    pub modality: Modality,
    pub is_operator: bool,
    pub is_infix: bool,
    /// For a function a plugin's FIR generator declared: the token the host named its declaration
    /// key by, which IR extensions find the function with. The host reads it back unchanged.
    pub generated_by: Option<String>,
    pub parameters: Vec<ParameterIr>,
    pub return_type: TypeIdentity,
    /// In source order.
    pub annotations: Vec<AnnotationIr>,
    /// `None` for an abstract function, and for a generated one an IR extension has yet to fill.
    pub body: Option<BodyIr>,
}

/// A regular value parameter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParameterIr {
    pub span: Span,
    pub name: String,
    pub ty: TypeIdentity,
    /// In source order.
    pub annotations: Vec<AnnotationIr>,
    /// The expression a call that omits the argument evaluates. It reads the parameters before this
    /// one by the [`ValueId`]s the body does.
    pub default: Option<ExpressionIr>,
}

/// A block body: what kotlinc builds for an expression body too, its expression returned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BodyIr {
    pub span: Span,
    pub statements: Vec<StatementIr>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StatementIr {
    Variable(VariableIr),
    Expression(ExpressionIr),
}

/// A local `val` or `var`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VariableIr {
    pub span: Span,
    pub name: String,
    pub ty: TypeIdentity,
    pub mutable: bool,
    /// A variable the compiler introduced, `IrDeclarationOrigin.IR_TEMPORARY_VARIABLE`.
    pub temporary: bool,
    pub initializer: Option<ExpressionIr>,
}

/// A value a function's body reads or writes: its parameters by index, then its variables in the
/// order they are declared, numbered on from its last parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ValueId(pub u32);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpressionIr {
    pub span: Span,
    pub kind: ExpressionKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExpressionKind {
    Constant(Constant),
    GetValue(ValueId),
    /// Implicit value read (`IrGetValue` with `IrStatementOrigin.IMPLICIT_ARGUMENT`), e.g. an implicit `<this>` dispatch receiver.
    GetImplicitArgument(ValueId),
    /// A primary constructor's parameter as the initializer of the property it declares.
    GetInitializerParameter(ValueId),
    /// The variable's value as an increment, decrement or augmented assignment reads it.
    GetUpdatedValue(ValueId, UpdateOrigin),
    /// An assignment, `value = to`. `origin` is the update that wrote it, `None` for a plain one.
    SetValue {
        value: ValueId,
        to: Box<ExpressionIr>,
        origin: Option<UpdateOrigin>,
    },
    /// Returns from the function whose body it is in.
    Return(Box<ExpressionIr>),
    Call(Box<CallIr>),
    Block(Box<BlockIr>),
    StringConcatenation(Vec<ExpressionIr>),
    FunctionExpression(Box<FunctionExpressionIr>),
    When(Box<WhenIr>),
    Throw(Box<ExpressionIr>),
    Try(Box<TryIr>),
    /// singleton instance read (`IrGetObjectValue`), e.g. `Foo` for `object Foo`.
    GetObject(ClassName),
    /// `is`, `!is`, `as`, `as?`, or the cast a smart cast inserts (`IrTypeOperatorCall`).
    TypeOperator(Box<TypeOperatorIr>),
    /// The `this(...)` or `super(...)` call that starts a secondary constructor.
    DelegatingConstructorCall(Box<CallIr>),
    /// Where a constructor that calls the superclass's runs the class's initializers.
    InstanceInitializerCall,
    /// A write to the backing field of one of the module's own properties.
    SetField(Box<FieldWriteIr>),
    /// A read of an enum's entry.
    GetEnumValue {
        class: ClassName,
        entry: String,
    },
    Loop(Box<LoopIr>),
    /// Leaves the loop this many enclosing loops out, the innermost being `0`.
    Break(u32),
    /// Starts the next iteration of the loop this many enclosing loops out.
    Continue(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypeOperator {
    InstanceOf,
    NotInstanceOf,
    Cast,
    SafeCast,
    ImplicitCast,
    ImplicitNotNull,
    ImplicitCoercionToUnit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeOperatorIr {
    pub operator: TypeOperator,
    /// The type tested for or cast to.
    pub type_operand: TypeIdentity,
    /// What the whole expression is.
    pub ty: TypeIdentity,
    pub argument: ExpressionIr,
}

/// Which construct a block stands for, as kotlinc's IR records it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockOrigin {
    None,
    /// A `when` with its subject's variable.
    When,
    /// An increment or decrement of a local variable.
    Update(UpdateOrigin),
}

/// The `++`, `--` or augmented assignment an element is part of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateOrigin {
    PrefixIncrement,
    PrefixDecrement,
    PostfixIncrement,
    PostfixDecrement,
    PlusAssign,
    MinusAssign,
    TimesAssign,
    DivideAssign,
    RemainderAssign,
}

/// A `while` or `do`-`while` loop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoopIr {
    /// Whether the condition follows the body, as in `do`-`while`.
    pub post_test: bool,
    /// The label the source wrote.
    pub label: Option<String>,
    pub condition: ExpressionIr,
    pub body: LoopBodyIr,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoopBodyIr {
    /// No body was written.
    Empty,
    /// A body written without braces.
    Expression(ExpressionIr),
    /// A braced body. A `do`-`while`'s condition sees what these statements declare.
    Braced {
        span: Span,
        statements: Vec<StatementIr>,
    },
}

/// A lexical block of statements whose final expression (when not `Unit`) produces the block value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockIr {
    pub ty: TypeIdentity,
    pub origin: BlockOrigin,
    pub statements: Vec<StatementIr>,
}

/// A local lambda expression (`FUN_EXPR` with `IrStatementOrigin.LAMBDA`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionExpressionIr {
    pub ty: TypeIdentity,
    pub function_span: Span,
    pub parameters: Vec<ParameterIr>,
    pub return_type: TypeIdentity,
    pub body: BodyIr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhenOrigin {
    None,
    If,
    When,
    AndAnd,
    OrOr,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WhenIr {
    pub ty: TypeIdentity,
    pub origin: WhenOrigin,
    pub branches: Vec<BranchIr>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchIr {
    pub span: Span,
    pub condition: ExpressionIr,
    pub result: ExpressionIr,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TryIr {
    pub ty: TypeIdentity,
    pub try_result: Box<ExpressionIr>,
    pub catches: Vec<CatchIr>,
    pub finally: Option<Box<ExpressionIr>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatchIr {
    pub span: Span,
    pub parameter: VariableIr,
    pub result: ExpressionIr,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Constant {
    Boolean(bool),
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    /// IEEE-754 binary32 bit pattern.
    FloatBits(u32),
    /// IEEE-754 binary64 bit pattern.
    DoubleBits(u64),
    /// UTF-16 code unit, preserving lone surrogates.
    Char(u16),
    UByte(u8),
    UShort(u16),
    UInt(u32),
    ULong(u64),
    String(String),
    Null(TypeIdentity),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallOrigin {
    None,
    Eqeq,
    Excleq,
    Eqeqeq,
    Excleqeq,
    Lt,
    Lteq,
    Gt,
    Gteq,
    GetProperty,
    Plus,
    Minus,
    Mul,
    Div,
    Perc,
    /// The `contains` call `x in c` selected.
    In,
    /// The `contains` call `x !in c` selected, and the `not` over it.
    NotIn,
    /// The `rangeTo` call `a..b` selected.
    Range,
    /// The `rangeUntil` call `a..<b` selected.
    RangeUntil,
    /// The operator call an increment, decrement or augmented assignment selected.
    Update(UpdateOrigin),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallIr {
    pub callee: Callee,
    pub origin: CallOrigin,
    /// The call's type, its callee's return type with the call's type arguments in it.
    pub ty: TypeIdentity,
    pub type_arguments: Vec<TypeIdentity>,
    /// One per parameter of the callee, in kotlinc's order (dispatch receiver, context parameters,
    /// extension receiver, regular parameters); `None` where the callee's default applies.
    pub arguments: Vec<Option<ExpressionIr>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Callee {
    /// The module's own function: the `function`th of the `file`th file.
    Module { file: u32, function: u32 },
    /// A member function of the module's own class: the `function`th method of the `class`th
    /// top-level class of the `file`th file.
    ModuleMember {
        file: u32,
        class: u32,
        function: u32,
        /// The file and class of the receiver when its class inherits the member: kotlinc's IR
        /// calls that class's fake override.
        inherited_by: Option<(u32, u32)>,
    },
    /// The getter or setter of the module's own property: the `property`th of the `file`th file,
    /// or of its `class`th top-level class.
    ModuleAccessor {
        file: u32,
        class: Option<u32>,
        property: u32,
        setter: bool,
        /// The file and class of the receiver when its class inherits the property: kotlinc's IR
        /// calls that class's fake override.
        inherited_by: Option<(u32, u32)>,
    },
    /// A constructor of the `class`th top-level class of the `file`th file: its primary one, or
    /// its `secondary`th secondary one.
    ModuleConstructor {
        file: u32,
        class: u32,
        secondary: Option<u32>,
    },
    /// A function on the session's classpath.
    External(Box<CallableIdentity>),
}
