use super::{
    Call, ComparisonOp, Expression, File, ForBinding, ForSource, Function, GuardedPattern,
    IfOrigin, InputBinding, IntegerOp, Lexeme, Statement, TypeName, TypedBinding,
};
use crate::syntax::parser::rusk_grammar_trait::{CommonStatement, ValueBlock};
use crate::{
    source::{Position, SourceFiles, SourceId},
    syntax::parser::{
        Cst,
        rusk_grammar_trait::{
            Additive, Arguments, ArmValue, AssignmentOperator, Bindings, BitAnd, BitOr, BitXor,
            Block, BlockHead, CallArguments, CallBody, Compared, Comparison, DoEnd, ElseBranch,
            ElseValue, Expression as CstExpression, Extremum, ExtremumOperator, ForHead,
            FunctionDeclaration, IfExpression, IfStatement, IndexedRep, InputTarget, Item, Literal,
            LogicalAnd, LoopForm, MethodCall, Multiplicative, NamedTail, NamedValue, OrExpression,
            Pattern as CstPattern, PatternAtom, PatternGuard, PlaceAction, PlaceStep, Postfix,
            PostfixPart, Primary, Product, RepBounds, RepHead, Shift, ShiftOperator,
            Statement as CstStatement, Sum, TypeArguments, TypeName as CstTypeName, TypeParameters,
            Unary, ValueBody, VectorLiteral, VectorTail,
        },
    },
};
use parol_runtime::{ToSpan, Token};
use std::iter;

pub(crate) fn lower(cst: &Cst<'_>, file: SourceId, sources: &SourceFiles) -> Result<File, String> {
    Lowering {
        cst,
        file,
        tuple_arities: Default::default(),
        expression_error: Default::default(),
    }
    .lower_file(sources)
}

struct Lowering<'tree, 'source> {
    cst: &'tree Cst<'source>,
    file: SourceId,
    expression_error: std::cell::RefCell<Option<(Position, String)>>,
    tuple_arities: std::cell::RefCell<std::collections::BTreeSet<usize>>,
}

impl Lowering<'_, '_> {
    fn lower_file(&self, sources: &SourceFiles) -> Result<File, String> {
        let cst = &self.cst.root;
        let interactive = self.interactive_directive(sources)?;
        let items = iter::once(cst.item.as_ref())
            .chain(cst.rusk_list.iter().map(|item| item.item.as_ref()))
            .map(|item| match item {
                Item::FunctionDeclaration(item) => {
                    super::Item::Function(self.lower_function(&item.function_declaration))
                }
                Item::Statement(item) => {
                    super::Item::Statement(self.lower_statement(&item.statement))
                }
                Item::Include(item) => {
                    super::Item::Include(self.lexeme(&item.include.string_literal.string_literal))
                }
            })
            .collect();
        if let Some((pos, message)) = self.expression_error.take() {
            return Err(pos.diagnostic(sources, message));
        }
        Ok(File {
            interactive,
            items,
            tuple_arities: self.tuple_arities.take(),
        })
    }

    fn interactive_directive(&self, sources: &SourceFiles) -> Result<Option<Position>, String> {
        let root = &self.cst.root;
        let directives = &root.directives.directives_list;
        let mut interactive = None;
        for (index, item) in directives.iter().enumerate() {
            let directive = &item.directive;
            let name = self.cst.text(directive.identifier.as_ref());
            let position = self.position(&directive.hash);
            if name != "interactive" {
                return Err(position.diagnostic(sources, format!("unknown directive '#{name}'")));
            }
            if self.cst.text(directive.as_ref()) != "#interactive" {
                return Err(position.diagnostic(sources, "write '#interactive' without spaces"));
            }
            if interactive.is_some() {
                return Err(position.diagnostic(sources, "duplicate '#interactive' directive"));
            }
            let next_start = directives
                .get(index + 1)
                .map_or_else(|| root.item.span().start, |next| next.span().start);
            if !self
                .cst
                .has_line_break_after(directive.as_ref(), next_start)
            {
                return Err(position.diagnostic(sources, "put '#interactive' on its own line"));
            }
            interactive = Some(position);
        }
        Ok(interactive)
    }

    fn counted_range(end: Expression, reverse: bool) -> ForSource {
        let start = Expression::Number(Lexeme {
            text: "0".into(),
            position: end.position(),
        });
        ForSource::Range {
            start,
            end,
            step: None,
            reverse,
        }
    }

    fn indexed_rep(&self, bounds: &IndexedRep<'_>, reverse: bool) -> (Option<Lexeme>, ForSource) {
        let name = self.lexeme(&bounds.name.identifier);
        let first = self.lower_expression(&bounds.first);
        let source = match &bounds.indexed_rep_opt {
            None => Self::counted_range(first, reverse),
            Some(tail) => ForSource::Range {
                start: first,
                end: self.lower_expression(&tail.rep_end.end),
                step: tail
                    .rep_end
                    .rep_end_opt
                    .as_ref()
                    .map(|part| Box::new(self.lower_expression(&part.rep_step.expression))),
                reverse,
            },
        };
        (Some(name), source)
    }

    fn syntax_error(&self, pos: Position, message: impl Into<String>) {
        self.expression_error
            .borrow_mut()
            .get_or_insert_with(|| (pos, message.into()));
    }

    fn parameters(
        &self,
        list: &crate::syntax::parser::rusk_grammar_trait::FunctionParameters<'_>,
    ) -> Vec<TypedBinding> {
        use crate::syntax::parser::rusk_grammar_trait::ParameterSlot;
        let mut parameters = Vec::new();
        let mut marker = None;
        for slot in iter::once(list.parameter_slot.as_ref()).chain(
            list.function_parameters_list
                .iter()
                .map(|item| item.parameter_slot.as_ref()),
        ) {
            match slot {
                ParameterSlot::Star(part) => {
                    let pos = self.position(&part.star.star);
                    if marker.replace(pos).is_some() {
                        self.syntax_error(pos, "duplicate named parameter marker");
                    }
                }
                ParameterSlot::ParameterValue(part) => {
                    let part = &part.parameter_value;
                    let mut binding = self.binding(&part.typed_binding);
                    binding.named = marker.is_some();
                    binding.default = part
                        .parameter_value_opt
                        .as_ref()
                        .map(|p| self.lower_expression(&p.parameter_default.expression));
                    if !binding.named && binding.default.is_some() {
                        self.syntax_error(
                            binding.name.position,
                            "only named parameters can have a default",
                        );
                    }
                    parameters.push(binding);
                }
            }
        }
        if let Some(pos) = marker
            && !parameters.last().is_some_and(|p| p.named)
        {
            self.syntax_error(pos, "expected a named parameter after '*'");
        }
        parameters
    }

    fn lower_function(&self, function: &FunctionDeclaration<'_>) -> Function {
        let parameters = function
            .function_declaration_opt0
            .as_ref()
            .map_or_else(Vec::new, |part| self.parameters(&part.function_parameters));
        Function {
            origin: super::FunctionOrigin::User,
            name: self.lexeme(&function.name.identifier),
            parameters,
            type_parameters: function
                .function_declaration_opt
                .as_ref()
                .map_or_else(Vec::new, |part| self.type_parameters(&part.type_parameters)),
            result: function
                .function_declaration_opt1
                .as_ref()
                .map(|part| self.lower_type_name(&part.function_result.type_name)),
            body: self.lower_block(&function.body),
        }
    }

    fn projection(&self, step: &PlaceStep<'_>) -> super::Projection {
        match step {
            PlaceStep::Index(p) => super::Projection::Index(
                self.position(&p.index.l_bracket),
                self.lower_expression(&p.index.expression),
            ),
            PlaceStep::Field(p) => {
                super::Projection::Field(self.lexeme(&p.field.identifier.identifier))
            }
        }
    }

    fn type_parameters(&self, params: &TypeParameters<'_>) -> Vec<super::GenericParameter> {
        iter::once(params.generic_parameter.as_ref())
            .chain(
                params
                    .type_parameters_list
                    .iter()
                    .map(|p| p.generic_parameter.as_ref()),
            )
            .map(|p| super::GenericParameter {
                name: self.lexeme(&p.name.identifier),
                kind: p
                    .generic_parameter_opt
                    .as_ref()
                    .map(|k| self.lexeme(&k.kind.identifier)),
            })
            .collect()
    }

    // A single destructuring declaration snapshots the entire RHS. Its bindings
    // cannot collide with source identifiers. Evaluate each target only when
    // its assignment is reached, as for an ordinary field or subscript store.
    fn assignment_pattern(
        &self,
        places: &crate::syntax::parser::rusk_grammar_trait::TuplePlaces<'_>,
        writes: &mut Vec<Statement>,
    ) -> super::Pattern {
        use crate::syntax::parser::rusk_grammar_trait::AssignmentPlace;
        let fields = [
            places.assignment_place.as_ref(),
            places.assignment_place0.as_ref(),
        ]
        .into_iter()
        .chain(
            places
                .tuple_places_list
                .iter()
                .map(|p| p.assignment_place.as_ref()),
        )
        .map(|place| match place {
            AssignmentPlace::TuplePlaces(p) => self.assignment_pattern(&p.tuple_places, writes),
            AssignmentPlace::NamedPlace(p) => {
                let p = &p.named_place;
                let name = self.lexeme(&p.identifier.identifier);
                if name.text == "_" && p.named_place_list.is_empty() {
                    return super::Pattern::Named(name, None);
                }
                let temporary = || Lexeme {
                    text: format!("$tuple{}", writes.len()),
                    position: name.position,
                };
                let binding = super::Pattern::Named(temporary(), None);
                let value = Expression::Name(temporary());
                writes.push(Statement::Assign(super::Assignment {
                    name,
                    indices: p
                        .named_place_list
                        .iter()
                        .map(|p| self.projection(&p.place_step))
                        .collect(),
                    compound: None,
                    value,
                }));
                binding
            }
        })
        .collect();
        super::Pattern::Tuple(fields)
    }

    fn lower_statement(&self, statement: &CstStatement<'_>) -> Statement {
        match statement {
            CstStatement::CommonStatement(item) => self.lower_common(&item.common_statement),
            CstStatement::MatchStatement(node) => {
                let m = &node.match_statement;
                Statement::Match(super::Match {
                    position: self.position(&m.match_keyword.match_keyword),
                    subject: Box::new(self.lower_expression(&m.expression)),
                    arms: m
                        .match_statement_list
                        .iter()
                        .map(|part| {
                            let arm = &part.statement_arm;
                            (
                                self.guarded_pattern(
                                    &arm.arm_head.pattern,
                                    &arm.arm_head.pattern_guard,
                                ),
                                self.lower_block(&arm.block),
                            )
                        })
                        .collect(),
                })
            }
            CstStatement::TupleAssignment(node) => {
                let node = &node.tuple_assignment;
                let mut writes = Vec::new();
                let pattern = self.assignment_pattern(&node.tuple_places, &mut writes);
                writes.insert(
                    0,
                    Statement::Let {
                        pattern,
                        failure: None,
                        ty: None,
                        value: self.lower_expression(&node.expression),
                    },
                );
                Statement::Block(writes)
            }
            CstStatement::PlaceStatement(statement) => {
                let statement = &statement.place_statement;
                let name = self.lexeme(&statement.identifier.identifier);
                let indices: Vec<_> = statement
                    .place_statement_list
                    .iter()
                    .map(|part| self.projection(&part.place_step))
                    .collect();
                let assignment = match statement.place_action.as_ref() {
                    PlaceAction::AssignValue(action) => &action.assign_value,
                    PlaceAction::MethodCall(action) => {
                        let receiver =
                            indices
                                .into_iter()
                                .fold(Expression::Name(name), |value, part| match part {
                                    super::Projection::Index(position, index) => {
                                        Expression::Index {
                                            position,
                                            vector: Box::new(value),
                                            index: Box::new(index),
                                        }
                                    }
                                    super::Projection::Field(name) => Expression::Field {
                                        receiver: Box::new(value),
                                        name,
                                    },
                                });
                        return Statement::Call(
                            self.lower_method_call(receiver, &action.method_call),
                        );
                    }
                };
                let compound = self.compound(&assignment.assignment_operator);
                let value = self.assignment_expression(&assignment.expression, true);
                Statement::Assign(super::Assignment {
                    name,
                    indices,
                    compound,
                    value,
                })
            }
            CstStatement::CallStatement(statement) => {
                let call = &statement.call_statement;
                let name = self.lexeme(&call.identifier.identifier);
                let (arguments, keywords) = self.call_body(&call.call_arguments.call_body);
                Statement::Call(Call {
                    keywords,
                    method: false,
                    name,
                    type_arguments: self.lower_type_arguments(&call.call_arguments),
                    arguments,
                })
            }
            CstStatement::BlockStatement(statement) => {
                Statement::Block(self.lower_block(&statement.block_statement.block))
            }
            CstStatement::IfStatement(statement) => {
                self.lower_if_statement(&statement.if_statement)
            }
        }
    }

    fn compound(&self, operator: &AssignmentOperator<'_>) -> Option<(IntegerOp, Position)> {
        match operator {
            AssignmentOperator::Equ(_) => None,
            AssignmentOperator::RightShiftAssign(op) => Some((
                IntegerOp::ShiftRight,
                self.position(&op.right_shift_assign.joint_right.right_angle),
            )),
            AssignmentOperator::CompoundOperator(operator) => {
                let token = &operator.compound_operator.compound_operator;
                let op = match self.cst.text(token) {
                    "+=" => IntegerOp::Add,
                    "-=" => IntegerOp::Subtract,
                    "*=" => IntegerOp::Multiply,
                    "/=" => IntegerOp::Divide,
                    "%=" => IntegerOp::Remainder,
                    "&=" => IntegerOp::BitAnd,
                    "|=" => IntegerOp::BitOr,
                    "^=" => IntegerOp::BitXor,
                    "<<=" => IntegerOp::ShiftLeft,
                    "**=" => IntegerOp::Power,
                    "<?=" => IntegerOp::Minimum,
                    ">?=" => IntegerOp::Maximum,
                    _ => unreachable!("grammar only accepts known compound operators"),
                };
                Some((op, self.position(token)))
            }
        }
    }

    fn lower_common(&self, statement: &CommonStatement<'_>) -> Statement {
        match statement {
            CommonStatement::StructDeclaration(item) => {
                let decl = &item.struct_declaration;
                Statement::TypeDeclaration(super::TypeDeclaration {
                    access: crate::types::RecordAccess::Public,
                    name: self.lexeme(&decl.name.identifier),
                    definition: super::TypeDefinition::Record {
                        parameters: decl
                            .struct_declaration_opt
                            .as_ref()
                            .map_or_else(Vec::new, |p| self.type_parameters(&p.type_parameters)),
                        fields: decl
                            .struct_declaration_list
                            .iter()
                            .map(|item| {
                                let field = &item.struct_field;
                                (
                                    self.lexeme(&field.name.identifier),
                                    self.lower_type_name(&field.ty),
                                )
                            })
                            .collect(),
                    },
                })
            }
            CommonStatement::EnumDeclaration(item) => {
                let decl = &item.enum_declaration;
                let parameters = decl
                    .enum_declaration_opt
                    .as_ref()
                    .map_or_else(Vec::new, |p| self.type_parameters(&p.type_parameters));
                let variants = decl
                    .enum_declaration_opt0
                    .iter()
                    .flat_map(|part| {
                        let items = &part.enum_variants;
                        iter::once(items.enum_variant.as_ref()).chain(
                            items
                                .enum_variants_list
                                .iter()
                                .map(|part| part.enum_variant.as_ref()),
                        )
                    })
                    .map(|item| {
                        let fields = item
                            .enum_variant_opt
                            .iter()
                            .flat_map(|p| p.enum_variant_opt0.iter())
                            .flat_map(|p| self.lower_type_list(&p.type_list))
                            .collect();
                        (self.lexeme(&item.identifier.identifier), fields)
                    })
                    .collect();
                Statement::TypeDeclaration(super::TypeDeclaration {
                    access: crate::types::RecordAccess::Public,
                    name: self.lexeme(&decl.name.identifier),
                    definition: super::TypeDefinition::Enum {
                        parameters,
                        variants,
                    },
                })
            }
            CommonStatement::TypeAlias(item) => {
                Statement::TypeDeclaration(super::TypeDeclaration {
                    access: crate::types::RecordAccess::Public,
                    name: self.lexeme(&item.type_alias.name.identifier),
                    definition: super::TypeDefinition::Alias(
                        self.lower_type_name(&item.type_alias.target),
                    ),
                })
            }
            CommonStatement::Declaration(statement) => Statement::Let {
                pattern: self.pattern(&statement.declaration.pattern),
                failure: statement
                    .declaration
                    .declaration_end
                    .declaration_end_opt
                    .as_ref()
                    .map(|part| {
                        (
                            self.position(&part.else_keyword.else_keyword),
                            self.lower_block(&part.block),
                        )
                    }),
                ty: statement
                    .declaration
                    .declaration_opt
                    .as_ref()
                    .map(|part| self.lower_type_name(&part.annotation.type_name)),
                value: self.lower_expression(&statement.declaration.expression),
            },
            CommonStatement::Output(statement) => Statement::Write(
                statement
                    .output
                    .output_opt
                    .as_ref()
                    .map_or_else(Vec::new, |output| self.lower_arguments(&output.arguments)),
                match statement.output.output_keyword.output_keyword.text() {
                    "wt" => super::OutputMode::Line,
                    "wr" => super::OutputMode::Raw,
                    "wf" => super::OutputMode::FlushLine,
                    _ => unreachable!("the grammar restricts output keywords"),
                },
            ),
            CommonStatement::ReturnStatement(statement) => {
                let statement = &statement.return_statement;
                Statement::Return {
                    keyword: self.lexeme(&statement.return_keyword.return_keyword),
                    value: statement
                        .return_statement_opt
                        .as_ref()
                        .map(|part| self.lower_expression(&part.expression)),
                }
            }
            CommonStatement::Input(statement) => {
                let bindings = &statement.input.input_bindings;
                let inputs = iter::once(bindings.input_binding.as_ref())
                    .chain(
                        bindings
                            .input_bindings_list
                            .iter()
                            .map(|item| item.input_binding.as_ref()),
                    )
                    .flat_map(|binding| {
                        iter::once(binding.input_target.as_ref())
                            .chain(
                                binding
                                    .input_binding_list
                                    .iter()
                                    .map(|item| item.input_target.as_ref()),
                            )
                            .map(|target| {
                                self.lower_input_target(
                                    target,
                                    Some(self.lower_type_name(&binding.ty)),
                                )
                            })
                    })
                    .collect();
                Statement::Read(inputs)
            }
            CommonStatement::ReadInto(statement) => {
                let read = &statement.read_into;
                Statement::Read(
                    iter::once(read.input_target.as_ref())
                        .chain(
                            read.read_into_list
                                .iter()
                                .map(|part| part.input_target.as_ref()),
                        )
                        .map(|target| self.lower_input_target(target, None))
                        .collect(),
                )
            }
            CommonStatement::Iteration(part) => {
                let iteration = &part.iteration;
                let label = iteration
                    .iteration_opt
                    .as_ref()
                    .map(|part| self.lexeme(&part.loop_label.loop_label_name.loop_label_name));
                self.lower_loop(label, &iteration.loop_form)
            }
            CommonStatement::BreakStatement(statement) => Statement::Break(
                self.position(&statement.break_statement.break_keyword.break_keyword),
                statement
                    .break_statement
                    .break_statement_opt
                    .as_ref()
                    .map(|part| self.lexeme(&part.identifier.identifier)),
            ),
            CommonStatement::ContinueStatement(statement) => Statement::Continue(
                self.position(
                    &statement
                        .continue_statement
                        .continue_keyword
                        .continue_keyword,
                ),
                statement
                    .continue_statement
                    .continue_statement_opt
                    .as_ref()
                    .map(|part| self.lexeme(&part.identifier.identifier)),
            ),
        }
    }

    fn lower_test(
        &self,
        condition: &crate::syntax::parser::rusk_grammar_trait::Condition<'_>,
    ) -> super::Condition {
        use crate::syntax::parser::rusk_grammar_trait::Condition;
        match condition {
            Condition::Expression(part) => {
                super::Condition::Expression(self.lower_expression(&part.expression))
            }
            Condition::PatternCondition(part) => {
                let pattern = &part.pattern_condition;
                super::Condition::Pattern {
                    pattern: self
                        .guarded_pattern(&pattern.let_pattern.pattern, &pattern.pattern_guard),
                    value: self.lower_expression(&pattern.expression),
                }
            }
        }
    }

    fn guarded_pattern(
        &self,
        pattern: &CstPattern<'_>,
        guard: &PatternGuard<'_>,
    ) -> GuardedPattern {
        GuardedPattern {
            pattern: self.pattern(pattern),
            guard: guard
                .pattern_guard_opt
                .as_ref()
                .map(|part| Box::new(self.lower_expression(&part.expression))),
        }
    }

    fn lower_loop(&self, label: Option<Lexeme>, form: &LoopForm<'_>) -> Statement {
        match form {
            LoopForm::DoStatement(statement) => {
                let statement = &statement.do_statement;
                Statement::While {
                    label,
                    test_after_body: true,
                    condition: super::Condition::Expression(
                        self.lower_expression(&statement.condition),
                    ),
                    body: self.lower_block(&statement.body),
                    else_block: match statement.do_end.as_ref() {
                        DoEnd::LoopElse(end) => self.lower_block(&end.loop_else.block),
                        DoEnd::Semicolon(_) => Vec::new(),
                    },
                }
            }
            LoopForm::WhileStatement(statement) => {
                let statement = &statement.while_statement;
                Statement::While {
                    label,
                    test_after_body: false,
                    condition: self.lower_test(&statement.condition),
                    body: self.lower_block(&statement.body),
                    else_block: statement
                        .while_statement_opt
                        .as_ref()
                        .map_or_else(Vec::new, |branch| self.lower_block(&branch.loop_else.block)),
                }
            }
            LoopForm::LoopStatement(statement) => {
                let statement = &statement.loop_statement;
                Statement::While {
                    label,
                    test_after_body: false,
                    condition: super::Condition::Expression(Expression::Bool {
                        value: true,
                        position: self.position(&statement.loop_keyword.loop_keyword),
                    }),
                    body: self.lower_block(&statement.block),
                    else_block: Vec::new(),
                }
            }
            LoopForm::RepStatement(statement) => {
                let statement = &statement.rep_statement;
                let (name, source) = match statement.rep_head.as_ref() {
                    RepHead::ForwardRep(part) => match part.forward_rep.rep_bounds.as_ref() {
                        RepBounds::IndexedRep(bounds) => {
                            self.indexed_rep(&bounds.indexed_rep, false)
                        }
                        RepBounds::Expression(count) => {
                            let end = self.lower_expression(&count.expression);
                            (None, Self::counted_range(end, false))
                        }
                    },
                    RepHead::ReverseRep(part) => {
                        self.indexed_rep(&part.reverse_rep.indexed_rep, true)
                    }
                };
                Statement::For {
                    label,
                    binding: ForBinding::Name(name),
                    source: Box::new(source),
                    body: self.lower_block(&statement.body),
                    else_block: statement
                        .rep_statement_opt
                        .as_ref()
                        .map_or_else(Vec::new, |part| self.lower_block(&part.loop_else.block)),
                }
            }
            LoopForm::ForStatement(statement) => {
                let statement = &statement.for_statement;
                let (binding, source) =
                    match statement.for_head.as_ref() {
                        ForHead::NamedFor(head) => {
                            let head = &head.named_for;
                            (
                                ForBinding::Name(Some(self.lexeme(&head.name.identifier))),
                                &head.for_source,
                            )
                        }
                        ForHead::TupleFor(head) => {
                            let head = &head.tuple_for;
                            (
                                ForBinding::Pattern(GuardedPattern {
                                    pattern: self.tuple_pattern(&head.pattern, &head.pattern_tail),
                                    guard: None,
                                }),
                                &head.for_source,
                            )
                        }
                        ForHead::PatternFor(head) => {
                            let head = &head.pattern_for;
                            (
                                ForBinding::Pattern(self.guarded_pattern(
                                    &head.let_pattern.pattern,
                                    &head.pattern_guard,
                                )),
                                &head.for_source,
                            )
                        }
                    };
                Statement::For {
                    label,
                    binding,
                    source: Box::new(self.lower_for_source(&source.first)),
                    body: self.lower_block(&statement.body),
                    else_block: statement
                        .for_statement_opt
                        .as_ref()
                        .map_or_else(Vec::new, |branch| self.lower_block(&branch.loop_else.block)),
                }
            }
        }
    }

    fn lower_if_statement(&self, statement: &IfStatement<'_>) -> Statement {
        let else_block = statement
            .if_statement_opt
            .as_ref()
            .map_or_else(Vec::new, |branch| {
                match branch.else_clause.else_branch.as_ref() {
                    ElseBranch::Block(block) => self.lower_block(&block.block),
                    ElseBranch::IfStatement(statement) => {
                        vec![self.lower_if_statement(&statement.if_statement)]
                    }
                }
            });
        Statement::If {
            condition: self.lower_test(&statement.condition),
            then_block: self.lower_block(&statement.then_block),
            else_block,
        }
    }

    fn lower_bindings(&self, bindings: &Bindings<'_>) -> Vec<TypedBinding> {
        iter::once(bindings.typed_binding.as_ref())
            .chain(
                bindings
                    .bindings_list
                    .iter()
                    .map(|item| item.typed_binding.as_ref()),
            )
            .map(|binding| self.binding(binding))
            .collect()
    }

    fn binding(
        &self,
        binding: &crate::syntax::parser::rusk_grammar_trait::TypedBinding<'_>,
    ) -> TypedBinding {
        TypedBinding {
            by_ref: binding.typed_binding_opt.is_some(),
            name: self.lexeme(&binding.name.identifier),
            ty: self.lower_type_name(&binding.ty),
            named: false,
            default: None,
        }
    }

    fn lower_type_list(
        &self,
        list: &crate::syntax::parser::rusk_grammar_trait::TypeList<'_>,
    ) -> Vec<TypeName> {
        iter::once(list.type_name.as_ref())
            .chain(list.type_list_list.iter().map(|r| r.type_name.as_ref()))
            .map(|t| self.lower_type_name(t))
            .collect()
    }

    fn lower_type_name(&self, name: &CstTypeName<'_>) -> TypeName {
        let ty = match name {
            CstTypeName::TrueLiteral(node) => TypeName {
                name: self.lexeme(&node.true_literal.true_literal),
                arguments: Vec::new(),
            },
            CstTypeName::FalseLiteral(node) => TypeName {
                name: self.lexeme(&node.false_literal.false_literal),
                arguments: Vec::new(),
            },
            CstTypeName::NumberLiteral(node) => TypeName {
                name: self.lexeme(&node.number_literal.number_literal),
                arguments: Vec::new(),
            },
            CstTypeName::NegativePattern(node) => {
                let token = &node.negative_pattern.number_literal.number_literal;
                let mut name = self.lexeme(token);
                name.text.insert(0, '-');
                name.position = self.position(&node.negative_pattern.minus);
                TypeName {
                    name,
                    arguments: Vec::new(),
                }
            }
            CstTypeName::NamedType(node) => {
                let node = &node.named_type;
                TypeName {
                    name: self.lexeme(&node.identifier.identifier),
                    arguments: node
                        .named_type_opt
                        .as_ref()
                        .map(|p| self.lower_type_list(&p.type_list))
                        .unwrap_or_default(),
                }
            }
            CstTypeName::TupleType(node) => {
                let node = &node.tuple_type;
                let mut arguments = vec![self.lower_type_name(&node.type_name)];
                arguments.extend(self.lower_type_list(&node.type_list));
                TypeName {
                    name: Lexeme {
                        text: "Tuple".into(),
                        position: self.position(&node.l_paren),
                    },
                    arguments,
                }
            }
        };
        if ty.name.text == "Tuple" && ty.arguments.len() >= 2 {
            self.tuple_arities.borrow_mut().insert(ty.arguments.len());
        }
        ty
    }

    fn lower_block(&self, block: &Block<'_>) -> Vec<Statement> {
        self.leading_loop(&block.block_head)
            .into_iter()
            .chain(
                block
                    .block_list
                    .iter()
                    .map(|item| self.lower_statement(&item.statement)),
            )
            .collect()
    }

    fn leading_loop(&self, head: &BlockHead<'_>) -> Option<Statement> {
        match head {
            BlockHead::LabelledBlockHead(p) => {
                let prefix = &p.labelled_block_head;
                let label = self.lexeme(&prefix.loop_label.loop_label_name.loop_label_name);
                Some(self.lower_loop(Some(label), &prefix.loop_form))
            }
            _ => None,
        }
    }

    fn lower_input_target(&self, target: &InputTarget<'_>, ty: Option<TypeName>) -> InputBinding {
        let (lengths, keywords) = target
            .input_target_opt
            .as_ref()
            .map_or_else(Default::default, |p| {
                self.call_items(&p.input_length.call_items)
            });
        InputBinding {
            name: self.lexeme(&target.name.identifier),
            ty,
            lengths,
            keywords,
        }
    }

    fn lower_for_source(&self, source: &CstExpression<'_>) -> ForSource {
        if let CstExpression::LogicalExpressionExpressionOpt(expr) = source
            && expr.expression_opt.is_none()
        {
            let expr = &expr.logical_expression;
            if let Some(tail) = &expr.logical_expression_opt {
                return ForSource::Range {
                    start: self.lower_or(&expr.first),
                    end: self.lower_or(&tail.range_end.end),
                    step: None,
                    reverse: false,
                };
            }
        }
        ForSource::Sequence(self.lower_expression(source))
    }

    fn lower_value_block(&self, block: &ValueBlock<'_>) -> Expression {
        let position = match block.block_head.as_ref() {
            BlockHead::PlainBrace(part) => self.position(&part.plain_brace.plain_brace),
            BlockHead::LabelledBlockHead(part) => {
                self.position(&part.labelled_block_head.record_brace.plain_brace)
            }
        };
        let mut statements: Vec<_> = self.leading_loop(&block.block_head).into_iter().collect();
        let mut items = block.value_items.as_ref();
        let tail = loop {
            statements.extend(
                items
                    .value_items_list
                    .iter()
                    .map(|item| self.lower_common(&item.common_statement)),
            );
            let Some(item) = &items.value_items_opt else {
                break Expression::Unit(position);
            };
            let expr =
                self.assignment_expression(&item.expression, item.value_items_opt0.is_some());
            let Some(rest) = &item.value_items_opt0 else {
                break expr;
            };
            statements.push(Statement::Discard(expr));
            items = &rest.discarded_value.value_items;
        };
        if statements.is_empty() {
            tail
        } else {
            Expression::Block {
                position,
                statements,
                tail: Box::new(tail),
            }
        }
    }

    fn assign_place(
        mut target: Expression,
        compound: Option<(IntegerOp, Position)>,
        value: Expression,
    ) -> Result<super::Assignment, Position> {
        let mut indices = Vec::new();
        loop {
            match target {
                Expression::Index {
                    position,
                    vector,
                    index,
                } => {
                    indices.push(super::Projection::Index(position, *index));
                    target = *vector;
                }
                Expression::Field { receiver, name } => {
                    indices.push(super::Projection::Field(name));
                    target = *receiver;
                }
                Expression::Name(name) => {
                    indices.reverse();
                    return Ok(super::Assignment {
                        name,
                        indices,
                        compound,
                        value,
                    });
                }
                other => return Err(other.position()),
            }
        }
    }

    fn tuple_assignment_items(
        target: Expression,
    ) -> Result<(super::Pattern, Expression), Position> {
        let position = target.position();
        if let Expression::Tuple { elements, .. } = target {
            let (bindings, results) = elements
                .into_iter()
                .map(Self::tuple_assignment_items)
                .collect::<Result<Vec<_>, _>>()?
                .into_iter()
                .unzip();
            return Ok((
                super::Pattern::Tuple(bindings),
                Expression::Tuple {
                    position,
                    elements: results,
                },
            ));
        }
        let temporary = Lexeme {
            text: format!("$assigned{}_{}", position.line, position.column),
            position,
        };
        let value = Expression::Name(temporary.clone());
        let result = if matches!(&target, Expression::Name(name) if name.text == "_") {
            value
        } else {
            Expression::Assignment {
                position,
                target: Box::new(Self::assign_place(target, None, value)?),
            }
        };
        Ok((super::Pattern::Named(temporary, None), result))
    }

    fn lower_expression(&self, expression: &CstExpression<'_>) -> Expression {
        self.assignment_expression(expression, false)
    }

    fn assignment_expression(&self, expression: &CstExpression<'_>, allowed: bool) -> Expression {
        let (expression, assignment) = match expression {
            CstExpression::Lambda(part) => {
                let lambda = &part.lambda;
                return Expression::Lambda {
                    position: self.position(&lambda.l_paren),
                    parameters: lambda
                        .lambda_opt
                        .as_ref()
                        .map_or_else(Vec::new, |part| self.lower_bindings(&part.bindings)),
                    body: Box::new(self.lower_expression(&lambda.expression)),
                };
            }
            CstExpression::LogicalExpressionExpressionOpt(part) => {
                (&part.logical_expression, &part.expression_opt)
            }
        };
        let value = self.lower_logical(expression);
        use crate::syntax::parser::rusk_grammar_trait::ExpressionTail;
        match assignment
            .as_ref()
            .map(|tail| tail.expression_tail.as_ref())
        {
            Some(ExpressionTail::AssignmentTail(part)) => {
                let tail = &part.assignment_tail;
                let compound = self.compound(&tail.assignment_operator);
                let position = match (compound, tail.assignment_operator.as_ref()) {
                    (Some((_, pos)), _) => pos,
                    (_, AssignmentOperator::Equ(token)) => self.position(&token.equ),
                    _ => unreachable!("compound operators carry their position"),
                };
                if !allowed {
                    self.syntax_error(
                        position,
                        "put parentheses around an assignment used as a value",
                    );
                }
                let rhs = self.assignment_expression(&tail.expression, true);
                let assignment = if compound.is_none() && matches!(value, Expression::Tuple { .. })
                {
                    Self::tuple_assignment_items(value).map(|(pattern, result)| Expression::Block {
                        position,
                        statements: vec![Statement::Let {
                            pattern,
                            ty: None,
                            failure: None,
                            value: rhs,
                        }],
                        tail: Box::new(result),
                    })
                } else {
                    Self::assign_place(value, compound, rhs).map(|target| Expression::Assignment {
                        position,
                        target: Box::new(target),
                    })
                };
                match assignment {
                    Ok(result) => result,
                    Err(pos) => {
                        self.syntax_error(pos, "invalid assignment target");
                        Expression::Unit(pos)
                    }
                }
            }
            Some(ExpressionTail::Coalescing(part)) => {
                let tail = &part.coalescing;
                Expression::Coalesce {
                    position: self.position(&tail.coalesce_operator.coalesce_operator),
                    option: Box::new(value),
                    fallback: Box::new(self.lower_expression(&tail.expression)),
                }
            }
            None => value,
        }
    }

    fn lower_logical(
        &self,
        expression: &crate::syntax::parser::rusk_grammar_trait::LogicalExpression<'_>,
    ) -> Expression {
        let mut left = self.lower_or(&expression.first);
        if let Some(tail) = &expression.logical_expression_opt {
            let position = self.position(&tail.range_end.range_dots.range_dots);
            left = Expression::Call(Call {
                keywords: Vec::new(),
                name: Lexeme {
                    text: "__range__".into(),
                    position,
                },
                method: false,
                type_arguments: Vec::new(),
                arguments: vec![left, self.lower_or(&tail.range_end.end)],
            });
        }
        left
    }

    fn lower_or(&self, expression: &OrExpression<'_>) -> Expression {
        let mut left = self.lower_and(&expression.logical_and);
        for tail in &expression.or_expression_list {
            let tail = &tail.disjunction;
            let position = self.position(&tail.or_or);
            left = logical_if(
                position,
                left,
                Expression::Bool {
                    value: true,
                    position,
                },
                self.lower_and(&tail.logical_and),
            );
        }
        left
    }

    fn lower_and(&self, expression: &LogicalAnd<'_>) -> Expression {
        let mut left = self.lower_bit_or(&expression.bit_or);
        for tail in &expression.logical_and_list {
            let tail = &tail.conjunction;
            let position = self.position(&tail.amp_amp);
            left = logical_if(
                position,
                left,
                self.lower_bit_or(&tail.bit_or),
                Expression::Bool {
                    value: false,
                    position,
                },
            );
        }
        left
    }

    fn lower_bit_or(&self, expression: &BitOr<'_>) -> Expression {
        let mut left = self.lower_bit_xor(&expression.bit_xor);
        for tail in &expression.bit_or_list {
            let tail = &tail.bit_or_tail;
            left = self.binary(
                IntegerOp::BitOr,
                &tail.or,
                left,
                self.lower_bit_xor(&tail.bit_xor),
            );
        }
        left
    }

    fn lower_bit_xor(&self, expression: &BitXor<'_>) -> Expression {
        let mut left = self.lower_bit_and(&expression.bit_and);
        for tail in &expression.bit_xor_list {
            let tail = &tail.bit_xor_tail;
            left = self.binary(
                IntegerOp::BitXor,
                &tail.circumflex,
                left,
                self.lower_bit_and(&tail.bit_and),
            );
        }
        left
    }

    fn lower_bit_and(&self, expression: &BitAnd<'_>) -> Expression {
        let mut left = self.lower_compared(&expression.compared);
        for tail in &expression.bit_and_list {
            let tail = &tail.bit_and_tail;
            left = self.binary(
                IntegerOp::BitAnd,
                &tail.amp,
                left,
                self.lower_compared(&tail.compared),
            );
        }
        left
    }

    fn lower_compared(&self, expression: &Compared<'_>) -> Expression {
        let left = self.lower_three_way(&expression.three_way);
        let mut comparisons = expression
            .compared_list
            .iter()
            .map(|tail| self.lower_comparison(&tail.comparison));
        let Some(first) = comparisons.next() else {
            return left;
        };
        Expression::Compare {
            left: Box::new(left),
            first: Box::new(first),
            rest: comparisons.collect(),
        }
    }

    fn lower_comparison(&self, tail: &Comparison<'_>) -> super::Comparison {
        let (op, operator, right) = match tail {
            Comparison::Equal(tail) => (
                ComparisonOp::Equal,
                &tail.equal.equ_equ,
                &tail.equal.three_way,
            ),
            Comparison::NotEqual(tail) => (
                ComparisonOp::NotEqual,
                &tail.not_equal.bang_equ,
                &tail.not_equal.three_way,
            ),
            Comparison::Less(tail) => (
                ComparisonOp::Less,
                &tail.less.type_open,
                &tail.less.three_way,
            ),
            Comparison::LessEqual(tail) => (
                ComparisonOp::LessEqual,
                &tail.less_equal.l_t_equ,
                &tail.less_equal.three_way,
            ),
            Comparison::Greater(tail) => (
                ComparisonOp::Greater,
                &tail.greater.right_angle.right_angle,
                &tail.greater.three_way,
            ),
            Comparison::GreaterEqual(tail) => (
                ComparisonOp::GreaterEqual,
                &tail.greater_equal.joint_right.right_angle,
                &tail.greater_equal.three_way,
            ),
        };
        super::Comparison {
            op,
            operator: if matches!(op, ComparisonOp::GreaterEqual) {
                super::Lexeme {
                    text: ">=".into(),
                    position: self.position(operator),
                }
            } else {
                self.lexeme(operator)
            },
            right: self.lower_three_way(right),
        }
    }

    fn lower_three_way(
        &self,
        expression: &crate::syntax::parser::rusk_grammar_trait::ThreeWay<'_>,
    ) -> Expression {
        let left = self.lower_extremum(&expression.extremum);
        let Some(tail) = &expression.three_way_opt else {
            return left;
        };
        let tail = &tail.three_way_tail;
        Expression::ThreeWay(Call {
            keywords: Vec::new(),
            method: false,
            name: Lexeme {
                text: "__cmp__".into(),
                position: self.position(&tail.spaceship.spaceship),
            },
            type_arguments: Vec::new(),
            arguments: vec![left, self.lower_extremum(&tail.extremum)],
        })
    }

    fn lower_extremum(&self, expression: &Extremum<'_>) -> Expression {
        let mut left = self.lower_shift(&expression.shift);
        for tail in &expression.extremum_list {
            let (op, operator, right) = match tail.extremum_operator.as_ref() {
                ExtremumOperator::Minimum(tail) => (
                    IntegerOp::Minimum,
                    &tail.minimum.l_t_quest,
                    &tail.minimum.shift,
                ),
                ExtremumOperator::Maximum(tail) => (
                    IntegerOp::Maximum,
                    &tail.maximum.g_t_quest,
                    &tail.maximum.shift,
                ),
            };
            left = self.binary(op, operator, left, self.lower_shift(right));
        }
        left
    }

    fn lower_shift(&self, expression: &Shift<'_>) -> Expression {
        let mut left = self.lower_sum(&expression.sum);
        for tail in &expression.shift_list {
            let (op, operator, right) = match tail.shift_operator.as_ref() {
                ShiftOperator::ShiftLeft(tail) => (
                    IntegerOp::ShiftLeft,
                    &tail.shift_left.l_t_l_t,
                    &tail.shift_left.sum,
                ),
                ShiftOperator::ShiftRight(tail) => (
                    IntegerOp::ShiftRight,
                    &tail.shift_right.joint_right.right_angle,
                    &tail.shift_right.sum,
                ),
            };
            left = self.binary(op, operator, left, self.lower_sum(right));
        }
        left
    }

    fn lower_sum(&self, sum: &Sum<'_>) -> Expression {
        let mut left = self.lower_product(&sum.product);
        for tail in &sum.sum_list {
            let (op, operator, right) = match tail.additive.as_ref() {
                Additive::Add(tail) => (IntegerOp::Add, &tail.add.plus, &tail.add.product),
                Additive::Subtract(tail) => (
                    IntegerOp::Subtract,
                    &tail.subtract.minus,
                    &tail.subtract.product,
                ),
            };
            left = self.binary(op, operator, left, self.lower_product(right));
        }
        left
    }

    fn lower_product(&self, product: &Product<'_>) -> Expression {
        let mut left = self.lower_unary(&product.unary);
        for tail in &product.product_list {
            let (op, operator, right) = match tail.multiplicative.as_ref() {
                Multiplicative::Multiply(tail) => (
                    IntegerOp::Multiply,
                    &tail.multiply.star,
                    &tail.multiply.unary,
                ),
                Multiplicative::Divide(tail) => {
                    (IntegerOp::Divide, &tail.divide.slash, &tail.divide.unary)
                }
                Multiplicative::Remainder(tail) => (
                    IntegerOp::Remainder,
                    &tail.remainder.percent,
                    &tail.remainder.unary,
                ),
            };
            left = self.binary(op, operator, left, self.lower_unary(right));
        }
        left
    }

    fn binary(
        &self,
        op: IntegerOp,
        operator: &Token<'_>,
        left: Expression,
        right: Expression,
    ) -> Expression {
        Expression::Binary {
            op,
            operator: if matches!(op, IntegerOp::ShiftRight) {
                super::Lexeme {
                    text: ">>".into(),
                    position: self.position(operator),
                }
            } else {
                self.lexeme(operator)
            },
            left: Box::new(left),
            right: Box::new(right),
        }
    }

    fn lower_unary(&self, expression: &Unary<'_>) -> Expression {
        match expression {
            Unary::UnaryPlus(expression) => {
                let expression = &expression.unary_plus;
                Expression::Positive {
                    operator: self.lexeme(&expression.plus),
                    operand: Box::new(self.lower_unary(&expression.unary)),
                }
            }
            Unary::BitNot(expression) => {
                let expression = &expression.bit_not;
                Expression::BitNot {
                    operator: self.lexeme(&expression.tilde),
                    operand: Box::new(self.lower_unary(&expression.unary)),
                }
            }
            Unary::Negation(expression) => Expression::Negate {
                operator: self.lexeme(&expression.negation.minus),
                operand: Box::new(self.lower_unary(&expression.negation.unary)),
            },
            Unary::LogicalNot(expression) => {
                let expression = &expression.logical_not;
                Expression::LogicalNot {
                    operator: self.lexeme(&expression.bang),
                    operand: Box::new(self.lower_unary(&expression.unary)),
                }
            }
            Unary::Power(expression) => {
                let expression = &expression.power;
                let base = self.lower_postfix(&expression.postfix);
                let Some(exponent) = &expression.power_opt else {
                    return base;
                };
                let exponent = &exponent.exponent;
                self.binary(
                    IntegerOp::Power,
                    &exponent.star_star,
                    base,
                    self.lower_unary(&exponent.unary),
                )
            }
        }
    }

    fn lower_postfix(&self, postfix: &Postfix<'_>) -> Expression {
        let mut value = self.lower_primary(&postfix.primary);
        for tail in &postfix.postfix_list {
            value = match tail.postfix_part.as_ref() {
                PostfixPart::Field(part) => Expression::Field {
                    receiver: Box::new(value),
                    name: self.lexeme(&part.field.identifier.identifier),
                },
                PostfixPart::Unwrap(part) => Expression::Call(super::Call {
                    keywords: Vec::new(),
                    method: false,
                    name: Lexeme {
                        text: "__unwrap__".into(),
                        position: self.position(&part.unwrap.unwrap),
                    },
                    type_arguments: Vec::new(),
                    arguments: vec![value],
                }),
                PostfixPart::Index(tail) => Expression::Index {
                    position: self.position(&tail.index.l_bracket),
                    vector: Box::new(value),
                    index: Box::new(self.lower_expression(&tail.index.expression)),
                },
                PostfixPart::MethodCall(tail) => {
                    Expression::Call(self.lower_method_call(value, &tail.method_call))
                }
            };
        }
        value
    }

    fn lower_literal(&self, literal: &Literal<'_>) -> Expression {
        match literal {
            Literal::NumberLiteral(literal) => {
                Expression::Number(self.lexeme(&literal.number_literal.number_literal))
            }
            Literal::CharLiteral(literal) => {
                Expression::Char(self.lexeme(&literal.char_literal.char_literal))
            }
            Literal::StringLiteral(literal) => {
                Expression::Str(self.lexeme(&literal.string_literal.string_literal))
            }
            Literal::TrueLiteral(literal) => Expression::Bool {
                value: true,
                position: self.position(&literal.true_literal.true_literal),
            },
            Literal::FalseLiteral(literal) => Expression::Bool {
                value: false,
                position: self.position(&literal.false_literal.false_literal),
            },
        }
    }

    fn pattern(&self, pattern: &CstPattern<'_>) -> super::Pattern {
        let first = self.pattern_atom(&pattern.pattern_atom);
        if pattern.pattern_list.is_empty() {
            return first;
        }
        super::Pattern::Or(
            iter::once(first)
                .chain(
                    pattern
                        .pattern_list
                        .iter()
                        .map(|part| self.pattern_atom(&part.pattern_atom)),
                )
                .collect(),
        )
    }

    fn payload_pattern(
        &self,
        payload: &crate::syntax::parser::rusk_grammar_trait::PayloadPattern<'_>,
    ) -> Vec<super::Pattern> {
        let Some(part) = &payload.payload_pattern_opt else {
            return Vec::new();
        };
        let mut fields = vec![self.pattern(&part.pattern)];
        if let Some(rest) = &part.payload_pattern_opt0 {
            let tail = &rest.pattern_tail;
            fields.extend(
                iter::once(tail.pattern.as_ref())
                    .chain(tail.pattern_tail_list.iter().map(|p| p.pattern.as_ref()))
                    .map(|p| self.pattern(p)),
            );
        }
        fields
    }

    fn tuple_pattern(
        &self,
        first: &CstPattern<'_>,
        tail: &crate::syntax::parser::rusk_grammar_trait::PatternTail<'_>,
    ) -> super::Pattern {
        let items = [first, tail.pattern.as_ref()]
            .into_iter()
            .chain(tail.pattern_tail_list.iter().map(|p| p.pattern.as_ref()))
            .map(|p| self.pattern(p))
            .collect();
        super::Pattern::Tuple(items)
    }

    fn pattern_atom(&self, pattern: &PatternAtom<'_>) -> super::Pattern {
        match pattern {
            PatternAtom::GroupedPattern(part) => {
                let p = &part.grouped_pattern;
                let Some(group) = &p.grouped_pattern_opt else {
                    return super::Pattern::Literal(Expression::Unit(self.position(&p.l_paren)));
                };
                match &group.grouped_pattern_opt0 {
                    Some(tail) => self.tuple_pattern(&group.pattern, &tail.pattern_tail),
                    None => self.pattern(&group.pattern),
                }
            }
            PatternAtom::Literal(part) => {
                super::Pattern::Literal(self.lower_literal(&part.literal))
            }
            PatternAtom::NegativePattern(part) => {
                let p = &part.negative_pattern;
                super::Pattern::Literal(Expression::Negate {
                    operator: self.lexeme(&p.minus),
                    operand: Box::new(Expression::Number(
                        self.lexeme(&p.number_literal.number_literal),
                    )),
                })
            }
            PatternAtom::NamedPattern(part) => {
                let p = &part.named_pattern;
                use crate::syntax::parser::rusk_grammar_trait::{PatternBody, PatternSuffix};
                let name = self.lexeme(&p.identifier.identifier);
                let Some(part) = &p.named_pattern_opt else {
                    return super::Pattern::Named(name, None);
                };
                let typed = match part.pattern_suffix.as_ref() {
                    PatternSuffix::PayloadPattern(part) => {
                        return super::Pattern::Named(
                            name,
                            Some(self.payload_pattern(&part.payload_pattern)),
                        );
                    }
                    PatternSuffix::TypedPattern(part) => &part.typed_pattern,
                };
                let owner = TypeName {
                    name,
                    arguments: typed
                        .typed_pattern_opt
                        .as_ref()
                        .map_or_else(Vec::new, |a| self.type_arguments(&a.type_arguments)),
                };
                match typed.pattern_body.as_ref() {
                    PatternBody::VariantPattern(part) => {
                        let v = &part.variant_pattern;
                        super::Pattern::Variant {
                            owner,
                            variant: self.lexeme(&v.variant.identifier),
                            payload: v.variant_pattern_opt.as_ref().map_or_else(Vec::new, |p| {
                                self.payload_pattern(&p.payload_pattern)
                            }),
                        }
                    }
                    PatternBody::RecordPattern(part) => {
                        let fields = self.record_pattern_fields(&part.record_pattern);
                        super::Pattern::Record { owner, fields }
                    }
                }
            }
        }
    }

    fn record_pattern_fields(
        &self,
        record: &crate::syntax::parser::rusk_grammar_trait::RecordPattern<'_>,
    ) -> Vec<super::PatternField> {
        use crate::syntax::parser::rusk_grammar_trait::RecordPatternField;
        record
            .record_pattern_opt
            .iter()
            .flat_map(|p| {
                let fields = &p.record_pattern_fields;
                iter::once(fields.record_pattern_field.as_ref()).chain(
                    fields
                        .record_pattern_fields_list
                        .iter()
                        .map(|p| p.record_pattern_field.as_ref()),
                )
            })
            .map(|entry| match entry {
                RecordPatternField::RangeDots(r) => {
                    super::PatternField::Rest(self.position(&r.range_dots.range_dots))
                }
                RecordPatternField::FieldPattern(f) => {
                    let field = &f.field_pattern;
                    let name = self.lexeme(&field.identifier.identifier);
                    let inner = field.field_pattern_opt.as_ref().map_or_else(
                        || super::Pattern::Named(name.clone(), None),
                        |p| self.pattern(&p.pattern),
                    );
                    super::PatternField::Field(name, Box::new(inner))
                }
            })
            .collect()
    }

    fn lower_primary(&self, primary: &Primary<'_>) -> Expression {
        match primary {
            Primary::ValueBlock(part) => self.lower_value_block(&part.value_block),
            Primary::MatchExpression(node) => {
                let m = &node.match_expression;
                Expression::Match(super::Match {
                    position: self.position(&m.match_keyword.match_keyword),
                    subject: Box::new(self.lower_expression(&m.expression)),
                    arms: m
                        .match_expression_list
                        .iter()
                        .map(|part| {
                            let arm = &part.value_arm;
                            let body = match arm.arm_value.as_ref() {
                                ArmValue::BlockArrowValueBlockArmValueOpt(block) => {
                                    self.lower_value_block(&block.value_block)
                                }
                                ArmValue::ExprArrowExpressionListComma(expr) => {
                                    self.lower_expression(&expr.expression)
                                }
                            };
                            (
                                self.guarded_pattern(
                                    &arm.arm_head.pattern,
                                    &arm.arm_head.pattern_guard,
                                ),
                                body,
                            )
                        })
                        .collect(),
                })
            }
            Primary::VectorLiteral(literal) => self.lower_vector(&literal.vector_literal),
            Primary::Literal(part) => self.lower_literal(&part.literal),
            Primary::NamedValue(value) => self.lower_named_value(&value.named_value),
            Primary::IfExpression(expression) => {
                self.lower_if_expression(&expression.if_expression)
            }
            Primary::Parenthesized(expression) => {
                let group = &expression.parenthesized;
                let first = self
                    .assignment_expression(&group.expression, group.parenthesized_opt.is_none());
                if let Some(tail) = &group.parenthesized_opt {
                    let mut elements = vec![first];
                    elements.extend(self.lower_arguments(&tail.arguments));
                    self.tuple_arities.borrow_mut().insert(elements.len());
                    Expression::Tuple {
                        position: self.position(&group.l_paren),
                        elements,
                    }
                } else {
                    first
                }
            }
        }
    }

    fn lower_vector(&self, literal: &VectorLiteral<'_>) -> Expression {
        let position = self.position(&literal.l_bracket);
        let Some(elements) = &literal.vector_literal_opt else {
            return Expression::Vector {
                position,
                elements: Vec::new(),
            };
        };
        let elements = &elements.vector_elements;
        let first = self.lower_expression(&elements.expression);
        match elements
            .vector_elements_opt
            .as_ref()
            .map(|tail| tail.vector_tail.as_ref())
        {
            Some(VectorTail::RepeatElements(tail)) => Expression::RepeatVector {
                position,
                value: Box::new(first),
                length: Box::new(self.lower_expression(&tail.repeat_elements.expression)),
            },
            tail => {
                let mut elements = vec![first];
                if let Some(VectorTail::MoreElements(tail)) = tail {
                    let more = &tail.more_elements;
                    elements.push(self.lower_expression(&more.expression));
                    elements.extend(
                        more.more_elements_list
                            .iter()
                            .map(|item| self.lower_expression(&item.expression)),
                    );
                }
                Expression::Vector { position, elements }
            }
        }
    }

    fn lower_if_expression(&self, expression: &IfExpression<'_>) -> Expression {
        let else_value = match expression.else_value.as_ref() {
            ElseValue::ValueBlock(block) => self.lower_value_block(&block.value_block),
            ElseValue::IfExpression(expression) => {
                self.lower_if_expression(&expression.if_expression)
            }
        };
        Expression::If {
            origin: IfOrigin::Written(self.position(&expression.keyword.if_keyword)),
            condition: Box::new(self.lower_test(&expression.condition)),
            then_value: Box::new(self.lower_value_block(&expression.then_value)),
            else_value: Box::new(else_value),
        }
    }

    fn lower_named_value(&self, value: &NamedValue<'_>) -> Expression {
        let name = self.lexeme(&value.identifier.identifier);
        let Some(tail) = &value.named_value_opt else {
            return Expression::Name(name);
        };
        let (types, body) = match tail.named_tail.as_ref() {
            NamedTail::TypeArgumentsNamedTailOpt(part) => {
                let Some(tail) = &part.named_tail_opt else {
                    return Expression::SpecializedFunction(
                        name,
                        self.type_arguments(&part.type_arguments),
                    );
                };
                (Some(part.type_arguments.as_ref()), &tail.value_body)
            }
            NamedTail::ValueBody(part) => (None, &part.value_body),
        };
        let type_arguments = types.map_or_else(Vec::new, |t| self.type_arguments(t));
        match body.as_ref() {
            ValueBody::VariantConstructor(part) => {
                let p = &part.variant_constructor;
                Expression::Variant {
                    owner: TypeName {
                        name,
                        arguments: type_arguments,
                    },
                    variant: self.lexeme(&p.variant.identifier),
                    payload: p
                        .variant_constructor_opt
                        .iter()
                        .flat_map(|a| a.variant_arguments.variant_arguments_opt.iter())
                        .flat_map(|a| self.lower_arguments(&a.arguments))
                        .collect(),
                }
            }
            ValueBody::CallBody(part) => {
                let (arguments, keywords) = self.call_body(&part.call_body);
                Expression::Call(Call {
                    keywords,
                    method: false,
                    name,
                    type_arguments,
                    arguments,
                })
            }
            ValueBody::RecordValue(item) => {
                let record = &item.record_value;
                Expression::Record {
                    name,
                    type_arguments,
                    fields: iter::once(record.record_entry.as_ref())
                        .chain(
                            record
                                .record_value_list
                                .iter()
                                .map(|p| p.record_entry.as_ref()),
                        )
                        .map(|field| {
                            (
                                self.lexeme(&field.identifier.identifier),
                                self.lower_expression(&field.expression),
                            )
                        })
                        .collect(),
                }
            }
        }
    }

    fn lower_method_call(&self, receiver: Expression, method: &MethodCall<'_>) -> Call {
        let (mut arguments, keywords) = self.call_body(&method.call_arguments.call_body);
        arguments.insert(0, receiver);
        Call {
            keywords,
            method: true,
            name: self.lexeme(&method.identifier.identifier),
            type_arguments: self.lower_type_arguments(&method.call_arguments),
            arguments,
        }
    }

    fn lower_type_arguments(&self, args: &CallArguments<'_>) -> Vec<TypeName> {
        args.call_arguments_opt
            .as_ref()
            .map_or_else(Vec::new, |part| self.type_arguments(&part.type_arguments))
    }

    fn type_arguments(&self, types: &TypeArguments<'_>) -> Vec<TypeName> {
        iter::once(types.type_name.as_ref())
            .chain(
                types
                    .type_arguments_list
                    .iter()
                    .map(|item| item.type_name.as_ref()),
            )
            .map(|ty| self.lower_type_name(ty))
            .collect()
    }

    fn call_body(&self, body: &CallBody<'_>) -> (Vec<Expression>, Vec<Lexeme>) {
        body.call_body_opt
            .as_ref()
            .map_or_else(Default::default, |part| self.call_items(&part.call_items))
    }

    fn call_items(
        &self,
        items: &crate::syntax::parser::rusk_grammar_trait::CallItems<'_>,
    ) -> (Vec<Expression>, Vec<Lexeme>) {
        let mut keywords: Vec<Lexeme> = Vec::new();
        let mut arguments = Vec::new();
        for item in iter::once(items.call_item.as_ref())
            .chain(items.call_items_list.iter().map(|p| p.call_item.as_ref()))
        {
            let value = self.lower_expression(&item.expression);
            if let Some(label) = &item.call_item_opt {
                let key = self.lexeme(&label.argument_label.identifier.identifier);
                if keywords.iter().any(|k| k.text == key.text) {
                    self.syntax_error(
                        key.position,
                        format!("duplicate named argument '{}'", key.text),
                    );
                }
                keywords.push(key);
            } else if !keywords.is_empty() {
                self.syntax_error(
                    value.position(),
                    "positional argument follows a named argument",
                );
            }
            arguments.push(value);
        }
        (arguments, keywords)
    }

    fn lower_arguments(&self, arguments: &Arguments<'_>) -> Vec<Expression> {
        iter::once(arguments.expression.as_ref())
            .chain(
                arguments
                    .arguments_list
                    .iter()
                    .map(|item| item.expression.as_ref()),
            )
            .map(|argument| self.lower_expression(argument))
            .collect()
    }

    fn lexeme(&self, token: &Token<'_>) -> Lexeme {
        Lexeme {
            text: self.cst.text(token).to_owned(),
            position: self.position(token),
        }
    }

    fn position(&self, token: &Token<'_>) -> Position {
        Position {
            file: self.file,
            line: token.location.start_line,
            column: token.location.start_column,
        }
    }
}

fn logical_if(
    position: Position,
    condition: Expression,
    then_value: Expression,
    else_value: Expression,
) -> Expression {
    Expression::If {
        origin: IfOrigin::Logical(position),
        condition: Box::new(super::Condition::Expression(condition)),
        then_value: Box::new(then_value),
        else_value: Box::new(else_value),
    }
}
