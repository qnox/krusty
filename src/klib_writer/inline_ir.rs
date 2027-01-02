//! Standards-compatible KLIB IR for declaration-owned inline templates.
//!
//! Kotlin 2.4 owns the declaration body under `default/ir/` and a separate prepared copy under
//! `default/ir_inlinable_functions/`. Both components use the declaration's public
//! `IdSignature` as their table key. The prepared copy is private and its declaration symbol is
//! scoped by the component's synthetic file in 2.4, and file-local in 2.5. This module writes both components for the exact
//! common-IR shape Krusty can currently serialize completely: `return value is/!is T` in an inline
//! function with a reified own type parameter.

use super::body_encoding::BodyEncoder;
use super::body_tree::{BodyScope, CallTarget, FunctionBody, ModuleFunctions};
use super::ir_tables::{
    declaration_table, entry_table, lattice, per_files, symbol, IrTables, FUNCTION_SYMBOL,
    RECEIVER_PARAMETER_SYMBOL, TYPE_PARAMETER_SYMBOL, VALUE_PARAMETER_SYMBOL,
};
use crate::fx_hash::HashMap;
use crate::ir::{FunId, IrExpr, IrFile, IrGeneratedParameterRole, IrParameterRole, IrTypeOp};
use crate::klib_lowering::ir_builtins::IrBuiltinOperators;
use crate::kotlin_version::KotlinVersion;
use crate::metadata::id_signature::KlibPublicIdSignature;
use crate::metadata::protobuf::Pb;
use crate::types::{Ty, TyKind, TypeName, TypeVariance};

const MAIN_PREFIX: &str = "default/ir/";
const PREPARED_PREFIX: &str = "default/ir_inlinable_functions/";

/// Exact metadata identities of declarations written into the KLIB fragment, including an
/// `@InlineOnly` template that deliberately has no standalone target realization.
#[derive(Default)]
pub(super) struct DeclarationSignatures {
    functions: HashMap<FunId, (CallTarget, Option<Ty>)>,
    /// The identity of each inline function's prepared copy, signed from the copy's own shape.
    prepared: HashMap<FunId, KlibPublicIdSignature>,
    /// The functions a compiler plugin rewrote, whose entry here is signed from the physical
    /// parameters the plugin left on them rather than from their metadata.
    physical: std::collections::HashSet<FunId>,
    /// The metadata names of each class's enclosing classes, outermost first and itself last.
    class_scopes: HashMap<crate::types::TypeName, Vec<String>>,
    /// The default accessors of the private member properties this file declares. No other
    /// module names them, so they are not exported, but the file's own IR declares and calls them.
    private_accessors: Vec<(
        crate::backend::ExportedPropertyAccessor,
        crate::metadata::id_signature::KlibAccessorIdSignature,
    )>,
}

impl DeclarationSignatures {
    pub(super) fn record(
        &mut self,
        function: FunId,
        signature: KlibPublicIdSignature,
        member_receiver: Option<Ty>,
    ) {
        self.record_target(function, CallTarget::Public(signature), member_receiver);
    }

    pub(super) fn record_file_private(
        &mut self,
        function: FunId,
        signature: KlibPublicIdSignature,
    ) {
        self.record_target(function, CallTarget::FilePrivate(signature), None);
    }

    fn record_target(&mut self, function: FunId, target: CallTarget, member_receiver: Option<Ty>) {
        let previous = self.functions.insert(function, (target, member_receiver));
        assert!(
            previous.is_none(),
            "one function has one KLIB declaration identity"
        );
    }

    /// Sign `function`, already recorded from its metadata, by `signature` instead: the identity
    /// of the physical declaration a compiler plugin rewrote it into.
    pub(super) fn realize_physical(&mut self, function: FunId, signature: KlibPublicIdSignature) {
        let (target, _) = self
            .functions
            .get_mut(&function)
            .expect("a rewritten function was declared by metadata");
        *target = match target {
            CallTarget::FilePrivate(_) => CallTarget::FilePrivate(signature),
            _ => CallTarget::Public(signature),
        };
        self.physical.insert(function);
    }

    pub(super) fn record_class_scope(&mut self, class: crate::types::TypeName, names: Vec<String>) {
        self.class_scopes.insert(class, names);
    }

    /// The metadata names of `class`'s enclosing classes, outermost first and itself last.
    pub(super) fn class_scope_names(&self, class: crate::types::TypeName) -> Option<&[String]> {
        self.class_scopes.get(&class).map(Vec::as_slice)
    }

    /// Whether `function`'s entry is signed from its physical parameters.
    pub(super) fn is_physical(&self, function: FunId) -> bool {
        self.physical.contains(&function)
    }

    pub(super) fn get(&self, function: FunId) -> Option<&(CallTarget, Option<Ty>)> {
        self.functions.get(&function)
    }

    pub(super) fn functions(&self) -> impl Iterator<Item = FunId> + '_ {
        self.functions.keys().copied()
    }

    pub(super) fn record_prepared(&mut self, function: FunId, signature: KlibPublicIdSignature) {
        let previous = self.prepared.insert(function, signature);
        assert!(
            previous.is_none(),
            "one inline function has one prepared copy"
        );
    }

    pub(super) fn record_private_accessor(
        &mut self,
        accessor: crate::backend::ExportedPropertyAccessor,
        signature: crate::metadata::id_signature::KlibAccessorIdSignature,
    ) {
        assert!(
            self.private_accessor(accessor).is_none(),
            "one private accessor has one KLIB declaration identity"
        );
        self.private_accessors.push((accessor, signature));
    }

    /// The identity of a private member property's default accessor this file declares.
    pub(super) fn private_accessor(
        &self,
        accessor: crate::backend::ExportedPropertyAccessor,
    ) -> Option<&crate::metadata::id_signature::KlibAccessorIdSignature> {
        self.private_accessors
            .iter()
            .find(|(recorded, _)| *recorded == accessor)
            .map(|(_, signature)| signature)
    }

    /// The identity of `function`'s prepared copy, when its shape is one that is signed.
    pub(super) fn prepared(&self, function: FunId) -> Option<&KlibPublicIdSignature> {
        self.prepared.get(&function)
    }
}

#[derive(Clone)]
pub(super) struct PreparedFunction {
    pub(super) signature: CallTarget,
    pub(super) name: String,
    /// `DEFINED`, or `DEFAULT_PROPERTY_ACCESSOR` for an accessor the compiler supplies.
    pub(super) origin: &'static str,
    pub(super) file_name: String,
    pub(super) flags: u64,
    pub(super) inline_only: bool,
    /// The prepared copy an `inline` declaration also owns.
    pub(super) prepared: Option<Box<PreparedCopy>>,
    pub(super) dispatch_receiver: Option<Ty>,
    pub(super) parameters: Vec<PreparedParameter>,
    pub(super) context_count: usize,
    pub(super) extension_parameter: Option<usize>,
    pub(super) result: Ty,
    pub(super) type_parameters: Vec<PreparedTypeParameter>,
    /// The members of the direct supertypes this member overrides.
    pub(super) overridden: Vec<CallTarget>,
    /// The declaration's place among its file's declarations, shared with classes.
    pub(super) source_order: Option<u32>,
    /// The applications of annotations the declaration states, in order.
    pub(super) annotations: Vec<super::annotation_ir::PreparedAnnotation>,
    /// `None` for an abstract member.
    pub(super) body: Option<FunctionBody>,
}

impl PreparedFunction {
    /// Whether the function's body links to the module's other files.
    pub(super) fn links(&self, module: &ModuleFunctions) -> bool {
        self.body.as_ref().is_none_or(|body| body.links(module))
            && super::annotation_ir::all_link(&self.annotations, module)
            && self
                .parameters
                .iter()
                .all(|parameter| super::annotation_ir::all_link(&parameter.annotations, module))
    }
}

/// What a prepared inline copy writes differently from its declaration.
#[derive(Clone)]
pub(super) struct PreparedCopy {
    /// The copy's own identity, beneath its file in the copy's composite symbol.
    pub(super) signature: KlibPublicIdSignature,
    /// The non-reified type parameters the copy erases, by name, each with its bound.
    pub(super) erasures: Vec<(String, Ty)>,
}

/// What a value parameter's declaration states beside its name and type.
struct ParameterFacts<'a> {
    origin: &'static str,
    default: Option<u32>,
    annotations: &'a [super::annotation_ir::PreparedAnnotation],
    inline_modifier: crate::types::InlineParameterModifier,
    assignable: bool,
}

#[derive(Clone)]
pub(super) struct PreparedParameter {
    pub(super) name: String,
    /// The declaration origin kotlinc records for the parameter.
    pub(super) origin: &'static str,
    pub(super) ty: Ty,
    /// The value a call that omits the argument passes.
    pub(super) default: Option<ParameterDefault>,
    /// The element type of a `vararg` parameter, whose own type is its array type.
    pub(super) vararg_element: Option<Ty>,
    /// The `crossinline`/`noinline` modifier the parameter's declaration states.
    pub(super) inline_modifier: crate::types::InlineParameterModifier,
    /// The body assigns the parameter, which a source parameter never is but a rewritten body
    /// may do to a parameter a compiler plugin appended.
    pub(super) assignable: bool,
    /// The applications of annotations the parameter's declaration states.
    pub(super) annotations: Vec<super::annotation_ir::PreparedAnnotation>,
}

impl PreparedTypeParameter {
    /// The declaration `parameter` writes.
    pub(super) fn of(parameter: &crate::ir::IrTypeParameter) -> Self {
        Self {
            name: parameter.name.clone(),
            ty: parameter.ty(),
            // Kotlin IR declares an unbounded type parameter's implicit `Any?` bound.
            bounds: if parameter.bounds.is_empty() {
                vec![parameter.upper_bound()]
            } else {
                parameter.bounds.iter().map(|(bound, _)| *bound).collect()
            },
            variance: parameter.variance,
            reified: parameter.reified,
        }
    }
}

/// A parameter's default value, evaluated with the parameters before it in scope.
#[derive(Clone)]
pub(super) enum ParameterDefault {
    /// `null`, which kotlinc writes as a constant of `Nothing?` whatever the parameter's type.
    Null,
    Expression(FunctionBody, super::body_tree::BodyExprId),
}

impl ParameterDefault {
    /// The default `default` of a declaration whose body translates in `scope`, or `None` when
    /// a node is not translated yet.
    pub(super) fn of(scope: &BodyScope<'_>, default: crate::ir::ExprId) -> Option<Self> {
        if is_null_default(scope.ir, default) {
            return Some(Self::Null);
        }
        let (body, value) = super::body_tree::expression_body(scope, default)?;
        Some(Self::Expression(body, value))
    }

    /// The default `default` of an annotation class's element.
    pub(super) fn of_annotation_element(
        scope: &BodyScope<'_>,
        default: crate::ir::ExprId,
    ) -> Option<Self> {
        if is_null_default(scope.ir, default) {
            return Some(Self::Null);
        }
        let (body, value) = super::body_tree::annotation_default_body(scope, default)?;
        Some(Self::Expression(body, value))
    }
}

#[derive(Clone)]
pub(super) struct PreparedTypeParameter {
    name: String,
    pub(super) ty: Ty,
    bounds: Vec<Ty>,
    variance: TypeVariance,
    reified: bool,
}

/// The facts a body names its callees by, beside the file it belongs to.
pub(super) struct BodyFacts<'a> {
    pub(super) classifiers: &'a dyn crate::backend::BackendClassifierSource,
    pub(super) callables: &'a crate::backend::CheckedBackendCallables,
    pub(super) builtins: &'a IrBuiltinOperators,
    pub(super) exports: &'a crate::backend::DependencyExportSignatures,
    /// The source file to use for same-file expansions when the first inlining phase runs.
    pub(super) inline_file: Option<&'a str>,
    pub(super) dependency_inline_bodies:
        Option<&'a super::dependency_inline_bodies::DependencyInlineBodies<'a>>,
}

/// The compiler built-in operators bodies call, signed once per process.
pub(super) fn builtin_operators() -> &'static IrBuiltinOperators {
    static BUILTINS: std::sync::OnceLock<IrBuiltinOperators> = std::sync::OnceLock::new();
    BUILTINS.get_or_init(IrBuiltinOperators::new)
}

/// Serialize every exact supported inline template from one checked file.
///
/// Unsupported inline bodies remain metadata-only. The returned functions are later combined into
/// matching ordinary and prepared-inline components. Ordinary functions whose body the body
/// writer translates are serialized as well, as kotlinc does.
pub(super) fn collect(
    ir: &IrFile,
    file_name: &str,
    declarations: &DeclarationSignatures,
    facts: &BodyFacts<'_>,
) -> Vec<PreparedFunction> {
    let mut functions = Vec::new();
    let mut ids = ir
        .public_inline_functions
        .iter()
        .copied()
        .collect::<Vec<_>>();
    ids.sort_unstable();
    for function in ids {
        let Some(prepared) =
            prepared_function(ir, file_name, declarations, facts, function, true, &[])
        else {
            continue;
        };
        functions.push(prepared);
    }
    for package_function in &ir.package_functions {
        let function = package_function.function;
        if package_function.inline
            && !matches!(
                declarations.get(function),
                Some((CallTarget::FilePrivate(_), _))
            )
        {
            continue;
        }
        if let Some(prepared) =
            prepared_function(ir, file_name, declarations, facts, function, false, &[])
        {
            functions.push(prepared);
        }
    }
    functions
}

/// Match recorded inline-parameter modifiers to `identities`: non-inline functions record none
/// (every non-receiver parameter is plain), while a non-empty modifier list must name one entry
/// for every declared non-extension-receiver parameter without padding. A parameter a compiler
/// plugin appended (Compose's `$composer` and `$changed`) is no declared one: it is plain.
fn parameter_inline_modifiers(
    identities: &[crate::ir::IrParameterIdentity],
    declared_modifiers: &[crate::types::InlineParameterModifier],
) -> Option<Vec<crate::types::InlineParameterModifier>> {
    let non_receiver_count = identities
        .iter()
        .filter(|identity| {
            identity.role != IrParameterRole::ExtensionReceiver && !is_plugin_appended(identity)
        })
        .count();
    if !declared_modifiers.is_empty() && declared_modifiers.len() != non_receiver_count {
        return None;
    }
    let mut declared = declared_modifiers.iter().copied();
    let mut modifiers = Vec::with_capacity(identities.len());
    for identity in identities {
        let modifier = if identity.role == IrParameterRole::ExtensionReceiver
            || is_plugin_appended(identity)
            || declared_modifiers.is_empty()
        {
            crate::types::InlineParameterModifier::None
        } else {
            declared.next()?
        };
        modifiers.push(modifier);
    }
    Some(modifiers)
}

/// Whether `identity` is a value parameter a compiler plugin appended to the declared ones.
fn is_plugin_appended(identity: &crate::ir::IrParameterIdentity) -> bool {
    identity.provenance == crate::ir::IrParameterProvenance::CompilerGenerated
}

pub(super) fn prepared_function(
    ir: &IrFile,
    file_name: &str,
    declarations: &DeclarationSignatures,
    facts: &BodyFacts<'_>,
    function: FunId,
    inline: bool,
    enclosing: &[crate::ir::IrTypeParameter],
) -> Option<PreparedFunction> {
    let (signature, dispatch_receiver) = declarations.get(function)?;
    // A function a plugin gave physical parameters is declared by the identity those parameters
    // give it; any other entry would name a declaration the IR does not have.
    if ir.plugin_extended_signatures.contains(&function) != declarations.is_physical(function) {
        return None;
    }
    let declaration = ir.functions.get(function as usize)?;
    let declared_modifiers = ir.declared_inline_modifiers(function);
    let overridden = overridden_members(ir, declarations, facts, function, *dispatch_receiver)?;
    // Only a generic function records a generic signature; any other function's signature is
    // exactly its declaration's physical parameters and result.
    let own_signature;
    let generic = match ir.signatures.get(&function) {
        Some(generic) => generic,
        None => {
            own_signature = crate::ir::IrGenericSig {
                type_params: Vec::new(),
                params: declaration.params.clone(),
                ret: Some(declaration.ret),
                supers: Vec::new(),
            };
            &own_signature
        }
    };
    // The type parameters in scope: the enclosing class's, then the function's own.
    let own_parameters = generic
        .type_params
        .iter()
        .filter(|parameter| !parameter.captured_from_enclosing)
        .cloned()
        .collect::<Vec<_>>();
    let scope_parameters = enclosing
        .iter()
        .chain(&own_parameters)
        .cloned()
        .collect::<Vec<_>>();
    // An inline function also owns a prepared copy, signed from the copy's own shape.
    let mut prepared = if inline {
        // A member of a generic class takes no prepared copy: its class parameters are not remapped
        // into the synthetic root, and its body is written inside its class. That is decided from
        // the declaration; every other inline function must have its copy.
        if dispatch_receiver.is_some() && !enclosing.is_empty() {
            None
        } else {
            let signature = declarations.prepared(function)?;
            Some(Box::new(PreparedCopy {
                signature: signature.clone(),
                erasures: super::prepared_inline::erasures(&generic.type_params)?,
            }))
        }
    } else {
        None
    };
    let identities = ir.function_parameter_identities(function)?;
    if identities.len() != generic.params.len() || generic.params.len() != declaration.params.len()
    {
        return None;
    }
    let vararg = vararg_parameter(ir, function, identities, &generic.params)?;
    let declared = generic
        .params
        .iter()
        .enumerate()
        .map(|(index, &ty)| match vararg {
            Some((at, _)) if at == index => ty.declared_vararg(),
            _ => Some(ty),
        })
        .collect::<Option<Vec<_>>>()?;
    let slots = dispatch_receiver
        .iter()
        .copied()
        .chain(declared.iter().copied())
        .collect::<Vec<_>>();
    let scope = BodyScope {
        ir,
        declarations,
        callables: facts.callables,
        builtins: facts.builtins,
        exports: facts.exports,
        inline_file: facts.inline_file,
        dependency_inline_bodies: facts.dependency_inline_bodies,
        parameters: &slots,
        type_parameters: &scope_parameters,
    };
    // A parameter the body assigns is a local `var` the body starts from the parameter.
    let assigned = declaration
        .body
        .map(|body| super::body_tree::assigned_locals(ir, body))
        .unwrap_or_default();
    let receiver_slots = usize::from(dispatch_receiver.is_some());
    let shadowed = identities
        .iter()
        .enumerate()
        .filter_map(|(index, identity)| {
            let slot = u32::try_from(index + receiver_slots).ok()?;
            assigned
                .contains(&slot)
                .then(|| Some((slot, identity.source_name.clone()?)))
        })
        .collect::<Option<Vec<_>>>()?;
    // A member without a body is abstract; any other function writes its body.
    let body = match declaration.body {
        Some(body) => Some(super::body_tree::function_body_shadowing(
            &scope, body, &shadowed,
        )?),
        None if dispatch_receiver.is_some() && !inline => None,
        None => return None,
    };
    let inline_modifiers = parameter_inline_modifiers(identities, &declared_modifiers)?;
    let parameters = identities
        .iter()
        .zip(&declared)
        .zip(inline_modifiers)
        .enumerate()
        .map(|(index, ((identity, &ty), inline_modifier))| {
            let (name, origin) = match (&identity.source_name, identity.role) {
                (Some(name), _) => (name.clone(), "DEFINED"),
                (None, IrParameterRole::ExtensionReceiver) => ("<this>".to_owned(), "DEFINED"),
                // The mask a compiler plugin's own default handling takes, as kotlinc declares it.
                (None, IrParameterRole::Generated(IrGeneratedParameterRole::DefaultMask)) => {
                    ("$default".to_owned(), "MASK_FOR_DEFAULT_FUNCTION")
                }
                _ => return None,
            };
            let default = match ir
                .declared_param_defaults(function)
                .and_then(|defaults| defaults.get(index))
                .copied()
                .flatten()
            {
                None => None,
                Some(default) => Some(ParameterDefault::of(&scope, default)?),
            };
            let vararg_element = vararg
                .filter(|(at, _)| *at == index)
                .map(|(_, element)| element);
            // Any application is recorded exactly, or the declaration is not written.
            let annotations = match ir.declared_parameters(function).annotations.get(index) {
                Some(annotations) => super::annotation_ir::prepare(annotations, facts)?,
                None => Vec::new(),
            };
            super::body_tree::supported_type(ty, &scope_parameters).then_some(PreparedParameter {
                name,
                origin,
                ty,
                default,
                vararg_element,
                inline_modifier,
                assignable: u32::try_from(index + usize::from(dispatch_receiver.is_some()))
                    .is_ok_and(|slot| assigned.contains(&slot))
                    || ir.declared_assignable_parameters(function).contains(&index),
                annotations,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    // The prepared component moves the body out of its original file. A file-scoped reference
    // needs an accessor before a copy can move there; the ordinary declaration remains valid.
    if prepared.is_some()
        && (body
            .as_ref()
            .is_some_and(FunctionBody::has_file_private_reference)
            || parameters.iter().any(|parameter| {
                matches!(&parameter.default, Some(ParameterDefault::Expression(body, _))
                    if body.has_file_private_reference())
            }))
    {
        prepared = None;
    }
    if ir
        .declared_param_defaults(function)
        .is_some_and(|defaults| defaults.len() != parameters.len())
    {
        return None;
    }
    let result = generic.ret?;
    if !super::body_tree::supported_type(result, &scope_parameters)
        || generic
            .type_params
            .iter()
            .flat_map(|parameter| parameter.bounds.iter().map(|(bound, _)| *bound))
            .any(|bound| !super::body_tree::supported_type(bound, &scope_parameters))
    {
        return None;
    }
    if dispatch_receiver.is_some_and(|ty| !super::body_tree::supported_type(ty, &scope_parameters))
    {
        return None;
    }
    let context_count = ir.declared_parameters(function).context_count;
    let extension_parameter = ir
        .extension_receiver_fns
        .contains(&function)
        .then_some(context_count);
    if context_count + usize::from(extension_parameter.is_some()) > parameters.len() {
        return None;
    }
    let inline_only = ir.inline_only_fns.contains(&function);
    let function_annotations = ir.function_annotations.get(&function);
    let retained_exact_inline_only = function_annotations.is_some_and(|annotations| {
        let applications = annotations.applications().collect::<Vec<_>>();
        matches!(applications.as_slice(), [annotation]
            if annotation.internal.matches("kotlin/internal/InlineOnly")
                && annotation.values.is_empty())
    });
    let annotations = if inline_only && retained_exact_inline_only {
        // `inline_only_fns` is the checked resolved annotation fact; its marker is written
        // beside the flags.
        Vec::new()
    } else {
        // Any other application is recorded exactly, or the declaration is not written.
        match function_annotations {
            Some(annotations) => super::annotation_ir::prepare(annotations, facts)?,
            None => Vec::new(),
        }
    };
    let suspend = u64::from(ir.suspend_funs.contains(&function))
        << crate::metadata::function_flags::IS_SUSPEND.trailing_zeros();
    let flags = crate::metadata::declaration_flags::function_flags(ir, function, declaration)
        | u64::from(inline_only)
        | suspend;
    Some(PreparedFunction {
        signature: signature.clone(),
        name: ir.facts(function).source_name.as_ref()?.clone(),
        origin: "DEFINED",
        file_name: file_name.to_owned(),
        flags,
        inline_only,
        prepared,
        dispatch_receiver: *dispatch_receiver,
        parameters,
        context_count,
        extension_parameter,
        result,
        type_parameters: own_parameters
            .iter()
            .map(PreparedTypeParameter::of)
            .collect(),
        overridden,
        source_order: ir.facts(function).source_order.as_ref().copied(),
        annotations,
        body,
    })
}

/// The members of `function`'s owner's direct supertypes that it overrides, by the identities
/// kotlinc records. A top-level function overrides nothing. `None` when an overridden member has
/// no identity this writer can name: the list a member records must be exact.
fn overridden_members(
    ir: &IrFile,
    declarations: &DeclarationSignatures,
    facts: &BodyFacts<'_>,
    function: FunId,
    dispatch_receiver: Option<Ty>,
) -> Option<Vec<CallTarget>> {
    let edges = ir
        .function_overrides
        .values()
        .flatten()
        .filter(|edge| ir.edge_implements(edge, function))
        .collect::<Vec<_>>();
    if edges.is_empty() {
        return Some(Vec::new());
    }
    let owner = dispatch_receiver?.obj_internal()?;
    let class = &ir.classes[ir.class_id_by_name(owner)? as usize];
    let mut overridden = Vec::new();
    for edge in edges {
        if edge.implementation_function.is_some() {
            return None;
        }
        let signature = match edge.overridden {
            crate::fir::ResolvedFunctionOverrideTarget::Module(callable) => {
                let overridden = *ir.checked_callable_functions.get(&callable)?;
                let (CallTarget::Public(signature), Some(_)) = declarations.get(overridden)? else {
                    return None;
                };
                signature.clone()
            }
            crate::fir::ResolvedFunctionOverrideTarget::External(callable) => match &facts
                .callables
                .callable(callable)?
                .dependency_callable
                .as_ref()?
                .declaration
            {
                crate::libraries::KlibDeclarationSignature::Public(signature) => signature.clone(),
                _ => return None,
            },
        };
        for named in inherited_names(ir, facts, class, edge.overridden_owner)? {
            let named = CallTarget::Public(match named {
                None => signature.clone(),
                Some(supertype) => signature.as_member_of(supertype)?,
            });
            if !overridden.contains(&named) {
                overridden.push(named);
            }
        }
    }
    Some(overridden)
}

/// How each direct supertype of `class` that reaches `owner` names a member `owner` declares:
/// `None` for `owner` itself, or the class signature of a supertype that only inherits it, under
/// whose paths kotlinc names the inherited (fake-override) member with the declaration's member
/// id. `None` overall when such a path crosses a class this writer cannot name.
pub(super) fn inherited_names<'f>(
    ir: &IrFile,
    facts: &BodyFacts<'f>,
    class: &crate::ir::IrClass,
    owner: TypeName,
) -> Option<Vec<Option<&'f KlibPublicIdSignature>>> {
    let mut names = Vec::new();
    for supertype in std::iter::once(class.superclass).chain(class.interfaces.iter()) {
        if supertype == owner {
            names.push(None);
        } else if inherits(ir, supertype, owner)? {
            let inheriting = ir.class_id_by_name(supertype)?;
            if !ir.classes[inheriting as usize].type_params.is_empty() {
                return None;
            }
            names.push(Some(&facts.exports.classifier(inheriting)?.signature));
        }
    }
    Some(names)
}

/// Whether the module class `class` inherits from `ancestor` through a proper supertype, or
/// `None` when the path would cross a class of another module this writer cannot walk.
fn inherits(ir: &IrFile, class: TypeName, ancestor: TypeName) -> Option<bool> {
    let Some(id) = ir.class_id_by_name(class) else {
        // A class of another module cannot inherit this module's classes, and `kotlin.Any` has
        // no supertypes; any other dependency class is not walked here.
        let unrelated = class.matches("kotlin/Any") || ir.class_id_by_name(ancestor).is_some();
        return unrelated.then_some(false);
    };
    let declaration = &ir.classes[id as usize];
    for supertype in std::iter::once(declaration.superclass).chain(declaration.interfaces.iter()) {
        if supertype == ancestor || inherits(ir, supertype, ancestor)? {
            return Some(true);
        }
    }
    Some(false)
}

/// Common lowering preserves the checked conversion from literal `null` to its declared nullable
/// parameter type. Both forms denote the same closed default and no other conversion is admitted.
fn is_null_default(ir: &IrFile, expression: u32) -> bool {
    match ir.expr(expression) {
        IrExpr::Const(crate::ir::IrConst::Null) => true,
        IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } => matches!(ir.expr(*arg), IrExpr::Const(crate::ir::IrConst::Null)),
        _ => false,
    }
}

/// The position among `params` of the function's `vararg` parameter and its element type, or
/// `None` without one; the outer `None` declines a vararg whose element is a projection. A vararg's
/// declared index counts the declared parameters, which the extension receiver is not.
fn vararg_parameter(
    ir: &IrFile,
    function: FunId,
    identities: &[crate::ir::IrParameterIdentity],
    params: &[Ty],
) -> Option<Option<(usize, Ty)>> {
    let Some(vararg) = ir.declared_parameters(function).vararg else {
        return Some(None);
    };
    let position = identities
        .iter()
        .enumerate()
        .filter(|(_, identity)| identity.role != IrParameterRole::ExtensionReceiver)
        .nth(vararg.index)?
        .0;
    let element = params.get(position)?.array_elem()?;
    let element = match element.kind() {
        TyKind::OutProjection(inner) => inner,
        TyKind::InProjection(_) | TyKind::StarProjection(_) => return None,
        _ => element,
    };
    Some(Some((position, element)))
}

#[derive(Clone, Copy)]
pub(super) enum Component {
    Main,
    LegacyPrepared,
    Prepared,
}

impl Component {
    fn prefix(self) -> &'static str {
        match self {
            Self::Main => MAIN_PREFIX,
            Self::LegacyPrepared | Self::Prepared => PREPARED_PREFIX,
        }
    }
}

/// Stable provenance for the prepared component's synthetic `IrFile`. Each prepared declaration
/// keeps its real source file in its function wrapper; the aggregate must not pretend that the
/// first declaration's source owns every declaration in the file.
const PREPARED_ROOT_FILE: &str = "<krusty-prepared-inline-ir>";

/// A source file that provides prepared inline copies even if ordinary IR cannot be written.
pub(super) struct PreparedFile {
    pub(super) source_path: String,
    pub(super) file_name: String,
    pub(super) package: Vec<String>,
    pub(super) functions: Vec<PreparedFunction>,
}

/// One source file of a module whose ordinary IR component is written: its name, package and
/// top-level declarations.
pub(super) struct MainFile {
    pub(super) file_name: String,
    pub(super) package: Vec<String>,
    pub(super) functions: Vec<PreparedFunction>,
    pub(super) classes: Vec<super::class_ir::PreparedClass>,
    pub(super) properties: Vec<super::property_ir::PreparedProperty>,
}

impl MainFile {
    /// Whether the file's bodies link to the module's other files.
    pub(super) fn links(&self, module: &ModuleFunctions) -> bool {
        self.functions.iter().all(|function| function.links(module))
            && self.classes.iter().all(|class| class.links(module))
            && self
                .properties
                .iter()
                .all(|property| property.links(module))
    }

    fn is_empty(&self) -> bool {
        self.functions.is_empty() && self.classes.is_empty() && self.properties.is_empty()
    }
}

/// Lay a module out as Kotlin's ordinary and prepared-inline IR components: one ordinary
/// `IrFile` for each of `files`, in the order `files` lists them (the module's files sorted by
/// name, as kotlinc lists them), and the prepared copies of `inline`.
///
/// kotlinc writes an `IrFile` for every source file of the module, a file declaring nothing or
/// only type aliases included, so the ordinary component lists them all once any declares one.
///
/// A call between the module's files is written as the signature `module` holds for it.
pub(super) fn artifacts(
    inline: &[PreparedFile],
    files: &[MainFile],
    module: &std::rc::Rc<ModuleFunctions>,
    release: KotlinVersion,
) -> Vec<(String, Vec<u8>)> {
    let mut artifacts = Vec::new();
    if files.iter().any(|file| !file.is_empty()) {
        let tables = files
            .iter()
            .map(|file| {
                file_tables(
                    &file.functions,
                    (&file.classes, &file.properties),
                    &file.package,
                    (&file.file_name, Component::Main),
                    module,
                    release,
                )
            })
            .collect();
        artifacts.extend(component_entries(tables, Component::Main));
    }
    if release >= KotlinVersion::V2_5_0 {
        let mut prepared_files = inline.iter().collect::<Vec<_>>();
        prepared_files.sort_by(|left, right| left.source_path.cmp(&right.source_path));
        let tables = prepared_files
            .into_iter()
            .filter_map(|file| {
                let functions = file
                    .functions
                    .iter()
                    .filter(|function| function.prepared.is_some())
                    .cloned()
                    .collect::<Vec<_>>();
                (!functions.is_empty()).then(|| {
                    file_tables(
                        &functions,
                        (&[], &[]),
                        &file.package,
                        (&file.file_name, Component::Prepared),
                        module,
                        release,
                    )
                })
            })
            .collect::<Vec<_>>();
        if !tables.is_empty() {
            artifacts.extend(component_entries(tables, Component::Prepared));
        }
    } else {
        let prepared = inline
            .iter()
            .flat_map(|file| &file.functions)
            .filter(|function| function.prepared.is_some())
            .cloned()
            .collect::<Vec<_>>();
        if !prepared.is_empty() {
            let tables = file_tables(
                &prepared,
                (&[], &[]),
                &[],
                (PREPARED_ROOT_FILE, Component::LegacyPrepared),
                module,
                release,
            );
            artifacts.extend(component_entries(vec![tables], Component::LegacyPrepared));
        }
    }
    artifacts
}

/// One top-level declaration of a file's IR.
enum FileDeclaration<'a> {
    Class(&'a super::class_ir::PreparedClass),
    Property(&'a super::property_ir::PreparedProperty),
    Function(&'a PreparedFunction),
}

/// The tables of one `IrFile`, in [`TABLE_NAMES`] order. Each file of a component owns its own
/// tables; a declaration refers only to its own file's entries.
type FileTables = [Vec<u8>; TABLE_NAMES.len()];

const TABLE_NAMES: [&str; 8] = [
    "files.knf",
    "fileEntries.knf",
    "bodies.knb",
    "irDeclarations.knd",
    "types.knt",
    "signatures.knt",
    "strings.knt",
    "debugInfo.knd",
];

fn file_tables(
    functions: &[PreparedFunction],
    (classes, properties): (
        &[super::class_ir::PreparedClass],
        &[super::property_ir::PreparedProperty],
    ),
    package: &[String],
    (file_name, component): (&str, Component),
    module: &std::rc::Rc<ModuleFunctions>,
    release: KotlinVersion,
) -> FileTables {
    let mut writer = FileWriter::default();
    writer.tables.module = std::rc::Rc::clone(module);
    writer.tables.marks_reference_adapter_parameters =
        crate::kotlin_version::ReferenceProfile::of_release(release)
            .has(crate::kotlin_version::Quirk::KlibReferenceAdapterParametersHaveAdapterOrigin);
    if matches!(component, Component::Prepared) {
        writer.tables.prepared_package = Some(writer.tables.package_signature(package));
    }
    // kotlinc lists a file's properties whose backing fields have an initializer first, the
    // file's initialization order, and then its classes and functions in source order. Each
    // property this writer writes is one of those.
    let mut ordered = properties
        .iter()
        .map(|property| {
            (
                (false, property.source_order()),
                FileDeclaration::Property(property),
            )
        })
        .chain(
            classes
                .iter()
                .map(|class| ((true, class.source_order()), FileDeclaration::Class(class))),
        )
        .chain(functions.iter().map(|function| {
            (
                (true, function.source_order.unwrap_or(u32::MAX)),
                FileDeclaration::Function(function),
            )
        }))
        .collect::<Vec<_>>();
    ordered.sort_by_key(|(order, _)| *order);
    let mut declarations = Vec::with_capacity(ordered.len());
    for (_, declaration) in ordered {
        declarations.push(match declaration {
            FileDeclaration::Class(class) => {
                super::class_ir::ClassWriter::new(&mut writer).class(class)
            }
            FileDeclaration::Property(property) => {
                super::property_ir::write_package_property(&mut writer, property)
            }
            FileDeclaration::Function(function) => writer.function(function, component),
        });
    }
    let ids = declarations
        .iter()
        .map(|(signature, _)| u64::from(*signature))
        .collect::<Vec<_>>();
    // The root package is one empty segment.
    let package = if package.is_empty() {
        vec![u64::from(writer.tables.string(""))]
    } else {
        package
            .iter()
            .map(|segment| u64::from(writer.tables.string(segment)))
            .collect::<Vec<_>>()
    };
    let file_entry = writer.tables.file_entry(file_name);
    let mut file = Pb::new();
    file.field_packed_varints(1, &ids);
    file.field_packed_varints(3, &package);
    file.field_varint(7, u64::from(file_entry));
    let strings = writer
        .tables
        .strings
        .iter()
        .map(|value| value.as_bytes().to_vec())
        .collect::<Vec<_>>();
    [
        file.into_bytes(),
        entry_table(&writer.tables.file_entries),
        entry_table(&writer.tables.bodies),
        declaration_table(&declarations),
        entry_table(&writer.tables.types),
        entry_table(&writer.tables.signatures),
        entry_table(&strings),
        entry_table(&[]),
    ]
}

/// A component's entries: each table of its files, in file order.
fn component_entries(files: Vec<FileTables>, component: Component) -> Vec<(String, Vec<u8>)> {
    let mut tables: [Vec<Vec<u8>>; TABLE_NAMES.len()] = Default::default();
    for file in files {
        for (table, bytes) in tables.iter_mut().zip(file) {
            table.push(bytes);
        }
    }
    TABLE_NAMES
        .into_iter()
        .zip(tables)
        .map(|(name, files)| (format!("{}{name}", component.prefix()), per_files(files)))
        .collect()
}

#[derive(Default)]
pub(super) struct FileWriter {
    pub(super) tables: IrTables,
}

impl FileWriter {
    /// The function's `IrDeclaration`, keyed by its signature's table index.
    pub(super) fn function(
        &mut self,
        function: &PreparedFunction,
        component: Component,
    ) -> (u32, Vec<u8>) {
        let (signature, function_wrapper) = self.function_declaration(function, component);
        let mut declaration = Pb::new();
        declaration.field_message(6, &function_wrapper);
        (signature, declaration.canonical().into_bytes())
    }

    /// The function's `IrFunction` message, as a property holds its accessors.
    pub(super) fn function_message(
        &mut self,
        function: &PreparedFunction,
        component: Component,
    ) -> Pb {
        self.function_declaration(function, component).1
    }

    fn function_declaration(
        &mut self,
        function: &PreparedFunction,
        component: Component,
    ) -> (u32, Pb) {
        let declaration_signature = self.tables.target_signature(&function.signature);
        // A prepared copy is its own declaration beneath its file, signed from the copy's shape:
        // every parameter is a regular one, the dispatch receiver `<this>` first, and each
        // non-reified type parameter is written as its bound. Only its table key is the original
        // identity.
        let copy = match component {
            Component::Main => None,
            Component::LegacyPrepared | Component::Prepared => function.prepared.as_deref(),
        };
        let symbol_signature = match (copy, self.tables.prepared_package) {
            (None, _) => declaration_signature,
            (Some(_), Some(package)) => self.tables.file_local_signature(package),
            (Some(copy), None) => {
                let inner = self.tables.public_signature(&copy.signature);
                let file = self.tables.file_signature();
                self.tables.composite_signature(file, inner)
            }
        };
        let erasures = copy.map(|copy| copy.erasures.clone()).unwrap_or_default();
        let outer_erasures = std::mem::replace(&mut self.tables.erasures, erasures);
        let declaration_symbol = symbol(symbol_signature, FUNCTION_SYMBOL);
        let type_parameters = function
            .type_parameters
            .iter()
            .enumerate()
            .map(|(index, parameter)| {
                // The copy's type parameters belong to its own declaration symbol, never the
                // public table key. Kotlin 2.5 numbers them in the file-local signature space.
                let signature = if self.tables.prepared_package.is_some() {
                    self.tables.file_local_signature(symbol_signature)
                } else {
                    self.tables
                        .type_parameter_signature(symbol_signature, index)
                };
                let symbol = symbol(signature, TYPE_PARAMETER_SYMBOL);
                (index, parameter, symbol)
            })
            .collect::<Vec<_>>();
        let parameter_symbols = (0..function.parameters.len()
            + usize::from(function.dispatch_receiver.is_some()))
            .map(|slot| {
                let signature = self.tables.local_signature();
                let logical_slot =
                    slot.checked_sub(usize::from(function.dispatch_receiver.is_some()));
                let receiver = copy.is_none()
                    && (function.dispatch_receiver.is_some_and(|_| slot == 0)
                        || logical_slot.is_some_and(|logical_slot| {
                            function.extension_parameter == Some(logical_slot)
                        }));
                symbol(
                    signature,
                    if receiver {
                        RECEIVER_PARAMETER_SYMBOL
                    } else {
                        VALUE_PARAMETER_SYMBOL
                    },
                )
            })
            .collect::<Vec<_>>();
        let mut base = Pb::new();
        base.field_varint(1, declaration_symbol);
        base.field_varint(2, u64::from(self.tables.string(function.origin)));
        let flags = match component {
            Component::Main => function.flags,
            // A prepared declaration is a private copy even when the metadata and ordinary IR
            // declaration are public. Only its table key projects back to that public identity.
            Component::LegacyPrepared | Component::Prepared => {
                (function.flags & !(0x7 << 1)) | (1 << 1)
            }
        };
        base.field_varint(4, flags);
        if function.inline_only {
            let annotation = self.inline_only_annotation();
            base.repeated_message(5, &annotation);
        }
        for annotation in &function.annotations {
            let encoded = self.annotation(annotation, declaration_symbol);
            base.repeated_message(5, &encoded);
        }

        let result = self.ty(function.result, &type_parameters);
        let mut function_base = Pb::new();
        function_base.field_message(1, &base);
        let name = self.tables.string(&function.name);
        function_base.field_varint(2, lattice(name, result));
        let scope = type_parameters
            .iter()
            .map(|(_, parameter, symbol)| (parameter.ty, *symbol))
            .collect::<Vec<_>>();
        for (_, parameter, parameter_symbol) in &type_parameters {
            let encoded = self.type_parameter(parameter, *parameter_symbol, &scope);
            function_base.repeated_message(3, &encoded);
        }

        let mut physical = 0usize;
        if let Some(dispatch) = function.dispatch_receiver {
            let parameter = self.parameter(
                "<this>",
                dispatch,
                parameter_symbols[physical],
                ParameterFacts {
                    origin: "DEFINED",
                    default: None,
                    annotations: &[],
                    inline_modifier: crate::types::InlineParameterModifier::None,
                    assignable: false,
                },
                &type_parameters,
            );
            if copy.is_some() {
                function_base.repeated_message(6, &parameter);
            } else {
                function_base.field_message(4, &parameter);
            }
            physical += 1;
        }
        for (index, parameter) in function.parameters.iter().enumerate() {
            let default = parameter.default.as_ref().map(|default| {
                self.parameter_default(
                    default,
                    declaration_symbol,
                    &parameter_symbols,
                    &type_parameters,
                )
            });
            let mut encoded = self.parameter(
                &parameter.name,
                parameter.ty,
                parameter_symbols[physical],
                ParameterFacts {
                    origin: parameter.origin,
                    default,
                    annotations: &parameter.annotations,
                    inline_modifier: parameter.inline_modifier,
                    assignable: parameter.assignable,
                },
                &type_parameters,
            );
            if let Some(element) = parameter.vararg_element {
                let element = self.ty(element, &type_parameters);
                encoded.field_varint(3, u64::from(element));
            }
            // A prepared copy declares every parameter a regular one.
            if copy.is_some() {
                function_base.repeated_message(6, &encoded);
            } else if index < function.context_count {
                function_base.repeated_message(9, &encoded);
            } else if function.extension_parameter == Some(index) {
                function_base.field_message(5, &encoded);
            } else {
                function_base.repeated_message(6, &encoded);
            }
            physical += 1;
        }
        if let Some(body) = &function.body {
            let body = self.body(
                body,
                declaration_symbol,
                &parameter_symbols,
                &type_parameters,
            );
            function_base.field_varint(7, u64::from(body));
        }
        let mut function_wrapper = Pb::new();
        function_wrapper.field_message(1, &function_base);
        let overridden = function
            .overridden
            .iter()
            .map(|target| {
                let signature = self.tables.target_signature(target);
                symbol(signature, FUNCTION_SYMBOL)
            })
            .collect::<Vec<_>>();
        function_wrapper.field_packed_varints(2, &overridden);
        if matches!(component, Component::LegacyPrepared | Component::Prepared) {
            let file_entry = self.tables.file_entry(&function.file_name);
            function_wrapper.field_varint(3, u64::from(file_entry));
        }
        self.tables.erasures = outer_erasures;
        (declaration_signature, function_wrapper)
    }

    fn parameter(
        &mut self,
        name: &str,
        ty: Ty,
        symbol: u64,
        declared: ParameterFacts<'_>,
        parameters: &[(usize, &PreparedTypeParameter, u64)],
    ) -> Pb {
        let ParameterFacts {
            origin,
            default,
            annotations,
            inline_modifier,
            assignable,
        } = declared;
        let mut base = Pb::new();
        base.field_varint(1, symbol);
        base.field_varint(2, u64::from(self.tables.string(origin)));
        // IrFlags: IS_CROSSINLINE is bit 2, IS_NOINLINE bit 3 and IS_ASSIGNABLE bit 5, the layout
        // the reader decodes.
        let flags = match inline_modifier {
            crate::types::InlineParameterModifier::None => 0,
            crate::types::InlineParameterModifier::Crossinline => 1 << 2,
            crate::types::InlineParameterModifier::Noinline => 1 << 3,
        } | if assignable { 1 << 5 } else { 0 };
        if flags != 0 {
            base.field_varint(4, flags);
        }
        for annotation in annotations {
            let encoded = self.annotation(annotation, symbol);
            base.repeated_message(5, &encoded);
        }
        let ty = self.ty(ty, parameters);
        let name = self.tables.string(name);
        let mut parameter = Pb::new();
        parameter.field_message(1, &base);
        parameter.field_varint(2, lattice(name, ty));
        if let Some(default) = default {
            parameter.field_varint(4, u64::from(default));
        }
        parameter
    }

    /// The application `annotation` of the declaration `declaration_symbol`.
    pub(super) fn annotation(
        &mut self,
        annotation: &super::annotation_ir::PreparedAnnotation,
        declaration_symbol: u64,
    ) -> Pb {
        BodyEncoder::new(&mut self.tables, declaration_symbol, &[], &[])
            .annotation(&annotation.body, annotation.call)
    }

    fn inline_only_annotation(&mut self) -> Pb {
        self.tables
            .marker_annotation(&["kotlin", "internal"], "InlineOnly")
    }

    /// One exact `null` default. Its expression type is Kotlin's `Nothing?`, not the receiving
    /// parameter type; the checked declaration already owns the implicit conversion.
    /// The expression `default` of a parameter of the declaration `declaration_symbol`, whose
    /// parameters `parameter_symbols` name, written as its `EXPRESSION_BODY`.
    pub(super) fn parameter_default(
        &mut self,
        default: &ParameterDefault,
        declaration_symbol: u64,
        parameter_symbols: &[u64],
        type_parameters: &[(usize, &PreparedTypeParameter, u64)],
    ) -> u32 {
        match default {
            ParameterDefault::Null => self.null_expression(type_parameters),
            ParameterDefault::Expression(body, value) => {
                let scope = type_parameters
                    .iter()
                    .map(|(_, parameter, symbol)| (parameter.ty, *symbol))
                    .collect::<Vec<_>>();
                BodyEncoder::new(
                    &mut self.tables,
                    declaration_symbol,
                    parameter_symbols,
                    &scope,
                )
                .expression_body(body, *value)
            }
        }
    }

    fn null_expression(&mut self, parameters: &[(usize, &PreparedTypeParameter, u64)]) -> u32 {
        let ty = self.ty(Ty::nullable(Ty::Nothing), parameters);
        let mut constant = Pb::new();
        constant.field_varint(1, 0);
        let mut expression = Pb::new();
        expression.field_varint(2, u64::from(ty));
        expression.field_message(5, &constant);
        self.tables.body(expression.canonical().into_bytes())
    }

    fn body(
        &mut self,
        body: &FunctionBody,
        declaration: u64,
        values: &[u64],
        parameters: &[(usize, &PreparedTypeParameter, u64)],
    ) -> u32 {
        let scope = parameters
            .iter()
            .map(|(_, parameter, symbol)| (parameter.ty, *symbol))
            .collect::<Vec<_>>();
        BodyEncoder::new(&mut self.tables, declaration, values, &scope).block_body(body)
    }

    /// The `IrTypeParameter` of `parameter`, whose bounds name the type parameters of `scope`.
    pub(super) fn type_parameter(
        &mut self,
        parameter: &PreparedTypeParameter,
        symbol_value: u64,
        scope: &[(Ty, u64)],
    ) -> Pb {
        let mut declaration = Pb::new();
        declaration.field_varint(1, symbol_value);
        declaration.field_varint(2, u64::from(self.tables.string("DEFINED")));
        let variance = match parameter.variance {
            TypeVariance::In => 0,
            TypeVariance::Out => 1,
            TypeVariance::Invariant => 2,
        };
        declaration.field_varint(4, (variance << 1) | (u64::from(parameter.reified) << 3));
        let mut encoded = Pb::new();
        encoded.field_message(1, &declaration);
        encoded.field_varint(2, u64::from(self.tables.string(&parameter.name)));
        let bounds = parameter
            .bounds
            .iter()
            .map(|bound| u64::from(self.tables.ty(*bound, scope)))
            .collect::<Vec<_>>();
        encoded.field_packed_varints(3, &bounds);
        encoded
    }

    fn ty(&mut self, ty: Ty, parameters: &[(usize, &PreparedTypeParameter, u64)]) -> u32 {
        let scope = parameters
            .iter()
            .map(|(_, parameter, symbol)| (parameter.ty, *symbol))
            .collect::<Vec<_>>();
        self.tables.ty(ty, &scope)
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use super::*;
    use crate::klib_writer::body_tree::{
        BodyExprId, BodyKind, FunctionBody, TypeOperator, ValueRef,
    };
    use crate::metadata::id_signature::{
        callable_signature, CallableShape, DeclarationContainer, Placement, SignatureType,
        TypeParameterShape, TypeView,
    };
    use crate::metadata::klib_ir::tree::{KlibIrBody, KlibIrExprKind, KlibIrNullability};
    use crate::metadata::klib_ir::{
        read_declaration_trees, read_inlinable_declaration_trees,
        read_inlinable_declaration_trees_where, KlibIrSignature,
    };
    use crate::types::TypeName;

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

    fn table_entries(bytes: &[u8]) -> Vec<&[u8]> {
        assert_eq!(u32::from_be_bytes(bytes[0..4].try_into().unwrap()), 1);
        let size = u32::from_be_bytes(bytes[4..8].try_into().unwrap()) as usize;
        assert_eq!(bytes.len(), 8 + size);
        let table = &bytes[8..];
        let count = i32::from_be_bytes(table[0..4].try_into().unwrap())
            .checked_neg()
            .expect("entry-table count is negative") as usize;
        let mut cursor = 4;
        let lengths = (0..count)
            .map(|_| take_varint(table, &mut cursor) as usize)
            .collect::<Vec<_>>();
        let entries = lengths
            .into_iter()
            .map(|length| {
                let start = cursor;
                cursor += length;
                &table[start..cursor]
            })
            .collect::<Vec<_>>();
        assert_eq!(cursor, table.len());
        entries
    }

    fn exact_message_field(bytes: &[u8], field: u64) -> Option<&[u8]> {
        if bytes.is_empty() {
            return None;
        }
        let mut cursor = 0;
        if take_varint(bytes, &mut cursor) != (field << 3) | 2 {
            return None;
        }
        let length = take_varint(bytes, &mut cursor) as usize;
        let end = cursor.checked_add(length)?;
        (end == bytes.len()).then_some(&bytes[cursor..end])
    }

    fn exact_composite_signature(bytes: &[u8]) -> Option<(usize, usize)> {
        let message = exact_message_field(bytes, 5)?;
        let mut cursor = 0;
        if take_varint(message, &mut cursor) != 1 << 3 {
            return None;
        }
        let container = take_varint(message, &mut cursor) as usize;
        if take_varint(message, &mut cursor) != 2 << 3 {
            return None;
        }
        let inner = take_varint(message, &mut cursor) as usize;
        (cursor == message.len()).then_some((container, inner))
    }

    fn is_exact_type_parameter_local(bytes: &[u8], strings: &[&[u8]]) -> bool {
        let Some(message) = exact_message_field(bytes, 6) else {
            return false;
        };
        let mut cursor = 0;
        if take_varint(message, &mut cursor) != (1 << 3) | 2 {
            return false;
        }
        let names_length = take_varint(message, &mut cursor) as usize;
        let names_end = cursor + names_length;
        let name = take_varint(message, &mut cursor) as usize;
        if cursor != names_end || strings.get(name) != Some(&b"<TP>".as_slice()) {
            return false;
        }
        if take_varint(message, &mut cursor) != 2 << 3 {
            return false;
        }
        take_varint(message, &mut cursor) == 0 && cursor == message.len()
    }

    fn exact_owned_type_parameter_signature(
        signatures: &[u8],
        strings: &[u8],
        prepared: bool,
    ) -> (u32, Vec<u8>) {
        let signatures = table_entries(signatures);
        let strings = table_entries(strings);
        let mut matches = signatures
            .iter()
            .enumerate()
            .filter_map(|(slot, signature)| {
                let (owner, inner) = exact_composite_signature(signature)?;
                is_exact_type_parameter_local(signatures.get(inner)?, &strings)
                    .then_some((slot, owner))
            });
        let (slot, owner) = matches.next().expect("one owned <TP> signature");
        assert!(matches.next().is_none(), "exactly one owned <TP> signature");

        let public = if prepared {
            let (file, public) = exact_composite_signature(signatures[owner])
                .expect("prepared function is owned by its file");
            assert_eq!(
                exact_message_field(signatures[file], 7),
                Some(&[][..]),
                "prepared function owner is an exact FileSignature"
            );
            exact_message_field(signatures[public], 1)
                .expect("prepared function has an exact PublicSignature")
        } else {
            exact_message_field(signatures[owner], 1)
                .expect("ordinary function has an exact PublicSignature")
        };
        (
            u32::try_from(slot).expect("signature slot fits u32"),
            public.to_vec(),
        )
    }

    /// Package segments and root file-entry id from the single `IrFile` emitted by this writer.
    fn root_file_identity(files: &[u8], strings: &[u8]) -> (Vec<String>, u64) {
        let bytes = files;
        assert_eq!(u32::from_be_bytes(bytes[0..4].try_into().unwrap()), 1);
        let size = u32::from_be_bytes(bytes[4..8].try_into().unwrap()) as usize;
        assert_eq!(bytes.len(), 8 + size);
        let message = &bytes[8..];
        let mut cursor = 0;
        assert_eq!(take_varint(message, &mut cursor), (1 << 3) | 2);
        let declaration_ids = take_varint(message, &mut cursor) as usize;
        cursor += declaration_ids;
        assert_eq!(take_varint(message, &mut cursor), (3 << 3) | 2);
        let package_size = take_varint(message, &mut cursor) as usize;
        let package_end = cursor + package_size;
        let string_entries = table_entries(strings);
        let package = std::iter::from_fn(|| {
            (cursor < package_end).then(|| {
                let slot = take_varint(message, &mut cursor) as usize;
                String::from_utf8(string_entries[slot].to_vec()).expect("package segment is UTF-8")
            })
        })
        .collect::<Vec<_>>();
        assert_eq!(cursor, package_end);
        assert_eq!(take_varint(message, &mut cursor), 7 << 3);
        let root = take_varint(message, &mut cursor);
        assert_eq!(cursor, message.len());
        (package, root)
    }

    struct FixtureSignatureType;

    impl SignatureType for FixtureSignatureType {
        type ParameterId = u32;

        fn view(&self) -> Result<TypeView<'_, Self>, crate::metadata::id_signature::ManglingError> {
            Ok(TypeView::Class {
                fq_name: Cow::Borrowed("kotlin.Any"),
                arguments: Vec::new(),
                nullable: true,
            })
        }
    }

    fn fixture_in(package: &[&str]) -> (PreparedFunction, KlibPublicIdSignature) {
        let package = package
            .iter()
            .map(|segment| (*segment).to_owned())
            .collect::<Vec<_>>();
        let signature_bound = FixtureSignatureType;
        let signature = callable_signature(
            DeclarationContainer {
                package: &package,
                classes: &[],
                native_interop_library: false,
            },
            &CallableShape {
                name: "probe",
                contexts: Vec::new(),
                receiver: None,
                params: vec![&signature_bound],
                vararg: None,
                type_parameters: vec![TypeParameterShape {
                    id: 0,
                    bounds: vec![&signature_bound],
                }],
                expect: false,
                placement: Placement::Ordinary,
            },
        )
        .expect("fixture has a supported callable identity");
        assert_eq!(signature.member_id(), Some(0x14ab_8f30_859f_59a9));
        let bound = Ty::nullable(Ty::obj("kotlin/Any"));
        let parameter = Ty::ty_param("fixture.T", bound);
        (
            PreparedFunction {
                signature: CallTarget::Public(signature.clone()),
                name: "probe".to_owned(),
                origin: "DEFINED",
                file_name: "Probe.kt".to_owned(),
                flags: 1030,
                inline_only: false,
                prepared: Some(Box::new(PreparedCopy {
                    signature: signature.clone(),
                    erasures: Vec::new(),
                })),
                dispatch_receiver: None,
                parameters: vec![PreparedParameter {
                    origin: "DEFINED",
                    name: "value".to_owned(),
                    ty: Ty::nullable(Ty::obj("kotlin/Any")),
                    default: Some(ParameterDefault::Null),
                    vararg_element: None,
                    inline_modifier: crate::types::InlineParameterModifier::None,
                    assignable: false,
                    annotations: Vec::new(),
                }],
                context_count: 0,
                extension_parameter: None,
                result: Ty::Boolean,
                type_parameters: vec![PreparedTypeParameter {
                    name: "T".to_owned(),
                    ty: parameter,
                    bounds: vec![bound],
                    variance: TypeVariance::Invariant,
                    reified: true,
                }],
                overridden: Vec::new(),
                source_order: None,
                annotations: Vec::new(),
                body: Some(returning(|body| {
                    let argument = body.push(
                        Ty::nullable(Ty::obj("kotlin/Any")),
                        BodyKind::GetValue(ValueRef::Parameter(0)),
                    );
                    body.push(
                        Ty::Boolean,
                        BodyKind::TypeOperator {
                            operator: TypeOperator::InstanceOf,
                            operand: parameter,
                            argument,
                        },
                    )
                })),
            },
            signature,
        )
    }

    /// The fixture function, its body returning a call of `target`.
    fn calling(target: CallTarget) -> PreparedFunction {
        let (mut function, _) = fixture();
        function.prepared = None;
        function.body = Some(returning(|body| {
            body.push(
                Ty::Boolean,
                BodyKind::Call {
                    target,
                    type_arguments: Vec::new(),
                    arguments: Vec::new(),
                    origin: None,
                },
            )
        }));
        function
    }

    /// An annotation application naming a class another file of the module declares links only
    /// once that file publishes the class's signature, wherever the application is stated.
    #[test]
    fn an_annotation_of_a_module_class_links_only_to_a_published_signature() {
        let annotation_class = TypeName::from("fixture/Marker");
        let mut body = FunctionBody::default();
        let call = body.push(
            Ty::obj_args_name(annotation_class, &[]),
            BodyKind::ConstructorCall {
                target: CallTarget::ModuleConstructor {
                    class: annotation_class,
                    parameters: Vec::new(),
                    vararg: None,
                },
                constructor_type_arguments: 0,
                type_arguments: Vec::new(),
                arguments: Vec::new(),
                origin: None,
            },
        );
        let application = crate::klib_writer::annotation_ir::PreparedAnnotation { body, call };
        let (mut on_function, callee) = fixture();
        on_function.annotations = vec![application.clone()];
        let (mut on_parameter, _) = fixture();
        on_parameter.parameters[0].annotations = vec![application];

        let mut module = ModuleFunctions::default();
        assert!(!on_function.links(&module));
        assert!(!on_parameter.links(&module));
        module.insert_class(annotation_class, callee);
        assert!(on_function.links(&module));
        assert!(on_parameter.links(&module));
    }

    /// A call of another file's function links only to the signature that file publishes for
    /// it, declared where the call's receiver says, and is then written as that signature.
    #[test]
    fn a_call_between_a_module_s_files_is_written_as_the_declaring_file_s_signature() {
        let (_, callee) = fixture();
        let function = crate::fir::CallableId::from_raw(7);
        let module_call = calling(CallTarget::Module {
            function,
            receiver: None,
        });
        let mut module = ModuleFunctions::default();
        assert!(!module_call.links(&module));
        module.insert(
            function,
            (callee.clone(), Some(TypeName::from("fixture/Owner"))),
        );
        assert!(!module_call.links(&module));
        module.insert(function, (callee.clone(), None));
        assert!(module_call.links(&module));
        let module = std::rc::Rc::new(module);
        let written = |function: PreparedFunction| {
            let file = MainFile {
                file_name: "Probe.kt".to_owned(),
                package: vec!["fixture".to_owned()],
                functions: vec![function],
                classes: Vec::new(),
                properties: Vec::new(),
            };
            artifacts(&[], &[file], &module, KotlinVersion::V2_4_21)
        };
        assert_eq!(
            written(module_call),
            written(calling(CallTarget::Public(callee)))
        );
    }

    /// A block body that returns `value`.
    fn returning(value: impl FnOnce(&mut FunctionBody) -> BodyExprId) -> FunctionBody {
        let mut body = FunctionBody::default();
        let value = value(&mut body);
        let returned = body.push(Ty::Nothing, BodyKind::Return(value));
        body.statements
            .push(crate::klib_writer::body_tree::BodyStatement::Expression(
                returned,
            ));
        body
    }

    /// The module of one file in `package` declaring `functions`, as the backend lays it out.
    fn module_artifacts(
        functions: &[PreparedFunction],
        package: &[&str],
    ) -> Vec<(String, Vec<u8>)> {
        let file = MainFile {
            file_name: "Probe.kt".to_owned(),
            package: package
                .iter()
                .map(|segment| (*segment).to_owned())
                .collect(),
            functions: functions
                .iter()
                .filter(|function| function.dispatch_receiver.is_none())
                .cloned()
                .collect(),
            classes: Vec::new(),
            properties: Vec::new(),
        };
        let prepared = PreparedFile {
            source_path: file.file_name.clone(),
            file_name: file.file_name.clone(),
            package: file.package.clone(),
            functions: functions.to_vec(),
        };
        artifacts(
            &[prepared],
            &[file],
            &std::rc::Rc::default(),
            KotlinVersion::V2_4_21,
        )
    }

    fn fixture() -> (PreparedFunction, KlibPublicIdSignature) {
        fixture_in(&["fixture"])
    }

    #[test]
    fn root_package_main_file_records_one_empty_segment() {
        let (function, _) = fixture_in(&[]);
        let artifacts = module_artifacts(&[function], &[]);
        let raw_entry = |name: &str| {
            artifacts
                .iter()
                .find(|(entry, _)| entry == name)
                .map(|(_, bytes)| bytes.as_slice())
                .expect("component has requested raw entry")
        };
        assert_eq!(
            root_file_identity(
                raw_entry("default/ir/files.knf"),
                raw_entry("default/ir/strings.knt")
            ),
            (vec![String::new()], 0)
        );
    }

    #[test]
    fn multi_segment_main_file_records_each_package_segment() {
        let (function, _) = fixture_in(&["fixture", "inline"]);
        let artifacts = module_artifacts(&[function], &["fixture", "inline"]);
        let raw_entry = |name: &str| {
            artifacts
                .iter()
                .find(|(entry, _)| entry == name)
                .map(|(_, bytes)| bytes.as_slice())
                .expect("component has requested raw entry")
        };
        assert_eq!(
            root_file_identity(
                raw_entry("default/ir/files.knf"),
                raw_entry("default/ir/strings.knt")
            ),
            (vec!["fixture".to_owned(), "inline".to_owned()], 0)
        );
    }

    #[test]
    fn prepared_inline_component_round_trips_exact_type_test_and_provenance() {
        let (function, signature) = fixture();
        let artifacts = module_artifacts(&[function], &["fixture"]);
        assert_eq!(artifacts.len(), 16);
        let main_file = artifacts
            .iter()
            .find(|(name, _)| name == "default/ir/files.knf")
            .map(|(_, bytes)| bytes)
            .expect("main component has one synthetic IrFile");
        let main_strings = artifacts
            .iter()
            .find(|(name, _)| name == "default/ir/strings.knt")
            .map(|(_, bytes)| bytes)
            .expect("main component has a string table");
        assert_eq!(
            root_file_identity(main_file, main_strings),
            (vec!["fixture".to_owned()], 0)
        );
        let prepared_file = artifacts
            .iter()
            .find(|(name, _)| name == "default/ir_inlinable_functions/files.knf")
            .map(|(_, bytes)| bytes)
            .expect("prepared component has one synthetic IrFile");
        let prepared_strings = artifacts
            .iter()
            .find(|(name, _)| name == "default/ir_inlinable_functions/strings.knt")
            .map(|(_, bytes)| bytes)
            .expect("prepared component has a string table");
        // The prepared declaration keeps `Probe.kt` at id 0; the aggregate root is distinct.
        assert_eq!(
            root_file_identity(prepared_file, prepared_strings),
            (vec![String::new()], 1)
        );
        let file_entries = artifacts
            .iter()
            .find(|(name, _)| name == "default/ir_inlinable_functions/fileEntries.knf")
            .map(|(_, bytes)| bytes)
            .expect("prepared component has a file-entry table");
        assert_ne!(file_entries, &per_files(vec![entry_table(&[])]));

        let raw_entry = |name: &str| {
            artifacts
                .iter()
                .find(|(entry, _)| entry == name)
                .map(|(_, bytes)| bytes.as_slice())
                .expect("component has requested raw entry")
        };
        let (_, ordinary_owner) = exact_owned_type_parameter_signature(
            raw_entry("default/ir/signatures.knt"),
            raw_entry("default/ir/strings.knt"),
            false,
        );
        let (prepared_type_parameter_slot, prepared_owner) = exact_owned_type_parameter_signature(
            raw_entry("default/ir_inlinable_functions/signatures.knt"),
            raw_entry("default/ir_inlinable_functions/strings.knt"),
            true,
        );
        assert_eq!(ordinary_owner, prepared_owner);

        let root = std::env::temp_dir().join(format!(
            "krusty-inline-ir-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let mut writer = crate::klib::write::KlibWriter::native_test_fixture("fixture");
        for (name, bytes) in artifacts {
            writer.add_file(&name, bytes);
        }
        for (name, bytes) in writer.entries() {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().expect("entry has a parent"))
                .expect("create fixture directory");
            std::fs::write(path, bytes).expect("write fixture entry");
        }
        let archive = crate::klib::KlibArchive::open(&root).expect("open generated KLIB");
        let ordinary = read_declaration_trees(&archive).expect("decode ordinary IR");
        let (_, ordinary) = ordinary
            .function(&KlibIrSignature::Public(signature.clone()))
            .expect("the ordinary declaration keeps its exact public identity");
        assert_eq!(ordinary.base.flags, 1030);
        assert_eq!(ordinary.prepared_inline_file, None);
        let [ordinary_type_parameter] = ordinary.type_parameters.as_slice() else {
            panic!("fixture has one ordinary type parameter")
        };
        // The ordinary declaration's own `Composite(Public, Local(<TP>, 0))` is its owner and
        // index, wherever the table stores it.
        assert_eq!(
            ordinary_type_parameter.base.symbol.signature,
            KlibIrSignature::TypeParameter {
                owner: signature.clone(),
                index: 0,
            }
        );
        let trees = read_inlinable_declaration_trees(&archive).expect("decode prepared IR");
        let reference = KlibIrSignature::Public(signature);
        let (arena, decoded) = trees
            .function(&reference)
            .expect("the exact public declaration is indexed");
        assert_eq!(decoded.base.flags, 1026);
        let source = trees
            .function_source_file(&reference)
            .expect("the original source file");
        assert_eq!(source.name, "Probe.kt");
        assert_eq!(decoded.prepared_inline_file.as_deref(), Some(source));
        let [parameter] = decoded.regular_parameters.as_slice() else {
            panic!("fixture has one regular parameter")
        };
        let default = parameter
            .default_value
            .expect("parameter keeps its default");
        assert!(matches!(
            arena.expr(default).kind,
            KlibIrExprKind::Const(crate::metadata::klib_ir::KlibIrConstant::Null)
        ));
        let KlibIrBody::Block(statements) = decoded.body.as_ref().expect("function has a body")
        else {
            panic!("function body is a block")
        };
        let [statement] = statements.as_slice() else {
            panic!("function body is one statement")
        };
        let crate::metadata::klib_ir::tree::KlibIrStatement::Expression(returned) = statement
        else {
            panic!("body statement is an expression")
        };
        let returned_expression = arena.expr(*returned);
        let KlibIrExprKind::Return { value, .. } = &returned_expression.kind else {
            panic!("body expression is a return")
        };
        let return_type = returned_expression.ty.expect("return has Nothing type");
        assert!(matches!(
            arena.ty(return_type),
            crate::metadata::klib_ir::tree::KlibIrType::Simple { classifier, .. }
                if classifier.signature
                    == KlibIrSignature::Public(KlibPublicIdSignature::classifier(
                        TypeName::from("kotlin/Nothing")
                    ))
        ));
        let KlibIrExprKind::TypeOperator { operand, .. } = &arena.expr(*value).kind else {
            panic!("returned expression is a type test")
        };
        let crate::metadata::klib_ir::tree::KlibIrType::Simple {
            classifier,
            nullability,
            arguments,
            abbreviation,
            annotations: _,
        } = arena.ty(*operand)
        else {
            panic!("type-test operand is a simple type parameter")
        };
        let [type_parameter] = decoded.type_parameters.as_slice() else {
            panic!("fixture has one type parameter")
        };
        assert_eq!(
            type_parameter.base.symbol.signature,
            KlibIrSignature::FileLocal {
                file: 0,
                slot: prepared_type_parameter_slot,
            }
        );
        assert_eq!(classifier, &type_parameter.base.symbol);
        assert_eq!(*nullability, KlibIrNullability::NotSpecified);
        assert!(arguments.is_empty());
        assert!(abbreviation.is_none());
        std::fs::remove_dir_all(root).expect("remove fixture directory");
    }

    #[test]
    fn a_filtered_prepared_decode_skips_unselected_declaration_bodies() {
        let (kept, kept_signature) = fixture();
        let (mut skipped, _) = fixture();
        let skipped_signature =
            KlibPublicIdSignature::classifier(TypeName::from("fixture/skipped"));
        skipped.signature = CallTarget::Public(skipped_signature.clone());
        skipped.name = "skipped".to_owned();

        let root = std::env::temp_dir().join(format!(
            "krusty-filtered-inline-ir-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let mut writer = crate::klib::write::KlibWriter::native_test_fixture("fixture");
        for (name, bytes) in module_artifacts(&[kept, skipped], &["fixture"]) {
            writer.add_file(&name, bytes);
        }
        for (name, bytes) in writer.entries() {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().expect("entry has a parent"))
                .expect("create fixture directory");
            std::fs::write(path, bytes).expect("write fixture entry");
        }
        let archive = crate::klib::KlibArchive::open(&root).expect("open generated KLIB");
        let mut offered = Vec::new();
        let trees = read_inlinable_declaration_trees_where(&archive, |identity| {
            offered.push(identity.clone());
            identity == &KlibIrSignature::Public(kept_signature.clone())
        })
        .expect("decode selected prepared IR");

        assert_eq!(
            offered,
            [
                KlibIrSignature::Public(kept_signature.clone()),
                KlibIrSignature::Public(skipped_signature.clone()),
            ]
        );
        assert!(trees
            .function(&KlibIrSignature::Public(kept_signature))
            .is_some());
        assert!(trees
            .function(&KlibIrSignature::Public(skipped_signature))
            .is_none());
        std::fs::remove_dir_all(root).expect("remove fixture directory");
    }

    #[test]
    fn inline_only_prepared_copy_has_exact_private_annotated_flags() {
        let (mut function, signature) = fixture();
        function.flags = 1031;
        function.inline_only = true;
        let root = std::env::temp_dir().join(format!(
            "krusty-inline-only-ir-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let mut writer = crate::klib::write::KlibWriter::native_test_fixture("fixture");
        for (name, bytes) in module_artifacts(&[function], &["fixture"]) {
            writer.add_file(&name, bytes);
        }
        for (name, bytes) in writer.entries() {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().expect("entry has a parent"))
                .expect("create fixture directory");
            std::fs::write(path, bytes).expect("write fixture entry");
        }
        let archive = crate::klib::KlibArchive::open(&root).expect("open generated KLIB");
        let trees = read_inlinable_declaration_trees(&archive).expect("decode prepared IR");
        let (_, decoded) = trees
            .function(&KlibIrSignature::Public(signature))
            .expect("the exact public declaration is indexed");
        assert_eq!(decoded.base.flags, 1027);
        let [annotation] = decoded.base.annotations.as_slice() else {
            panic!("InlineOnly copy has one annotation")
        };
        assert_eq!(
            annotation.access.symbol.kind,
            crate::metadata::klib_ir::KlibIrSymbolKind::Constructor
        );
        assert_eq!(annotation.constructor_type_arguments, 0);
        std::fs::remove_dir_all(root).expect("remove fixture directory");
    }

    /// A non-inline function owns only the ordinary component, and its returned constant or
    /// parameter reads back exactly.
    #[test]
    fn ordinary_function_bodies_round_trip_constants_and_parameter_reads() {
        use crate::metadata::klib_ir::KlibIrConstant;

        let bodies = [
            (
                returning(|body| body.push(Ty::Int, BodyKind::Const(crate::ir::IrConst::Int(-7)))),
                Some(KlibIrConstant::Int(-7)),
            ),
            (
                returning(|body| {
                    body.push(Ty::Long, BodyKind::Const(crate::ir::IrConst::Long(1 << 40)))
                }),
                Some(KlibIrConstant::Long(1 << 40)),
            ),
            (
                returning(|body| {
                    body.push(
                        Ty::Boolean,
                        BodyKind::Const(crate::ir::IrConst::Boolean(true)),
                    )
                }),
                Some(KlibIrConstant::Boolean(true)),
            ),
            (
                returning(|body| {
                    body.push(
                        Ty::String,
                        BodyKind::Const(crate::ir::IrConst::String(
                            crate::kt_string::KtString::from("ok"),
                        )),
                    )
                }),
                Some(KlibIrConstant::String("ok".to_owned())),
            ),
            (
                returning(|body| {
                    body.push(
                        Ty::obj("kotlin/Any"),
                        BodyKind::GetValue(ValueRef::Parameter(0)),
                    )
                }),
                None,
            ),
        ];
        for (index, (body, constant)) in bodies.into_iter().enumerate() {
            let (mut function, signature) = fixture();
            function.prepared = None;
            function.inline_only = false;
            function.type_parameters.clear();
            function.parameters[0].ty = Ty::obj("kotlin/Any");
            function.parameters[0].default = None;
            function.result = Ty::obj("kotlin/Any");
            function.body = Some(body);
            let artifacts = module_artifacts(&[function], &["fixture"]);
            assert!(
                artifacts
                    .iter()
                    .all(|(name, _)| name.starts_with("default/ir/")),
                "a function that is not inline has no prepared copy: {:?}",
                artifacts.iter().map(|(name, _)| name).collect::<Vec<_>>()
            );
            let root = std::env::temp_dir().join(format!(
                "krusty-ordinary-ir-{}-{index}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            let _ = std::fs::remove_dir_all(&root);
            let mut writer = crate::klib::write::KlibWriter::native_test_fixture("fixture");
            for (name, bytes) in artifacts {
                writer.add_file(&name, bytes);
            }
            for (name, bytes) in writer.entries() {
                let path = root.join(name);
                std::fs::create_dir_all(path.parent().expect("entry has a parent"))
                    .expect("create fixture directory");
                std::fs::write(path, bytes).expect("write fixture entry");
            }
            let archive = crate::klib::KlibArchive::open(&root).expect("open generated KLIB");
            let trees = read_declaration_trees(&archive).expect("decode ordinary IR");
            let (arena, decoded) = trees
                .function(&KlibIrSignature::Public(signature))
                .expect("the declaration keeps its exact public identity");
            let KlibIrBody::Block(statements) = decoded.body.as_ref().expect("function has a body")
            else {
                panic!("function body is a block")
            };
            let [crate::metadata::klib_ir::tree::KlibIrStatement::Expression(returned)] =
                statements.as_slice()
            else {
                panic!("function body is one expression statement")
            };
            let KlibIrExprKind::Return { value, .. } = &arena.expr(*returned).kind else {
                panic!("body expression is a return")
            };
            match (&arena.expr(*value).kind, constant) {
                (KlibIrExprKind::Const(actual), Some(expected)) => assert_eq!(actual, &expected),
                (KlibIrExprKind::GetValue { symbol, .. }, None) => {
                    assert_eq!(
                        symbol.signature,
                        decoded.regular_parameters[0].base.symbol.signature
                    )
                }
                (other, _) => panic!("unexpected returned expression {other:?}"),
            }
            std::fs::remove_dir_all(root).expect("remove fixture directory");
        }
    }

    #[test]
    fn parameter_inline_modifiers_reject_short_non_empty_lists_and_keep_non_inline_plain() {
        use crate::ir::IrParameterIdentity;
        use crate::types::InlineParameterModifier;

        let identities = [
            IrParameterIdentity::extension_receiver(),
            IrParameterIdentity::source("transform"),
            IrParameterIdentity::source("fallback"),
        ];

        assert_eq!(
            parameter_inline_modifiers(&identities, &[]),
            Some(vec![
                InlineParameterModifier::None,
                InlineParameterModifier::None,
                InlineParameterModifier::None,
            ])
        );
        assert_eq!(
            parameter_inline_modifiers(&identities, &[InlineParameterModifier::Crossinline]),
            None,
        );
        assert_eq!(
            parameter_inline_modifiers(
                &identities,
                &[
                    InlineParameterModifier::Crossinline,
                    InlineParameterModifier::Noinline,
                    InlineParameterModifier::None,
                ],
            ),
            None,
        );
        assert_eq!(
            parameter_inline_modifiers(
                &identities,
                &[
                    InlineParameterModifier::Crossinline,
                    InlineParameterModifier::Noinline,
                ],
            ),
            Some(vec![
                InlineParameterModifier::None,
                InlineParameterModifier::Crossinline,
                InlineParameterModifier::Noinline,
            ])
        );
    }
}
