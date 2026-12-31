//! What a `super` access enters: the method of a `super` call, and the accessor or storage of a
//! `super` property access. Neither dispatches.

use super::*;
use krusty::backend::interface_defaults::InterfaceMember;

impl Body<'_> {
    /// `super.p` and `super.p = v`: the qualifier's own realization of the property. Nothing here
    /// dispatches, since the override that asks is what the slot reaches: a source accessor of the
    /// qualifier runs directly, and a default one is the field the qualifier contributes.
    pub(super) fn super_property(
        &mut self,
        (owner, params, result): (TypeName, &[Ty], Ty),
        target: PropertyId,
        setter: bool,
        receiver: u32,
        args: &[u32],
    ) -> Result<(), Unsupported> {
        // An interface another file declares has no layout here, only the accessors that file
        // defines.
        if !self.ir.local_property_layouts.contains_key(&target) {
            let member = if setter {
                InterfaceMember::Setter(target)
            } else {
                InterfaceMember::Getter(target)
            };
            if let Some(function) = self.file_classes()?.interface_default(member) {
                return self.other_file_super_call(function, (params, result), receiver, args);
            }
        }
        let (class, index) = self.member_property(None, target)?;
        // An interface's property the named class implements by delegation: the access enters
        // the accessor that class runs for it.
        if let Some(named) =
            krusty::backend::class_tables::delegating_super_class(self.ir, owner, class)
        {
            let role = if setter {
                AccessorRole::Setter
            } else {
                AccessorRole::Getter
            };
            let key = role.key(ResolvedPropertyOverrideTarget::Module(target));
            if let Some(method) = self.file_classes()?.tables.table(named).method(&key) {
                return self.direct_member_call(method, receiver, args);
            }
        }
        if self.ir.class_id_by_name(owner) != Some(class) {
            return Err("a `super` property target owned by another class".to_string());
        }
        let property = self.ir.classes[class as usize].properties[index].clone();
        let missing = || {
            format!(
                "a `super` access to `{}` with neither an accessor nor storage",
                property.name
            )
        };
        match (setter, args) {
            (false, []) => match (property.getter, property.backing_field) {
                (Some(getter), _) => self.direct_member_call(getter, receiver, &[]),
                (None, Some(field)) => {
                    self.guarded_field_read(receiver, class, field)?;
                    let raw = property
                        .storage_ty
                        .unwrap_or(self.ir.classes[class as usize].fields[field as usize].ty);
                    let stored = if raw == Ty::Unit {
                        Ty::nullable(Ty::Unit)
                    } else {
                        raw
                    };
                    if stored != property.ty {
                        self.coerce_emitted_value(stored, property.ty)?;
                    }
                    Ok(())
                }
                (None, None) => Err(missing()),
            },
            (true, [value]) => match (property.setter, property.backing_field) {
                (Some(setter), _) => self.direct_member_call(setter, receiver, &[*value]),
                (None, Some(field)) => self.field_write(receiver, class, field, *value),
                (None, None) => Err(missing()),
            },
            _ => Err(format!(
                "a `super` access to `{}` with {} operands",
                property.name,
                args.len()
            )),
        }
    }

    /// The method a `super` call that selected `function` enters. A class the call names may
    /// implement the selected interface member by delegation: the call enters the method that
    /// class runs for it, not the interface's own body.
    pub(super) fn super_target(
        &self,
        callee: &Callee,
        function: FunId,
    ) -> Result<FunId, Unsupported> {
        let declaration = &self.ir.functions[function as usize];
        let Callee::Super { owner, .. } = callee else {
            return Ok(function);
        };
        let Some(declaring) = declaration
            .dispatch_receiver
            .and_then(|receiver| self.ir.class_id_by_name(receiver))
        else {
            return Ok(function);
        };
        let Some(class) =
            krusty::backend::class_tables::delegating_super_class(self.ir, *owner, declaring)
        else {
            return Ok(function);
        };
        let key = function_key(self.ir, declaring, function);
        let method = self.file_classes()?.tables.table(class).method(&key);
        Ok(method.unwrap_or(function))
    }
}
