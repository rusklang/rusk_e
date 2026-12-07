use crate::{hir, lir::Type, source::SourceFiles};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
};

#[derive(Default)]
struct Layouts {
    ids: HashMap<hir::Type, usize>,
    types: Vec<hir::Type>,
}

pub(super) struct Storage {
    layouts: RefCell<Layouts>,
    pub(super) borrowed: Vec<Vec<bool>>,
}

impl Storage {
    pub(super) fn new(hir: &hir::Program) -> Self {
        Self {
            layouts: Default::default(),
            borrowed: hir
                .functions
                .iter()
                .map(hir::Function::borrowed_parameters)
                .collect(),
        }
    }

    pub(super) fn ty(&self, ty: &hir::Type) -> Type {
        use hir::Type as H;
        match ty {
            H::Tuple(_) | H::Record { .. } => {
                let mut layouts = self.layouts.borrow_mut();
                if let Some(id) = layouts.ids.get(ty) {
                    return Type::Record(*id);
                }
                let id = layouts.types.len();
                layouts.ids.insert(ty.clone(), id);
                layouts.types.push(ty.clone());
                Type::Record(id)
            }
            H::Enum(_) | H::Int => Type::Int,
            H::Int128 => Type::Int128,
            H::Float => Type::Float,
            H::Char => Type::Char,
            H::Unit | H::Function(_) | H::Bool => Type::Bool,
            H::Str => Type::Str,
            H::Vector(child) | H::ValueArray(child) | H::Option(child) => {
                Type::vector_of(self.ty(child))
            }
        }
    }
    pub(super) fn finish(
        self,
        hir: &hir::Program,
        sources: &SourceFiles,
    ) -> Result<BTreeMap<usize, crate::lir::ir::RecordLayout>, String> {
        // Library declarations also enter HIR. Emit layouts only for reachable types,
        // including records reachable solely through another record's fields.
        let mut records = BTreeMap::new();
        let mut depth = 0;
        let mut start = 0;
        let mut specialized = 0;
        loop {
            let end = self.layouts.borrow().types.len();
            if start == end {
                break;
            }
            for id in start..end {
                let ty = self.layouts.borrow().types[id].clone();
                let fields = hir.record_layout(&ty);
                if let hir::Type::Record {
                    definition,
                    arguments,
                } = &ty
                    && !arguments.is_empty()
                {
                    specialized += 1;
                    if depth >= 64
                        || specialized > 256
                        || fields.iter().any(|t| !t.within_specialization_limit())
                    {
                        return Err(definition
                            .position
                            .diagnostic(sources, "struct specialization limit exceeded"));
                    }
                }
                let immutable = matches!(&ty, hir::Type::Record { definition, .. } if definition.access == crate::types::RecordAccess::Immutable);
                records.insert(
                    id,
                    crate::lir::ir::RecordLayout {
                        fields: fields.iter().map(|t| self.ty(t)).collect(),
                        immutable,
                    },
                );
            }
            start = end;
            depth += 1;
        }
        Ok(records)
    }
}
