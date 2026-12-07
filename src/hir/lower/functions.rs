use super::generics::{Declaration, TypeBinding, TypeBindings};
use super::{Lowering, ReturnContext, check_new_binding, error, lower_block};
use crate::hir::types::GenericArgument;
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
}

struct Instantiation {
    name: String,
    site: Position,
    caller: Option<Rc<Instantiation>>,
}

enum Pending {
    Named {
        signature: Rc<Signature>,
        declaration: usize,
        types: Vec<GenericArgument>,
        trace: Option<Rc<Instantiation>>,
    },
    Lambda(Function),
}

#[derive(Default)]
struct Instances {
    ids: HashMap<(usize, Vec<GenericArgument>), Rc<Signature>>,
    lambdas: HashMap<usize, Rc<Signature>>,
    queue: Vec<Option<Pending>>,
    generic_count: usize,
    active_trace: Option<Rc<Instantiation>>,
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

    pub(super) fn family_name(&self, id: usize) -> &ast::Lexeme {
        &self.declarations[id].function.name
    }

    pub(super) fn register_lambda(
        &self,
        record: usize,
        parameters: Vec<(Type, bool)>,
        body: Function,
    ) {
        let mut instances = self.instances.borrow_mut();
        let signature = Rc::new(Signature {
            id: FunctionId(instances.queue.len()),
            parameters,
            result: body.result.clone(),
        });
        instances.lambdas.insert(record, signature);
        instances.queue.push(Some(Pending::Lambda(body)));
    }

    pub(super) fn lambda(&self, ty: &Type) -> Option<Rc<Signature>> {
        let Type::Record { definition, .. } = ty else {
            return None;
        };
        self.instances.borrow().lambdas.get(&definition.id).cloned()
    }

    pub(super) fn instantiate(
        &self,
        decl: &Declaration<'_>,
        types: Vec<GenericArgument>,
        site: Position,
        sources: &SourceFiles,
    ) -> Result<Rc<Signature>, String> {
        let mut instances = self.instances.borrow_mut();
        if types
            .iter()
            .filter_map(GenericArgument::ty)
            .any(|t| !t.within_specialization_limit())
        {
            return Err(site.diagnostic(sources, "generic function specialization limit exceeded"));
        }
        let key = (decl.index, types);
        if let Some(signature) = instances.ids.get(&key) {
            return Ok(Rc::clone(signature));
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
        let caller = instances.active_trace.clone();
        let trace = if decl.concrete() {
            caller
        } else {
            Some(Rc::new(Instantiation {
                name: decl.function.name.text.clone(),
                site,
                caller,
            }))
        };
        instances.queue.push(Some(Pending::Named {
            signature: signature.clone(),
            declaration: decl.index,
            types: key.1.clone(),
            trace,
        }));
        instances.ids.insert(key, signature.clone());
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
        let pending = signatures
            .instances
            .borrow_mut()
            .queue
            .get_mut(lowered.len())
            .and_then(Option::take);
        let (signature, declaration, type_arguments, trace) = match pending {
            Some(Pending::Named {
                signature,
                declaration,
                types,
                trace,
            }) => (signature, declaration, types, trace),
            Some(Pending::Lambda(body)) => {
                lowered.push(body);
                continue;
            }
            None => break,
        };
        let function = signatures.declarations[declaration].function;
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
                .zip(&type_arguments)
                .map(|(p, t)| {
                    (
                        p.name.text.as_str(),
                        match t {
                            GenericArgument::Type(t) => TypeBinding::Parameter(t.clone()),
                            GenericArgument::Integer(n) => TypeBinding::Integer(*n),
                        },
                    )
                }),
        );
        let context = Lowering {
            captures: None,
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
        signatures.instances.borrow_mut().active_trace = trace.clone();
        let body = lower_block(&function.body, &mut bindings, &mut locals, &context).and_then(
            |mut statements| {
                if signature.result.is_some() && flow(&statements).next {
                    if signature.result == Some(Type::Unit) {
                        statements
                            .push(crate::hir::Statement::Return(Some(crate::hir::Value::Unit)));
                        return Ok(statements);
                    }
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
        let statements = body.map_err(|mut message| {
            let mut next = trace.as_deref();
            while let Some(frame) = next {
                message.push('\n');
                message.push_str(
                    &frame
                        .site
                        .diagnostic(sources, format!("while instantiating '{}'", frame.name)),
                );
                next = frame.caller.as_deref();
            }
            message
        })?;
        lowered.push(Function {
            track_caller: sources.is_library(function.name.position.file),
            locals,
            ref_parameters: signature.parameters.iter().map(|&(_, r)| r).collect(),
            result: signature.result.clone(),
            statements,
        });
    }
    Ok(lowered)
}
