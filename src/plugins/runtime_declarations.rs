//! The runtime declarations a native plugin's generated code calls.
//!
//! A plugin names each one by its declaration: the package or classifier that declares it, its
//! name, and its parameter and result types. At the frontend/backend handoff the compilation's
//! symbol source answers that query like any other, the declared signature selects exactly one
//! candidate, and the selected identity is frozen with the file's other dependency declarations.
//! Generated code then calls the identity, and the target realizes the call as it realizes every
//! checked call to a dependency: no owner, physical name or descriptor crosses the boundary.

use crate::ir::ExternalCallableId;
use crate::ir::{Callee, DeclarationId, ExprId, IrFile, SourceFileId};
use crate::types::{ClassifierDeclarationKind, ResolvedAnnotation, Ty, TypeName};

/// A runtime function a plugin's generated code calls.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeFunction {
    pub declaration: RuntimeDeclaration,
    pub name: &'static str,
    /// The declared value parameters, without the dispatch receiver.
    pub params: Vec<Ty>,
    pub ret: Ty,
    /// The parameters the plugin's own transform appends to the declaration when it compiles it,
    /// which every call passes after the declared ones: Compose's `$composer` and `$changed` for a
    /// composable runtime function. The target checks them against the compiled declaration.
    pub appended: Vec<Ty>,
}

/// Where a [`RuntimeFunction`] is declared.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RuntimeDeclaration {
    /// A top-level function of this package.
    Package(TypeName),
    /// A top-level extension function of this package. Its receiver is the first of the declared
    /// parameters.
    PackageExtension(TypeName),
    /// The getter of a top-level extension property of this package; the requirement's name is the
    /// property's and its one declared parameter is the receiver.
    PackageExtensionGetter(TypeName),
    /// A member function this classifier declares.
    Member(TypeName),
    /// The getter of a member property this classifier declares; the requirement's name is the
    /// property's, it takes no parameters and returns the property's type.
    MemberGetter(TypeName),
    /// A static function this classifier declares (a Java `static` method).
    Static(TypeName),
    /// A constructor this classifier declares. The requirement's name is [`CONSTRUCTOR_NAME`] and
    /// its result is the constructed classifier's type.
    Constructor(TypeName),
}

/// The name a [`RuntimeDeclaration::Constructor`] requirement carries.
pub const CONSTRUCTOR_NAME: &str = "<init>";

/// A runtime function a plugin declares it may call: where it is declared, its name and its exact
/// signature. A plugin lists these before the file is checked, so resolution can select each one
/// among the provider's declarations once and the handoff only looks the selection up.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RuntimeRequirement {
    pub declaration: RuntimeDeclaration,
    pub name: &'static str,
    pub params: Vec<Ty>,
    pub ret: Ty,
}

/// Every top-level function a package declares under one name, which a plugin asks for when which
/// overload it calls depends on the call it rewrites.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RuntimeOverloads {
    pub package: TypeName,
    pub name: String,
}

/// One overload of a [`RuntimeOverloads`] function, declared by a dependency or by the compiled
/// module itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeOverload {
    pub declaration: OverloadDeclaration,
    /// Its declared parameters.
    pub params: Vec<Ty>,
    pub inline: bool,
}

/// The identity of a [`RuntimeOverload`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverloadDeclaration {
    Dependency(ExternalCallableId),
    Module {
        declaration: DeclarationId,
        /// The one source that sees a private function.
        private_to: Option<SourceFileId>,
    },
}

/// The requirements a plugin's binding code asks for, recorded by running that code against a
/// runtime that answers every request. A plugin declares its requirements this way so the list can
/// never drift from the functions its binding selects.
pub fn record_requirements(
    bind: impl FnOnce(&mut dyn PluginRuntime) -> Result<(), String>,
) -> Vec<RuntimeRequirement> {
    struct Recording(Vec<RuntimeRequirement>);

    impl PluginRuntime for Recording {
        fn function(&mut self, function: &RuntimeFunction) -> Result<BoundRuntimeFunction, String> {
            self.0.push(function.requirement());
            Ok(BoundRuntimeFunction {
                target: ExternalCallableId::from_raw(0),
                type_parameters: Vec::new(),
                params: function.params.clone(),
                ret: function.ret,
                extension_receiver_position: None,
            })
        }

        fn classifier(&self, _classifier: TypeName) -> Option<PluginClassifier> {
            None
        }

        fn appended_parameters(&mut self, _target: ExternalCallableId, _appended: Vec<Ty>) {}

        fn overloads(&self, _package: TypeName, _name: &str) -> Vec<RuntimeOverload> {
            Vec::new()
        }

        fn call_overload(
            &mut self,
            _ir: &mut IrFile,
            _callee: &mut Callee,
            _overload: &RuntimeOverload,
        ) -> Result<(), &'static str> {
            unreachable!("no overload is offered here")
        }

        fn lambda(
            &mut self,
            _ir: &mut IrFile,
            _lambda: PluginLambda,
        ) -> Result<(ExprId, u32), &'static str> {
            unreachable!("no plugin lambda is written here")
        }
    }

    let mut recording = Recording(Vec::new());
    bind(&mut recording).expect("a recording runtime answers every request");
    recording.0
}

/// One [`RuntimeFunction`] the compilation selected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoundRuntimeFunction {
    pub target: ExternalCallableId,
    /// The selected declaration's type parameters, in its declared order. When non-empty, `params`
    /// and `ret` are the declaration's own signature over them; the type arguments of a call are
    /// bound to them by position.
    pub type_parameters: Vec<crate::types::TyParamName>,
    pub params: Vec<Ty>,
    pub ret: Ty,
    /// The position in `params` of the extension receiver, for a selected top-level extension
    /// function. A call of one passes its receiver at that position, so the call records it.
    pub extension_receiver_position: Option<u32>,
}

/// The handoff's selection of the runtime declarations one file's plugins call.
pub trait PluginRuntime {
    /// Select `function` among the declarations the compilation sees, or say why none is selected.
    fn function(&mut self, function: &RuntimeFunction) -> Result<BoundRuntimeFunction, String>;

    /// The declaration of `classifier` the compilation sees, as its provider normalized it. A plugin
    /// detects the runtime version it generates code for by whether a runtime classifier exists.
    fn classifier(&self, classifier: TypeName) -> Option<PluginClassifier>;

    /// Record that the plugin's own transform appended `appended` to the dependency declaration
    /// `target` when its library was compiled, so the calls the plugin rewrote pass them after the
    /// declared arguments. The target checks them against the compiled declaration.
    fn appended_parameters(&mut self, target: ExternalCallableId, appended: Vec<Ty>);

    /// The overloads of a function an enabled plugin asked for with [`RuntimeOverloads`] that a
    /// call in this file may name.
    fn overloads(&self, package: TypeName, name: &str) -> Vec<RuntimeOverload>;

    /// Make `callee`, a call of one of the function's overloads, call `overload`.
    fn call_overload(
        &mut self,
        ir: &mut IrFile,
        callee: &mut Callee,
        overload: &RuntimeOverload,
    ) -> Result<(), &'static str>;

    /// The lambda expression over `lambda`, carrying the facts a source literal carries, and its
    /// implementation function.
    fn lambda(
        &mut self,
        ir: &mut IrFile,
        lambda: PluginLambda,
    ) -> Result<(ExprId, u32), &'static str>;
}

/// A lambda literal a plugin's transform writes at a call.
pub struct PluginLambda {
    /// The call the lambda is written at; it takes the call's source position.
    pub at: ExprId,
    /// The name of the function whose body the call is in.
    pub enclosing: String,
    /// The class that function is a member of, when it is one.
    pub owner: Option<crate::ir::ClassId>,
    /// The locals the body reads, with their types and names. The body reads them as its values
    /// `0..captures.len()`.
    pub captures: Vec<(u32, Ty, String)>,
    pub body: ExprId,
    pub result: Ty,
    /// An invocation of a lambda literal inside `body` that is expanded where it stands, as
    /// Kotlin expands a literal invoked where it is written.
    pub expand: Option<ExprId>,
    /// The captures that pass a shared cell of a reassigned local, by their index in `captures`,
    /// with the type of the value the cell holds.
    pub shared: Vec<(u32, Ty)>,
}

/// The facts a plugin reads about a classifier the file does not declare, normalized at the
/// provider boundary from source, Kotlin metadata or a Java class file alike.
#[derive(Clone, Debug)]
pub struct PluginClassifier {
    pub kind: ClassifierDeclarationKind,
    /// A Kotlin declaration, including a Kotlin builtin its provider realizes by a platform class
    /// (`kotlin/collections/List`); `false` for a Java classifier.
    pub is_kotlin: bool,
    /// Neither `open`, `abstract` nor `sealed`.
    pub is_final: bool,
    /// A value class's declaration: its underlying type over its own type parameters.
    pub value_class: Option<crate::types::DeclaredValueClass>,
    /// Declared by another file of the current compilation module.
    pub in_module: bool,
    /// An `inner` class, which captures an instance of its outer class.
    pub is_inner: bool,
    /// How many type parameters the classifier itself declares.
    pub type_parameters: usize,
    /// Its direct supertypes.
    pub supertypes: Vec<TypeName>,
    /// The annotations applied to it, with their arguments.
    pub annotations: Vec<ResolvedAnnotation>,
    /// The classifier its static `CREATOR` field is declared as, for a source class that declares
    /// one: a `@JvmField` property named `CREATOR` of its companion.
    pub creator_field_type: Option<TypeName>,
}

impl RuntimeFunction {
    /// The requirement a plugin declares for this function.
    pub fn requirement(&self) -> RuntimeRequirement {
        RuntimeRequirement {
            declaration: self.declaration,
            name: self.name,
            params: self.params.clone(),
            ret: self.ret,
        }
    }

    /// `owner.name(Parameter, …): Result`, for a diagnostic.
    pub fn described(&self) -> String {
        let owner = match self.declaration {
            RuntimeDeclaration::Package(package)
            | RuntimeDeclaration::PackageExtension(package)
            | RuntimeDeclaration::PackageExtensionGetter(package) => package,
            RuntimeDeclaration::Member(owner)
            | RuntimeDeclaration::MemberGetter(owner)
            | RuntimeDeclaration::Static(owner)
            | RuntimeDeclaration::Constructor(owner) => owner,
        };
        let params = self
            .params
            .iter()
            .map(|param| param.source_name())
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "{}.{}({params}): {}",
            owner.render().replace('/', "."),
            self.name,
            self.ret.source_name()
        )
    }
}
