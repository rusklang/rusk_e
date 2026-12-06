use super::generics::{Declaration, TypeBinding, TypeBindings};
use super::{Lowering, ReturnContext, check_new_binding, error, lower_block};
use crate::{
    hir::{Function, FunctionId, LocalId, Type, flow},
    source::{Position, SourceFiles, SourceId},
    syntax::ast,
};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

pub(super) struct Signature {
    pub(super) id: FunctionId,
    pub(super) parameters: Vec<(Type, bool)>,
    pub(super) result: Option<Type>,
    declaration: usize,
    types: Vec<Type>,
    site: Position,
}

#[derive(Default)]
struct Instances {
    ids: HashMap<(usize, Vec<Type>), FunctionId>,
    queue: Vec<Rc<Signature>>,
    generic_count: usize,
}

#[derive(Default)]
pub(super) struct Signatures<'ast> {
    by_name: HashMap<&'ast str, Vec<usize>>,
    private: HashMap<SourceId, HashMap<&'ast str, Vec<usize>>>,
    declarations: Vec<Declaration<'ast>>,
    instances: RefCell<Instances>,
}

impl Signatures<'_> {
    pub(super) fn named(&self, name: &ast::Lexeme) -> impl Iterator<Item = &Declaration<'_>> {
        self.private
            .get(&name.position.file)
            .and_then(|helpers| helpers.get(name.text.as_str()))
            .or_else(|| self.by_name.get(name.text.as_str()))
            .into_iter()
            .flatten()
            .map(|&i| &self.declarations[i])
    }

    pub(super) fn instantiate(
        &self,
        decl: &Declaration<'_>,
        types: Vec<Type>,
        site: Position,
        sources: &SourceFiles,
    ) -> Result<Rc<Signature>, String> {
        let mut instances = self.instances.borrow_mut();
        if types.iter().any(|t| !t.within_specialization_limit()) {
            return Err(site.diagnostic(sources, "generic function specialization limit exceeded"));
        }
        let key = (decl.index, types);
        if let Some(id) = instances.ids.get(&key) {
            return Ok(Rc::clone(&instances.queue[id.0]));
        }
        if !decl.concrete() {
            // Same bound as rusk_c. Reusing an existing specialization does not consume it.
            if instances.generic_count >= 256 {
                return Err(
                    site.diagnostic(sources, "generic function specialization limit exceeded")
                );
            }
            instances.generic_count += 1;
        }
        let id = FunctionId(instances.queue.len());
        let bindings: Vec<_> = key.1.iter().cloned().map(Some).collect();
        let signature = Rc::new(Signature {
            id,
            declaration: decl.index,
            site,
            types: key.1.clone(),
            parameters: decl
                .parameters
                .iter()
                .map(|(p, r)| (p.substitute(&bindings).unwrap(), *r))
                .collect(),
            result: decl
                .result
                .as_ref()
                .map(|p| p.substitute(&bindings).unwrap()),
        });
        instances.ids.insert(key, id);
        instances.queue.push(Rc::clone(&signature));
        Ok(signature)
    }
}

pub(super) fn collect_signatures<'ast>(
    functions: &'ast [ast::Function],
    user_types: &TypeBindings<'ast>,
    library_types: &TypeBindings<'ast>,
    sources: &SourceFiles,
) -> Result<Signatures<'ast>, String> {
    let mut signatures = Signatures::default();
    for (index, function) in functions.iter().enumerate() {
        let aliases = if function.origin == ast::FunctionOrigin::User {
            user_types
        } else {
            library_types
        };
        let names = if function.origin == ast::FunctionOrigin::LibraryPrivate {
            signatures
                .private
                .entry(function.name.position.file)
                .or_default()
        } else {
            &mut signatures.by_name
        };
        names.entry(&function.name.text).or_default().push(index);
        signatures
            .declarations
            .push(Declaration::parse(function, index, aliases, sources)?);
    }
    for decl in &signatures.declarations {
        if decl.concrete() && decl.function.origin == ast::FunctionOrigin::User {
            signatures.instantiate(decl, vec![], decl.function.name.position, sources)?;
        }
    }
    Ok(signatures)
}

pub(super) fn lower_functions<'ast>(
    signatures: &Signatures<'ast>,
    user_types: &TypeBindings<'ast>,
    library_types: &TypeBindings<'ast>,
    records: &super::records::Records,
    sources: &SourceFiles,
) -> Result<Vec<Function>, String> {
    let mut lowered = Vec::new();
    // Lowering a body may register new instances, including forward or mutual calls.
    loop {
        let Some(signature) = signatures
            .instances
            .borrow()
            .queue
            .get(lowered.len())
            .cloned()
        else {
            break;
        };
        let function = signatures.declarations[signature.declaration].function;
        let mut types = if function.origin == ast::FunctionOrigin::User {
            user_types
        } else {
            library_types
        }
        .clone();
        types.extend(
            function
                .type_parameters
                .iter()
                .zip(&signature.types)
                .map(|(p, t)| (p.text.as_str(), TypeBinding::Parameter(t.clone()))),
        );
        let context = Lowering {
            records,
            sources,
            signatures,
            types: &types,
            ordering: library_types["Ordering"]
                .ty()
                .expect("standard Ordering type"),
            standard_library: function.origin != ast::FunctionOrigin::User,
            result: ReturnContext::Function(signature.result.clone()),
            loop_labels: &[],
        };
        let mut locals = signature
            .parameters
            .iter()
            .map(|(t, _)| t.clone())
            .collect();
        let mut bindings = HashMap::new();
        for (index, param) in function.parameters.iter().enumerate() {
            check_new_binding(&param.name, &bindings, sources)?;
            bindings.insert(param.name.text.as_str(), LocalId(index));
        }
        let body = lower_block(&function.body, &mut bindings, &mut locals, &context).and_then(
            |statements| {
                if signature.result.is_some() && flow(&statements).next {
                    return Err(error(
                        sources,
                        &function.name,
                        format!(
                            "function '{}' may finish without returning a value",
                            function.name.text
                        ),
                    ));
                }
                Ok(statements)
            },
        );
        let statements = body.map_err(|e| {
            if signature.types.is_empty() {
                e
            } else {
                format!(
                    "{}\n{}",
                    e,
                    signature.site.diagnostic(
                        sources,
                        format!("while instantiating '{}'", function.name.text)
                    )
                )
            }
        })?;
        lowered.push(Function {
            locals,
            ref_parameters: signature.parameters.iter().map(|&(_, r)| r).collect(),
            result: signature.result.clone(),
            statements,
        });
    }
    Ok(lowered)
}
