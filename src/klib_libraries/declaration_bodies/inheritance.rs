//! Members a class inherits without overriding them.
//!
//! A producer serializes no fake override: the linker rebuilds a member a class inherits without
//! overriding it, as kotlinc's fake-override builder does. A call symbol or an override edge
//! naming one stands for the members with the same member identity in the declaring class's
//! direct supertypes, followed until each reaches a serialized declaration. kotlinc's member ids
//! hash the member's own mangled signature, never its owner, so an inherited member keeps them in
//! every class.

mod applied_member;
mod member_keys;
mod most_specific;

use super::{ir_signature, signature_links, KlibCalleeOrigin, KlibDeclarationBodies};
use crate::fx_hash::HashSet;
use crate::libraries::{KlibDeclarationSignature, KlibDependencyCallable};
use crate::metadata::id_signature::{KlibAccessorIdSignature, KlibPublicIdSignature};
use crate::metadata::klib_ir::semantic_types::{
    function_classifier_supertypes, is_function_classifier_member,
};
use crate::metadata::klib_ir::tree::{KlibIrArena, KlibIrClass, KlibIrMember, KlibIrType};
use crate::metadata::klib_ir::{ClassAt, KlibIrModuleTrees, KlibIrSignature, KlibIrSymbol};

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub(super) enum ClassScope {
    ProducerGraph,
    SerializedReference,
}

/// The question a class lookup answers, with the signature it asks about.
#[derive(Clone, Eq, Hash, PartialEq)]
pub(super) enum ClassQuery {
    /// The class serialized at the signature.
    Signature(KlibPublicIdSignature),
    /// The class owning the member the signature names.
    OwnerOf(KlibPublicIdSignature),
}

/// A class lookup: the module asking, its scope, and the question.
pub(super) type ClassSiteQuestion = (usize, ClassScope, ClassQuery);

/// The library and class a lookup selects.
pub(super) type ClassSiteAnswer = Result<Option<(usize, ClassAt)>, ()>;

impl KlibDeclarationBodies {
    /// The public member the file-local fake override `signature` of `module` stands for: a
    /// member a class private to its file inherits from a public superclass, which is a call of
    /// that provider member. `Ok(None)` when `signature` is no fake override, inherits no single
    /// declaration, or inherits one the library keeps private to its file. A walk that cannot
    /// read the hierarchy is an error, not one of those answers.
    pub(crate) fn module_inherited_public_member(
        &self,
        module: &str,
        signature: &KlibIrSignature,
    ) -> Result<Option<KlibIrSignature>, &'static str> {
        let Some(&library) = self.modules.get(module) else {
            return Ok(None);
        };
        // The fake override's id is the one it would have in a public class.
        if self.libraries[library]
            .file_private_identity(signature)
            .is_none()
        {
            return Ok(None);
        }
        // A member the class declares is its own declaration, which no walk resolves.
        if self.libraries[library].local_function(signature).is_some() {
            return Ok(None);
        }
        // The walk starts at the call's own file-local signature: it names the file, and so the
        // class private to it that inherits the member, which its public-form id alone cannot.
        let KlibIrSignature::FileLocal { file, slot } = *signature else {
            return Ok(None);
        };
        let Ok(inherited) = <[KlibDependencyCallable; 1]>::try_from(self.overridden_declarations(
            module,
            &KlibDeclarationSignature::FileLocal { file, slot },
        )?) else {
            return Ok(None);
        };
        let [inherited] = inherited;
        let KlibCalleeOrigin::Exact(_) =
            self.callee_origin(&inherited.module, &inherited.declaration)
        else {
            return Ok(None);
        };
        Ok(match inherited.declaration {
            KlibDeclarationSignature::Public(public) => Some(KlibIrSignature::Public(public)),
            KlibDeclarationSignature::Accessor(accessor) => {
                Some(KlibIrSignature::Accessor(accessor))
            }
            KlibDeclarationSignature::FileLocal { .. } => None,
        })
    }

    /// The one serialized declaration the fake override `declaration` inherits. Of several
    /// inherited declarations, only one with a body is the implementation it inherits; more than
    /// one is ambiguous. When none has a body, the fake override is abstract and stands for the
    /// most specific of them (`most_specific`).
    pub(super) fn inherited_origin(
        &self,
        body_module: &str,
        declaration: &KlibDeclarationSignature,
    ) -> KlibCalleeOrigin {
        // A language-declared function classifier has no serialized class: its members are the
        // ones its declared supertypes provide.
        let class = match self.member_class(body_module, declaration) {
            Ok(Some((arena, class, _))) => Some((arena, class)),
            Ok(None)
                if language_function_supertypes(declaration).is_empty()
                    && self
                        .metadata_class_supertypes(body_module, declaration)
                        .is_empty() =>
            {
                return KlibCalleeOrigin::Missing
            }
            Ok(None) => None,
            Err(()) => return KlibCalleeOrigin::Ambiguous,
        };
        let found = match self.inherited(body_module, declaration) {
            Ok(found) => found,
            Err(()) => return KlibCalleeOrigin::Ambiguous,
        };
        match found.as_slice() {
            [] => KlibCalleeOrigin::Missing,
            [one] => KlibCalleeOrigin::Exact(one.clone()),
            several => {
                // The origin of a fake override is the declaration it IS, so a class body that
                // overrides an interface default is a legitimate origin and any set of bodies is
                // reduced to those no other overrides. The implementation walk below
                // (`inherited_implementations`) instead decides what a class inherits: there a class body
                // among several stays ambiguous and only interface defaults are reduced.
                let implemented = several
                    .iter()
                    .filter(|identity| self.function_has_body(identity) == Some(true))
                    .cloned()
                    .collect::<Vec<_>>();
                let Ok(implemented) = self.without_overridden(implemented) else {
                    return KlibCalleeOrigin::Ambiguous;
                };
                match (implemented.as_slice(), class) {
                    ([one], _) => KlibCalleeOrigin::Exact(one.clone()),
                    ([], Some(class)) => self.most_specific(body_module, class, several),
                    _ => KlibCalleeOrigin::Ambiguous,
                }
            }
        }
    }

    /// Whether a library of the producer graph declares the class `class` in its metadata alone.
    fn is_metadata_class(&self, body_module: &str, class: &KlibPublicIdSignature) -> bool {
        let key = class.declaration_path();
        self.body_provider_modules(body_module)
            .iter()
            .filter_map(|module| self.modules.get(module))
            .any(|&library| self.metadata_classes[library].contains_key(&key))
    }

    /// The direct supertypes of the class a member `declaration` belongs to, when a library of the
    /// producer graph declares that class in its metadata alone.
    fn metadata_class_supertypes(
        &self,
        body_module: &str,
        declaration: &KlibDeclarationSignature,
    ) -> Vec<KlibPublicIdSignature> {
        let Some(member) = declaring_member(declaration) else {
            return Vec::new();
        };
        let Some(owner) = member.owner_path() else {
            return Vec::new();
        };
        let key = owner;
        let mut supertypes = Vec::new();
        for module in self.body_provider_modules(body_module) {
            let Some(&library) = self.modules.get(&module) else {
                continue;
            };
            if let Some(found) = self.metadata_classes[library].get(&key) {
                supertypes.extend(found.iter().cloned());
            }
        }
        supertypes
    }

    /// The declarations a serialized override edge of a body in `body_module` overrides: the
    /// declaration it names, or those a fake override it names inherits.
    pub(crate) fn overridden_declarations(
        &self,
        body_module: &str,
        declaration: &KlibDeclarationSignature,
    ) -> Result<Vec<KlibDependencyCallable>, &'static str> {
        match self.callee_origin(body_module, declaration) {
            KlibCalleeOrigin::Exact(identity) => return Ok(vec![identity]),
            KlibCalleeOrigin::Ambiguous => {
                return Err("an overridden declaration has more than one producer")
            }
            KlibCalleeOrigin::Missing => {}
        }
        let mut builtin = Vec::new();
        let found = self
            .inherited_through(body_module, declaration, &mut builtin)
            .map_err(|()| "an overridden declaration's class is not unique")?;
        // A member the compiler declares on a builtin function classifier has no serialized
        // declaration to name; the target realizes it.
        if found.is_empty() && !builtin.is_empty() {
            return Ok(found);
        }
        if found.is_empty() {
            return Err("an overridden declaration reaches no serialized declaration");
        }
        Ok(found)
    }

    /// The members of builtin function classifiers that `declaration`, a member no library
    /// serializes, inherits: `ComposableLambda.invoke` inherits `Function2.invoke` from the
    /// function supertype its class declares.
    pub(crate) fn inherited_function_classifier_members(
        &self,
        body_module: &str,
        declaration: &KlibDeclarationSignature,
    ) -> Vec<KlibPublicIdSignature> {
        let mut builtin = Vec::new();
        match self.inherited_through(body_module, declaration, &mut builtin) {
            Ok(_) => builtin,
            // An ambiguous hierarchy inherits no one function classifier member.
            Err(()) => Vec::new(),
        }
    }

    /// The declarations an override edge of a body in `body_module` overrides, as
    /// [`Self::overridden_declarations`], and every declaration those override in turn:
    /// `EmptyList.isEmpty` overrides `List.isEmpty` and, through it, `Collection.isEmpty`.
    pub(crate) fn overridden_closure(
        &self,
        body_module: &str,
        declaration: &KlibDeclarationSignature,
    ) -> Result<Vec<KlibDependencyCallable>, &'static str> {
        let mut found = self.overridden_declarations(body_module, declaration)?;
        self.extend_overridden_closure(&mut found)?;
        Ok(found)
    }

    /// Append to `found` every declaration those in it override, directly or in turn.
    fn extend_overridden_closure(
        &self,
        found: &mut Vec<KlibDependencyCallable>,
    ) -> Result<(), &'static str> {
        let mut next = 0;
        while let Some(identity) = found.get(next).cloned() {
            next += 1;
            let Some((_, function)) = member_keys::member_function(self, &identity) else {
                continue;
            };
            for symbol in &function.overridden {
                let overridden = match member_signature(&symbol.signature) {
                    Some(overridden) => {
                        self.overridden_declarations(&identity.module, &overridden)?
                    }
                    None => {
                        member_keys::member_identity(self, &identity.module, &symbol.signature)?
                            .into_iter()
                            .collect()
                    }
                };
                for overridden in overridden {
                    if !found.contains(&overridden) {
                        found.push(overridden);
                    }
                }
            }
        }
        Ok(())
    }

    /// Every serialized declaration the member `declaration` of a class stands for: itself when
    /// a module serializes it, else each declaration its fake override inherits; and, as
    /// kotlinc's fake-override builder does, the member each other direct supertype of the
    /// class (`supertypes`) declares with the same signature, which the class's member
    /// overrides although the serialized overridden symbols name only one declaration.
    pub(crate) fn inherited_declarations(
        &self,
        body_module: &str,
        declaration: &KlibDeclarationSignature,
        supertypes: &[KlibPublicIdSignature],
    ) -> Result<Vec<KlibDependencyCallable>, ()> {
        let mut found = self.inherited(body_module, declaration)?;
        for supertype in supertypes {
            let Some(member) = as_member_of(declaration, supertype) else {
                continue;
            };
            if member == *declaration {
                continue;
            }
            for inherited in self.inherited(body_module, &member)? {
                if !found.contains(&inherited) {
                    found.push(inherited);
                }
            }
        }
        // Each of them overrides the declarations it redeclares in turn.
        self.extend_overridden_closure(&mut found).map_err(|_| ())?;
        Ok(found)
    }

    /// The nearest declaration the function `identity` overrides that declares a default, when
    /// `identity` itself is an override: a call leaving such a parameter out reaches the default
    /// through that declaration, while the override stays the selected callee.
    pub(crate) fn inherited_defaults_supplier(
        &self,
        identity: &KlibDependencyCallable,
    ) -> Result<Option<KlibPublicIdSignature>, &'static str> {
        let Some((_, declaration)) = self.function(identity) else {
            return Ok(None);
        };
        let mut overridden = Vec::new();
        for symbol in &declaration.overridden {
            let signature = match member_signature(&symbol.signature) {
                Some(signature) => signature,
                // A member of a class private to its library file names its overridden
                // declaration by file-local slot. Only a declaration that supplies a default
                // could answer here, and a file-local one has no public signature to name.
                None => {
                    let KlibIrSignature::FileLocal { .. } = &symbol.signature else {
                        return Err("an override names a declaration that is not a member");
                    };
                    let (_, local) = self
                        .module_local_function(&identity.module, &symbol.signature)
                        .ok_or("an override names a declaration that is not a member")?;
                    if local.declares_default() {
                        return Err(
                            "an override of a file-local declaration that declares a default",
                        );
                    }
                    continue;
                }
            };
            for found in self.overridden_closure(&identity.module, &signature)? {
                if !overridden.contains(&found) {
                    overridden.push(found);
                }
            }
        }
        for found in overridden {
            let declares = self
                .function(&found)
                .is_some_and(|(_, function)| function.declares_default());
            if let (true, KlibDeclarationSignature::Public(public)) = (declares, &found.declaration)
            {
                return Ok(Some(public.clone()));
            }
        }
        Ok(None)
    }

    /// Every serialized declaration the fake override `declaration` inherits, through each
    /// direct supertype of its declaring class until a serialized declaration is reached.
    fn inherited(
        &self,
        body_module: &str,
        declaration: &KlibDeclarationSignature,
    ) -> Result<Vec<KlibDependencyCallable>, ()> {
        self.inherited_through(body_module, declaration, &mut Vec::new())
    }

    /// [`Self::inherited`], recording in `builtin` each member of a builtin function classifier
    /// the walk reached. The compiler declares that member and no library serializes it.
    fn inherited_through(
        &self,
        body_module: &str,
        declaration: &KlibDeclarationSignature,
        builtin: &mut Vec<KlibPublicIdSignature>,
    ) -> Result<Vec<KlibDependencyCallable>, ()> {
        let mut found = Vec::new();
        // Breadth first, each class's supertypes in their declared order: the order kotlinc's
        // fake-override builder meets the inherited declarations in.
        // A member a class private to its file inherits is queued with that class's own
        // file-local signature, which the supertype named: it is resolved once, there.
        let mut pending = std::collections::VecDeque::from([(
            declaration.clone(),
            applied_member::Application::default(),
            None::<KlibIrSignature>,
        )]);
        let mut visited = HashSet::default();
        while let Some((declaration, application, private_class)) = pending.pop_front() {
            if !visited.insert((declaration.clone(), private_class.clone())) {
                continue;
            }
            // The root is the fake override itself, which no module serializes.
            match self.callee_origin(body_module, &declaration) {
                KlibCalleeOrigin::Exact(identity) => {
                    if !found.contains(&identity) {
                        found.push(identity);
                    }
                    continue;
                }
                KlibCalleeOrigin::Ambiguous => return Err(()),
                KlibCalleeOrigin::Missing => {}
            }
            // A member a class private to its file declares has the identity it would have in a
            // public class; the class's own function is serialized under a file-local signature.
            if self.declares_file_private_member(body_module, &declaration) {
                let identity = KlibDependencyCallable {
                    module: body_module.to_owned(),
                    declaration,
                };
                if !found.contains(&identity) {
                    found.push(identity);
                }
                continue;
            }
            let resolved = match &private_class {
                Some(local) => self
                    .module_local_class(body_module, local)
                    .map(|(arena, class)| (arena, class, declaration.clone())),
                None => self.member_class(body_module, &declaration)?,
            };
            let Some((arena, class, member)) = resolved else {
                if let KlibDeclarationSignature::Public(member) = &declaration {
                    if is_function_classifier_member(member) {
                        builtin.push(member.clone());
                    }
                }
                // A class no tree serializes states its supertypes elsewhere: the language for
                // a function classifier, the library's metadata for an interop struct.
                let supertypes = language_function_supertypes(&declaration)
                    .into_iter()
                    .chain(self.metadata_class_supertypes(body_module, &declaration));
                pending.extend(supertypes.filter_map(|supertype| {
                    let inherited = as_member_of(&declaration, &supertype)?;
                    // A supertype an interop library declares keeps the interop flag its members
                    // are signed with; any other serialized its members without it.
                    let inherited = if self.is_metadata_class(body_module, &supertype) {
                        inherited
                    } else {
                        outside_interop_library(&inherited)
                    };
                    Some((inherited, applied_member::Application::default(), None))
                }));
                continue;
            };
            let application = application.rooted_at(class);
            for &supertype in &class.supertypes {
                let KlibIrType::Simple { classifier, .. } = arena.ty(supertype) else {
                    continue;
                };
                // A supertype private to its file is named by the public identity it would have.
                let private_supertype = match &classifier.signature {
                    KlibIrSignature::FileLocal { .. } => {
                        self.module_file_private_class_identity(body_module, &classifier.signature)
                    }
                    _ => None,
                };
                let supertype_signature = match (&classifier.signature, &private_supertype) {
                    (KlibIrSignature::Public(public), _) | (_, Some(public)) => public,
                    _ => continue,
                };
                let applied = match self.declaring_class_of(body_module, supertype_signature)? {
                    Some((_, supertype_class)) => {
                        let parameters = supertype_class
                            .type_parameters
                            .iter()
                            .map(|parameter| parameter.base.symbol.clone())
                            .collect::<Vec<_>>();
                        application.of_supertype(arena, supertype, &parameters, &|signature| {
                            self.module_file_private_class_identity(body_module, signature)
                        })
                    }
                    None => applied_member::Application::default(),
                };
                let private_class = private_supertype
                    .is_some()
                    .then(|| classifier.signature.clone());
                pending.extend(
                    as_member_of(&member, supertype_signature)
                        .map(|inherited| (inherited, applied.clone(), private_class)),
                );
                // A fake override's id hashes the parameters as the inheriting class applies the
                // supertype's arguments, so the supertype's own declaration of the member is the
                // one whose applied id it is.
                if let Some((supertype_arena, supertype_class)) =
                    self.declaring_class_of(body_module, supertype_signature)?
                {
                    pending.extend(
                        self.declared_with_applied_id(
                            body_module,
                            supertype_arena,
                            supertype_class,
                            &member,
                            &applied,
                        )
                        .into_iter()
                        .map(|(declaration, application)| (declaration, application, None)),
                    );
                }
            }
        }
        Ok(found)
    }

    /// The supertype class's own declarations of the member `member` names, those whose parameters
    /// as `applied` writes them give `member`'s id.
    fn declared_with_applied_id(
        &self,
        body_module: &str,
        arena: &KlibIrArena,
        class: &KlibIrClass,
        member: &KlibDeclarationSignature,
        applied: &applied_member::Application,
    ) -> Vec<(KlibDeclarationSignature, applied_member::Application)> {
        let KlibDeclarationSignature::Public(wanted) = member else {
            return Vec::new();
        };
        let (Some(name), Some(id)) = (wanted.declaration().segments().last(), wanted.member_id())
        else {
            return Vec::new();
        };
        class
            .members
            .iter()
            .flat_map(|member| member_functions(arena, member))
            .filter(|function| function.name == *name)
            .filter(|function| {
                applied.member_id(arena, function, &|signature| {
                    self.module_file_private_class_identity(body_module, signature)
                }) == Some(id)
            })
            .filter_map(|function| member_signature(&function.base.symbol.signature))
            .map(|declaration| (declaration, applied_member::Application::default()))
            .collect()
    }

    /// The members the class `class` (serialized at `signature` in `arena`) inherits from its
    /// supertypes, direct or not, without overriding them, each with the one inherited
    /// declaration that has a body and the bodyless declarations it implements with it:
    /// `AbstractList` implements `List.contains` with `AbstractCollection.contains`, and a
    /// subclass of `AbstractMutableList` implements `List.isEmpty`, which it reaches only through
    /// `MutableList`, with `AbstractCollection.isEmpty`. An interface default that nothing else
    /// declares implements itself: `CombinedContext` implements `CoroutineContext.plus` with it.
    pub(crate) fn inherited_implementations(
        &self,
        body_module: &str,
        arena: &KlibIrArena,
        class: &KlibIrClass,
    ) -> Result<Vec<(KlibDependencyCallable, Vec<KlibDependencyCallable>)>, &'static str> {
        let key = |function| member_keys::function_key(self, body_module, function);
        let declared = class
            .members
            .iter()
            .flat_map(|member| member_functions(arena, member))
            .filter(|function| !function.constructor)
            .filter_map(key)
            .collect::<HashSet<_>>();
        let mut found: Vec<(KlibDependencyCallable, Vec<KlibDependencyCallable>)> = Vec::new();
        let mut met = HashSet::default();
        // Every supertype once, nearest first: a member a supertype redeclares is met through it
        // before the declaration it redeclares.
        let mut pending = class
            .supertypes
            .iter()
            .map(|&supertype| (arena, supertype))
            .collect::<std::collections::VecDeque<_>>();
        let mut visited = HashSet::default();
        while let Some((supertype_arena, supertype)) = pending.pop_front() {
            let Some((interface_arena, interface)) =
                self.supertype_class(body_module, supertype_arena, supertype, &mut visited)?
            else {
                continue;
            };
            pending.extend(
                interface
                    .supertypes
                    .iter()
                    .map(|&supertype| (interface_arena, supertype)),
            );
            for function in interface
                .members
                .iter()
                .flat_map(|member| member_functions(interface_arena, member))
                .filter(|function| !function.constructor)
                // A private member is not inherited: it is no declaration a subclass implements
                // and no fake override of it exists.
                .filter(|function| {
                    crate::metadata::semantic::declaration_visibility(function.base.flags)
                        != crate::types::Visibility::Private
                })
            {
                let Some(member) = key(function) else {
                    continue;
                };
                if declared.contains(&member) || !met.insert(member.clone()) {
                    continue;
                }
                let declarations =
                    self.fake_override_closure(body_module, arena, class, &member)?;
                let with_body = declarations
                    .iter()
                    .filter(|identity| {
                        member_keys::member_function(self, identity)
                            .is_some_and(|(_, function)| function.body.is_some())
                    })
                    .cloned()
                    .collect::<Vec<_>>();
                // Of several bodies, only interface defaults resolve to the most derived one; a
                // body of a class among them stays ambiguous.
                let all_interface_defaults = with_body.iter().all(|identity| {
                    matches!(
                        self.member_owner(identity),
                        crate::klib_libraries::LocatedMember::One { class, .. }
                            if crate::metadata::semantic::class_kind(class.base.flags)
                                == crate::libraries::TypeKind::Interface
                    )
                });
                if with_body.len() > 1 && !all_interface_defaults {
                    continue;
                }
                let most_derived = self.without_overridden(with_body)?;
                let [body] = most_derived.as_slice() else {
                    continue;
                };
                let body = body.clone();
                let mut implemented = declarations
                    .into_iter()
                    .filter(|identity| *identity != body)
                    .collect::<Vec<_>>();
                // An interface default implements itself for the class, whether or not it also
                // implements declarations it overrides: the class's instances reach it through
                // the interface it declares (`CoroutineContext.Element.get` overrides
                // `CoroutineContext.get`, and a call through either reaches that one body). A
                // body a superclass declares is inherited only for the declarations it implements.
                if self.is_interface_member(&body) && !implemented.contains(&body) {
                    implemented.push(body.clone());
                }
                if implemented.is_empty() {
                    if crate::metadata::semantic::class_kind(interface.base.flags)
                        != crate::libraries::TypeKind::Interface
                    {
                        continue;
                    }
                    implemented.push(body.clone());
                }
                if !found.iter().any(|(known, _)| *known == body) {
                    found.push((body, implemented));
                }
            }
        }
        Ok(found)
    }

    /// Whether `identity` is declared by an interface, so a class inheriting it reaches it
    /// through that interface.
    fn is_interface_member(&self, identity: &KlibDependencyCallable) -> bool {
        matches!(
            self.member_owner(identity),
            crate::klib_libraries::LocatedMember::One { class, .. }
                if crate::metadata::semantic::class_kind(class.base.flags)
                    == crate::libraries::TypeKind::Interface
        )
    }

    /// `declarations` without those another of them overrides, directly or through the
    /// declarations it overrides in turn: the default `ContinuationInterceptor.get` that
    /// overrides `CoroutineContext.Element.get` is the one a class inheriting both implements.
    fn without_overridden(
        &self,
        declarations: Vec<KlibDependencyCallable>,
    ) -> Result<Vec<KlibDependencyCallable>, &'static str> {
        // One declaration has no other to be overridden by.
        if declarations.len() < 2 {
            return Ok(declarations);
        }
        let mut overridden = Vec::new();
        for identity in &declarations {
            let mut found = vec![identity.clone()];
            self.extend_overridden_closure(&mut found)?;
            overridden.extend(found.into_iter().skip(1));
        }
        Ok(declarations
            .into_iter()
            .filter(|identity| !overridden.contains(identity))
            .collect())
    }

    /// The class the supertype `supertype` of a class serialized in `arena` names, unless an
    /// earlier step of the same walk met it: a public class under the link policy, or a class
    /// private to its file, which only its producer can serialize.
    fn supertype_class<'a>(
        &'a self,
        body_module: &str,
        arena: &'a KlibIrArena,
        supertype: crate::metadata::klib_ir::tree::KlibIrTypeId,
        visited: &mut HashSet<KlibIrSignature>,
    ) -> Result<Option<(&'a KlibIrArena, &'a KlibIrClass)>, &'static str> {
        let KlibIrType::Simple { classifier, .. } = arena.ty(supertype) else {
            return Ok(None);
        };
        if !visited.insert(classifier.signature.clone()) {
            return Ok(None);
        }
        match &classifier.signature {
            KlibIrSignature::Public(signature) => self
                .declaring_class_of(body_module, signature)
                .map_err(|()| "a supertype is serialized twice"),
            local @ KlibIrSignature::FileLocal { .. } => {
                Ok(self.module_local_class(body_module, local))
            }
            KlibIrSignature::Accessor(_) | KlibIrSignature::TypeParameter { .. } => Ok(None),
        }
    }

    /// The declarations the fake override of `member` in the class `class` (serialized in
    /// `arena`) overrides, and every declaration those override in turn. The fake override
    /// overrides, on each path through the class's supertypes, the first supertype's own
    /// declaration of the member, as kotlinc's fake-override builder does.
    fn fake_override_closure(
        &self,
        body_module: &str,
        arena: &KlibIrArena,
        class: &KlibIrClass,
        member: &member_keys::MemberKey,
    ) -> Result<Vec<KlibDependencyCallable>, &'static str> {
        let mut found = Vec::new();
        let mut pending = class
            .supertypes
            .iter()
            .map(|&supertype| (arena, supertype))
            .collect::<std::collections::VecDeque<_>>();
        let mut visited = HashSet::default();
        while let Some((supertype_arena, supertype)) = pending.pop_front() {
            let Some((declaring_arena, declaring)) =
                self.supertype_class(body_module, supertype_arena, supertype, &mut visited)?
            else {
                continue;
            };
            let mut declares = false;
            for function in declaring
                .members
                .iter()
                .flat_map(|candidate| member_functions(declaring_arena, candidate))
                .filter(|function| !function.constructor)
            {
                if member_keys::function_key(self, body_module, function).as_ref() != Some(member) {
                    continue;
                }
                declares = true;
                if let Some(identity) = member_keys::member_identity(
                    self,
                    body_module,
                    &function.base.symbol.signature,
                )? {
                    if !found.contains(&identity) {
                        found.push(identity);
                    }
                }
            }
            if !declares {
                pending.extend(
                    declaring
                        .supertypes
                        .iter()
                        .map(|&supertype| (declaring_arena, supertype)),
                );
            }
        }
        let mut next = 0;
        while let Some(identity) = found.get(next).cloned() {
            next += 1;
            let Some((_, function)) = member_keys::member_function(self, &identity) else {
                continue;
            };
            for symbol in &function.overridden {
                let overridden = match member_signature(&symbol.signature) {
                    Some(overridden) => {
                        self.overridden_declarations(&identity.module, &overridden)?
                    }
                    None => {
                        member_keys::member_identity(self, &identity.module, &symbol.signature)?
                            .into_iter()
                            .collect()
                    }
                };
                for overridden in overridden {
                    if !found.contains(&overridden) {
                        found.push(overridden);
                    }
                }
            }
        }
        Ok(found)
    }

    /// [`Self::inherited_implementations`] of the class serialized at `signature` in the producer
    /// graph rooted at `body_module`; a class private to its file is one `body_module` itself
    /// serializes.
    pub(crate) fn inherited_implementations_of(
        &self,
        body_module: &str,
        signature: &KlibIrSignature,
    ) -> Result<Vec<(KlibDependencyCallable, Vec<KlibDependencyCallable>)>, &'static str> {
        let class = match signature {
            KlibIrSignature::Public(public) => self
                .class_with_signature(body_module, public, ClassScope::ProducerGraph)
                .map_err(|()| "a class is serialized twice")?,
            local @ KlibIrSignature::FileLocal { .. } => {
                self.module_local_class(body_module, local)
            }
            KlibIrSignature::Accessor(_) | KlibIrSignature::TypeParameter { .. } => None,
        };
        match class {
            Some((arena, class)) => self.inherited_implementations(body_module, arena, class),
            None => Ok(Vec::new()),
        }
    }

    /// The public class a serialized supertype names.
    fn declaring_class_of(
        &self,
        body_module: &str,
        signature: &KlibPublicIdSignature,
    ) -> Result<Option<(&KlibIrArena, &KlibIrClass)>, ()> {
        self.class_with_signature(body_module, signature, ClassScope::SerializedReference)
    }

    fn class_with_signature(
        &self,
        body_module: &str,
        signature: &KlibPublicIdSignature,
        scope: ClassScope,
    ) -> Result<Option<(&KlibIrArena, &KlibIrClass)>, ()> {
        let wanted = KlibIrSignature::Public(signature.clone());
        self.class_in_owner_scope(
            body_module,
            scope,
            ClassQuery::Signature(signature.clone()),
            |trees| {
                trees.class_handles_at_path(signature).filter(|at| {
                    trees
                        .class_at(at)
                        .is_some_and(|(_, class)| class.base.symbol.signature == wanted)
                })
            },
        )
    }

    /// The getter of the property of `function`'s own class whose backing field is `field`, for a
    /// body of `module` that reads the field of a class the unit does not materialize. The
    /// serialized field names no owner, so the class is the one declaring the body's function.
    pub(crate) fn module_property_getter_of_field(
        &self,
        module: &str,
        function: &KlibIrSymbol,
        field: &KlibIrSymbol,
    ) -> Option<KlibIrSymbol> {
        let KlibIrSignature::Public(member) = &function.signature else {
            return None;
        };
        let (arena, class) = self.declaring_class(module, member).ok()??;
        class.members.iter().find_map(|member| match member {
            KlibIrMember::Property(declared)
                if declared
                    .backing_field
                    .as_ref()
                    .is_some_and(|backing| backing.base.symbol == *field) =>
            {
                let getter = arena.function(declared.getter?);
                (getter.base.origin == super::DEFAULT_PROPERTY_ACCESSOR
                    && matches!(getter.base.symbol.signature, KlibIrSignature::Accessor(_)))
                .then(|| getter.base.symbol.clone())
            }
            _ => None,
        })
    }

    /// The class a member `declaration` of a body in `body_module` belongs to, with the arena
    /// that owns it and the member's public identity in that class: the one class serializing the
    /// member's owner, or, for a fake override of a class private to its file, that class. kotlinc
    /// names such a fake override `Composite(File, Public)` with the public identity it would have
    /// in a public class, so its member id is the one of the member it inherits; a fake override
    /// of a property accessor is `Composite(File, Accessor)` with the accessor identity it would
    /// have.
    fn member_class(
        &self,
        body_module: &str,
        declaration: &KlibDeclarationSignature,
    ) -> Result<Option<(&KlibIrArena, &KlibIrClass, KlibDeclarationSignature)>, ()> {
        let KlibDeclarationSignature::FileLocal { file, .. } = declaration else {
            let Some(member) = declaring_member(declaration) else {
                return Ok(None);
            };
            return Ok(self
                .declaring_class(body_module, member)?
                .map(|(arena, class)| (arena, class, declaration.clone())));
        };
        let Some(&library) = self.modules.get(body_module) else {
            return Ok(None);
        };
        let library = &self.libraries[library];
        let signature = ir_signature(declaration);
        // A member the class declares is its own declaration, never a fake override.
        if library.local_function(&signature).is_some() {
            return Ok(None);
        }
        let Some(member) = library.file_private_identity(&signature) else {
            return Ok(None);
        };
        // A member function names its class through its own identity; an accessor through its
        // property's.
        let owner = match &member {
            KlibDeclarationSignature::Public(function) => function,
            KlibDeclarationSignature::Accessor(accessor) => accessor.property(),
            KlibDeclarationSignature::FileLocal { .. } => return Ok(None),
        };
        let Some(owner) = owner.owner_path().filter(|_| owner.member_id().is_some()) else {
            return Ok(None);
        };
        Ok(library
            .file_private_class_at(*file, &owner)
            .map(|(arena, class)| (arena, class, member)))
    }

    /// The public identity the class private to its file `signature` of `body_module` has.
    fn module_file_private_class_identity(
        &self,
        body_module: &str,
        signature: &KlibIrSignature,
    ) -> Option<KlibPublicIdSignature> {
        let library = &self.libraries[*self.modules.get(body_module)?];
        match library.file_private_identity(signature)? {
            KlibDeclarationSignature::Public(public) => Some(public.clone()),
            _ => None,
        }
    }

    /// Whether a class private to its file in `body_module` itself declares a function whose
    /// identity is `declaration`.
    fn declares_file_private_member(
        &self,
        body_module: &str,
        declaration: &KlibDeclarationSignature,
    ) -> bool {
        let Some(&library) = self.modules.get(body_module) else {
            return false;
        };
        !matches!(declaration, KlibDeclarationSignature::FileLocal { .. })
            && self.libraries[library]
                .file_private_function_signature(declaration)
                .is_some()
    }

    /// The constructors of the class that declares the member `identity`, each linked in the
    /// producer graph that serializes the class. A class private to its file is declared under a
    /// file-wrapped signature no member signature names, so the class is the one of the member's
    /// own arena that lists the serialized member.
    pub(crate) fn declaring_class_constructors(
        &self,
        identity: &KlibDependencyCallable,
    ) -> Vec<KlibDependencyCallable> {
        self.declaring_class_functions(identity, |function| function.constructor)
    }

    /// The members with a body of the class private to its file that declares the member
    /// `identity`, each linked as its constructors are: the class is lowered whole, so every
    /// member it carries is emitted with it.
    pub(crate) fn declaring_class_members(
        &self,
        identity: &KlibDependencyCallable,
    ) -> Vec<KlibDependencyCallable> {
        self.declaring_class_functions(identity, |function| {
            !function.constructor && function.body.is_some()
        })
    }

    fn declaring_class_functions(
        &self,
        identity: &KlibDependencyCallable,
        wanted: impl Fn(&crate::metadata::klib_ir::tree::KlibIrFunction) -> bool,
    ) -> Vec<KlibDependencyCallable> {
        // A member of a class private to its file is serialized under a file-local signature, and
        // a public identity of it names the declaration it inherits.
        let signature = ir_signature(&identity.declaration);
        let declared = match &signature {
            KlibIrSignature::FileLocal { .. } => signature.clone(),
            _ => self
                .module_inherited_file_private_function(&identity.module, &signature)
                .unwrap_or(signature),
        };
        let Some((arena, class)) = self.module_class_declaring(&identity.module, &declared) else {
            return Vec::new();
        };
        class
            .members
            .iter()
            .flat_map(
                |candidate| -> Vec<&crate::metadata::klib_ir::tree::KlibIrFunction> {
                    match candidate {
                        KlibIrMember::Function(function) => vec![arena.function(*function)],
                        KlibIrMember::Property(property) => property
                            .getter
                            .iter()
                            .chain(&property.setter)
                            .map(|accessor| arena.function(*accessor))
                            .collect(),
                        _ => Vec::new(),
                    }
                },
            )
            .filter(|function| wanted(function))
            .filter_map(|function| match &function.base.symbol.signature {
                KlibIrSignature::Public(signature) => {
                    Some(KlibDeclarationSignature::Public(signature.clone()))
                }
                KlibIrSignature::Accessor(signature) => {
                    Some(KlibDeclarationSignature::Accessor(signature.clone()))
                }
                &KlibIrSignature::FileLocal { file, slot } => {
                    Some(KlibDeclarationSignature::FileLocal { file, slot })
                }
                KlibIrSignature::TypeParameter { .. } => None,
            })
            // `wanted` already chose the member functions; the linkage rule is the one shared with
            // the callee edges.
            .filter_map(|declaration| {
                self.reached_callable(&identity.module, &declaration, |_| true)
            })
            .collect()
    }

    /// The classifier named by the owner path of a serialized member's identity.
    fn declaring_class(
        &self,
        body_module: &str,
        member: &KlibPublicIdSignature,
    ) -> Result<Option<(&KlibIrArena, &KlibIrClass)>, ()> {
        self.class_in_owner_scope(
            body_module,
            ClassScope::SerializedReference,
            ClassQuery::OwnerOf(member.clone()),
            |trees| {
                trees
                    .class_handles_owning_member(member)
                    .filter(|at| trees.class_at(at).is_some())
            },
        )
    }

    /// A whole-program link arbitrates copies of the same exact class signature as its policy
    /// arbitrates every duplicate signature: by the winning library of its order. A member
    /// identifies the owner's path, so different class signatures at that path still conflict.
    /// Producer-graph queries retain their unique-owner rule.
    fn class_in_owner_scope<'a, I>(
        &'a self,
        body_module: &str,
        scope: ClassScope,
        query: ClassQuery,
        candidates: impl Fn(&'a KlibIrModuleTrees) -> I,
    ) -> Result<Option<(&'a KlibIrArena, &'a KlibIrClass)>, ()>
    where
        I: Iterator<Item = ClassAt>,
    {
        let Some(&body_library) = self.modules.get(body_module) else {
            return Ok(None);
        };
        // The libraries are immutable once linked, so the answer is a function of the question:
        // each member of a class asks it again.
        let selected = self
            .facts
            .class_sites
            .get_or_derive((body_library, scope, query), || {
                let whole_program = matches!(scope, ClassScope::SerializedReference)
                    && self.link.uses_whole_program_owners();
                let reachable = (!whole_program).then(|| self.body_provider_modules(body_module));
                let mut found: Vec<(usize, &str, ClassAt)> = Vec::new();
                for (index, (module, trees)) in
                    self.input_order.iter().zip(&self.libraries).enumerate()
                {
                    if reachable
                        .as_ref()
                        .is_some_and(|reachable| !reachable.contains(module))
                    {
                        continue;
                    }
                    let mut matching = candidates(trees);
                    let Some(at) = matching.next() else {
                        continue;
                    };
                    if matching.next().is_some() {
                        return Err(());
                    }
                    found.push((index, module.as_str(), at));
                }
                let Some((first_library, _, first)) = found.first() else {
                    return Ok(None);
                };
                if found.len() == 1 {
                    return Ok(Some((*first_library, first.clone())));
                }
                let first_signature = class_signature(&self.libraries[*first_library], first);
                if !whole_program
                    || found.iter().any(|(library, _, at)| {
                        class_signature(&self.libraries[*library], at) != first_signature
                    })
                {
                    return Err(());
                }
                let (order, winner) = self.signature_link_order().ok_or(())?;
                let position = order
                    .iter()
                    .enumerate()
                    .map(|(index, module)| (module.as_str(), index))
                    .collect();
                let winning = signature_links::winning_module(
                    &position,
                    winner,
                    found.iter().map(|&(_, module, _)| module),
                )
                .ok_or(())?;
                Ok(found
                    .into_iter()
                    .find(|&(_, module, _)| module == winning)
                    .map(|(library, _, at)| (library, at)))
            });
        Ok(selected?.and_then(|(library, at)| self.libraries[library].class_at(&at)))
    }
}

/// The serialized signature of the class at `at` in `library`.
fn class_signature<'a>(
    library: &'a KlibIrModuleTrees,
    at: &ClassAt,
) -> Option<&'a KlibIrSignature> {
    library
        .class_at(at)
        .map(|(_, class)| &class.base.symbol.signature)
}

/// The declaration a member function or property accessor symbol names. Only these take part
/// in dispatch: a file-private declaration is never a member.
pub(crate) fn member_signature(signature: &KlibIrSignature) -> Option<KlibDeclarationSignature> {
    match signature {
        KlibIrSignature::Public(signature) => {
            Some(KlibDeclarationSignature::Public(signature.clone()))
        }
        KlibIrSignature::Accessor(signature) => {
            Some(KlibDeclarationSignature::Accessor(signature.clone()))
        }
        KlibIrSignature::FileLocal { .. } | KlibIrSignature::TypeParameter { .. } => None,
    }
}

/// The member signature whose declaring class a member declaration names: a function's own, or
/// an accessor's property's. A top-level declaration has none.
fn declaring_member(declaration: &KlibDeclarationSignature) -> Option<&KlibPublicIdSignature> {
    let member = match declaration {
        KlibDeclarationSignature::Public(signature) => signature,
        KlibDeclarationSignature::Accessor(accessor) => accessor.property(),
        KlibDeclarationSignature::FileLocal { .. } => return None,
    };
    (member.declaration().segments().len() > 1).then_some(member)
}

/// The instance functions a class member declares: itself, or a property's accessors.
fn member_functions<'a>(
    arena: &'a KlibIrArena,
    member: &KlibIrMember,
) -> Vec<&'a crate::metadata::klib_ir::tree::KlibIrFunction> {
    let functions = match member {
        KlibIrMember::Function(function) => vec![arena.function(*function)],
        KlibIrMember::Property(property) => [property.getter, property.setter]
            .into_iter()
            .flatten()
            .map(|function| arena.function(function))
            .collect(),
        _ => Vec::new(),
    };
    // A member without a dispatch receiver is static: a companion-block member such as
    // `Sequence.of`, or an enum's `values`. kotlinc's fake-override builder inherits only members
    // an instance dispatches on, so no subclass inherits or implements a static one.
    functions
        .into_iter()
        .filter(|function| function.constructor || function.dispatch_receiver.is_some())
        .collect()
}

/// The declared supertypes of the language-declared function classifier that owns `declaration`;
/// empty when no such classifier does. No KLIB serializes `FunctionN`, `KFunctionN` or
/// `SuspendFunctionN`, so the compiler's declaration of the classifier is the one place its
/// supertypes, and so its inherited members, are stated.
fn language_function_supertypes(
    declaration: &KlibDeclarationSignature,
) -> Vec<KlibPublicIdSignature> {
    let Some(member) = declaring_member(declaration) else {
        return Vec::new();
    };
    function_classifier_supertypes(member)
}

/// `declaration` as the same member of `class`.
fn as_member_of(
    declaration: &KlibDeclarationSignature,
    class: &KlibPublicIdSignature,
) -> Option<KlibDeclarationSignature> {
    match declaration {
        KlibDeclarationSignature::Public(signature) => signature
            .as_member_of(class)
            .map(KlibDeclarationSignature::Public),
        KlibDeclarationSignature::Accessor(accessor) => {
            let property = accessor.property().as_member_of(class)?;
            Some(KlibDeclarationSignature::Accessor(
                KlibAccessorIdSignature::new(
                    property,
                    accessor.name().to_owned(),
                    accessor.member_id(),
                    accessor.mask(),
                ),
            ))
        }
        KlibDeclarationSignature::FileLocal { .. } => None,
    }
}

/// `declaration` as a library that is not a Native interop library serializes it.
fn outside_interop_library(declaration: &KlibDeclarationSignature) -> KlibDeclarationSignature {
    match declaration {
        KlibDeclarationSignature::Public(signature) => {
            KlibDeclarationSignature::Public(signature.outside_interop_library())
        }
        KlibDeclarationSignature::Accessor(accessor) => {
            KlibDeclarationSignature::Accessor(accessor.outside_interop_library())
        }
        KlibDeclarationSignature::FileLocal { .. } => declaration.clone(),
    }
}
