//! What krusty resolved about its source declarations, as a plugin's FIR status transformers read
//! it: each class by identity, kind, declared visibility and modality, annotation classes, direct
//! supertypes and declared members and constructors, and each top-level callable. A plugin sees
//! only these declarations and no source text.

use crate::ir::{ClassName, TypeIdentity};
use crate::ModuleIrRefusal;

/// A plugin whose FIR status transformers the frontend asks, once per module, before it publishes
/// its declaration headers. Like [`crate::ModuleIrPlugin`], the compiler holds one only through
/// this trait.
pub trait DeclarationStatusPlugin: std::fmt::Debug + Send + Sync {
    fn statuses(&self, module: &ModuleHeaders) -> Result<ModuleStatuses, ModuleIrRefusal>;
}

/// Plugins whose FIR extensions answer questions the frontend asks while it checks bodies. Like
/// [`crate::ModuleIrPlugin`], the compiler holds one only through this trait.
pub trait FirQueryPlugin: std::fmt::Debug + Send + Sync {
    /// Records the module's declarations, once, before any question about them.
    fn sources(&self, module: &ModuleHeaders) -> Result<(), ModuleIrRefusal>;

    /// The function type kinds the plugins register. A function type written with a kind's
    /// annotation is a type of that kind.
    fn function_type_kinds(&self) -> Result<Vec<FunctionTypeKind>, ModuleIrRefusal>;

    /// Whether a SAM conversion transformer makes the first parameter of the abstract function of
    /// the functional interface `converted` the converted lambda's receiver.
    fn sam_takes_receiver(&self, converted: &ClassName) -> Result<bool, ModuleIrRefusal>;

    /// Whether an assignment alterer makes `target = value`, where `target` is a variable of the
    /// class `target`, the call `assign` on it. `writable` tells a `var` from a `val`; an
    /// alteration of a `var` is not applied, so it is refused.
    fn alters_assignment(
        &self,
        target: &ClassName,
        writable: bool,
    ) -> Result<bool, ModuleIrRefusal>;
}

/// A function type kind a plugin registers, as kotlinc's `FirFunctionTypeKind` declares it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionTypeKind {
    /// The annotation that makes a function type one of this kind.
    pub annotation: ClassName,
    /// The kind's classifiers without their arity: `FooFunction` of `FooFunction0`.
    pub classifier_prefix: ClassName,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClassKind {
    Class,
    Interface,
    Object,
    Enum,
    Annotation,
    /// An object expression, or an enum entry's body. A transformer is asked about its members and
    /// not about the object itself.
    AnonymousObject,
}

/// An annotation a declaration states, with the arguments written on it, by parameter name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnnotationHeader {
    pub class: ClassName,
    pub arguments: Vec<(String, AnnotationValue)>,
}

impl AnnotationHeader {
    /// An annotation written without arguments.
    pub fn bare(class: ClassName) -> Self {
        Self {
            class,
            arguments: Vec::new(),
        }
    }
}

/// A constant annotation argument.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AnnotationValue {
    Boolean(bool),
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    UByte(u8),
    UShort(u16),
    UInt(u32),
    ULong(u64),
    /// The value's bits, so that every `NaN` stays what it was.
    Float(u32),
    Double(u64),
    /// A UTF-16 code unit.
    Char(u16),
    /// UTF-16 code units: a Kotlin string may hold an unpaired surrogate.
    String(Vec<u16>),
    Enum {
        class: ClassName,
        entry: String,
    },
    /// `class::class`, inside `array_dimensions` levels of `Array`.
    Class {
        class: ClassName,
        array_dimensions: u32,
    },
    Annotation(AnnotationHeader),
    Array(Vec<AnnotationValue>),
}

/// A declaration's modality. `None` where a declaration states none and kotlinc's default applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modality {
    Final,
    Open,
    Abstract,
    Sealed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visibility {
    Public,
    Internal,
    Protected,
    Private,
    /// A class declared in a body.
    Local,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberKind {
    Function,
    Val,
    Var,
    /// A constructor's `name` is not read.
    PrimaryConstructor,
    SecondaryConstructor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variance {
    Invariant,
    In,
    Out,
}

/// A type parameter of a class or callable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeParameterHeader {
    pub name: String,
    pub variance: Variance,
    pub reified: bool,
    /// The declared upper bounds; none where the source writes none.
    pub bounds: Vec<TypeIdentity>,
}

/// A value or context parameter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParameterHeader {
    pub name: String,
    /// The type as declared: a `vararg` parameter's is its array type.
    pub ty: TypeIdentity,
    pub vararg: bool,
    pub has_default: bool,
    pub annotations: Vec<AnnotationHeader>,
}

/// A declared callable: what a status transformer reads of it, and what it may change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberHeader {
    pub kind: MemberKind,
    pub name: String,
    pub visibility: Visibility,
    pub modality: Option<Modality>,
    /// Whether the declaration is written `override`.
    pub is_override: bool,
    pub modifiers: Modifiers,
    pub annotations: Vec<AnnotationHeader>,
    pub type_parameters: Vec<TypeParameterHeader>,
    pub context_parameters: Vec<ParameterHeader>,
    pub receiver: Option<TypeIdentity>,
    /// The value parameters of a function or constructor.
    pub parameters: Vec<ParameterHeader>,
    /// A function's return type or a property's type, where the declaration has one before
    /// inference: written, or `Unit` for a block body. A constructor's is its class and is not sent.
    pub ty: Option<TypeIdentity>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassHeader {
    /// The identity other headers refer to it by. A class declared in a body has one the compiler
    /// made up, so that two of them never share it.
    pub name: ClassName,
    /// For a class declared in a body, and a class nested in one: the names the source writes,
    /// outermost first. A transformer sees it as kotlinc's local class of that name.
    pub local_name: Option<Vec<String>>,
    pub kind: ClassKind,
    pub visibility: Visibility,
    pub modality: Option<Modality>,
    pub modifiers: Modifiers,
    pub annotations: Vec<AnnotationHeader>,
    /// The class's own type parameters.
    pub type_parameters: Vec<TypeParameterHeader>,
    /// The type parameters of enclosing declarations that an inner or local class captures, as
    /// kotlinc lists them after its own.
    pub captured_type_parameters: Vec<CapturedTypeParameter>,
    pub supertypes: Vec<TypeIdentity>,
    pub members: Vec<MemberHeader>,
}

/// One type parameter an inner or local class captures.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CapturedTypeParameter {
    /// The type parameter at `index` of an enclosing class that was sent.
    Class { owner: ClassName, index: u32 },
    /// An enclosing function's or property's. A type names it as the capturing class's own, at
    /// its position among these counted on from the class's type parameters.
    Callable(TypeParameterHeader),
}

/// A function or property declared directly in a file of `package` (dot-separated).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopLevelHeader {
    pub package: String,
    pub callable: MemberHeader,
}

/// Every declaration of a module that a status transformer is asked about.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModuleHeaders {
    pub classes: Vec<ClassHeader>,
    pub callables: Vec<TopLevelHeader>,
}

/// What the [`ModuleHeaders`] ended with after the plugins' FIR status transformers, each list in
/// the order it was sent. A transformer's change to anything else is refused by the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleStatuses {
    pub classes: Vec<ClassStatus>,
    pub callables: Vec<MemberStatus>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassStatus {
    pub modality: Option<Modality>,
    pub members: Vec<MemberStatus>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemberStatus {
    pub modality: Option<Modality>,
    pub is_override: bool,
}

/// What a generated declaration's status sets besides visibility, modality and `override`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub companion: bool,
    pub inner: bool,
    pub data: bool,
    pub value: bool,
    /// A `fun interface`.
    pub fun_interface: bool,
    pub operator: bool,
    pub infix: bool,
    pub inline: bool,
    pub suspend: bool,
    pub const_val: bool,
    pub lateinit: bool,
}

/// A callable a FIR declaration generator made. Its header's type is always present.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeneratedCallable {
    pub header: MemberHeader,
    /// The class of the plugin's declaration key, which marks what the declaration is generated for.
    pub generated_by: String,
}

/// A classifier a FIR declaration generator made. Its name says what it is nested in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeneratedClass {
    pub name: ClassName,
    pub kind: ClassKind,
    pub visibility: Visibility,
    pub modality: Option<Modality>,
    pub modifiers: Modifiers,
    pub annotations: Vec<AnnotationHeader>,
    pub type_parameters: Vec<TypeParameterHeader>,
    pub captured_type_parameters: Vec<CapturedTypeParameter>,
    pub supertypes: Vec<TypeIdentity>,
    pub members: Vec<GeneratedCallable>,
    /// As [`GeneratedCallable::generated_by`].
    pub generated_by: String,
}

/// A callable generated into a class krusty sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeneratedMember {
    pub owner: ClassName,
    pub callable: GeneratedCallable,
}

/// A generated top-level callable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeneratedTopLevel {
    pub package: String,
    pub callable: GeneratedCallable,
}

/// Everything the FIR declaration generators added to a module.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GeneratedDeclarations {
    /// An outer class comes before those nested in it.
    pub classes: Vec<GeneratedClass>,
    pub members: Vec<GeneratedMember>,
    pub callables: Vec<GeneratedTopLevel>,
}
