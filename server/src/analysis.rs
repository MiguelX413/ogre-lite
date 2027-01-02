//! Works out what the server can say about a file. This is done once for each version.

use crate::outline::{Symbol, outline};
use ast::{Ast, CompoundOp, Declaration, ExprId, ExprKind, NameKind, StmtKind};
use checker::{Checked, Member, Problem, check, check_with_lints, problems};
use lsp_types::SemanticTokenType;
use parser::{ParseOptions, ParsedExample, ParsedFile, parse_example, parse_file_with_options};
use resolver::{Builtin, Definition, LocalKind, Resolution, prelude, resolve, resolve_with_lints};
use std::collections::HashSet;
use std::sync::LazyLock;
use syntax::{LintLevels, Span};

pub(crate) struct Analysis {
    pub(crate) problems: Vec<Problem>,
    /// Every name whose meaning is known, in source order.
    pub(crate) names: Vec<Name>,
    /// Types that the source leaves out, with the end of the name that has them.
    pub(crate) hints: Vec<(Span, String)>,
    pub(crate) outline: Vec<Symbol>,
    /// What is written about each declaration.
    documentation: Vec<String>,
    example_documentation: Vec<Vec<String>>,
}

/// A name, where it is introduced or used.
pub(crate) struct Name {
    pub(crate) span: Span,
    /// What it means, which all uses share. A part of a type is identified by its Name node,
    /// like a local name.
    pub(crate) meaning: Option<Definition>,
    /// The example owning this name, or `None` for the surrounding file and prelude.
    pub(crate) scope: Option<usize>,
    /// Whether this is where the name gets its meaning.
    pub(crate) introduces: bool,
    /// Where the name is introduced, if that is in this file.
    pub(crate) definition: Option<Span>,
    pub(crate) origin: Origin,
    /// The declaration as it would look in the source, if its type is known.
    pub(crate) description: Option<String>,
    pub(crate) role: SemanticTokenType,
    pub(crate) is_constant: bool,
}

#[derive(Copy, Clone, Eq, PartialEq)]
pub(crate) enum Origin {
    /// Introduced for one meaning in this file.
    File,
    /// The name of a part, which several types can share.
    Part,
    /// Comes with the language.
    Language,
}

impl Analysis {
    pub(crate) fn new(source: &str, lints: LintLevels) -> Self {
        let options = ParseOptions {
            lints,
            ..ParseOptions::default()
        };
        let file = parse_file_with_options(source, options);
        let resolution = resolve_with_lints(&file, lints);
        let checked = check_with_lints(&file, &resolution, lints);
        let mut names =
            Names::new(file.ast(), file.declarations(), &resolution, &checked).collect();
        let mut problems = problems(&file, &resolution, &checked);
        let mut example_documentation = Vec::new();
        for (index, example) in file.ast().examples().iter().enumerate() {
            let source = example.source(source);
            let parsed = parse_example(&source, options);
            let resolved = resolver::resolve_example(&parsed, &file, lints);
            let example_checked =
                checker::check_example(&parsed, &resolved, &file, &resolution, lints);
            problems.extend(checker::problems_in_example(
                &parsed,
                &resolved,
                &example_checked,
                &file,
                example,
            ));
            let mut example_names = Names::new(
                parsed.ast(),
                parsed.declarations(),
                &resolved,
                &example_checked,
            );
            example_names.scope = Some(index);
            example_names.enclosing = Some((&file, &checked));
            names.extend(example_names.collect());
            example_documentation.push(match &parsed {
                ParsedExample::File(file) => file.documentation(),
                ParsedExample::Expression(_) => Vec::new(),
            });
        }
        names.sort_by_key(|name| name.span.byte_start);
        problems.sort_by_key(|problem| problem.span.byte_start);
        Self {
            problems,
            names,
            hints: hints(&file, &resolution, &checked),
            outline: outline(&file, &checked),
            documentation: file.documentation(),
            example_documentation,
        }
    }
    /// The name at a byte offset, or right before it.
    pub(crate) fn name_at(&self, offset: usize) -> Option<&Name> {
        self.names
            .iter()
            .find(|name| name.span.byte_start <= offset && offset <= name.span.byte_end)
    }
    /// What the comment before the declaration of a name says.
    pub(crate) fn documentation(&self, name: &Name) -> Option<&str> {
        let text = match name.meaning? {
            Definition::Declaration(index) => match name.scope {
                Some(example) => self.example_documentation.get(example)?.get(index),
                None => self.documentation.get(index),
            },
            Definition::Prelude(index) => STANDARD.documentation.get(index),
            Definition::Local(_) | Definition::Builtin(_) | Definition::Enclosing(_) => None,
        }?;
        (!text.is_empty()).then_some(text)
    }
    /// Every name with the same meaning.
    pub(crate) fn uses(&self, name: &Name) -> impl Iterator<Item = &Name> {
        let meaning = name.meaning;
        self.names.iter().filter(move |other| {
            meaning.is_some() && other.meaning == meaning && other.scope == name.scope
        })
    }
}

/// The keyword and the name of a declaration. An instance has no name.
pub(crate) fn declared(declaration: &Declaration) -> Option<(&'static str, ExprId)> {
    match declaration {
        Declaration::Const(binding) => Some(("const", binding.pattern)),
        Declaration::Type(binding) => Some(("type", binding.pattern)),
        Declaration::Class(binding) => Some(("class", binding.pattern)),
        Declaration::Instance(_) | Declaration::Inherited(_) => None,
    }
}

pub(crate) fn is_type(kind: NameKind) -> bool {
    !matches!(kind, NameKind::Ordinary { .. })
}

/// The names given to types in `(name: Type)`, and which of them are cases of a sum.
#[derive(Default)]
struct Typed {
    all: HashSet<ExprId>,
    cases: HashSet<ExprId>,
}

impl Typed {
    fn new(ast: &Ast<'_>) -> Self {
        let mut typed = Self::default();
        for (_, node) in ast.iter() {
            match &node.kind {
                ExprKind::Typed { expression, .. } => {
                    typed.all.insert(*expression);
                }
                ExprKind::Compound {
                    op: CompoundOp::Coproduct,
                    parts,
                    ..
                } => typed
                    .cases
                    .extend(parts.iter().filter_map(|part| part_name(ast, *part))),
                _ => {}
            }
        }
        typed
    }
}

/// The name in `(name: Type)`.
pub(crate) fn part_name(ast: &Ast<'_>, part: ExprId) -> Option<ExprId> {
    let ExprKind::Group { expression, .. } = ast.get(part)?.kind else {
        return None;
    };
    match ast.get(expression)?.kind {
        ExprKind::Typed { expression, .. } => Some(expression),
        _ => None,
    }
}

/// The standard file and what is known about it.
struct Standard {
    file: &'static ParsedFile<'static>,
    checked: Checked,
    documentation: Vec<String>,
}

static STANDARD: LazyLock<Standard> = LazyLock::new(|| {
    let file = prelude();
    Standard {
        file,
        checked: check(file, &resolve(file)),
        documentation: file.documentation(),
    }
});

struct Names<'a> {
    ast: &'a Ast<'a>,
    declarations: &'a [Declaration],
    scope: Option<usize>,
    enclosing: Option<(&'a ParsedFile<'a>, &'a Checked)>,
    resolution: &'a Resolution,
    checked: &'a Checked,
    typed: Typed,
}

impl<'a> Names<'a> {
    fn new(
        ast: &'a Ast<'a>,
        declarations: &'a [Declaration],
        resolution: &'a Resolution,
        checked: &'a Checked,
    ) -> Self {
        Self {
            ast,
            declarations,
            scope: None,
            enclosing: None,
            resolution,
            checked,
            typed: Typed::new(ast),
        }
    }
    fn collect(&self) -> Vec<Name> {
        let declared: std::collections::HashMap<_, _> = self
            .declarations
            .iter()
            .enumerate()
            .filter_map(|(index, declaration)| Some((declared(declaration)?.1, index)))
            .collect();
        let nodes = self.ast.iter();
        nodes
            .filter_map(|(id, node)| match &node.kind {
                ExprKind::Name(name) => {
                    if let Some(index) = declared.get(&id) {
                        return self.defined(id, name, Definition::Declaration(*index), true);
                    }
                    if self.resolution.local(id).is_some() {
                        return self.defined(id, name, Definition::Local(id), true);
                    }
                    match self.resolution.definition(id) {
                        Some(definition) => self.defined(id, name, definition, false),
                        None => self.part(id, name),
                    }
                }
                ExprKind::Member {
                    member: Some(member),
                    ..
                }
                | ExprKind::Associated {
                    member: Some(member),
                    ..
                } => self.member(id, member.text, member.span),
                _ => None,
            })
            .collect()
    }
    fn span(&self, id: ExprId) -> Option<Span> {
        Some(self.ast.get(id)?.span)
    }

    /// A name that the resolver knows.
    fn defined(
        &self,
        id: ExprId,
        name: &ast::Name<'_>,
        definition: Definition,
        introduces: bool,
    ) -> Option<Name> {
        let mut keyword = None;
        let mut ty = None;
        let mut is_function = false;
        let mut target = None;
        let mut describe = |checked: &Checked, at| {
            if let Some(info) = checked.name(at) {
                ty.clone_from(&info.ty);
                is_function = info.is_function;
            }
        };
        match definition {
            Definition::Local(local) => {
                describe(self.checked, local);
                target = self.span(local);
            }
            Definition::Declaration(index) => {
                let (word, at) = declared(&self.declarations[index])?;
                describe(self.checked, at);
                keyword = Some(word);
                target = self.span(at);
            }
            Definition::Prelude(index) => {
                let (word, at) = declared(&STANDARD.file.declarations()[index])?;
                describe(&STANDARD.checked, at);
                keyword = Some(word);
            }
            Definition::Enclosing(index) => {
                let (file, checked) = self.enclosing?;
                let (word, at) = declared(&file.declarations()[index])?;
                describe(checked, at);
                keyword = Some(word);
                target = Some(file.ast().get(at)?.span);
            }
            Definition::Builtin(builtin) => ty = Some(builtin_type(builtin).to_owned()),
        }
        let local = match definition {
            Definition::Local(local) => self.resolution.local(local),
            _ => None,
        };
        let role = match (keyword, local) {
            (Some("class"), _) => SemanticTokenType::INTERFACE,
            (_, Some(LocalKind::Quantified)) => SemanticTokenType::TYPE_PARAMETER,
            (_, Some(LocalKind::Part)) => SemanticTokenType::PROPERTY,
            _ if is_type(name.kind) => SemanticTokenType::TYPE,
            (_, Some(LocalKind::Parameter | LocalKind::Argument)) => SemanticTokenType::PARAMETER,
            _ if is_function => SemanticTokenType::FUNCTION,
            _ => SemanticTokenType::VARIABLE,
        };
        Some(Name {
            span: self.span(id)?,
            // Each of these is a type of its own, so `U8` and `U24` have different meanings.
            meaning: (definition != Definition::Builtin(Builtin::Integer)).then_some(
                match definition {
                    Definition::Enclosing(index) => Definition::Declaration(index),
                    definition => definition,
                },
            ),
            scope: match definition {
                Definition::Declaration(_) | Definition::Local(_) => self.scope,
                _ => None,
            },
            introduces,
            definition: target,
            origin: match definition {
                Definition::Prelude(_) | Definition::Builtin(_) => Origin::Language,
                _ if local == Some(LocalKind::Part) => Origin::Part,
                _ => Origin::File,
            },
            description: ty.map(|ty| match keyword {
                Some(keyword) => format!("{keyword} {}: {ty}", name.text),
                None => format!("{}: {ty}", name.text),
            }),
            is_constant: keyword.is_some() && role == SemanticTokenType::VARIABLE,
            role,
        })
    }
    /// The name of a part, in a type or in a tuple.
    fn part(&self, id: ExprId, name: &ast::Name<'_>) -> Option<Name> {
        let info = self.checked.name(id);
        let introduces = self.typed.all.contains(&id);
        let part = if introduces {
            Some(id)
        } else {
            // Anything else without a meaning is unknown to the resolver.
            let info = info?;
            info.definition.or(info.enclosing_definition)
        };
        let in_enclosing = info.is_some_and(|info| info.enclosing_definition.is_some());
        let role = if self.typed.cases.contains(&id) {
            SemanticTokenType::ENUM_MEMBER
        } else {
            SemanticTokenType::PROPERTY
        };
        Some(Name {
            span: self.span(id)?,
            scope: if in_enclosing { None } else { self.scope },
            meaning: part.map(Definition::Local),
            introduces,
            definition: part.and_then(|part| {
                if in_enclosing {
                    Some(self.enclosing?.0.ast().get(part)?.span)
                } else {
                    self.span(part)
                }
            }),
            origin: Origin::Part,
            description: info
                .and_then(|info| info.ty.as_ref())
                .map(|ty| format!("{}: {ty}", name.text)),
            role,
            is_constant: false,
        })
    }
    /// What follows `.` or `::`.
    fn member(&self, id: ExprId, text: &str, span: Span) -> Option<Name> {
        let info = self.checked.name(id)?;
        // Nothing is known about one that doesn't exist.
        let ty = info.ty.as_ref()?;
        let role = match info.member? {
            Member::Case => SemanticTokenType::ENUM_MEMBER,
            Member::New | Member::Operation if info.is_function => SemanticTokenType::METHOD,
            Member::Part | Member::New | Member::Operation => SemanticTokenType::PROPERTY,
        };
        Some(Name {
            span,
            scope: if info.enclosing_definition.is_some() {
                None
            } else {
                self.scope
            },
            // `new` leads to its type, but isn't a use of the type's name.
            meaning: info
                .definition
                .or(info.enclosing_definition)
                .filter(|_| info.member != Some(Member::New))
                .map(Definition::Local),
            introduces: false,
            definition: if let Some(definition) = info.enclosing_definition {
                Some(self.enclosing?.0.ast().get(definition)?.span)
            } else {
                info.definition.and_then(|definition| self.span(definition))
            },
            origin: Origin::Part,
            description: Some(format!("{text}: {ty}")),
            role,
            is_constant: false,
        })
    }
}

fn builtin_type(builtin: Builtin) -> &'static str {
    match builtin {
        Builtin::Unsigned | Builtin::Signed => "Nat -> $",
        Builtin::Io => "$ -> $",
        Builtin::Ref => "Lifetime -> $ -> $",
        // Its argument is the name of a function, and decides nothing about the type.
        Builtin::Foreign => "∀T. _ -> T",
        Builtin::Integer | Builtin::Unit | Builtin::Int | Builtin::Lifetime => "$",
    }
}

/// The types of values whose type isn't written next to them.
fn hints(file: &ParsedFile<'_>, resolution: &Resolution, checked: &Checked) -> Vec<(Span, String)> {
    let ast = file.ast();
    let mut stated = Typed::new(ast).all;
    let mut constants = HashSet::new();
    for declaration in file.declarations() {
        if let Declaration::Const(binding) = declaration {
            constants.insert(binding.pattern);
        }
        if let Declaration::Const(binding)
        | Declaration::Type(binding)
        | Declaration::Class(binding) = declaration
        {
            state(ast, binding, &mut stated);
        }
    }
    for (_, statement) in ast.statements() {
        if let StmtKind::Let(binding) | StmtKind::Bind(binding) | StmtKind::Type(binding) =
            &statement.kind
        {
            state(ast, binding, &mut stated);
        }
    }
    let mut hints: Vec<_> = ast
        .iter()
        .filter_map(|(id, node)| {
            let ExprKind::Name(name) = node.kind else {
                return None;
            };
            let has_value = constants.contains(&id)
                || matches!(
                    resolution.local(id),
                    Some(LocalKind::Parameter | LocalKind::Variable)
                );
            if !has_value || is_type(name.kind) || stated.contains(&id) {
                return None;
            }
            Some((node.span, checked.name(id)?.ty.clone()?))
        })
        .collect();
    hints.sort_by_key(|(span, _)| span.byte_start);
    hints
}

/// Adds the names whose type a binding states: its own, and those of the first arguments, as
/// in `const add: U8 -> U8 -> U8 := x => y => x + y;`.
fn state(ast: &Ast<'_>, binding: &ast::Binding, stated: &mut HashSet<ExprId>) {
    if binding.annotation.is_none() {
        return;
    }
    stated.insert(binding.pattern);
    let mut value = binding.initializer;
    while let Some(ExprKind::Closure {
        parameter, body, ..
    }) = ast.get(value).map(|node| &node.kind)
    {
        stated.insert(*parameter);
        value = *body;
    }
}

#[cfg(test)]
mod tests {
    use super::Analysis;
    use lsp_types::SemanticTokenType;
    use syntax::LintLevels;

    #[test]
    fn example_names_have_semantic_roles() {
        let source = "/// ```\n/// { let id: U8 -> U8 := x => x;\n/// id(1) }\n/// ```\nconst outer: U8 := 1;";
        let analysis = Analysis::new(source, LintLevels::default());
        assert_eq!(analysis.problems, []);
        let names: Vec<_> = analysis
            .names
            .iter()
            .filter(|name| name.span.start.line < 4)
            .map(|name| {
                (
                    &source[name.span.byte_start..name.span.byte_end],
                    name.role.clone(),
                    name.introduces,
                )
            })
            .collect();
        assert_eq!(
            names,
            [
                ("id", SemanticTokenType::FUNCTION, true),
                ("U8", SemanticTokenType::TYPE, false),
                ("U8", SemanticTokenType::TYPE, false),
                ("x", SemanticTokenType::PARAMETER, true),
                ("x", SemanticTokenType::PARAMETER, false),
                ("id", SemanticTokenType::FUNCTION, false),
            ]
        );
    }

    #[test]
    fn edited_documentation_keeps_valid_spans() {
        let source = "/** 😀\n * ```ogre\n * const id: U8 -> U8 := x => x;\n * const result: U8 := id(1);\n * ```\n */\nconst a: U8 := 1;";
        let offsets = source
            .char_indices()
            .map(|(offset, _)| offset)
            .chain([source.len()]);
        for offset in offsets {
            for inserted in ["`", "*/", "///", "\r\n", "é", "{", "}"] {
                let mut edited = source.to_owned();
                edited.insert_str(offset, inserted);
                let analysis = Analysis::new(&edited, LintLevels::default());
                for span in analysis
                    .names
                    .iter()
                    .flat_map(|name| [Some(name.span), name.definition])
                    .flatten()
                    .chain(analysis.problems.iter().map(|problem| problem.span))
                {
                    assert!(
                        edited.get(span.byte_start..span.byte_end).is_some(),
                        "{edited}: {span:?}"
                    );
                }
                assert!(
                    analysis
                        .names
                        .windows(2)
                        .all(|names| names[0].span.byte_end <= names[1].span.byte_start),
                    "{edited}"
                );
            }
        }
    }
}
