//! Declaration status from plugins the driver hosts outside the compiler: kotlinc's status phase
//! asks every `FirStatusTransformerExtension` about each declaration, and krusty asks the hosted
//! ones about all of its source declarations at once, before it publishes any header.
//!
//! The declarations sent are classes, their functions, properties and constructors, and top-level
//! callables, with those of local classes and object expressions, which kotlinc's transformers see
//! too. Type aliases, accessors and local variables are not sent.

use crate::diag::{DiagSink, DiagnosticKind, Span};
use crate::fir::{DeclarationFlags, DeclarationId, DeclarationKind, DeclarationStub};
use crate::fx_hash::{HashMap, HashSet};
use crate::plugin_ir::types::{class_name, package_name};
use crate::types::{TypeName, Visibility};
use krusty_plugin_api::fir::{
    AnnotationHeader, ClassHeader, ClassKind, ClassStatus, MemberHeader, MemberKind, MemberStatus,
    Modality, Modifiers, ModuleHeaders, ModuleStatuses, TopLevelHeader,
    Visibility as HeaderVisibility,
};

use super::plugin_status::OpenByDefault;
use super::streaming_signature_bridge::StableMemberIndex;
use super::SymbolTable;

mod header_types;

use header_types::PropertyTypeParameters;

/// What the headers are read from.
pub(super) struct Declarations<'a> {
    pub(super) headers: &'a crate::fir::StreamedHeaderModule,
    pub(super) table: &'a SymbolTable,
    pub(super) classifier_types: &'a HashMap<DeclarationId, TypeName>,
    pub(super) members: &'a StableMemberIndex,
    /// What signature solving typed, and the extension receivers it resolved.
    pub(super) index: &'a crate::fir::ResolvedModuleIndex,
    pub(super) receivers: &'a HashMap<DeclarationId, crate::fir::ResolvedTy>,
    pub(super) suppressed: &'a HashSet<DeclarationId>,
    pub(super) open_by_default: &'a OpenByDefault,
}

/// What a transformer changed of one declaration.
#[derive(Clone, Copy)]
struct Change {
    modality: Option<Option<Modality>>,
    is_override: bool,
}

#[derive(Default)]
pub(super) struct HostedStatuses {
    changes: HashMap<DeclarationId, Change>,
}

impl HostedStatuses {
    pub(super) fn collect(source: &Declarations<'_>, diags: &mut DiagSink) -> HostedStatuses {
        let Some(plugin) = source.table.native_plugins.status_plugin() else {
            return HostedStatuses::default();
        };
        let answered = source.module_headers().and_then(|sent| {
            plugin
                .statuses(&sent.module)
                .map_err(|refusal| refusal.message)
                .and_then(|statuses| sent.changes(statuses))
        });
        match answered {
            Ok(changes) => HostedStatuses { changes },
            // An error in the source leaves a type unresolved, and is reported already.
            Err(_) if diags.has_errors() => HostedStatuses::default(),
            Err(message) => {
                diags.error_kind(Span::new(0, 0), DiagnosticKind::PluginRefusal, message);
                HostedStatuses::default()
            }
        }
    }

    /// The header flags `declaration` publishes: `flags`, with what a transformer changed.
    pub(super) fn status(
        &self,
        declaration: DeclarationId,
        kind: DeclarationKind,
        flags: DeclarationFlags,
    ) -> DeclarationFlags {
        use DeclarationFlags as F;
        let Some(change) = self.changes.get(&declaration) else {
            return flags;
        };
        let flags = flags.with(F::OVERRIDE, change.is_override);
        let Some(modality) = change.modality else {
            return flags;
        };
        let classifier = kind == DeclarationKind::Classifier;
        let is_final = modality == Some(Modality::Final);
        flags
            .with(F::FINAL, is_final)
            .with(F::FINAL_MODIFIER, is_final && classifier)
            .with(F::OPEN, modality == Some(Modality::Open))
            .with(F::ABSTRACT, modality == Some(Modality::Abstract))
            .with(F::SEALED, modality == Some(Modality::Sealed))
    }
}

/// The modifiers a declaration is written with, as a header says them.
fn modifiers(flags: DeclarationFlags) -> Modifiers {
    use DeclarationFlags as F;
    Modifiers {
        companion: flags.has(F::COMPANION),
        inner: flags.has(F::INNER),
        data: flags.has(F::DATA),
        value: super::plugin_status::is_value(flags),
        fun_interface: flags.has(F::FUN_INTERFACE),
        operator: flags.has(F::OPERATOR),
        infix: flags.has(F::INFIX),
        inline: flags.has(F::INLINE),
        suspend: flags.has(F::SUSPEND),
        const_val: flags.has(F::CONST),
        lateinit: flags.has(F::LATEINIT),
    }
}

/// The headers sent, and which declaration each position of them is.
struct Sent {
    module: ModuleHeaders,
    classes: Vec<DeclarationId>,
    members: Vec<Vec<DeclarationId>>,
    callables: Vec<DeclarationId>,
}

impl Sent {
    /// Adds the anonymous object an enum entry's body is, which the headers name only as the entry.
    fn enum_entry_body(
        &mut self,
        headers: &crate::fir::StreamedHeaderModule,
        entry: DeclarationId,
    ) -> Result<usize, String> {
        let owner = headers
            .declarations
            .anchor(entry)
            .and_then(|anchor| anchor.owner)
            .and_then(|owner| self.classes.iter().position(|class| *class == owner));
        let (Some(owner), Some(DeclarationKind::EnumEntry)) =
            (owner, headers.stub(entry).map(|stub| stub.kind))
        else {
            return Err("a source member's class was not among the headers".to_string());
        };
        let entry_name = headers
            .stub(entry)
            .and_then(|stub| headers.source_simple_name(stub))
            .unwrap_or_default()
            .to_string();
        let mut name = self.module.classes[owner].name.clone();
        name.classes.push(entry_name);
        let position = self.module.classes.len();
        self.module.classes.push(ClassHeader {
            name,
            local_name: None,
            kind: ClassKind::AnonymousObject,
            visibility: HeaderVisibility::Local,
            modality: None,
            modifiers: Modifiers::default(),
            annotations: Vec::new(),
            type_parameters: Vec::new(),
            captured_type_parameters: Vec::new(),
            supertypes: Vec::new(),
            members: Vec::new(),
        });
        self.classes.push(entry);
        self.members.push(Vec::new());
        Ok(position)
    }

    /// What differs between the headers sent and `statuses`, which must answer every one of them.
    fn changes(&self, statuses: ModuleStatuses) -> Result<HashMap<DeclarationId, Change>, String> {
        let complete = statuses.classes.len() == self.module.classes.len()
            && statuses.callables.len() == self.module.callables.len()
            && self
                .module
                .classes
                .iter()
                .zip(&statuses.classes)
                .all(|(header, status)| status.members.len() == header.members.len());
        if !complete {
            return Err("the plugin host did not answer every declaration it was sent".to_string());
        }
        let mut changes = HashMap::default();
        let mut record = |declaration, sent: &MemberHeader, got: MemberStatus| {
            let modality = (got.modality != sent.modality).then_some(got.modality);
            if modality.is_some() || got.is_override != sent.is_override {
                changes.insert(
                    declaration,
                    Change {
                        modality,
                        is_override: got.is_override,
                    },
                );
            }
        };
        let mut classes = Vec::new();
        for ((header, status), declarations) in self
            .module
            .classes
            .iter()
            .zip(statuses.classes)
            .zip(&self.members)
        {
            let ClassStatus { modality, members } = status;
            for ((sent, got), declaration) in header.members.iter().zip(members).zip(declarations) {
                record(*declaration, sent, got);
            }
            classes.push((header.modality, modality));
        }
        for ((header, got), declaration) in self
            .module
            .callables
            .iter()
            .zip(statuses.callables)
            .zip(&self.callables)
        {
            record(*declaration, &header.callable, got);
        }
        for ((sent, got), declaration) in classes.into_iter().zip(&self.classes) {
            if sent != got {
                changes.insert(
                    *declaration,
                    Change {
                        modality: Some(got),
                        is_override: false,
                    },
                );
            }
        }
        Ok(changes)
    }
}

impl Declarations<'_> {
    /// Sends the module's declarations to the hosted FIR extensions the frontend asks while it
    /// checks bodies.
    pub(super) fn record_hosted_sources(&self) {
        let Some(queries) = self.table.native_plugins.hosted_queries() else {
            return;
        };
        match self.module_headers() {
            Ok(sent) => queries.sources(&sent.module),
            Err(message) => queries.refuse(message),
        }
    }

    fn module_headers(&self) -> Result<Sent, String> {
        let mut sent = Sent {
            module: ModuleHeaders::default(),
            classes: Vec::new(),
            members: Vec::new(),
            callables: Vec::new(),
        };
        let mut class_positions = HashMap::default();
        let generics = PropertyTypeParameters::read(self.table);
        for stub in &self.headers.stubs {
            if stub.kind != DeclarationKind::Classifier {
                continue;
            }
            let Some(&classifier) = self.classifier_types.get(&stub.id) else {
                continue;
            };
            class_positions.insert(stub.id, sent.module.classes.len());
            sent.module
                .classes
                .push(self.class_header(stub, classifier)?);
            sent.classes.push(stub.id);
            sent.members.push(Vec::new());
        }
        for stub in &self.headers.stubs {
            let kind = match stub.kind {
                DeclarationKind::Function => MemberKind::Function,
                DeclarationKind::Property if stub.flags.has(DeclarationFlags::MUTABLE) => {
                    MemberKind::Var
                }
                DeclarationKind::Property => MemberKind::Val,
                // Which constructor it is, its class says.
                DeclarationKind::Constructor => MemberKind::SecondaryConstructor,
                DeclarationKind::Classifier
                | DeclarationKind::EnumEntry
                | DeclarationKind::TypeAlias
                | DeclarationKind::Accessor
                | DeclarationKind::Initializer => continue,
            };
            if self.suppressed.contains(&stub.id)
                || stub.flags.has(DeclarationFlags::COMPILER_GENERATED)
                || stub
                    .flags
                    .has(DeclarationFlags::GENERATED_STRUCTURAL_MEMBER)
            {
                continue;
            }
            let owner = self
                .headers
                .declarations
                .anchor(stub.id)
                .and_then(|anchor| anchor.owner);
            match owner {
                None => {
                    let package = self
                        .headers
                        .sources
                        .get(stub.source)
                        .expect("every stable source identity must retain its package")
                        .package;
                    sent.module.callables.push(TopLevelHeader {
                        package: package_name(package),
                        callable: self.member_header(stub, kind, &generics)?,
                    });
                    sent.callables.push(stub.id);
                }
                Some(owner) => {
                    let position = match class_positions.get(&owner) {
                        Some(&position) => position,
                        None => {
                            let position = sent.enum_entry_body(self.headers, owner)?;
                            class_positions.insert(owner, position);
                            position
                        }
                    };
                    let mut header = self.member_header(stub, kind, &generics)?;
                    if stub.kind == DeclarationKind::Constructor && self.is_primary(owner, stub.id)
                    {
                        header.kind = MemberKind::PrimaryConstructor;
                        if sent.module.classes[position].kind == ClassKind::AnonymousObject {
                            header.visibility = HeaderVisibility::Private;
                        }
                    }
                    sent.module.classes[position].members.push(header);
                    sent.members[position].push(stub.id);
                }
            }
        }
        Ok(sent)
    }

    /// The resolved annotation classes `stub` states.
    fn annotations(&self, stub: &DeclarationStub) -> Vec<TypeName> {
        self.members
            .stated(self.table, self.headers, self.classifier_types, stub)
    }

    /// `stub`'s annotations as a header states them. The resolved arguments are not sent yet.
    fn bare_annotations(&self, stub: &DeclarationStub) -> Vec<AnnotationHeader> {
        self.annotations(stub)
            .into_iter()
            .map(|class| AnnotationHeader::bare(class_name(class)))
            .collect()
    }

    fn is_primary(&self, owner: DeclarationId, constructor: DeclarationId) -> bool {
        self.classifier_types
            .get(&owner)
            .and_then(|name| self.table.class_with_declaration(*name, owner))
            .is_some_and(|class| class.primary_constructor_declaration == Some(constructor))
    }

    /// The flags `stub` publishes before any hosted transformer runs.
    fn flags(&self, stub: &DeclarationStub) -> DeclarationFlags {
        self.open_by_default
            .status(self.headers, stub.id, stub.kind, stub.flags)
    }

    fn class_header(
        &self,
        stub: &DeclarationStub,
        classifier: TypeName,
    ) -> Result<ClassHeader, String> {
        use DeclarationFlags as F;
        let flags = self.flags(stub);
        let local = flags.has(F::LOCAL_CLASS);
        let kind = if flags.has(F::ANONYMOUS_OBJECT) {
            ClassKind::AnonymousObject
        } else if flags.has(F::ANNOTATION_CLASS) {
            ClassKind::Annotation
        } else if flags.has(F::INTERFACE) {
            ClassKind::Interface
        } else if flags.has(F::ENUM) {
            ClassKind::Enum
        } else if flags.has(F::SINGLETON) {
            ClassKind::Object
        } else {
            ClassKind::Class
        };
        // A classifier's `FINAL` is its default; only a written `final` is one.
        let modality = if flags.has(F::SEALED) {
            Some(Modality::Sealed)
        } else if flags.has(F::FINAL_MODIFIER) {
            Some(Modality::Final)
        } else if flags.has(F::OPEN) {
            Some(Modality::Open)
        } else if flags.has(F::ABSTRACT) && kind != ClassKind::Interface {
            Some(Modality::Abstract)
        } else {
            None
        };
        let types = self.class_types(stub, classifier)?;
        Ok(ClassHeader {
            name: class_name(classifier),
            local_name: (local && kind != ClassKind::AnonymousObject)
                .then(|| self.local_name(stub)),
            kind,
            visibility: if local {
                HeaderVisibility::Local
            } else {
                visibility(stub.visibility)
            },
            modality,
            modifiers: modifiers(flags),
            annotations: self.bare_annotations(stub),
            type_parameters: types.type_parameters,
            captured_type_parameters: types.captured_type_parameters,
            supertypes: types.supertypes,
            members: Vec::new(),
        })
    }

    /// The names the source writes for a local class and the local classes it is nested in.
    fn local_name(&self, stub: &DeclarationStub) -> Vec<String> {
        let mut names = Vec::new();
        let mut next = Some(stub);
        while let Some(class) = next {
            names.push(
                self.headers
                    .classifier_source_spelling(class.id)
                    .unwrap_or_default()
                    .to_string(),
            );
            next = self
                .headers
                .declarations
                .anchor(class.id)
                .and_then(|anchor| anchor.owner)
                .and_then(|owner| self.headers.stub(owner))
                .filter(|owner| {
                    owner.kind == DeclarationKind::Classifier
                        && owner.flags.has(DeclarationFlags::LOCAL_CLASS)
                });
        }
        names.reverse();
        names
    }

    fn member_header(
        &self,
        stub: &DeclarationStub,
        kind: MemberKind,
        generics: &PropertyTypeParameters,
    ) -> Result<MemberHeader, String> {
        use DeclarationFlags as F;
        let flags = self.flags(stub);
        let modality = if flags.has(F::FINAL) {
            Some(Modality::Final)
        } else if flags.has(F::ABSTRACT) {
            Some(Modality::Abstract)
        } else if flags.has(F::OPEN) {
            Some(Modality::Open)
        } else {
            None
        };
        let mut header = MemberHeader {
            kind,
            name: stub
                .lookup_name
                .and_then(|name| self.headers.lookup_names.get(name))
                .unwrap_or_default()
                .to_string(),
            visibility: visibility(stub.visibility),
            modality,
            is_override: flags.has(F::OVERRIDE),
            modifiers: modifiers(flags),
            // kotlinc's status phase reaches a local class's members before their annotations are
            // resolved, so no predicate matches them.
            annotations: if flags.has(F::LOCAL_CLASS) {
                Vec::new()
            } else {
                self.bare_annotations(stub)
            },
            type_parameters: Vec::new(),
            context_parameters: Vec::new(),
            receiver: None,
            parameters: Vec::new(),
            ty: None,
        };
        self.member_types(stub, &mut header, generics)
            .map_err(|what| format!("cannot show the plugin `{}`: {what}", header.name))?;
        Ok(header)
    }
}

fn visibility(visibility: Visibility) -> HeaderVisibility {
    match visibility {
        Visibility::Public => HeaderVisibility::Public,
        Visibility::Internal => HeaderVisibility::Internal,
        Visibility::Protected => HeaderVisibility::Protected,
        Visibility::Private => HeaderVisibility::Private,
        Visibility::PackagePrivate => unreachable!("Kotlin source declares no package-private"),
    }
}
