use super::delegated_properties::MemberDelegate;
use super::streaming_signature_bridge::ProductionSignatureSemantics;
use super::{
    accessor_bodies, applied_symbol_hierarchy, backing_field_binding, class_internal,
    enclosing_enum_entry_context, enum_entry_member_signature, enum_entry_method_owner,
    lexical_context_receiver, lexical_receiver_declaration, signature_from_resolved_function,
    type_name, type_name_nested_child, Checker, CheckerModuleSymbols, CheckerScope,
    ClassCapturePlan, ClassSig, CtorDelegationCall, EnumEntryStorage, ExprLowering, Ns,
    PlatformNarrowing, ReceiverDeclarationRole, ResolvedConstructor, ResolvedCtorDelegation,
    ResolvedCtorDelegationTarget, ResolvedEnumEntry, ScopeBinding, ScopeKind, ScopedProperty,
    SourceConstructorSelection, SymbolTable, TParams,
};
use crate::ast::{
    AstEnumEntry, ClassDecl, ClassInit, Decl, DeclId, ExprId, FunBody, FunDecl, PropDecl,
};
use crate::fir::ResolvedDelegateDispatchName;
use crate::fir::{DeclarationId, DeclarationKind, SignatureScope, StreamedHeaderModule};
use crate::libraries::Callables;
use crate::symbol_resolver::ScopedValue;
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TypeName, Visibility};

/// Whether a header declaration is an enum entry, which owns its body's members and has no
/// classifier of its own.
pub(super) fn is_enum_entry(headers: &StreamedHeaderModule, declaration: DeclarationId) -> bool {
    headers
        .declarations
        .anchor(declaration)
        .is_some_and(|anchor| anchor.kind == DeclarationKind::EnumEntry)
}

/// The enum entry whose body lexically encloses `declaration`.
pub(super) fn enclosing_entry(
    headers: &StreamedHeaderModule,
    declaration: DeclarationId,
) -> Option<DeclarationId> {
    std::iter::successors(Some(declaration), |&declaration| {
        headers.declarations.anchor(declaration)?.owner
    })
    .find(|&declaration| is_enum_entry(headers, declaration))
}

/// Whether `classifier` declares or inherits a property `name`. A classifier declared in an entry
/// body is an implicit receiver nearer than the entry, so such a property hides the entry's.
pub(super) fn declares_property(
    source: &dyn SymbolSource,
    classifier: TypeName,
    name: &str,
) -> bool {
    applied_symbol_hierarchy(source, Ty::obj_name(classifier))
        .into_iter()
        .any(|(owner, _, depth)| {
            source
                .classifier_for_hierarchy(owner)
                .is_some_and(|declaring| {
                    declaring
                        .declared_callables
                        .get(name)
                        .into_iter()
                        .flat_map(Callables::properties)
                        .any(|property| depth == 0 || property.visibility != Visibility::Private)
                })
        })
}

/// The enclosing enum entry, when nothing nearer than it declares a property `spelling`: a
/// classifier declared in the entry body is its own implicit receiver, and its members, inherited
/// ones included, hide the entry's.
fn entry_declaring_scope(
    headers: &StreamedHeaderModule,
    table: &SymbolTable,
    scope: SignatureScope,
    spelling: &str,
) -> Option<DeclarationId> {
    let entry = enclosing_entry(headers, scope.owner)?;
    let module = crate::module_symbols::ModuleSymbols::for_file(table, scope.source.raw());
    let source = crate::symbol_source::CompositeSource::new(vec![
        &module as &dyn SymbolSource,
        &*table.libraries as &dyn SymbolSource,
    ]);
    let hidden = std::iter::successors(Some(scope.owner), |&declaration| {
        headers.declarations.anchor(declaration)?.owner
    })
    .take_while(|&declaration| declaration != entry)
    .filter_map(|declaration| {
        table
            .classes
            .values()
            .find(|class| class.stable_declaration == Some(declaration))
    })
    .any(|class| declares_property(&source, class.internal, spelling));
    (!hidden).then_some(entry)
}

/// Stable declaration selected by an enum-entry property's own member scope.
///
/// Entry-body properties belong to the anonymous entry subclass rather than the parent enum's
/// nominal member table. Compact signature evaluation therefore follows the header ownership
/// edge directly and demands the selected declaration, preserving lazy dependencies such as
/// `override val value = value3` without retaining the entry AST.
pub(super) fn entry_property(
    semantics: &ProductionSignatureSemantics<'_>,
    scope: SignatureScope,
    spelling: &str,
) -> Option<DeclarationId> {
    let headers = semantics.headers;
    let entry = entry_declaring_scope(headers, semantics.table, scope, spelling)?;
    headers.owned_stubs(entry).find_map(|stub| {
        (stub.kind == DeclarationKind::Property
            && stub
                .lookup_name
                .and_then(|name| headers.lookup_names.get(name))
                == Some(spelling))
        .then_some(stub.id)
    })
}

/// The functions of that name declared by the enclosing enum-entry body.
pub(super) fn entry_callables(
    headers: &StreamedHeaderModule,
    scope: SignatureScope,
    spelling: &str,
) -> Vec<DeclarationId> {
    let Some(entry) = enclosing_entry(headers, scope.owner) else {
        return Vec::new();
    };
    headers
        .stubs
        .iter()
        .filter_map(|stub| {
            let anchor = headers.declarations.anchor(stub.id)?;
            (stub.kind == DeclarationKind::Function
                && anchor.owner == Some(entry)
                && stub
                    .lookup_name
                    .and_then(|name| headers.lookup_names.get(name))
                    == Some(spelling))
            .then_some(stub.id)
        })
        .collect()
}

pub(super) struct EnumEntryCheckContext<'a> {
    pub(super) class: &'a ClassDecl,
    pub(super) declaration: DeclId,
    pub(super) current_owner: Option<TypeName>,
    pub(super) default_owned_class: bool,
    pub(super) class_tparams: &'a TParams,
    pub(super) class_props: &'a [ScopedProperty],
    pub(super) method_capture_plan: Option<&'a ClassCapturePlan>,
    pub(super) method_check_index: &'a mut usize,
}

/// Enclosing enum entries whose body is currently being checked.
#[derive(Default)]
pub(super) struct ActiveEnumEntryReceivers {
    entries: Vec<(TypeName, u32, (usize, usize))>,
}

impl ActiveEnumEntryReceivers {
    fn depth(&self) -> usize {
        self.entries.len()
    }

    fn push(&mut self, owner: TypeName, ordinal: u32, receiver_identity: (usize, usize)) {
        self.entries.push((owner, ordinal, receiver_identity));
    }

    fn truncate(&mut self, depth: usize) {
        self.entries.truncate(depth);
    }

    fn innermost_receiver(&self, owner: TypeName, ordinal: u32) -> Option<(usize, usize)> {
        self.entries
            .last()
            .filter(|&&(entry_owner, entry_ordinal, _)| {
                entry_owner == owner && entry_ordinal == ordinal
            })
            .map(|&(_, _, receiver_identity)| receiver_identity)
    }
}

struct EnumEntryMemberSignature<'a> {
    entry_owner: TypeName,
    entry_tparams: &'a TParams,
    source_member: crate::libraries::SourceMember,
    stable_declaration: Option<crate::fir::DeclarationId>,
    allow_body_fallback: bool,
}

impl Checker<'_> {
    /// Resolve the stable declaration ID for an enum-entry method from the active parser unit,
    /// or from `resolved_index` when checking without active bindings.
    fn enum_entry_method_declaration(
        &self,
        class: DeclId,
        entry_index: usize,
        method_index: usize,
        method: &FunDecl,
    ) -> (
        crate::libraries::SourceMember,
        Option<crate::fir::DeclarationId>,
    ) {
        let source_member = crate::libraries::SourceMember::EnumEntry {
            file: self.file_index,
            owner: class.0,
            entry: entry_index as u32,
            method: method_index as u32,
        };
        let declaration = match self.active_declarations {
            Some(active) => active.enum_entry_method_declaration(
                class,
                u32::try_from(entry_index).expect("too many enum entries"),
                u32::try_from(method_index).expect("too many enum-entry methods"),
            ),
            None => self.resolved_index.and_then(|index| {
                index.declaration_at(
                    crate::fir::SourceFileId::from_raw(self.file_index),
                    method.span,
                    crate::fir::DeclarationKind::Function,
                )
            }),
        };
        (source_member, declaration)
    }

    fn enum_entry_method_signature(
        &mut self,
        scope: &CheckerScope<'_>,
        method: &FunDecl,
        member: EnumEntryMemberSignature<'_>,
    ) -> super::Signature {
        let EnumEntryMemberSignature {
            entry_owner,
            entry_tparams,
            source_member,
            stable_declaration,
            allow_body_fallback,
        } = member;
        let mut signature = match &self.module {
            CheckerModuleSymbols::Streamed(source) => {
                let declaration = stable_declaration
                    .expect("a streamed enum-entry method must have an active stable declaration");
                let function = source
                    .function_for_declaration(declaration, entry_owner, false)
                    .expect("a streamed enum-entry method must have a finalized callable header");
                signature_from_resolved_function(&function)
            }
            CheckerModuleSymbols::Legacy(_) => {
                let ret = if let Some(ret) = method.ret.as_ref() {
                    self.type_ref_ty(scope, ret)
                } else {
                    match method.body {
                        FunBody::Expr(body) if allow_body_fallback => self.expr(scope, body),
                        // A capture-discovery pass has no identities: a sibling it does not check
                        // has no result yet.
                        FunBody::Expr(_) => stable_declaration.map_or(Ty::Pending, |declaration| {
                            self.resolved_index
                                .expect(
                                    "an unselected enum-entry expression-bodied method requires a finalized signature index",
                                )
                                .signature(declaration)
                                .expect(
                                    "an unselected enum-entry expression-bodied method must have a finalized signature",
                                )
                                .result
                                .get()
                        }),
                        FunBody::Block(_) | FunBody::None => Ty::Unit,
                    }
                };
                let CheckerModuleSymbols::Legacy(module) = &self.module else {
                    unreachable!("checked Legacy arm")
                };
                enum_entry_member_signature(
                    self.file,
                    method,
                    ret,
                    &module.pass_one_symbols().class_names,
                    entry_tparams,
                    self.compilation_id,
                    self.file_index,
                    source_member,
                    self.libraries,
                    self.diags,
                )
            }
        };
        signature.stable_declaration = stable_declaration;
        signature.source_member = Some(source_member);
        signature
    }

    pub(super) fn declare_enclosing_enum_entry_methods(
        &mut self,
        scope: &CheckerScope<'_>,
        class: &ClassDecl,
    ) {
        let Some((owner_declaration, owner, entry_index, entry)) =
            enclosing_enum_entry_context(self.file, class)
        else {
            return;
        };
        let receiver = Ty::obj_name(type_name(&class_internal(self.file, &owner.name)));
        let entry_owner = enum_entry_method_owner::for_entry(
            receiver
                .obj_internal()
                .expect("enum receiver has a classifier"),
            &entry.name,
        );
        let entry_tparams = TParams::default();
        for (method_index, method) in self.file.enum_entry_methods(entry).iter().enumerate() {
            let (source_member, stable_declaration) = self.enum_entry_method_declaration(
                owner_declaration,
                entry_index,
                method_index,
                method,
            );
            let signature = self.enum_entry_method_signature(
                scope,
                method,
                EnumEntryMemberSignature {
                    entry_owner,
                    entry_tparams: &entry_tparams,
                    source_member,
                    stable_declaration,
                    allow_body_fallback: true,
                },
            );
            self.register_lexical_member(scope, &method.name, receiver, entry_owner, signature);
        }
    }

    fn enum_entry_method_is_selected(
        &self,
        class_decl: DeclId,
        entry_index: usize,
        method_index: usize,
        method: &FunDecl,
        default_owned_class: bool,
    ) -> bool {
        if self.signature_defaults_only {
            let source_member = crate::libraries::SourceMember::EnumEntry {
                file: self.file_index,
                owner: class_decl.0,
                entry: entry_index as u32,
                method: method_index as u32,
            };
            default_owned_class
                || self.selected_signature_default_source_member(source_member)
                || self.selected_signature_default_source_member_container(source_member)
        } else {
            self.selected_body_declarations
                .as_ref()
                .is_none_or(|selected| selected.contains(&method.span))
        }
    }

    fn enum_entry_property_init_is_selected(
        &self,
        class_decl: DeclId,
        entry_index: usize,
        property_index: usize,
        property: &PropDecl,
        default_owned_class: bool,
    ) -> bool {
        if self.signature_defaults_only && !default_owned_class {
            self.selected_signature_default_enum_entry_property_container(
                class_decl,
                entry_index,
                property_index,
            )
        } else {
            (!self.signature_defaults_only || default_owned_class)
                && self
                    .selected_body_declarations
                    .as_ref()
                    .is_none_or(|selected| selected.contains(&property.span))
        }
    }

    fn enum_entry_property_accessor_is_selected(
        &self,
        class_decl: DeclId,
        entry_index: usize,
        property_index: usize,
        body: Option<&FunBody>,
        default_owned_class: bool,
    ) -> bool {
        if self.signature_defaults_only && !default_owned_class {
            body.is_some()
                && self.selected_signature_default_enum_entry_property_container(
                    class_decl,
                    entry_index,
                    property_index,
                )
        } else {
            (!self.signature_defaults_only || default_owned_class)
                && body.is_some_and(|body| self.should_check_selected_fun_body(body))
        }
    }

    fn enum_entry_initializer_is_selected(
        &self,
        class_decl: DeclId,
        entry_index: usize,
        step_index: usize,
        body: ExprId,
        default_owned_class: bool,
    ) -> bool {
        if self.signature_defaults_only && !default_owned_class {
            self.selected_signature_default_enum_entry_initializer_container(
                class_decl,
                entry_index,
                step_index,
            )
        } else {
            (!self.signature_defaults_only || default_owned_class)
                && self
                    .selected_body_declarations
                    .as_ref()
                    .is_none_or(|selected| {
                        self.file
                            .expr_span(body)
                            .is_some_and(|span| selected.contains(&span))
                    })
        }
    }

    fn enum_entry_has_selected_work(
        &self,
        class_decl: DeclId,
        entry_index: usize,
        entry: &AstEnumEntry,
        default_owned_class: bool,
    ) -> bool {
        let entry_selected = (!self.signature_defaults_only || default_owned_class)
            && self
                .selected_body_declarations
                .as_ref()
                .is_none_or(|selected| selected.contains(&entry.span));
        if entry_selected {
            return true;
        }
        self.file
            .enum_entry_methods(entry)
            .iter()
            .enumerate()
            .any(|(method_index, method)| {
                self.enum_entry_method_is_selected(
                    class_decl,
                    entry_index,
                    method_index,
                    method,
                    default_owned_class,
                )
            })
            || self
                .file
                .enum_entry_properties(entry)
                .iter()
                .enumerate()
                .any(|(property_index, property)| {
                    self.enum_entry_property_init_is_selected(
                        class_decl,
                        entry_index,
                        property_index,
                        property,
                        default_owned_class,
                    ) || self.enum_entry_property_accessor_is_selected(
                        class_decl,
                        entry_index,
                        property_index,
                        property.getter.as_ref(),
                        default_owned_class,
                    ) || self.enum_entry_property_accessor_is_selected(
                        class_decl,
                        entry_index,
                        property_index,
                        property.setter.as_ref().and_then(|s| s.body.as_ref()),
                        default_owned_class,
                    )
                })
            || self
                .file
                .enum_entry_init_order(entry)
                .iter()
                .enumerate()
                .any(|(step_index, step)| match step {
                    ClassInit::Block(body) => self.enum_entry_initializer_is_selected(
                        class_decl,
                        entry_index,
                        step_index,
                        *body,
                        default_owned_class,
                    ),
                    ClassInit::PropInit(_) => false,
                })
    }

    /// Check enum entry bodies (`ENTRY { val y = … ; override fun m() = y }`): each override is
    /// checked like a method of the enum — `this` is the enum type, the enum's properties AND the
    /// entry's own body properties are in scope, and the return type comes from the abstract member
    /// it overrides. Selection gates every entry and member so compacted Pass-1 ASTs and Pass-2
    /// work units never touch dropped expressions while still checking selected defaults and inline
    /// members.
    pub(super) fn check_enum_entry_bodies(
        &mut self,
        scope: &CheckerScope<'_>,
        context: EnumEntryCheckContext<'_>,
    ) {
        let EnumEntryCheckContext {
            class: cl,
            declaration: d,
            current_owner,
            default_owned_class,
            class_tparams,
            class_props,
            method_capture_plan,
            method_check_index,
        } = context;
        for (entry_index, entry) in cl.enum_entries.iter().enumerate() {
            if self.file.enum_entry_methods(entry).is_empty()
                && self.file.enum_entry_properties(entry).is_empty()
                && self.file.enum_entry_init_order(entry).is_empty()
            {
                continue;
            }
            if !self.enum_entry_has_selected_work(d, entry_index, entry, default_owned_class) {
                *method_check_index += self.file.enum_entry_methods(entry).len();
                continue;
            }
            self.with_scoped_capture_identities(|checker| {
                // Every declaration in the entry body shares the entry subclass's lexical scope and
                // `this@ENTRY` label. Its semantic receiver is still the enum type: the anonymous
                // subclass is an emission detail and must not leak into source typing.
                let entry_scope = scope.child(ScopeKind::Block);
                let entry_scope = &entry_scope;
                let nested_prefix = format!("{}.{}.", cl.name, entry.name);
                for &declaration in &checker.file.decls {
                    let Decl::Class(nested) = checker.file.decl(declaration) else {
                        continue;
                    };
                    let Some(simple) = nested.name.strip_prefix(&nested_prefix) else {
                        continue;
                    };
                    if !simple.contains('.') {
                        crate::trace_compiler!(
                            "resolve",
                            "entry nested classifier entry={} source={} simple={}",
                            entry.name,
                            nested.name,
                            simple,
                        );
                        entry_scope.rebind(
                            simple,
                            Ns::Classifier,
                            ScopeBinding::LocalClass(type_name(&class_internal(
                                checker.file,
                                &nested.name,
                            ))),
                        );
                    }
                }
                for property in class_props {
                    checker.declare_scoped_property(entry_scope, property, false);
                }
                let label_depth = checker.this_labels.len();
                let active_entry_depth = checker.active_enum_entry_receivers.depth();
                if let Some(this_ty) = scope.this_ty() {
                    checker
                        .this_labels
                        .push((entry.name.clone(), this_ty, false, None));
                }
                if let (Some(enum_owner), Some(receiver_identity)) = (
                    current_owner,
                    entry_scope.innermost_class_receiver_identity(),
                ) {
                    checker.active_enum_entry_receivers.push(
                        enum_owner,
                        u32::try_from(entry_index).expect("too many enum entries"),
                        receiver_identity,
                    );
                }
                let entry_receiver = scope
                    .this_ty()
                    .expect("an enum entry body has its enum receiver");
                let entry_owner = type_name_nested_child(
                    current_owner.expect("enum class must have a source owner"),
                    &entry.name,
                );
                let entry_tparams = class_tparams.clone();
                for (method_index, method) in self.file.enum_entry_methods(entry).iter().enumerate()
                {
                    let (source_member, stable_declaration) =
                        checker.enum_entry_method_declaration(d, entry_index, method_index, method);
                    let allow_body_fallback = (!checker.signature_defaults_only
                        || default_owned_class)
                        && checker.should_check_selected_fun_body(&method.body);
                    let signature = checker.enum_entry_method_signature(
                        entry_scope,
                        method,
                        EnumEntryMemberSignature {
                            entry_owner,
                            entry_tparams: &entry_tparams,
                            source_member,
                            stable_declaration,
                            allow_body_fallback,
                        },
                    );
                    checker.register_lexical_member(
                        entry_scope,
                        &method.name,
                        entry_receiver,
                        entry_owner,
                        signature,
                    );
                }

                // Type each selected entry-body property's initializer/accessors, and declare every
                // entry-body property in scope (reading finalized signatures when unselected) so
                // sibling methods and defaults see the entry's properties without touching dropped AST.
                let mut entry_props = class_props.to_vec();
                let entry_selected = (!checker.signature_defaults_only || default_owned_class)
                    && checker
                        .selected_body_declarations
                        .as_ref()
                        .is_none_or(|selected| selected.contains(&entry.span));
                for (field, bp) in self.file.enum_entry_properties(entry).iter().enumerate() {
                    let Some((entry_decl, prop_decl)) = checker.enum_entry_property_declaration(
                        d,
                        entry_index as u32,
                        field as u32,
                    ) else {
                        checker.diags.internal_error(
                            bp.span,
                            "enum-entry property has no active declaration",
                        );
                        continue;
                    };
                    let selected_property = super::EnumEntryProperty {
                        owner: entry_decl,
                        sibling: field as u32,
                    };
                    let check_init = checker.enum_entry_property_init_is_selected(
                        d,
                        entry_index,
                        field,
                        bp,
                        default_owned_class,
                    );
                    let check_getter = checker.enum_entry_property_accessor_is_selected(
                        d,
                        entry_index,
                        field,
                        bp.getter.as_ref(),
                        default_owned_class,
                    );
                    let check_setter = checker.enum_entry_property_accessor_is_selected(
                        d,
                        entry_index,
                        field,
                        bp.setter.as_ref().and_then(|s| s.body.as_ref()),
                        default_owned_class,
                    );
                    let any_prop_body = check_init || check_getter || check_setter;

                    if !any_prop_body {
                        if entry_selected {
                            checker.check_bodyless_property_bounds(entry_scope, bp, prop_decl);
                        }
                        let Some(ty) = prop_decl
                            .and_then(|declaration| checker.resolved_index?.signature(declaration))
                            .map(|signature| signature.result.get())
                        else {
                            continue;
                        };
                        checker.declare_enum_entry_property_storage(
                            entry_scope,
                            &bp.name,
                            ty,
                            bp.is_var,
                            EnumEntryStorage {
                                owner: entry_owner,
                                property: selected_property,
                            },
                        );
                        entry_props.push(ScopedProperty {
                            name: bp.name.clone(),
                            ty,
                            owner_storage_ty: None,
                            is_var: bp.is_var,
                            owner: entry_owner,
                            dispatch_receiver_identity: entry_scope
                                .innermost_class_receiver_identity(),
                            class_storage: Some(field as u32),
                            enum_entry_property: Some((selected_property, bp.span)),
                            source_visible: true,
                            source_member: None,
                            stable_declaration: None,
                        });
                        continue;
                    }

                    let property_scope = entry_scope.child(ScopeKind::Function { receiver: None });
                    let property_tparams = property_scope
                        .visible_tparams()
                        .symbolic_extended_with(&bp.type_params, &bp.type_param_bounds, &|name| {
                            checker.select_classifier(&property_scope, name).found()
                        })
                        .alpha_renamed_declaration(
                            &bp.type_params,
                            checker.compilation_id,
                            checker.file_index,
                            bp.span.lo,
                        );
                    property_scope.declare_property_tparams(bp, &property_tparams);
                    checker.resolved_declaration_type_parameters.insert(
                        bp.span.lo,
                        bp.type_params
                            .iter()
                            .map(|source| {
                                property_tparams
                                    .bound(source)
                                    .ty_param_name()
                                    .unwrap_or(source)
                                    .to_string()
                            })
                            .collect(),
                    );
                    checker
                        .check_declaration_type_parameter_annotations(&property_scope, bp.span.lo);
                    checker.check_callable_type_parameter_bounds(
                        &property_scope,
                        &bp.type_param_bounds,
                    );
                    checker.check_duplicate_param_names(
                        &property_scope,
                        &bp.context_params,
                        bp.context_params.len(),
                    );

                    let extension_receiver = bp
                        .receiver
                        .as_ref()
                        .map(|receiver| checker.type_ref_ty(&property_scope, receiver));
                    let Some(ty) = (if !check_init {
                        prop_decl
                            .and_then(|declaration| checker.resolved_index?.signature(declaration))
                            .map(|signature| signature.result.get())
                    } else if let Some(delegate) = bp.delegate {
                        let declared = bp.ty.as_ref().map(|reference| {
                            checker.check_declaration_type(&property_scope, reference)
                        });
                        let signature = prop_decl
                            .and_then(|declaration| checker.resolved_index?.signature(declaration))
                            .map(|signature| signature.result.get());
                        let inferred = checker.check_member_property_delegate(
                            &property_scope,
                            bp,
                            delegate,
                            MemberDelegate {
                                owner: entry_receiver,
                                dispatch_name: ResolvedDelegateDispatchName::Anonymous,
                                extension_receiver,
                                expected: declared,
                                signature,
                            },
                        );
                        declared.or(signature).or(inferred)
                    } else if let Some(reference) = &bp.ty {
                        let declared = checker.check_declaration_type(&property_scope, reference);
                        if let Some(init) = bp.init {
                            let nominal = checker.expr_declared(&property_scope, init, declared);
                            let it = checker.recorded_expression_type_for_expected(
                                &property_scope,
                                init,
                                nominal,
                                declared,
                            );
                            let sp = checker.value_diagnostic_span(init, it);
                            checker.narrow_platform_value(
                                declared,
                                init,
                                PlatformNarrowing::Declaration,
                            );
                            checker.expect_assignable(declared, it, sp, "property initializer");
                            checker.finish_executable_root(init);
                        }
                        Some(declared)
                    } else if let Some(init) = bp.init {
                        let inferred = checker.expr(&property_scope, init);
                        checker.finish_executable_root(init);
                        Some(inferred)
                    } else if let Some((declaration, index)) = prop_decl.zip(checker.resolved_index)
                    {
                        index
                            .signature(declaration)
                            .map(|signature| signature.result.get())
                    } else if let Some(FunBody::Expr(getter)) = &bp.getter {
                        Some(checker.expr(&property_scope, *getter))
                    } else {
                        None
                    }) else {
                        continue;
                    };
                    checker.declare_enum_entry_property_storage(
                        entry_scope,
                        &bp.name,
                        ty,
                        bp.is_var,
                        EnumEntryStorage {
                            owner: entry_owner,
                            property: selected_property,
                        },
                    );
                    entry_props.push(ScopedProperty {
                        name: bp.name.clone(),
                        ty,
                        owner_storage_ty: None,
                        is_var: bp.is_var,
                        owner: entry_owner,
                        dispatch_receiver_identity: entry_scope.innermost_class_receiver_identity(),
                        class_storage: Some(field as u32),
                        enum_entry_property: Some((selected_property, bp.span)),
                        source_visible: true,
                        source_member: None,
                        stable_declaration: None,
                    });

                    // Entry-body properties are declarations of the synthetic entry subclass, not
                    // ordinary enum members. Check their accessors on the entry's lexical receiver
                    // rung now; the file-level declaration walk has no separate AST declaration to
                    // revisit. Every transient expression fact produced here is consumed by the
                    // selected Pass-2 accessor body and never becomes module identity.
                    let previous_extension_receiver = checker.this_extension_receiver;
                    if let (Some(receiver), Some(reference)) =
                        (extension_receiver, bp.receiver.as_ref())
                    {
                        checker.this_labels.push((
                            bp.name.clone(),
                            receiver,
                            false,
                            Some(ReceiverDeclarationRole::Extension(reference.span)),
                        ));
                        let label_index = checker.this_labels.len() - 1;
                        checker
                            .extension_receiver_labels
                            .push((label_index, reference.span));
                        checker.this_extension_receiver = Some(reference.span);
                    }
                    let context_receivers = bp
                        .context_params
                        .iter()
                        .map(|parameter| {
                            lexical_context_receiver(
                                checker.file,
                                parameter,
                                checker.type_ref_ty(&property_scope, &parameter.ty),
                            )
                        })
                        .collect::<Vec<_>>();
                    let accessor_scope = property_scope.declaration_function_child_with_context(
                        extension_receiver,
                        bp.receiver
                            .as_ref()
                            .map(|receiver| lexical_receiver_declaration(checker.file, receiver)),
                        &context_receivers,
                    );
                    for receiver in &context_receivers {
                        if let Some(name) = receiver.name() {
                            checker.declare(&accessor_scope, name, receiver.ty, false);
                            checker.record_context_declaration(&accessor_scope, name, receiver);
                        }
                    }
                    let field_ty =
                        (bp.receiver.is_none() && bp.context_params.is_empty()).then_some(ty);
                    if check_getter {
                        if let Some(getter) = &bp.getter {
                            let result = accessor_bodies::GetterResult {
                                ty,
                                field: field_ty
                                    .filter(|_| backing_field_binding::getter_declares_field(bp)),
                                declared: bp.ty.is_some(),
                                declaration: None,
                            };
                            checker.check_getter_body(&accessor_scope, bp, getter, result);
                        }
                    }
                    if check_setter {
                        if let Some(setter) = &bp.setter {
                            if let Some(body) = &setter.body {
                                checker.check_setter_body(
                                    &accessor_scope,
                                    bp,
                                    setter,
                                    body,
                                    ty,
                                    field_ty,
                                );
                            }
                        }
                    }
                    if extension_receiver.is_some() {
                        checker.extension_receiver_labels.pop();
                        checker.this_labels.pop();
                    }
                    checker.this_extension_receiver = previous_extension_receiver;
                }
                for (entry_method, bm) in self.file.enum_entry_methods(entry).iter().enumerate() {
                    let (source_member, stable_declaration) =
                        checker.enum_entry_method_declaration(d, entry_index, entry_method, bm);
                    let selected = checker.enum_entry_method_is_selected(
                        d,
                        entry_index,
                        entry_method,
                        bm,
                        default_owned_class,
                    );
                    if !selected {
                        checker.check_unselected_method_annotation_applications(entry_scope, bm);
                        checker.check_bodyless_method_bounds(entry_scope, bm, stable_declaration);
                        *method_check_index += 1;
                        continue;
                    }
                    checker.check_method_in_capture_plan(
                        entry_scope,
                        bm,
                        &entry_props,
                        method_capture_plan,
                        *method_check_index,
                        (source_member, stable_declaration),
                    );
                    *method_check_index += 1;
                }
                let selected_inits = self
                    .file
                    .enum_entry_init_order(entry)
                    .iter()
                    .enumerate()
                    .filter_map(|(step_index, step)| match step {
                        ClassInit::Block(body)
                            if checker.enum_entry_initializer_is_selected(
                                d,
                                entry_index,
                                step_index,
                                *body,
                                default_owned_class,
                            ) =>
                        {
                            Some(*body)
                        }
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                if !selected_inits.is_empty() {
                    // A deferred entry-body `val` is writable only during the entry subclass's
                    // initialization. Keep the ordinary entry scope immutable for methods/accessors,
                    // then shadow just those storage bindings in the init scope with their one-time
                    // assignment capability.
                    let entry_init_scope = entry_scope.child(ScopeKind::Block);
                    for (field, property) in self
                        .file
                        .enum_entry_properties(entry)
                        .iter()
                        .enumerate()
                        .filter(|(_, property)| {
                            !property.is_var
                                && property.init.is_none()
                                && (property.getter.is_none() || property.getter_reads_field)
                                && property.ty.is_some()
                        })
                    {
                        let Some(ty) = entry_props
                            .iter()
                            .rev()
                            .find(|candidate| candidate.name == property.name)
                            .map(|candidate| candidate.ty)
                        else {
                            continue;
                        };
                        let Some(selected_property) =
                            checker.enum_entry_property_for(d, entry_index as u32, field as u32)
                        else {
                            checker.diags.internal_error(
                                property.span,
                                "enum-entry property has no active declaration",
                            );
                            continue;
                        };
                        checker.declare_enum_entry_property_storage(
                            &entry_init_scope,
                            &property.name,
                            ty,
                            true,
                            EnumEntryStorage {
                                owner: entry_owner,
                                property: selected_property,
                            },
                        );
                    }
                    for body in selected_inits {
                        checker.check_initializer_block(&entry_init_scope, body);
                    }
                }
                checker
                    .active_enum_entry_receivers
                    .truncate(active_entry_depth);
                checker.this_labels.truncate(label_depth);
            });
        }
    }

    fn enum_entry_constructor_is_selected(
        &self,
        entry: &AstEnumEntry,
        default_owned_class: bool,
    ) -> bool {
        if self.signature_defaults_only && !default_owned_class {
            self.selected_signature_default_enum_entry_args(entry)
        } else {
            self.selected_body_declarations
                .as_ref()
                .is_none_or(|selected| selected.contains(&entry.span))
        }
    }

    /// Check enum entry constructor arguments (e.g. `RED(0xff0000)`) in a static
    /// classifier-receiver scope (`this` is the nearest companion published by the enum hierarchy).
    pub(super) fn check_enum_entry_constructors(
        &mut self,
        scope: &CheckerScope<'_>,
        cl: &ClassDecl,
        d: DeclId,
        current_owner: Option<TypeName>,
        default_owned_class: bool,
    ) {
        if !cl.is_enum() {
            return;
        }
        let has_selected_entry = cl
            .enum_entries
            .iter()
            .any(|entry| self.enum_entry_constructor_is_selected(entry, default_owned_class));
        if !has_selected_entry {
            return;
        }
        let static_this = current_owner.and_then(|owner| {
            crate::symbol_resolver::classifier_companion_instance(
                &self.fed_source(),
                Ty::obj_name(owner),
            )
        });
        let entry_scope = scope.singleton_receiver_child(
            static_this
                .as_ref()
                .map(|instance| Ty::obj_name(instance.companion)),
        );
        let scope = &entry_scope;
        let previous_static_this = std::mem::replace(&mut self.static_companion_this, static_this);
        let streamed_enum_owner = self
            .active_declarations
            .zip(self.resolved_index)
            .and_then(|(active, index)| active.canonical_classifier_declaration(d, index));
        let enum_signature = streamed_enum_owner.is_none().then(|| {
            current_owner
                .and_then(|owner| {
                    self.module
                        .legacy_symbols()
                        .and_then(|symbols| symbols.class_by_type_name(owner))
                })
                .expect("checked enum has a collected signature")
                .clone()
        });
        let constructor_candidates = if let Some(owner) = streamed_enum_owner {
            self.streamed_source_constructor_candidates(scope, owner, Some(cl))
        } else {
            self.source_constructor_candidates(
                scope,
                Some(cl),
                enum_signature
                    .as_ref()
                    .expect("legacy enum signature must be available"),
            )
        };
        for entry in &cl.enum_entries {
            if !self.enum_entry_constructor_is_selected(entry, default_owned_class) {
                continue;
            }
            self.with_scoped_capture_identities(|checker| {
                // Establish non-contextual argument types before selection, exactly as an ordinary
                // source-constructor call does. Lambdas and callable references remain postponed until
                // the selected parameter supplies their expected shape.
                for &argument in &entry.args {
                    if !checker.file.is_callable_syntax(argument) {
                        checker.expr(scope, argument);
                    }
                }
                let arguments =
                    CtorDelegationCall::new(entry.args.clone(), entry.arg_names.clone(), false);
                let selected = match checker.select_source_constructor(
                    scope,
                    &arguments,
                    &constructor_candidates,
                    false,
                ) {
                    SourceConstructorSelection::Selected { resolved, .. } => {
                        checker.record_whole_array_delegation_arguments(&arguments, &resolved);
                        *resolved
                    }
                    SourceConstructorSelection::NoMatch { rejected, .. } => {
                        if !checker.report_single_constructor_argument_mismatches(
                            scope,
                            &arguments,
                            &constructor_candidates,
                            &rejected,
                        ) {
                            checker.diags.error(
                                entry.span,
                                format!(
                                    "none of the constructors of '{}' can be called with the arguments supplied",
                                    cl.name
                                ),
                            );
                        }
                        for &argument in &entry.args {
                            checker.finish_executable_root(argument);
                        }
                        return;
                    }
                    SourceConstructorSelection::Ambiguous { .. } => {
                        checker.diags.error(
                            entry.span,
                            format!(
                                "overload resolution ambiguity for enum entry '{}' constructor",
                                entry.name
                            ),
                        );
                        for &argument in &entry.args {
                            checker.finish_executable_root(argument);
                        }
                        return;
                    }
                };
                for (source_index, (&argument, &expected)) in
                    entry.args.iter().zip(&selected.argument_types).enumerate()
                {
                    let has_receiver = selected
                        .argument_lambda_receivers
                        .get(source_index)
                        .copied()
                        .unwrap_or(false);
                    let actual = checker.check_argument_expected(
                        scope,
                        argument,
                        expected,
                        has_receiver,
                        None,
                    );
                    if !checker.commit_implicit_integer_coercion(
                        argument,
                        expected,
                        selected
                            .argument_implicit_integer_coercion
                            .get(source_index)
                            .copied()
                            .unwrap_or(false),
                    ) {
                        checker.expect_assignable(
                            expected,
                            actual,
                            checker.span(argument),
                            "enum entry argument",
                        );
                    }
                }
                checker.record_enum_entry_constructor(
                    scope,
                    entry,
                    streamed_enum_owner,
                    enum_signature.as_ref(),
                    selected,
                );
            });
        }
        self.static_companion_this = previous_static_this;
    }

    /// Finish the checked arguments of an enum `entry` and record the constructor it selects with
    /// its declaration-owned classifier identity.
    /// A deferred header does not erase the identity already bound for that same declaration.
    pub(super) fn record_enum_entry_constructor(
        &mut self,
        scope: &CheckerScope<'_>,
        entry: &crate::ast::AstEnumEntry,
        streamed_enum_owner: Option<crate::fir::DeclarationId>,
        enum_signature: Option<&ClassSig>,
        selected: ResolvedCtorDelegation,
    ) {
        for &argument in &entry.args {
            self.finish_executable_root(argument);
        }
        let (primary, stable_declaration) = match &selected.target {
            ResolvedCtorDelegationTarget::ThisPrimary { .. } => (
                true,
                streamed_enum_owner
                    .and_then(|owner| {
                        self.resolved_index?.owned_declaration(
                            owner,
                            crate::fir::DeclarationKind::Constructor,
                            0,
                        )
                    })
                    .or_else(|| {
                        enum_signature
                            .and_then(|signature| signature.primary_constructor_declaration)
                    }),
            ),
            ResolvedCtorDelegationTarget::ThisSecondary { index, .. } => {
                let sibling =
                    u32::try_from(*index + 1).expect("too many enum secondary constructors");
                (
                    false,
                    streamed_enum_owner
                        .and_then(|owner| {
                            self.resolved_index?.owned_declaration(
                                owner,
                                crate::fir::DeclarationKind::Constructor,
                                sibling,
                            )
                        })
                        .or_else(|| {
                            enum_signature.and_then(|signature| {
                                signature
                                    .secondary_constructor_declarations
                                    .get(*index)
                                    .copied()
                                    .flatten()
                            })
                        }),
                )
            }
            ResolvedCtorDelegationTarget::Super { .. } => {
                unreachable!("an enum entry selects a constructor of its enum class")
            }
        };
        // The entry's own annotations (`@OptIn(M::class) ENTRY`) accept what its call needs.
        let entry_policy_depth =
            self.push_declaration_policies(scope, &entry.annotations, &entry.annotation_args);
        self.check_enum_entry_opt_in(entry.span, entry.explicit_call, stable_declaration);
        self.active_lexical_policies.truncate(entry_policy_depth);
        let entry_span = entry.span;
        self.resolved_enum_entry_constructors.insert(
            (entry_span.lo, entry_span.hi),
            ResolvedConstructor::Source {
                // A deferred local enum publishes its classifier identity before its
                // header. The header remains authoritative when it exists; the identity
                // is the owner Pass 2 already bound for that same declaration.
                owner: streamed_enum_owner
                    .and_then(|owner| {
                        let index = self.resolved_index?;
                        index
                            .classifier_header(owner)
                            .map(|header| header.classifier)
                            .or_else(|| index.classifier_identity(owner))
                    })
                    .or_else(|| enum_signature.map(ClassSig::internal_name))
                    .expect("checked enum must have a semantic owner"),
                stable_declaration,
                outer: None,
                primary,
                context_args: selected.context_args,
                declaration_params: selected.target.params().to_vec(),
                params: selected.target.params().to_vec(),
                argument_slots: selected.argument_slots,
                argument_bindings: Vec::new(),
                argument_types: selected.argument_types,
                omitted: selected.omitted,
                vararg: selected.vararg,
                default_masks: selected.default_masks,
            },
        );
    }

    pub(super) fn classifier_enum_entry_ordinal(
        &self,
        owner: TypeName,
        name: &str,
    ) -> Option<usize> {
        self.resolver()
            .classifier(owner)?
            .enum_entries
            .iter()
            .position(|entry| entry == name)
    }

    pub(super) fn classifier_has_enum_entry(&self, owner: TypeName, name: &str) -> bool {
        self.classifier_enum_entry_ordinal(owner, name).is_some()
    }

    /// The enum whose companion is the already-bound receiver value. `Enum.entries` is a
    /// classifier property of the enum, not a member of the companion value. Inspecting the
    /// resolved receiver type preserves a local/property root that shadows the enum spelling.
    pub(super) fn enum_entries_value_classifier(
        &mut self,
        scope: &CheckerScope<'_>,
        receiver: ExprId,
    ) -> Option<TypeName> {
        let companion = self.expr(scope, receiver).non_null().obj_internal()?;
        let owner = companion.nested_owner()?;
        let declaration = self.resolver().classifier(owner)?;
        if !declaration.is_enum() {
            return None;
        }
        let declared_companion = declaration.companion_object.as_ref()?.1;
        (declared_companion == companion).then_some(owner)
    }

    pub(super) fn record_enum_entry(&mut self, expression: ExprId, owner: TypeName, name: &str) {
        let ordinal = self.classifier_enum_entry_ordinal(owner, name);
        if let Some(ordinal) = ordinal.and_then(|ordinal| u32::try_from(ordinal).ok()) {
            if !self.suppress_receiver_capture_accounting {
                if let Some(receiver_identity) = self
                    .active_enum_entry_receivers
                    .innermost_receiver(owner, ordinal)
                {
                    self.implicit_receiver_identity_uses.record(
                        receiver_identity,
                        super::receiver_uses::ReceiverUseSite::Expression(expression),
                    );
                }
            }
            let declaration = self.resolved_index.and_then(|index| {
                let classifier = index.classifier_declaration(owner)?;
                index.owned_declaration(classifier, crate::fir::DeclarationKind::EnumEntry, ordinal)
            });
            self.resolved_enum_entries.insert(
                expression,
                ResolvedEnumEntry {
                    classifier: owner,
                    ordinal,
                    name: name.to_owned(),
                    declaration,
                },
            );
        }
    }

    /// Read `name` as the enum entry an import rung offers. The nearest rung offering a value for
    /// the name decides: one enum entry binds, and an entry tied with any other value of that rung
    /// (another enum's entry, a static field, a top-level property) is kotlinc's ambiguity. A rung
    /// offering only properties is left to property selection, which owns their context arguments.
    pub(super) fn read_imported_enum_entry(
        &mut self,
        expression: ExprId,
        name: &str,
    ) -> Option<Ty> {
        if let Some(ty) = self.imported_classifier_property(expression, name) {
            return Some(ty);
        }
        let mut values = self.resolver().nearest_scope_level_values(name);
        let mut seen = Vec::new();
        values.retain(|value| match value {
            ScopedValue::EnumEntry { owner, name } => {
                let fresh = !seen.contains(&(*owner, name.clone()));
                seen.push((*owner, name.clone()));
                fresh
            }
            ScopedValue::Property(_) => true,
        });
        if !values
            .iter()
            .any(|value| matches!(value, ScopedValue::EnumEntry { .. }))
        {
            return None;
        }
        if let [ScopedValue::EnumEntry { owner, name }] = values.as_slice() {
            let owner = *owner;
            self.record_enum_entry(expression, owner, &name.clone());
            return Some(Ty::obj_name(owner));
        }
        let message = crate::diagnostic_wording::overload_resolution_ambiguity(
            values.iter().map(|value| self.scoped_value_display(value)),
        );
        self.diags.report_error(self.span(expression), message);
        Some(Ty::Error)
    }

    /// kotlinc's rendering of one candidate value: `enum entry SOME: SomeEnum`, a platform
    /// declaration's own label (`static field SOME: String`), or `val SOME: Int`. A candidate list
    /// renders a platform type by its lower bound.
    pub(super) fn scoped_value_display(&self, value: &ScopedValue) -> String {
        match value {
            ScopedValue::EnumEntry { owner, name } => {
                let ty = Ty::obj_name(*owner);
                format!(
                    "enum entry {name}: {}",
                    self.diagnostic_type_name(ty, &[ty])
                )
            }
            ScopedValue::Property(property) => {
                let ty = property.ty.platform_lower_bound();
                property
                    .getter
                    .external_property_identity
                    .and_then(|identity| {
                        self.libraries.external_property_diagnostic_label(
                            identity,
                            &property.name,
                            ty,
                        )
                    })
                    .unwrap_or_else(|| {
                        let keyword = if property.setter.is_some() {
                            "var"
                        } else {
                            "val"
                        };
                        let ty = self.diagnostic_type_name(ty, &[ty]);
                        format!("{keyword} {}: {ty}", property.name)
                    })
            }
        }
    }

    /// `import pkg.SomeEnum.entries` (or an alias of it): the explicit import names the enum's
    /// synthetic classifier property, which has no declaration of its own for the import scope
    /// to bind. The import scope has already resolved the owner path and alias to stable
    /// identities; [`crate::libraries::ImplicitClassifierProperty`] decides what the name is.
    pub(super) fn imported_classifier_property(
        &mut self,
        expression: ExprId,
        name: &str,
    ) -> Option<Ty> {
        let mut targets = self
            .function_import_scope
            .explicit_targets(name)
            .into_iter()
            .filter_map(|(namespace, declared_name)| {
                let crate::symbol_source::SymbolNamespace::Classifier(owner) = namespace else {
                    return None;
                };
                // A property the owner declares itself (a Java static field named `entries`)
                // is the import's value; the synthetic classifier property only fills a gap.
                if self
                    .resolver()
                    .associated_property(owner, &declared_name)
                    .is_some()
                {
                    return None;
                }
                self.classifier_property_for_owner(owner, &declared_name)
            })
            .collect::<Vec<_>>();
        if targets.len() != 1 {
            return None;
        }
        let (owner, property) = targets.pop()?;
        let crate::libraries::ImplicitClassifierProperty::EnumEntries = property.operation;
        let ty = property.ty;
        self.expr_lowers.insert(
            expression,
            ExprLowering::ClassifierPropertyRead {
                owner,
                property: Box::new(property),
            },
        );
        Some(self.set(expression, ty))
    }

    /// The synthetic classifier property on the owner the scope tower already selected.
    ///
    /// The prioritized rung carries that owner. `name` is only the lookup spelling;
    /// [`crate::libraries::ImplicitClassifierProperty`] decides the result.
    pub(super) fn prioritized_classifier_property(
        &mut self,
        expression: ExprId,
        name: &str,
        owner: TypeName,
    ) -> Option<Ty> {
        let (owner, property) = self.classifier_property_for_owner(owner, name)?;
        let crate::libraries::ImplicitClassifierProperty::EnumEntries = property.operation;
        let ty = property.ty;
        self.expr_lowers.insert(
            expression,
            ExprLowering::ClassifierPropertyRead {
                owner,
                property: Box::new(property),
            },
        );
        Some(ty)
    }
}

/// Publish the compact entry inventory into the transitional module table before any inferred
/// companion/member signature is solved, so the ordinary shared resolver exposes entries and the
/// synthetic `values`/`valueOf` callables, whether or not the legacy collector owns the class AST.
pub(super) fn publish_compact_enum_entries(
    headers: &crate::fir::StreamedHeaderModule,
    classifier_types: &crate::fx_hash::HashMap<crate::fir::DeclarationId, TypeName>,
    table: &mut super::SymbolTable,
) {
    for stub in &headers.stubs {
        if stub.kind != crate::fir::DeclarationKind::EnumEntry {
            continue;
        }
        let spelling = stub
            .lookup_name
            .and_then(|name| headers.lookup_names.get(name));
        let owner = headers
            .declarations
            .enclosing_classifier(stub.id, |owner| classifier_types.get(&owner).copied());
        if let Some((spelling, (declaration, classifier))) = spelling.zip(owner) {
            table
                .class_with_declaration_mut(classifier, declaration)
                .expect("a collected enum declaration")
                .declare_enum_entry(spelling);
        }
    }
}
