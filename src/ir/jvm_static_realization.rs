//! Backend-populated side tables recording how the JVM realized static storage after common
//! lowering: companion storage hoisted onto its outer class, `@JvmField` statics, and a field name
//! disambiguated from another static of the same owner. Keeping these here, rather than on
//! [`IrStatic`](super::IrStatic), prevents a physical JVM layout fact from becoming part of an
//! ordinary common-IR static declaration.

use super::{IrFile, IrStaticAccessor, TypeName};

/// Facade synthetic annotation markers for package properties and typealiases. Populated only
/// by JVM realization; common lowering carries only semantic annotation facts.
#[derive(Default)]
pub(super) struct JvmPackageAnnotationMarkers {
    pub(super) properties: crate::fx_hash::HashMap<crate::fir::PropertyId, u32>,
    pub(super) type_aliases: crate::fx_hash::HashMap<u32, u32>,
}

impl IrFile {
    /// Every exact property annotation carrier recorded by the JVM, on classes and package parts.
    pub fn jvm_property_annotation_markers(&self) -> impl Iterator<Item = u32> + '_ {
        self.property_annotation_markers
            .values()
            .chain(self.jvm_package_annotation_markers.properties.values())
            .chain(self.jvm_package_annotation_markers.type_aliases.values())
            .copied()
    }

    /// The checked field payload of the package declaration whose layout owns this static.
    pub fn package_static_field_annotations(
        &self,
        storage: u32,
    ) -> Option<&super::DeclarationAnnotations> {
        self.local_property_layouts.iter().find_map(|(property, layout)| {
            matches!(layout, super::IrLocalPropertyLayout::TopLevelStorage { storage: selected, .. } if *selected == storage)
                .then(|| self.package_property_annotations.get(property))
                .flatten()
                .map(|annotations| &annotations.field)
        })
    }

    pub fn mark_jvm_package_property_annotation_marker(
        &mut self,
        property: crate::fir::PropertyId,
        function: u32,
    ) {
        self.jvm_package_annotation_markers
            .properties
            .insert(property, function);
    }

    /// Record the facade method that carries the annotations of the package alias declared at
    /// `source_order`.
    pub fn mark_jvm_type_alias_annotation_marker(&mut self, source_order: u32, function: u32) {
        self.jvm_package_annotation_markers
            .type_aliases
            .insert(source_order, function);
    }

    /// Whether `function` is the annotation marker of a package typealias.
    pub fn is_jvm_type_alias_annotation_marker(&self, function: u32) -> bool {
        self.jvm_package_annotation_markers
            .type_aliases
            .values()
            .any(|&marker| marker == function)
    }

    pub fn jvm_package_property_annotation_marker(
        &self,
        property: crate::fir::PropertyId,
    ) -> Option<u32> {
        self.jvm_package_annotation_markers
            .properties
            .get(&property)
            .copied()
    }

    /// Record/query the JVM-only companion backing-storage realization selected after common
    /// lowering. Keeping this in a backend-populated side table prevents a physical JVM layout bit
    /// from becoming part of an ordinary common-IR static declaration.
    pub fn mark_jvm_companion_hoisted_static(&mut self, index: u32) {
        self.jvm_companion_hoisted_statics.insert(index);
    }

    pub fn mark_jvm_companion_property_static(
        &mut self,
        companion: TypeName,
        property: u32,
        index: u32,
    ) {
        self.jvm_companion_property_statics
            .insert((companion, property), index);
    }

    pub fn jvm_companion_property_static(&self, companion: TypeName, property: u32) -> Option<u32> {
        self.jvm_companion_property_statics
            .get(&(companion, property))
            .copied()
    }

    pub fn mark_jvm_companion_delegate_static(
        &mut self,
        companion: TypeName,
        property: u32,
        index: u32,
    ) {
        self.jvm_companion_delegate_statics
            .insert((companion, property), index);
    }

    /// The outer-class static holding a delegated companion property's `x$delegate`.
    pub fn jvm_companion_delegate_static(&self, companion: TypeName, property: u32) -> Option<u32> {
        self.jvm_companion_delegate_statics
            .get(&(companion, property))
            .copied()
    }

    /// The exact companion property declaration whose storage `index` realizes on the JVM.
    /// Consumers that need declaration-owned facts use this recorded edge instead of recovering
    /// an owner or property from the physical static's spelling.
    pub fn jvm_companion_static_declaration(
        &self,
        index: u32,
    ) -> Option<(&super::IrClass, &super::IrProperty)> {
        let (companion, property) = self.jvm_companion_static_property(index)?;
        let class = self
            .classes
            .iter()
            .find(|class| class.fq_name == companion)?;
        Some((class, class.properties.get(property as usize)?))
    }

    /// The exact `(companion, property index)` declaration whose storage `index` realizes.
    pub fn jvm_companion_static_property(&self, index: u32) -> Option<(TypeName, u32)> {
        self.jvm_companion_property_statics
            .iter()
            .find(|(_, static_index)| **static_index == index)
            .map(|(&declaration, _)| declaration)
    }

    pub fn set_jvm_static_field_name(&mut self, index: u32, name: String) {
        self.jvm_static_field_names.insert(index, name);
    }

    /// The physical JVM field name of static `index`: its source name unless the JVM realization
    /// had to disambiguate it from another static field of the same owner.
    pub fn static_field_jvm_name(&self, index: u32) -> &str {
        self.jvm_static_field_names
            .get(&index)
            .map_or(self.statics[index as usize].name.as_str(), String::as_str)
    }

    pub fn is_jvm_companion_hoisted_static(&self, index: u32) -> bool {
        self.jvm_companion_hoisted_statics.contains(&index)
    }

    /// Record the companion initializer that `outer`'s `<clinit>` runs after storing the instance.
    pub fn set_companion_clinit_body(&mut self, outer: TypeName, body: super::ExprId) {
        self.companion_clinit_bodies.insert(outer, body);
    }

    /// The companion initializer scheduled for `outer`'s `<clinit>`, if that class has one.
    pub fn companion_clinit_body(&self, outer: TypeName) -> Option<super::ExprId> {
        self.companion_clinit_bodies.get(&outer).copied()
    }

    /// Record/query the `@JvmField` realization of a hoisted companion property: the static IS the
    /// property's public JVM surface — no accessors, no `access$…$cp` bridges — so every reader and
    /// writer goes `getstatic`/`putstatic` on the owner directly (kotlinc's shape).
    pub fn mark_jvm_field_static(&mut self, index: u32) {
        self.jvm_field_statics.insert(index);
    }

    pub fn is_jvm_field_static(&self, index: u32) -> bool {
        self.jvm_field_statics.contains(&index)
    }

    /// The annotations on the accessors of the source property static `index` stores: a top-level
    /// property, or a companion property hoisted onto its outer class.
    pub fn static_accessor_annotations(
        &self,
        index: u32,
    ) -> Option<&crate::ir::AccessorAnnotations> {
        let top_level = self
            .local_property_layouts
            .iter()
            .find_map(|(property, layout)| match layout {
                crate::ir::IrLocalPropertyLayout::TopLevelStorage { storage, .. }
                    if *storage == index =>
                {
                    self.accessor_annotations.get(property)
                }
                _ => None,
            });
        let hoisted = || {
            self.jvm_companion_property_statics
                .iter()
                .find(|(_, static_index)| **static_index == index)
                .and_then(|((companion, property), _)| {
                    let class = self
                        .classes
                        .iter()
                        .find(|class| class.fq_name == *companion)?;
                    Some(
                        &class
                            .properties
                            .get(*property as usize)?
                            .accessor_annotations,
                    )
                })
        };
        top_level.or_else(hoisted)
    }

    /// The resolved annotations of the source property static `index` stores: a top-level
    /// property, or a companion property hoisted onto its outer class. Other statics have none.
    pub fn static_declaration_annotations(&self, index: u32) -> &[TypeName] {
        let top_level = self.local_property_layouts.iter().find_map(|(property, layout)| {
            matches!(
                layout,
                crate::ir::IrLocalPropertyLayout::TopLevelStorage { storage, .. } if *storage == index
            )
            .then(|| {
                self.package_properties
                    .iter()
                    .find(|declaration| declaration.property == *property)
            })
            .flatten()
            .map(|declaration| &declaration.annotations[..])
        });
        let hoisted = || {
            self.hoisted_companion_property(index)
                .map(|(_, property)| &property.annotations[..])
        };
        let block = || {
            self.companion_blocks
                .property_for_storage(index)
                .map(|property| &property.annotations[..])
        };
        top_level
            .or_else(hoisted)
            .or_else(block)
            .unwrap_or_default()
    }

    /// The companion property static `index` stores, when it was hoisted onto the outer class.
    pub fn hoisted_companion_property(
        &self,
        index: u32,
    ) -> Option<(&crate::ir::IrClass, &crate::ir::IrProperty)> {
        let ((companion, property), _) = self
            .jvm_companion_property_statics
            .iter()
            .find(|(_, static_index)| **static_index == index)?;
        let class = self
            .classes
            .iter()
            .find(|class| class.fq_name == *companion)?;
        Some((class, class.properties.get(*property as usize)?))
    }

    /// Whether static `index` is published through a compiler-default `getX`. A `const val`
    /// inlines, a `@JvmField` is its own surface, and a private property is reached only through
    /// its field or `access$…$p` bridges, so none of those has default accessors; a declared getter
    /// is an ordinary function.
    pub fn has_jvm_default_static_getter(&self, index: u32) -> bool {
        self.publishes_jvm_default_static_accessors(index)
            && self.statics[index as usize].accessors.getter == IrStaticAccessor::Default
    }

    /// [`Self::has_jvm_default_static_getter`] for a `var`'s `setX`.
    pub fn has_jvm_default_static_setter(&self, index: u32) -> bool {
        let storage = &self.statics[index as usize];
        storage.is_var
            && self.publishes_jvm_default_static_accessors(index)
            && storage.accessors.setter == IrStaticAccessor::Default
    }

    fn publishes_jvm_default_static_accessors(&self, index: u32) -> bool {
        let storage = &self.statics[index as usize];
        !(storage.is_const || self.is_jvm_field_static(index) || storage.visibility.is_private())
    }
}
