//! Module loading, declarations, types, functions and statements.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxc_allocator::Allocator;
use oxc_ast::ast::*;
use oxc_ast_visit::{Visit, walk};
use oxc_parser::Parser;
use oxc_span::{GetSpan, SourceType, Span};
use oxc_syntax::scope::ScopeFlags;

use crate::ty::*;

pub struct Output {
    pub cpp: String,
    pub assets: BTreeMap<String, PathBuf>,
    pub inputs: Vec<PathBuf>,
    pub warnings: Vec<String>,
}

/// An error at a source position in the module being compiled.
#[derive(Debug)]
pub struct Diag {
    pub span: Span,
    pub message: String,
}
pub type R<T> = Result<T, Diag>;

pub fn err<T>(span: Span, message: impl Into<String>) -> R<T> {
    Err(Diag { span, message: message.into() })
}

fn reported<T>() -> R<T> {
    err(Span::new(0, 0), "")
}

/// What a module-level name refers to.
#[derive(Clone)]
pub enum Global {
    Import { module: usize, name: String },
    /// Exported by 'react' or 'react-native'; "React" is the namespace itself.
    Builtin(String),
    Asset(String),
    Func(usize),
    Var(usize),
}

#[derive(Clone, Copy)]
enum TypeDecl<'a> {
    Alias(&'a TSTypeAliasDeclaration<'a>),
    Interface(&'a TSInterfaceDeclaration<'a>),
}

struct Module<'a> {
    path: PathBuf,
    label: String,
    ns: String,
    source: &'a str,
    values: HashMap<String, Global>,
    types: HashMap<String, TypeDecl<'a>>,
    exports: HashMap<String, String>,
}

#[derive(Clone, Copy)]
pub enum Body<'a> {
    Block(&'a [Statement<'a>]),
    Expr(&'a Expression<'a>),
}

/// Anything with parameters and a body.
#[derive(Clone, Copy)]
pub struct FnSyntax<'a> {
    pub params: &'a FormalParameters<'a>,
    pub ret: Option<&'a TSTypeAnnotation<'a>>,
    pub body: Body<'a>,
    pub span: Span,
}

#[derive(Clone)]
enum State<T> {
    Pending,
    InProgress,
    Done(T),
    /// Already reported; users of the declaration fail silently.
    Failed,
}

struct FuncDecl<'a> {
    module: usize,
    name: String,
    syntax: FnSyntax<'a>,
    /// `P` from a `React.FC<P>` annotation.
    fc_props: Option<&'a TSType<'a>>,
    sig: State<Rc<FnTy>>,
    code: String,
}

struct VarDecl<'a> {
    module: usize,
    name: String,
    init: &'a Expression<'a>,
    ann: Option<&'a TSTypeAnnotation<'a>>,
    mutable: bool,
    ty: State<Ty>,
    code: String,
}

#[derive(Clone)]
pub struct Local {
    pub code: String,
    pub ty: Ty,
    pub mutable: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Closure {
    /// Outlives the statement: captures by value.
    Value,
    /// Called before the enclosing statement ends: captures by reference.
    Sync,
    /// The callback of useEffect, which may return a cleanup function.
    Effect,
}

/// Return statements seen while lowering a function body.
struct RetCx {
    expected: Option<Ty>,
    found: Option<Ty>,
    /// Effect callbacks: `return` yields an optional cleanup function.
    effect: bool,
}

/// State of the function being lowered. Swapped out when another declaration has to be
/// lowered on demand to learn its type.
#[derive(Default)]
struct Cx {
    module: usize,
    scopes: Vec<HashMap<String, Local>>,
    rets: Vec<RetCx>,
    boxed: HashSet<String>,
    loop_vars: HashSet<String>,
    in_switch: bool,
    /// Blocks around the current statement, up to the outermost function.
    blocks: usize,
}

pub struct Compiler<'a> {
    allocator: &'a Allocator,
    root: PathBuf,
    modules: Vec<Module<'a>>,
    loaded: HashMap<PathBuf, usize>,
    loading: Vec<PathBuf>,
    funcs: Vec<FuncDecl<'a>>,
    vars: Vec<VarDecl<'a>>,
    types: HashMap<(usize, String), Ty>,
    pub objects: Vec<ObjectTy>,
    pub sheets: Vec<Vec<(String, String)>>,
    cx: Cx,
    counter: usize,
    literals: Vec<String>,
    literal_ids: HashMap<String, usize>,
    /// Constant styles, hoisted so that each exists once.
    pub statics: Vec<String>,
    pub assets: BTreeMap<String, PathBuf>,
    warnings: Vec<String>,
    errors: Vec<String>,
}

pub fn compile(entry: &Path) -> Result<Output, Vec<String>> {
    let allocator: &'static Allocator = Box::leak(Box::default());
    let entry = entry.canonicalize().map_err(|e| vec![format!("error: cannot open {}: {e}", entry.display())])?;
    let mut c = Compiler {
        allocator,
        root: entry.parent().unwrap_or(Path::new(".")).to_path_buf(),
        modules: vec![],
        loaded: HashMap::new(),
        loading: vec![],
        funcs: vec![],
        vars: vec![],
        types: HashMap::new(),
        objects: builtin_objects(),
        sheets: vec![],
        cx: Cx::default(),
        counter: 0,
        literals: vec![],
        literal_ids: HashMap::new(),
        statics: vec![],
        assets: BTreeMap::new(),
        warnings: vec![],
        errors: vec![],
    };
    let app = c.load(&entry).and_then(|m| {
        c.cx.module = m;
        match c.export(m, "default") {
            Some(Global::Func(f)) => Some(f),
            _ => {
                c.errors.push(format!("{}: error: the entry file must `export default` a component", c.modules[m].label));
                None
            }
        }
    });
    if c.errors.is_empty() {
        for f in 0..c.funcs.len() {
            if let Err(d) = c.func_sig(f) {
                c.report(c.funcs[f].module, d);
            }
        }
        for v in 0..c.vars.len() {
            if let Err(d) = c.var_ty(v) {
                c.report(c.vars[v].module, d);
            }
        }
    }
    let mut seen = HashSet::new();
    c.errors.retain(|e| seen.insert(e.clone()));
    if !c.errors.is_empty() {
        return Err(c.errors);
    }
    let cpp = c.emit(app.unwrap());
    Ok(Output { cpp, assets: c.assets, inputs: c.modules.iter().map(|m| m.path.clone()).collect(), warnings: c.warnings })
}

pub const WINDOW: usize = 0;
pub const INSETS: usize = 1;
pub const END_RESULT: usize = 2;
pub const TIMING: usize = 3;
pub const SPRING: usize = 4;
pub const PRESS_STATE: usize = 5;

fn builtin_objects() -> Vec<ObjectTy> {
    let obj = |label: &str, fields: &[(&str, Ty)], required: &[&str]| ObjectTy {
        label: label.into(),
        cpp: format!("rng::{label}"),
        fields: fields
            .iter()
            .map(|(n, t)| Field { name: n.to_string(), ty: t.clone(), optional: !required.contains(n) })
            .collect(),
        builtin: true,
    };
    use Ty::Num;
    vec![
        obj("WindowDimensions", &[("width", Num), ("height", Num), ("scale", Num), ("fontScale", Num)], &[]),
        obj("EdgeInsets", &[("top", Num), ("right", Num), ("bottom", Num), ("left", Num)], &[]),
        obj("EndResult", &[("finished", Ty::Bool)], &["finished"]),
        obj(
            "TimingConfig",
            &[("toValue", Num), ("duration", Num), ("delay", Num), ("easing", func(vec![Num], Num))],
            &["toValue"],
        ),
        obj(
            "SpringConfig",
            &[
                ("toValue", Num),
                ("stiffness", Num),
                ("damping", Num),
                ("mass", Num),
                ("velocity", Num),
                ("tension", Num),
                ("friction", Num),
            ],
            &["toValue"],
        ),
        obj("PressState", &[("pressed", Ty::Bool)], &["pressed"]),
    ]
}

// ---------------------------------------------------------------- modules

impl<'a> Compiler<'a> {
    fn label(&self, path: &Path) -> String {
        path.strip_prefix(&self.root).unwrap_or(path).display().to_string()
    }

    fn load(&mut self, path: &Path) -> Option<usize> {
        if let Some(&m) = self.loaded.get(path) {
            return Some(m);
        }
        let label = self.label(path);
        let source = match std::fs::read_to_string(path) {
            Ok(s) => &*self.allocator.alloc_str(&s),
            Err(e) => {
                self.errors.push(format!("{label}: error: {e}"));
                return None;
            }
        };
        let source_type = SourceType::from_path(path).unwrap_or(SourceType::tsx());
        let parsed = Parser::new(self.allocator, source, source_type).parse();
        let failed = parsed.diagnostics.iter().next().is_some();
        for d in parsed.diagnostics.iter() {
            let span = d.labels.first().map_or(Span::new(0, 0), |l| {
                Span::new(l.offset() as u32, (l.offset() + l.len()) as u32)
            });
            self.errors.push(render(&label, source, span, "error", &d.message));
        }
        if failed {
            return None;
        }
        let program: &'a Program<'a> = Box::leak(Box::new(parsed.program));
        let stem: String = label.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
        let index = self.modules.len();
        self.modules.push(Module {
            path: path.to_path_buf(),
            label,
            ns: format!("m{index}_{stem}"),
            source,
            values: HashMap::new(),
            types: HashMap::new(),
            exports: HashMap::new(),
        });
        self.loaded.insert(path.to_path_buf(), index);
        self.loading.push(path.to_path_buf());
        for s in &program.body {
            if let Err(d) = self.declare(index, s) {
                self.report(index, d);
            }
        }
        self.loading.pop();
        Some(index)
    }

    fn report(&mut self, module: usize, d: Diag) {
        if d.message.is_empty() {
            return; // follows from an error that was already reported
        }
        let m = &self.modules[module];
        self.errors.push(render(&m.label, m.source, d.span, "error", &d.message));
    }

    pub fn warn(&mut self, span: Span, message: &str) {
        let m = &self.modules[self.cx.module];
        let w = render(&m.label, m.source, span, "warning", message);
        if !self.warnings.contains(&w) {
            self.warnings.push(w);
        }
    }

    fn declare(&mut self, m: usize, s: &'a Statement<'a>) -> R<()> {
        match s {
            Statement::ImportDeclaration(i) => self.import(m, i),
            Statement::ExportDefaultDeclaration(e) => {
                let local = match &e.declaration {
                    ExportDefaultDeclarationKind::FunctionDeclaration(f) => {
                        let name = f.id.as_ref().map_or("default".to_string(), |i| i.name.to_string());
                        self.declare_function(m, &name, f)?;
                        name
                    }
                    ExportDefaultDeclarationKind::TSInterfaceDeclaration(_) | ExportDefaultDeclarationKind::ClassDeclaration(_) => {
                        return err(e.span, "this kind of default export is not supported");
                    }
                    other => {
                        let x = other.to_expression();
                        if let Expression::Identifier(i) = unwrap_memo(x) {
                            i.name.to_string()
                        } else {
                            self.declare_value(m, "default", x, None, false)?;
                            "default".into()
                        }
                    }
                };
                self.modules[m].exports.insert("default".into(), local);
                Ok(())
            }
            Statement::ExportDeclaration(e) => {
                for n in self.declare_decl(m, &e.declaration)? {
                    self.modules[m].exports.insert(n.clone(), n);
                }
                Ok(())
            }
            Statement::ExportNamedDeclaration(e) => {
                for s in &e.specifiers {
                    self.modules[m].exports.insert(s.exported.name().to_string(), s.local.name().to_string());
                }
                Ok(())
            }
            Statement::ExportFromDeclaration(e) => {
                let from = self.resolve(m, e.source.value.as_str().unwrap_or(""), e.source.span)?;
                for s in &e.specifiers {
                    let (name, exported) = (s.local.name().to_string(), s.exported.name().to_string());
                    let hidden = format!("{exported} (re-export)");
                    self.modules[m].values.insert(hidden.clone(), Global::Import { module: from, name });
                    self.modules[m].exports.insert(exported, hidden);
                }
                Ok(())
            }
            Statement::EmptyStatement(_) => Ok(()),
            Statement::ExpressionStatement(e) => err(
                e.span,
                "statements with side effects at module level are not supported; move this into a component or an effect",
            ),
            other => match other.as_declaration() {
                Some(d) => self.declare_decl(m, d).map(|_| ()),
                None => err(other.span(), "this statement is not supported at module level"),
            },
        }
    }

    fn declare_decl(&mut self, m: usize, d: &'a Declaration<'a>) -> R<Vec<String>> {
        match d {
            Declaration::FunctionDeclaration(f) => {
                let name = f.id.as_ref().map(|i| i.name.to_string()).unwrap_or_default();
                self.declare_function(m, &name, f)?;
                Ok(vec![name])
            }
            Declaration::VariableDeclaration(v) => {
                let mut names = vec![];
                for d in &v.declarations {
                    let BindingPattern::BindingIdentifier(id) = &d.id else {
                        return err(d.span, "destructuring is not supported at module level");
                    };
                    let Some(init) = &d.init else { return err(d.span, "a module-level variable needs an initial value") };
                    let name = id.name.to_string();
                    self.declare_value(m, &name, init, d.type_annotation.as_deref(), v.kind != VariableDeclarationKind::Const)?;
                    names.push(name);
                }
                Ok(names)
            }
            Declaration::TSTypeAliasDeclaration(t) => {
                if t.type_parameters.is_some() {
                    return err(t.span, "generic types are not supported");
                }
                self.modules[m].types.insert(t.id.name.to_string(), TypeDecl::Alias(t));
                Ok(vec![t.id.name.to_string()])
            }
            Declaration::TSInterfaceDeclaration(t) => {
                if t.type_parameters.is_some() {
                    return err(t.span, "generic types are not supported");
                }
                self.modules[m].types.insert(t.id.name.to_string(), TypeDecl::Interface(t));
                Ok(vec![t.id.name.to_string()])
            }
            Declaration::TSEnumDeclaration(e) => err(e.span, "enums are not supported; use a union of string literals"),
            Declaration::ClassDeclaration(c) => err(c.span, "classes are not supported; use functions and hooks"),
            other => err(other.span(), "this declaration is not supported"),
        }
    }

    fn declare_function(&mut self, m: usize, name: &str, f: &'a Function<'a>) -> R<()> {
        let syntax = fn_syntax(f)?;
        self.add_func(m, name, syntax, None);
        Ok(())
    }

    fn add_func(&mut self, module: usize, name: &str, syntax: FnSyntax<'a>, fc_props: Option<&'a TSType<'a>>) {
        self.modules[module].values.insert(name.into(), Global::Func(self.funcs.len()));
        self.funcs.push(FuncDecl { module, name: name.into(), syntax, fc_props, sig: State::Pending, code: String::new() });
    }

    fn declare_value(
        &mut self,
        m: usize,
        name: &str,
        init: &'a Expression<'a>,
        ann: Option<&'a TSTypeAnnotation<'a>>,
        mutable: bool,
    ) -> R<()> {
        // const Row: React.FC<Props> = ...
        let mut fc = None;
        if let Some(TSType::TSTypeReference(r)) = ann.map(|a| &a.type_annotation) {
            if matches!(type_name(&r.type_name).as_str(), "React.FC" | "FC" | "React.FunctionComponent") {
                fc = r.type_arguments.as_ref().and_then(|a| a.params.first());
            }
        }
        if !mutable {
            let syntax = match unwrap_memo(init) {
                Expression::ArrowFunctionExpression(a) => Some(arrow_syntax(a)?),
                Expression::FunctionExpression(f) => Some(fn_syntax(f)?),
                Expression::CallExpression(c) if is_component_wrapper(c) => {
                    return err(c.span, "forwardRef and lazy are not supported");
                }
                _ => None,
            };
            if let Some(s) = syntax {
                self.add_func(m, name, s, fc);
                return Ok(());
            }
        }
        self.modules[m].values.insert(name.into(), Global::Var(self.vars.len()));
        self.vars.push(VarDecl { module: m, name: name.into(), init, ann, mutable, ty: State::Pending, code: String::new() });
        Ok(())
    }

    fn resolve(&mut self, m: usize, source: &str, span: Span) -> R<usize> {
        if !source.starts_with('.') {
            return err(
                span,
                format!("cannot import '{source}': only 'react', 'react-native' and your own files can be compiled; npm packages contain JavaScript"),
            );
        }
        let base = self.modules[m].path.parent().unwrap().join(source);
        let with = |ext: &str| PathBuf::from(format!("{}{ext}", base.display()));
        let found = [with(""), with(".tsx"), with(".ts"), base.join("index.tsx"), base.join("index.ts")]
            .into_iter()
            .find(|p| p.is_file())
            .and_then(|p| p.canonicalize().ok());
        let Some(path) = found else { return err(span, format!("cannot find '{source}'")) };
        if self.loading.contains(&path) {
            return err(span, format!("circular import of '{source}'"));
        }
        match self.load(&path) {
            Some(i) => Ok(i),
            None => err(span, format!("'{source}' has errors")),
        }
    }

    fn import(&mut self, m: usize, i: &'a ImportDeclaration<'a>) -> R<()> {
        let source = i.source.value.as_str().unwrap_or("").to_string();
        let builtin = matches!(source.as_str(), "react" | "react-native");
        let image = is_image(&source);
        let Some(specifiers) = &i.specifiers else {
            return err(i.span, "an import without names only runs side effects, which modules cannot have");
        };
        let from = if builtin || image { 0 } else { self.resolve(m, &source, i.source.span)? };
        for s in specifiers {
            let (local, name) = match s {
                ImportDeclarationSpecifier::ImportSpecifier(s) => (s.local.name.to_string(), s.imported.name().to_string()),
                ImportDeclarationSpecifier::ImportDefaultSpecifier(s) => (s.local.name.to_string(), "default".to_string()),
                ImportDeclarationSpecifier::ImportNamespaceSpecifier(s) if builtin => (s.local.name.to_string(), "default".to_string()),
                ImportDeclarationSpecifier::ImportNamespaceSpecifier(s) => {
                    return err(s.span, "`import * as` is only supported for 'react'; import the names you need");
                }
            };
            let g = if image {
                Global::Asset(self.asset(m, &source, i.source.span)?)
            } else if builtin {
                Global::Builtin(if name == "default" { "React".into() } else { name })
            } else {
                if !self.modules[from].exports.contains_key(&name) {
                    return err(s.span(), format!("'{source}' has no export named '{name}'"));
                }
                Global::Import { module: from, name }
            };
            self.modules[m].values.insert(local, g);
        }
        Ok(())
    }

    /// Registers a bundled image and returns its name inside the bundle.
    fn asset(&mut self, m: usize, source: &str, span: Span) -> R<String> {
        let path = self.modules[m].path.parent().unwrap().join(source);
        let Ok(path) = path.canonicalize() else { return err(span, format!("cannot find '{source}'")) };
        let mut name = self.label(&path).replace(['/', '\\', ' '], "_");
        name = format!("images/{}", name.trim_start_matches('_'));
        self.assets.insert(name.clone(), path);
        Ok(name)
    }

    pub fn require(&mut self, source: &str, span: Span) -> R<Val> {
        if !is_image(source) {
            return err(span, "require() is only supported for .png and .jpg files");
        }
        let name = self.asset(self.cx.module, source, span)?;
        Ok(val(self.lit(&name), Ty::Asset))
    }

    fn export(&self, module: usize, name: &str) -> Option<Global> {
        let local = self.modules[module].exports.get(name)?;
        self.global_in(module, local)
    }

    fn global_in(&self, module: usize, name: &str) -> Option<Global> {
        match self.modules[module].values.get(name)? {
            Global::Import { module, name } => self.export(*module, name),
            g => Some(g.clone()),
        }
    }

    pub fn global(&self, name: &str) -> Option<Global> {
        self.global_in(self.cx.module, name)
    }
}

fn is_image(s: &str) -> bool {
    [".png", ".jpg", ".jpeg"].iter().any(|e| s.to_ascii_lowercase().ends_with(e))
}

fn render(label: &str, source: &str, span: Span, kind: &str, message: &str) -> String {
    let at = (span.start as usize).min(source.len());
    let line_start = source[..at].rfind('\n').map_or(0, |i| i + 1);
    let line_no = source[..at].matches('\n').count() + 1;
    let line = source[line_start..].lines().next().unwrap_or("");
    let col = source[line_start..at].chars().count();
    let width = source[at..(span.end as usize).clamp(at, source.len())].lines().next().unwrap_or("").chars().count().max(1);
    let gutter = " ".repeat(line_no.to_string().len());
    let pad: String = line.chars().take(col).map(|c| if c == '\t' { '\t' } else { ' ' }).collect();
    format!("{label}:{line_no}:{}: {kind}: {message}\n {line_no} | {line}\n {gutter} | {pad}{}", col + 1, "^".repeat(width))
}

/// `memo(X)` only skips work, so the component is compiled as if it were not there.
fn unwrap_memo<'a>(e: &'a Expression<'a>) -> &'a Expression<'a> {
    match e {
        Expression::ParenthesizedExpression(p) => unwrap_memo(&p.expression),
        Expression::CallExpression(c) if matches!(callee_path(&c.callee).as_deref(), Some("memo" | "React.memo")) => {
            c.arguments.first().and_then(|a| a.as_expression()).map_or(e, unwrap_memo)
        }
        _ => e,
    }
}

fn is_component_wrapper(c: &CallExpression) -> bool {
    matches!(callee_path(&c.callee).as_deref(), Some("forwardRef" | "React.forwardRef" | "lazy" | "React.lazy"))
}

/// `a` or `a.b` as text.
pub fn callee_path(e: &Expression) -> Option<String> {
    match e {
        Expression::Identifier(i) => Some(i.name.to_string()),
        Expression::StaticMemberExpression(m) => match &m.object {
            Expression::Identifier(o) => Some(format!("{}.{}", o.name, m.property.name)),
            _ => None,
        },
        _ => None,
    }
}

pub fn fn_syntax<'a>(f: &'a Function<'a>) -> R<FnSyntax<'a>> {
    if f.r#async || f.generator {
        return err(f.span, "async and generator functions are not supported");
    }
    if f.type_parameters.is_some() {
        return err(f.span, "generic functions are not supported");
    }
    let Some(body) = &f.body else { return err(f.span, "a function needs a body") };
    Ok(FnSyntax { params: &f.params, ret: f.return_type.as_deref(), body: Body::Block(&body.statements), span: f.span })
}

pub fn arrow_syntax<'a>(a: &'a ArrowFunctionExpression<'a>) -> R<FnSyntax<'a>> {
    if a.r#async {
        return err(a.span, "async functions are not supported");
    }
    if a.type_parameters.is_some() {
        return err(a.span, "generic functions are not supported");
    }
    let body = match &a.body {
        ArrowFunctionBody::FunctionBody(b) => Body::Block(&b.statements),
        other => Body::Expr(other.to_expression()),
    };
    Ok(FnSyntax { params: &a.params, ret: a.return_type.as_deref(), body, span: a.span })
}

fn type_name(t: &TSTypeName) -> String {
    match t {
        TSTypeName::IdentifierReference(i) => i.name.to_string(),
        TSTypeName::QualifiedName(q) => format!("{}.{}", type_name(&q.left), q.right.name),
        TSTypeName::ThisExpression(_) => "this".into(),
    }
}

pub fn key_name(k: &PropertyKey) -> R<String> {
    match k {
        PropertyKey::StaticIdentifier(i) => Ok(i.name.to_string()),
        PropertyKey::StaticStringLiteral(s) if s.value.as_str().is_some_and(|v| v.chars().all(|c| c.is_alphanumeric() || c == '_')) => {
            Ok(s.value.as_str().unwrap().to_string())
        }
        other => err(other.span(), "only plain property names are supported"),
    }
}

// ---------------------------------------------------------------- types

impl<'a> Compiler<'a> {
    /// A type as the author would write it.
    pub fn show(&self, t: &Ty) -> String {
        match t {
            Ty::Num => "number".into(),
            Ty::Str => "string".into(),
            Ty::Bool => "boolean".into(),
            Ty::Void => "void".into(),
            Ty::Null => "null".into(),
            Ty::Node => "ReactNode".into(),
            Ty::Style => "style".into(),
            Ty::Asset => "ImageSourcePropType".into(),
            Ty::AnimVal => "Animated.Value".into(),
            Ty::AnimNode => "Animated.AnimatedInterpolation".into(),
            Ty::Anim => "Animated.CompositeAnimation".into(),
            Ty::Array(t) => match &**t {
                Ty::Opt(_) | Ty::Fn(_) => format!("({})[]", self.show(t)),
                t => format!("{}[]", self.show(t)),
            },
            Ty::Opt(t) => format!("{} | undefined", self.show(t)),
            Ty::Setter(t) => format!("Dispatch<SetStateAction<{}>>", self.show(t)),
            Ty::RefObj(t) => format!("RefObject<{}>", self.show(t)),
            Ty::Tuple(ts) => format!("[{}]", ts.iter().map(|t| self.show(t)).collect::<Vec<_>>().join(", ")),
            Ty::Fn(f) => {
                let ps: Vec<_> = f.params.iter().enumerate().map(|(i, t)| format!("arg{i}: {}", self.show(t))).collect();
                format!("({}) => {}", ps.join(", "), self.show(&f.ret))
            }
            Ty::Obj(o) => self.objects[*o].label.clone(),
            Ty::Sheet(_) => "StyleSheet".into(),
        }
    }

    pub fn cpp(&self, t: &Ty) -> String {
        match t {
            Ty::Num => "double".into(),
            Ty::Str | Ty::Asset => "rng::String".into(),
            Ty::Bool => "bool".into(),
            Ty::Void => "void".into(),
            Ty::Null | Ty::Sheet(_) => "std::nullopt_t".into(),
            Ty::Node => "rng::Node".into(),
            Ty::Style => "rng::Style".into(),
            Ty::AnimVal => "rng::AnimatedValue".into(),
            Ty::AnimNode => "rng::AnimatedNode".into(),
            Ty::Anim => "rng::Animation".into(),
            Ty::Array(t) => format!("rng::Array<{}>", self.cpp(t)),
            Ty::Opt(t) => format!("std::optional<{}>", self.cpp(t)),
            Ty::Setter(t) => format!("rng::Setter<{}>", self.cpp(t)),
            Ty::RefObj(t) => format!("rng::Ref<rng::RefObject<{}>>", self.cpp(t)),
            Ty::Tuple(ts) => format!("std::tuple<{}>", ts.iter().map(|t| self.cpp(t)).collect::<Vec<_>>().join(", ")),
            Ty::Fn(f) => {
                format!("rng::Fn<{}({})>", self.cpp(&f.ret), f.params.iter().map(|t| self.cpp(t)).collect::<Vec<_>>().join(", "))
            }
            Ty::Obj(o) => format!("rng::Ref<{}>", self.objects[*o].cpp),
        }
    }

    /// Anonymous object types are shared by structure. `({ finished }: { finished: boolean })`
    /// is how animation callbacks are written, so the runtime's type for that counts as one.
    pub fn anonymous(&mut self, fields: Vec<Field>) -> Ty {
        let same = |a: &ObjectTy| {
            (a.label.starts_with('{') || a.label == "EndResult" && a.builtin)
                && a.fields.len() == fields.len()
                && a.fields.iter().zip(&fields).all(|(x, y)| x.name == y.name && x.ty == y.ty)
        };
        if let Some(i) = self.objects.iter().position(same) {
            return Ty::Obj(i);
        }
        let label = format!(
            "{{ {} }}",
            fields.iter().map(|f| format!("{}: {}", f.name, self.show(&f.ty))).collect::<Vec<_>>().join("; ")
        );
        let i = self.objects.len();
        self.objects.push(ObjectTy { label, cpp: format!("app::Object{i}"), fields, builtin: false });
        Ty::Obj(i)
    }

    fn named_object(&mut self, m: usize, name: &str) -> usize {
        let i = self.objects.len();
        self.objects.push(ObjectTy { label: name.into(), cpp: format!("app::{name}_{i}"), fields: vec![], builtin: false });
        self.types.insert((m, name.into()), Ty::Obj(i));
        i
    }

    fn named_type(&mut self, m: usize, name: &str, span: Span) -> R<Ty> {
        if let Some(t) = self.types.get(&(m, name.to_string())) {
            return Ok(t.clone());
        }
        if let Some(Global::Import { module, name }) = self.modules[m].values.get(name).cloned() {
            let local = self.modules[module].exports.get(&name).cloned().unwrap_or(name);
            return self.named_type(module, &local, span);
        }
        let Some(decl) = self.modules[m].types.get(name).copied() else {
            return err(span, format!("unknown or unsupported type '{name}'"));
        };
        // Types resolve in the scope of the module that declares them.
        let here = std::mem::replace(&mut self.cx.module, m);
        let result = self.declared_type(m, name, decl);
        self.cx.module = here;
        result.or_else(|d| if m == here { Err(d) } else { err(span, format!("in type '{name}': {}", d.message)) })
    }

    fn declared_type(&mut self, m: usize, name: &str, decl: TypeDecl<'a>) -> R<Ty> {
        match decl {
            TypeDecl::Interface(i) => {
                let id = self.named_object(m, name);
                let mut fields = vec![];
                for h in &i.extends {
                    let t = self.type_ref(&type_name(&h.type_name), h.type_arguments.as_deref(), h.span)?;
                    fields.extend(self.object_fields(&t, h.span)?);
                }
                self.members(&i.body.body, &mut fields)?;
                self.objects[id].fields = fields;
                Ok(Ty::Obj(id))
            }
            TypeDecl::Alias(a) => {
                let mut t = &a.type_annotation;
                while let TSType::TSParenthesizedType(p) = t {
                    t = &p.type_annotation;
                }
                match t {
                    TSType::TSTypeLiteral(l) => {
                        let id = self.named_object(m, name);
                        let mut fields = vec![];
                        self.members(&l.members, &mut fields)?;
                        self.objects[id].fields = fields;
                        Ok(Ty::Obj(id))
                    }
                    TSType::TSIntersectionType(_) => {
                        let id = self.named_object(m, name);
                        let fields = self.fields_of(t)?;
                        self.objects[id].fields = fields;
                        Ok(Ty::Obj(id))
                    }
                    TSType::TSUnionType(u) if u.types.len() > 1 && u.types.iter().all(|t| matches!(t, TSType::TSTypeLiteral(_))) => {
                        let id = self.named_object(m, name);
                        let fields = self.tagged_union(u)?;
                        self.objects[id].fields = fields;
                        Ok(Ty::Obj(id))
                    }
                    _ => {
                        let t = self.ty(t)?;
                        self.types.insert((m, name.into()), t.clone());
                        Ok(t)
                    }
                }
            }
        }
    }

    /// `{type: 'a', x: T} | {type: 'b', y: U}` becomes one struct; fields that some
    /// members lack are optional.
    fn tagged_union(&mut self, u: &'a TSUnionType<'a>) -> R<Vec<Field>> {
        let mut variants = vec![];
        for t in &u.types {
            variants.push(self.fields_of(t)?);
        }
        let mut fields: Vec<Field> = vec![];
        for f in variants.iter().flatten() {
            match fields.iter_mut().find(|g| g.name == f.name) {
                None => fields.push(f.clone()),
                Some(g) if g.ty.strip() == f.ty.strip() => {
                    g.optional |= f.optional;
                    if g.optional {
                        g.ty = opt(g.ty.clone());
                    }
                }
                Some(_) => {
                    return err(u.span, format!("'{}' has different types in the members of this union", f.name));
                }
            }
        }
        for f in &mut fields {
            if !variants.iter().all(|v| v.iter().any(|g| g.name == f.name)) {
                f.optional = true;
                f.ty = opt(f.ty.clone());
            }
        }
        Ok(fields)
    }

    fn object_fields(&self, t: &Ty, span: Span) -> R<Vec<Field>> {
        match t {
            Ty::Obj(o) => Ok(self.objects[*o].fields.clone()),
            _ => err(span, format!("{} is not an object type", self.show(t))),
        }
    }

    fn fields_of(&mut self, t: &'a TSType<'a>) -> R<Vec<Field>> {
        match t {
            TSType::TSTypeLiteral(l) => {
                let mut f = vec![];
                self.members(&l.members, &mut f)?;
                Ok(f)
            }
            TSType::TSIntersectionType(i) => {
                let mut all: Vec<Field> = vec![];
                for t in &i.types {
                    for f in self.fields_of(t)? {
                        all.retain(|g| g.name != f.name);
                        all.push(f);
                    }
                }
                Ok(all)
            }
            _ => {
                let r = self.ty(t)?;
                self.object_fields(&r, t.span())
            }
        }
    }

    fn members(&mut self, sigs: &'a [TSSignature<'a>], fields: &mut Vec<Field>) -> R<()> {
        for s in sigs {
            let (name, ty, optional) = match s {
                TSSignature::TSPropertySignature(p) => {
                    let Some(a) = &p.type_annotation else { return err(p.span, "a property needs a type") };
                    (key_name(&p.key)?, self.ty(&a.type_annotation)?, p.optional)
                }
                TSSignature::TSMethodSignature(p) => {
                    (key_name(&p.key)?, self.fn_type(&p.params, p.return_type.as_deref(), p.span)?, p.optional)
                }
                other => return err(other.span(), "only named properties are supported in object types"),
            };
            // A node can already be nothing; other optional fields need a representation.
            let ty = if optional && ty != Ty::Node && ty != Ty::Style { opt(ty) } else { ty };
            let optional = optional || matches!(ty, Ty::Opt(_)) && optional;
            fields.retain(|f| f.name != name);
            fields.push(Field { name, ty, optional });
        }
        Ok(())
    }

    fn fn_type(&mut self, params: &'a FormalParameters<'a>, ret: Option<&'a TSTypeAnnotation<'a>>, span: Span) -> R<Ty> {
        if params.rest.is_some() {
            return err(span, "rest parameters are not supported");
        }
        let mut ps = vec![];
        for p in &params.items {
            let Some(a) = &p.type_annotation else { return err(p.span, "a parameter needs a type") };
            let t = self.ty(&a.type_annotation)?;
            ps.push(if p.optional { opt(t) } else { t });
        }
        let r = match ret {
            Some(a) => self.ty(&a.type_annotation)?,
            None => Ty::Void,
        };
        Ok(func(ps, r))
    }

    fn type_ref(&mut self, name: &str, args: Option<&'a TSTypeParameterInstantiation<'a>>, span: Span) -> R<Ty> {
        let m = self.cx.module;
        if self.modules[m].types.contains_key(name)
            || matches!(self.modules[m].values.get(name), Some(Global::Import { .. }))
        {
            return self.named_type(m, name, span);
        }
        let first = args.and_then(|a| a.params.first());
        let short = name.strip_prefix("React.").unwrap_or(name);
        Ok(match (short, first) {
            ("ReactNode" | "ReactElement" | "JSX.Element", _) => Ty::Node,
            ("ViewStyle" | "TextStyle" | "ImageStyle" | "StyleProp", _) => Ty::Style,
            ("ImageSourcePropType", _) => Ty::Asset,
            ("Animated.Value", _) => Ty::AnimVal,
            ("Animated.AnimatedInterpolation", _) => Ty::AnimNode,
            ("Animated.CompositeAnimation", _) => Ty::Anim,
            ("Array" | "ReadonlyArray", Some(t)) => array(self.ty(t)?),
            ("Readonly" | "NonNullable", Some(t)) => self.ty(t)?.strip().clone(),
            ("Dispatch", Some(t)) => match t {
                TSType::TSTypeReference(r) if type_name(&r.type_name).ends_with("SetStateAction") => {
                    match r.type_arguments.as_ref().and_then(|a| a.params.first()) {
                        Some(t) => Ty::Setter(Rc::new(self.ty(t)?)),
                        None => return err(span, "SetStateAction needs a type argument"),
                    }
                }
                t => func(vec![self.ty(t)?], Ty::Void),
            },
            ("RefObject" | "MutableRefObject", Some(t)) => Ty::RefObj(Rc::new(self.ty(t)?)),
            ("PropsWithChildren", Some(t)) => {
                let mut fields = self.fields_of(t)?;
                fields.push(Field { name: "children".into(), ty: Ty::Node, optional: true });
                self.anonymous(fields)
            }
            ("ReturnType", Some(TSType::TSTypeQuery(_))) => Ty::Num, // ReturnType<typeof setTimeout>
            _ => return err(span, format!("unknown or unsupported type '{name}'")),
        })
    }

    pub fn ty(&mut self, t: &'a TSType<'a>) -> R<Ty> {
        Ok(match t {
            TSType::TSNumberKeyword(_) => Ty::Num,
            TSType::TSStringKeyword(_) => Ty::Str,
            TSType::TSBooleanKeyword(_) => Ty::Bool,
            TSType::TSVoidKeyword(_) => Ty::Void,
            TSType::TSNullKeyword(_) | TSType::TSUndefinedKeyword(_) => Ty::Null,
            TSType::TSParenthesizedType(p) => self.ty(&p.type_annotation)?,
            TSType::TSArrayType(a) => array(self.ty(&a.element_type)?),
            TSType::TSTypeOperatorType(o) if o.operator == TSTypeOperatorOperator::Readonly => self.ty(&o.type_annotation)?,
            TSType::TSFunctionType(f) => self.fn_type(&f.params, Some(&f.return_type), f.span)?,
            TSType::TSLiteralType(l) => match &l.literal {
                TSLiteral::StringLiteral(_) | TSLiteral::TemplateLiteral(_) => Ty::Str,
                TSLiteral::NumericLiteral(_) | TSLiteral::UnaryExpression(_) => Ty::Num,
                TSLiteral::BooleanLiteral(_) => Ty::Bool,
                TSLiteral::BigIntLiteral(b) => return err(b.span, "bigint is not supported"),
            },
            TSType::TSTupleType(tuple) => {
                let mut ts = vec![];
                for e in &tuple.element_types {
                    match e {
                        TSTupleElement::TSOptionalType(_) | TSTupleElement::TSRestType(_) => {
                            return err(e.span(), "optional and rest tuple elements are not supported");
                        }
                        TSTupleElement::TSNamedTupleMember(n) => match &n.element_type {
                            TSTupleElement::TSOptionalType(_) | TSTupleElement::TSRestType(_) => {
                                return err(e.span(), "optional and rest tuple elements are not supported");
                            }
                            t => ts.push(self.ty(t.to_ts_type())?),
                        },
                        t => ts.push(self.ty(t.to_ts_type())?),
                    }
                }
                Ty::Tuple(Rc::new(ts))
            }
            TSType::TSUnionType(u) => {
                let mut nullable = false;
                let mut kind: Option<Ty> = None;
                for m in &u.types {
                    let t = self.ty(m)?;
                    if t == Ty::Null {
                        nullable = true;
                        continue;
                    }
                    let (t, inner) = match &t {
                        Ty::Opt(i) => ((**i).clone(), true),
                        _ => (t, false),
                    };
                    nullable |= inner;
                    match &kind {
                        None => kind = Some(t),
                        Some(k) if *k == t => {}
                        Some(k) => {
                            let (a, b) = (self.show(k), self.show(&t));
                            return err(u.span, format!("a value cannot be either {a} or {b}: a native value has one type"));
                        }
                    }
                }
                match kind {
                    None => Ty::Null,
                    Some(k) if nullable && !matches!(k, Ty::Node | Ty::Style) => opt(k),
                    Some(k) => k,
                }
            }
            TSType::TSTypeLiteral(_) | TSType::TSIntersectionType(_) => {
                let f = self.fields_of(t)?;
                self.anonymous(f)
            }
            TSType::TSTypeReference(r) => self.type_ref(&type_name(&r.type_name), r.type_arguments.as_deref(), r.span)?,
            TSType::TSAnyKeyword(k) => return err(k.span, "`any` has no native representation; give this a real type"),
            TSType::TSUnknownKeyword(k) => return err(k.span, "`unknown` has no native representation; give this a real type"),
            other => return err(other.span(), "this kind of type is not supported"),
        })
    }
}

// ---------------------------------------------------------------- declarations

pub fn is_component_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_uppercase()) || name == "default"
}

impl<'a> Compiler<'a> {
    pub fn func_name(&self, f: usize) -> String {
        let d = &self.funcs[f];
        format!("app::{}::{}_", self.modules[d.module].ns, d.name)
    }

    /// Signature of a module-level function. Without a return annotation the body has to
    /// be lowered to find out, so every function is lowered the first time it is needed.
    pub fn func_sig(&mut self, f: usize) -> R<Rc<FnTy>> {
        let d = &self.funcs[f];
        match &d.sig {
            State::Done(s) => return Ok(s.clone()),
            State::Failed => return reported(),
            State::InProgress => {
                return err(d.syntax.span, format!("'{}' calls itself; add a return type annotation", d.name));
            }
            State::Pending => {}
        }
        let (module, name, syntax, fc) = (d.module, d.name.clone(), d.syntax, d.fc_props);
        self.funcs[f].sig = State::InProgress;
        let outer = std::mem::replace(&mut self.cx, Cx { module, ..Cx::default() });
        let result = self.lower_func(f, &name, syntax, fc);
        self.cx = outer;
        result.or_else(|d| {
            self.report(module, d);
            self.funcs[f].sig = State::Failed;
            reported()
        })
    }

    fn lower_func(&mut self, f: usize, name: &str, s: FnSyntax<'a>, fc: Option<&'a TSType<'a>>) -> R<Rc<FnTy>> {
        self.cx.boxed = captured_mutables(s);
        self.cx.scopes.push(HashMap::new());
        let component = is_component_name(name);
        let mut params = vec![];
        let mut list = vec![];
        let mut prologue = String::new();
        if s.params.rest.is_some() {
            return err(s.span, "rest parameters are not supported");
        }
        if component && s.params.items.len() > 1 {
            return err(s.span, "a component takes one parameter, its props");
        }
        for (i, p) in s.params.items.iter().enumerate() {
            let ty = match (&p.type_annotation, fc) {
                (Some(a), _) => self.ty(&a.type_annotation)?,
                (None, Some(t)) if i == 0 => self.ty(t)?,
                _ => return err(p.span, "this parameter needs a type annotation"),
            };
            if component && !matches!(ty, Ty::Obj(_)) {
                return err(p.span, "props must be an object type");
            }
            let ty = if p.optional || p.initializer.is_some() { opt(ty) } else { ty };
            let arg = format!("p{i}");
            list.push(format!("const {}& {arg}", self.cpp(&ty)));
            prologue += &self.bind_param(p, &arg, &ty)?;
            params.push(ty);
        }
        if component && params.is_empty() {
            let empty = self.anonymous(vec![]);
            list.push(format!("const {}&", self.cpp(&empty)));
            params.push(empty);
        }
        let annotated = match s.ret {
            Some(a) => Some(self.ty(&a.type_annotation)?),
            None if component => Some(Ty::Node),
            None => None,
        };
        if component && annotated != Some(Ty::Node) {
            return err(s.span, "a component must return JSX (functions with capitalized names are components)");
        }
        if let Some(ret) = &annotated {
            // Known up front, which also allows recursion.
            self.funcs[f].sig = State::Done(Rc::new(FnTy { params: params.clone(), ret: ret.clone() }));
        }
        let (body, ret) = self.function_body(s.body, annotated, false)?;
        let sig = Rc::new(FnTy { params, ret });
        self.funcs[f].code =
            format!("{} {}({}) {{\n{prologue}{body}}}\n", self.cpp(&sig.ret), self.func_name(f), list.join(", "));
        self.funcs[f].sig = State::Done(sig.clone());
        Ok(sig)
    }

    pub fn var_name(&self, v: usize) -> String {
        let d = &self.vars[v];
        format!("app::{}::{}_()", self.modules[d.module].ns, d.name)
    }
    pub fn var_mutable(&self, v: usize) -> bool {
        self.vars[v].mutable
    }

    pub fn var_ty(&mut self, v: usize) -> R<Ty> {
        let d = &self.vars[v];
        match &d.ty {
            State::Done(t) => return Ok(t.clone()),
            State::Failed => return reported(),
            State::InProgress => return err(d.init.span(), format!("'{}' refers to itself", d.name)),
            State::Pending => {}
        }
        let (module, init, ann, mutable) = (d.module, d.init, d.ann, d.mutable);
        self.vars[v].ty = State::InProgress;
        let outer = std::mem::replace(&mut self.cx, Cx { module, ..Cx::default() });
        self.cx.scopes.push(HashMap::new());
        let result = self.lower_var(v, init, ann, mutable);
        self.cx = outer;
        match result {
            Ok(t) => {
                self.vars[v].ty = State::Done(t.clone());
                Ok(t)
            }
            Err(d) => {
                self.report(module, d);
                self.vars[v].ty = State::Failed;
                reported()
            }
        }
    }

    fn lower_var(&mut self, v: usize, init: &'a Expression<'a>, ann: Option<&'a TSTypeAnnotation<'a>>, mutable: bool) -> R<Ty> {
        if let Expression::CallExpression(c) = init {
            if callee_path(&c.callee).as_deref() == Some("StyleSheet.create") {
                return self.style_sheet(c);
            }
        }
        let expected = match ann {
            Some(a) => Some(self.ty(&a.type_annotation)?),
            None => None,
        };
        let x = self.expr(init, expected.as_ref())?;
        let x = self.concrete(x, expected.as_ref(), init.span())?;
        let t = self.cpp(&x.ty);
        let q = if mutable { "" } else { "const " };
        self.vars[v].code = format!("{q}{t}& {} {{\n  static {q}{t} value = {};\n  return value;\n}}\n", self.var_name(v), x.code);
        Ok(x.ty)
    }

    /// Settles the type of a new variable: coerces to an annotation, and rejects
    /// initializers that do not determine a type.
    pub fn concrete(&mut self, x: Val, expected: Option<&Ty>, span: Span) -> R<Val> {
        match expected {
            Some(t) => Ok(val(self.coerce(x, t, span)?, t.clone())),
            None => match x.ty {
                Ty::Null => err(span, "cannot infer a type from null; add a type annotation"),
                Ty::Void => err(span, "this expression has no value"),
                _ => Ok(x),
            },
        }
    }

    fn emit(&mut self, app: usize) -> String {
        let mut o = String::from("// Generated by rngc. Do not edit.\n#include \"rng/rng.h\"\n\nnamespace app {\n\n");
        let user = |c: &ObjectTy| !c.builtin;
        for t in self.objects.iter().filter(|t| user(t)) {
            o += &format!("struct {};\n", &t.cpp[5..]);
        }
        for t in self.objects.iter().filter(|t| user(t)) {
            o += &format!("\nstruct {} {{  // {}\n", &t.cpp[5..], t.label.replace('\n', " "));
            for f in &t.fields {
                o += &format!("  {} {}{{}};\n", self.cpp(&f.ty), t.member(&f.name));
            }
            o += "};\n";
        }
        o += "\nnamespace lit {\n";
        for (i, s) in self.literals.iter().enumerate() {
            o += &format!("static const rng::String s{i}({});\n", quote(s));
        }
        o += "}  // namespace lit\n\n";
        for m in 0..self.modules.len() {
            o += &format!("namespace {} {{  // {}\n", self.modules[m].ns, self.modules[m].label);
            for f in self.funcs.iter().filter(|f| f.module == m) {
                let head = f.code.split(" {\n").next().unwrap_or("");
                o += &format!("{};\n", head.replacen(&format!("app::{}::", self.modules[m].ns), "", 1));
            }
            for v in self.vars.iter().filter(|v| v.module == m && !v.code.is_empty()) {
                let head = v.code.split(" {\n").next().unwrap_or("");
                o += &format!("{};\n", head.replacen(&format!("app::{}::", self.modules[m].ns), "", 1));
            }
            o += "}\n";
        }
        o += "\n";
        for s in &self.statics {
            o += s;
        }
        o += "\n}  // namespace app\n\n";
        for v in &self.vars {
            o += &v.code;
        }
        for f in &self.funcs {
            o += &f.code;
            o += "\n";
        }
        let State::Done(sig) = &self.funcs[app].sig else { unreachable!() };
        let Ty::Obj(props) = sig.params[0] else { unreachable!() };
        o += &format!(
            "rng::Node rng::appRoot() {{\n  return rng::component<{0}>({1}, std::make_shared<{0}>());\n}}\n",
            self.objects[props].cpp,
            self.func_name(app)
        );
        o
    }

    /// An interned string constant.
    pub fn lit(&mut self, s: &str) -> String {
        if s.is_empty() {
            return "rng::String()".into();
        }
        let i = *self.literal_ids.entry(s.to_string()).or_insert_with(|| {
            self.literals.push(s.to_string());
            self.literals.len() - 1
        });
        format!("app::lit::s{i}")
    }

    pub fn fresh(&mut self, prefix: &str) -> String {
        self.counter += 1;
        format!("{prefix}{}", self.counter)
    }
}

/// A C++ string literal.
pub fn quote(s: &str) -> String {
    let mut o = String::from("\"");
    for b in s.bytes() {
        match b {
            b'"' => o += "\\\"",
            b'\\' => o += "\\\\",
            0x20..=0x7E if b != b'?' => o.push(b as char),
            _ => o += &format!("\\{b:03o}"),
        }
    }
    o.push('"');
    o
}

// ---------------------------------------------------------------- functions

/// Names of variables that are reassigned and also used by a nested function. They have
/// to live in a shared cell, because C++ closures here capture by value.
fn captured_mutables(f: FnSyntax) -> HashSet<String> {
    #[derive(Default)]
    struct V {
        depth: usize,
        captured: HashSet<String>,
        assigned: HashSet<String>,
    }
    impl<'b> Visit<'b> for V {
        fn visit_identifier_reference(&mut self, i: &IdentifierReference<'b>) {
            if self.depth > 0 {
                self.captured.insert(i.name.to_string());
            }
        }
        fn visit_assignment_expression(&mut self, a: &AssignmentExpression<'b>) {
            if let AssignmentTarget::AssignmentTargetIdentifier(i) = &a.left {
                self.assigned.insert(i.name.to_string());
            }
            walk::walk_assignment_expression(self, a);
        }
        fn visit_update_expression(&mut self, u: &UpdateExpression<'b>) {
            if let SimpleAssignmentTarget::AssignmentTargetIdentifier(i) = &u.argument {
                self.assigned.insert(i.name.to_string());
            }
            walk::walk_update_expression(self, u);
        }
        fn visit_function(&mut self, f: &Function<'b>, flags: ScopeFlags) {
            self.depth += 1;
            walk::walk_function(self, f, flags);
            self.depth -= 1;
        }
        fn visit_arrow_function_expression(&mut self, a: &ArrowFunctionExpression<'b>) {
            self.depth += 1;
            walk::walk_arrow_function_expression(self, a);
            self.depth -= 1;
        }
    }
    let mut v = V::default();
    match f.body {
        Body::Block(b) => b.iter().for_each(|s| v.visit_statement(s)),
        Body::Expr(e) => v.visit_expression(e),
    }
    v.captured.intersection(&v.assigned).cloned().collect()
}

impl<'a> Compiler<'a> {
    pub fn lookup(&self, name: &str) -> Option<&Local> {
        self.cx.scopes.iter().rev().find_map(|s| s.get(name))
    }

    pub fn in_scope(&self) -> bool {
        !self.cx.rets.is_empty()
    }
    /// Inside a nested block or function, where hooks are not allowed.
    pub fn conditional(&self) -> bool {
        self.cx.blocks > 0 || self.cx.rets.len() > 1
    }

    /// Declares a local holding `x` and returns the C++ for it.
    fn declare_local(&mut self, name: &str, x: Val, mutable: bool, span: Span) -> R<String> {
        let t = self.cpp(&x.ty);
        let unique = if self.cx.scopes.iter().any(|s| s.contains_key(name)) { self.fresh("_") } else { String::new() };
        let cpp = format!("{name}_{unique}");
        let boxed = self.cx.boxed.contains(name);
        if boxed && self.cx.loop_vars.contains(name) {
            return err(span, format!("'{name}' changes while a function captures it; copy it to a const inside the loop first"));
        }
        let (code, decl) = if boxed {
            (format!("{cpp}.get()"), format!("const rng::Box<{t}> {cpp}{{{}}};\n", x.code))
        } else {
            (cpp.clone(), format!("{}{t} {cpp} = {};\n", if mutable { "" } else { "const " }, x.code))
        };
        self.cx.scopes.last_mut().unwrap().insert(name.into(), Local { code, ty: x.ty, mutable });
        Ok(decl)
    }

    /// Binds a pattern to `source`, a C++ expression that is cheap to repeat.
    fn bind(&mut self, p: &'a BindingPattern<'a>, source: Val, mutable: bool) -> R<String> {
        match p {
            BindingPattern::BindingIdentifier(i) => self.declare_local(&i.name, source, mutable, i.span),
            BindingPattern::AssignmentPattern(a) => {
                let v = self.with_default(source, &a.right)?;
                self.bind(&a.left, v, mutable)
            }
            BindingPattern::ObjectPattern(o) => {
                if let Some(r) = &o.rest {
                    return err(r.span, "rest properties are not supported");
                }
                let source = match &source.ty {
                    Ty::Opt(t) => val(format!("rng::unwrap({})", source.code), (**t).clone()),
                    _ => source,
                };
                let mut code = String::new();
                for prop in &o.properties {
                    let name = key_name(&prop.key)?;
                    let field = self.member(source.clone(), &name, prop.span)?;
                    code += &self.bind(&prop.value, field, mutable)?;
                }
                Ok(code)
            }
            BindingPattern::ArrayPattern(a) => {
                if let Some(r) = &a.rest {
                    return err(r.span, "rest elements are not supported");
                }
                let mut code = String::new();
                for (i, e) in a.elements.iter().enumerate() {
                    let Some(e) = e.as_binding_pattern() else { continue };
                    let item = match &source.ty {
                        Ty::Tuple(ts) => match ts.get(i) {
                            Some(t) => val(format!("std::get<{i}>({})", source.code), t.clone()),
                            None => return err(e.span(), format!("this only has {} elements", ts.len())),
                        },
                        Ty::Array(t) => val(format!("{}.at({i})", source.code), opt((**t).clone())),
                        t => return err(a.span, format!("{} cannot be destructured as an array", self.show(t))),
                    };
                    code += &self.bind(e, item, mutable)?;
                }
                Ok(code)
            }
        }
    }

    fn with_default(&mut self, v: Val, default: &'a Expression<'a>) -> R<Val> {
        let Ty::Opt(t) = v.ty.clone() else { return Ok(v) };
        let d = self.coerced(default, &t)?;
        Ok(val(format!("rng::coalesce<{}>({}, [&] {{ return {d}; }})", self.cpp(&t), v.code), (*t).clone()))
    }

    fn bind_param(&mut self, p: &'a FormalParameter<'a>, arg: &str, ty: &Ty) -> R<String> {
        let mut v = val(arg, ty.clone());
        if let Some(d) = &p.initializer {
            v = self.with_default(v, d)?;
        }
        self.bind(&p.pattern, v, true)
    }

    /// Lowers a body in the current scope. Returns its code and return type.
    fn function_body(&mut self, body: Body<'a>, expected: Option<Ty>, effect: bool) -> R<(String, Ty)> {
        let in_switch = std::mem::take(&mut self.cx.in_switch);
        self.cx.rets.push(RetCx { expected: expected.clone(), found: None, effect });
        let result = (|| -> R<(String, Ty)> {
            match body {
                Body::Expr(e) if effect || expected == Some(Ty::Void) => {
                    let x = self.expr(e, None)?;
                    Ok((format!("{};\n{}", x.code, if effect { "return {};\n" } else { "" }), Ty::Void))
                }
                Body::Expr(e) => {
                    let x = self.expr(e, expected.as_ref())?;
                    if expected.is_none() && x.ty == Ty::Void {
                        return Ok((format!("{};\n", x.code), Ty::Void));
                    }
                    let x = self.concrete(x, expected.as_ref(), e.span())?;
                    Ok((format!("return {};\n", x.code), x.ty))
                }
                Body::Block(stmts) => {
                    let mut code = self.statements(stmts)?;
                    let found = self.cx.rets.last().unwrap().found.clone();
                    let ret = expected.clone().or(found).unwrap_or(Ty::Void);
                    if !matches!(stmts.last(), Some(Statement::ReturnStatement(_))) {
                        if effect || matches!(ret, Ty::Opt(_)) {
                            code += "return {};\n";
                        } else if ret != Ty::Void {
                            code += "rng::panic(\"a function ended without returning a value\");\n";
                        }
                    }
                    Ok((code, ret))
                }
            }
        })();
        self.cx.rets.pop();
        self.cx.in_switch = in_switch;
        result
    }

    /// Lowers a function value to a lambda.
    pub fn closure(&mut self, s: FnSyntax<'a>, expected: Option<&[Ty]>, ret: Option<Ty>, kind: Closure) -> R<(String, FnTy)> {
        let effect = kind == Closure::Effect;
        if s.params.rest.is_some() {
            return err(s.span, "rest parameters are not supported");
        }
        if let Some(e) = expected {
            if s.params.items.len() > e.len() {
                return err(
                    s.span,
                    format!("this callback takes {} parameter(s) but is called with {}", s.params.items.len(), e.len()),
                );
            }
        }
        self.cx.scopes.push(HashMap::new());
        let outer_boxed = self.cx.boxed.clone();
        self.cx.boxed.extend(captured_mutables(s));
        let result = (|| {
            let mut params = vec![];
            let mut list = vec![];
            let mut prologue = String::new();
            for (i, p) in s.params.items.iter().enumerate() {
                let ty = match (&p.type_annotation, expected) {
                    (Some(a), _) => {
                        let t = self.ty(&a.type_annotation)?;
                        if p.optional || p.initializer.is_some() { opt(t) } else { t }
                    }
                    (None, Some(e)) => e[i].clone(),
                    (None, None) => return err(p.span, "this parameter needs a type annotation"),
                };
                if let Some(e) = expected {
                    if e[i] != ty {
                        return err(p.span, format!("this parameter is {}, not {}", self.show(&e[i]), self.show(&ty)));
                    }
                }
                let arg = self.fresh("a");
                list.push(format!("const {}& {arg}", self.cpp(&ty)));
                prologue += &self.bind_param(p, &arg, &ty)?;
                params.push(ty);
            }
            if let Some(e) = expected {
                for t in &e[params.len()..] {
                    list.push(format!("const {}&", self.cpp(t)));
                    params.push(t.clone());
                }
            }
            let ret = match s.ret {
                Some(a) => Some(self.ty(&a.type_annotation)?),
                None => ret,
            };
            let (body, ret) = self.function_body(s.body, ret, effect)?;
            let cpp_ret = if effect { "rng::Cleanup".into() } else { self.cpp(&ret) };
            let capture = if kind == Closure::Sync { "&" } else { "=" };
            Ok((format!("[{capture}]({}) -> {cpp_ret} {{\n{prologue}{body}}}", list.join(", ")), FnTy { params, ret }))
        })();
        self.cx.boxed = outer_boxed;
        self.cx.scopes.pop();
        result
    }

    // ------------------------------------------------------------ statements

    fn statements(&mut self, stmts: &'a [Statement<'a>]) -> R<String> {
        let mut o = String::new();
        for s in stmts {
            o += &self.statement(s)?;
        }
        Ok(o)
    }

    fn block(&mut self, s: &'a Statement<'a>) -> R<String> {
        self.cx.scopes.push(HashMap::new());
        self.cx.blocks += 1;
        let r = match s {
            Statement::BlockStatement(b) => self.statements(&b.body),
            s => self.statement(s),
        };
        self.cx.blocks -= 1;
        self.cx.scopes.pop();
        Ok(format!("{{\n{}}}", r?))
    }

    fn loop_body(&mut self, s: &'a Statement<'a>) -> R<String> {
        let in_switch = std::mem::take(&mut self.cx.in_switch);
        let r = self.block(s);
        self.cx.in_switch = in_switch;
        r
    }

    fn variables(&mut self, v: &'a VariableDeclaration<'a>) -> R<String> {
        let mutable = v.kind != VariableDeclarationKind::Const;
        let mut o = String::new();
        for d in &v.declarations {
            let expected = match &d.type_annotation {
                Some(a) => Some(self.ty(&a.type_annotation)?),
                None => None,
            };
            let x = match &d.init {
                Some(e) => {
                    if let (BindingPattern::BindingIdentifier(id), Expression::ArrowFunctionExpression(_)) = (&d.id, e) {
                        if mentions(e, &id.name) {
                            return err(d.span, format!("'{}' calls itself; move it to module level", id.name));
                        }
                    }
                    let x = self.expr(e, expected.as_ref())?;
                    self.concrete(x, expected.as_ref(), e.span())?
                }
                None => match expected {
                    // `let x: T;` starts out as the zero value; TypeScript rejects reads before assignment.
                    Some(t) => val(format!("{}{{}}", self.cpp(&t)), t),
                    None => return err(d.span, "a variable without an initial value needs a type annotation"),
                },
            };
            if let BindingPattern::BindingIdentifier(_) = &d.id {
                o += &self.bind(&d.id, x, mutable)?;
            } else {
                let tmp = self.fresh("t");
                o += &format!("const {} {tmp} = {};\n", self.cpp(&x.ty), x.code);
                o += &self.bind(&d.id, val(tmp, x.ty), mutable)?;
            }
        }
        Ok(o)
    }

    fn statement(&mut self, s: &'a Statement<'a>) -> R<String> {
        match s {
            Statement::VariableDeclaration(v) => self.variables(v),
            Statement::FunctionDeclaration(f) => {
                let name = f.id.as_ref().unwrap().name.to_string();
                let (code, t) = self.closure(fn_syntax(f)?, None, None, Closure::Value)?;
                let t = Ty::Fn(Rc::new(t));
                self.declare_local(&name, val(format!("{}({code})", self.cpp(&t)), t), false, f.span)
            }
            Statement::ExpressionStatement(e) => Ok(format!("{};\n", self.expr(&e.expression, None)?.code)),
            Statement::ReturnStatement(r) => self.return_statement(r),
            Statement::BlockStatement(_) => Ok(self.block(s)? + "\n"),
            Statement::EmptyStatement(_) => Ok(String::new()),
            Statement::IfStatement(i) => {
                let mut o = format!("if ({}) {}", self.cond(&i.test)?, self.block(&i.consequent)?);
                if let Some(e) = &i.alternate {
                    o += &format!(" else {}", self.block(e)?);
                }
                Ok(o + "\n")
            }
            Statement::WhileStatement(w) => Ok(format!("while ({}) {}\n", self.cond(&w.test)?, self.loop_body(&w.body)?)),
            Statement::DoWhileStatement(w) => {
                let body = self.loop_body(&w.body)?;
                Ok(format!("do {body} while ({});\n", self.cond(&w.test)?))
            }
            Statement::ForStatement(f) => {
                self.cx.scopes.push(HashMap::new());
                let vars = self.cx.loop_vars.clone();
                let r = (|| {
                    let init = match &f.init {
                        Some(ForStatementInit::VariableDeclaration(v)) => {
                            for d in &v.declarations {
                                if let BindingPattern::BindingIdentifier(i) = &d.id {
                                    self.cx.loop_vars.insert(i.name.to_string());
                                }
                            }
                            self.variables(v)?
                        }
                        Some(e) => self.expr(e.to_expression(), None)?.code + ";\n",
                        None => String::new(),
                    };
                    let test = match &f.test {
                        Some(t) => self.cond(t)?,
                        None => String::new(),
                    };
                    let update = match &f.update {
                        Some(u) => self.expr(u, None)?.code,
                        None => String::new(),
                    };
                    Ok(format!("{{\n{init}for (; {test}; {update}) {}\n}}\n", self.loop_body(&f.body)?))
                })();
                self.cx.loop_vars = vars;
                self.cx.scopes.pop();
                r
            }
            Statement::ForOfStatement(f) => {
                let list = self.expr(&f.right, None)?;
                let Ty::Array(t) = list.ty.strip().clone() else {
                    return err(f.right.span(), format!("cannot loop over {}", self.show(&list.ty)));
                };
                let ForStatementLeft::VariableDeclaration(v) = &f.left else {
                    return err(f.span, "declare the loop variable: for (const x of ...)");
                };
                let list_ty = Ty::Array(t.clone());
                let code = self.coerce(list, &list_ty, f.right.span())?;
                let (a, i) = (self.fresh("t"), self.fresh("i"));
                self.cx.scopes.push(HashMap::new());
                let r = (|| {
                    let item = val(format!("rng::unwrap({a}.at({i}))"), (*t).clone());
                    let bind = self.bind(&v.declarations[0].id, item, v.kind != VariableDeclarationKind::Const)?;
                    Ok(format!(
                        "{{\nconst {} {a} = {code};\nfor (double {i} = 0; {i} < {a}.length(); {i}++) {{\n{bind}{}\n}}\n}}\n",
                        self.cpp(&list_ty),
                        self.loop_body(&f.body)?
                    ))
                })();
                self.cx.scopes.pop();
                r
            }
            Statement::BreakStatement(b) if b.label.is_none() => Ok("break;\n".into()),
            Statement::ContinueStatement(c) if c.label.is_none() => {
                if self.cx.in_switch {
                    return err(c.span, "`continue` inside a switch is not supported");
                }
                Ok("continue;\n".into())
            }
            Statement::SwitchStatement(s) => self.switch(s),
            Statement::ThrowStatement(t) => {
                let message = match &t.argument {
                    Expression::NewExpression(n) => n.arguments.first().and_then(|a| a.as_expression()),
                    e => Some(e),
                };
                let code = match message {
                    Some(e) => self.coerced(e, &Ty::Str)?,
                    None => "rng::String(\"Error\")".into(),
                };
                Ok(format!("rng::panic({code}.utf8());\n"))
            }
            Statement::TryStatement(t) => err(t.span, "try/catch is not supported: errors end the app"),
            Statement::ForInStatement(f) => err(f.span, "for...in is not supported; use for...of or an array method"),
            Statement::TSTypeAliasDeclaration(t) => err(t.span, "declare types at module level"),
            Statement::TSInterfaceDeclaration(t) => err(t.span, "declare types at module level"),
            other => err(other.span(), "this statement is not supported"),
        }
    }

    fn return_statement(&mut self, r: &'a ReturnStatement<'a>) -> R<String> {
        let cx = self.cx.rets.last().unwrap();
        let (expected, effect) = (cx.expected.clone(), cx.effect);
        let Some(e) = &r.argument else {
            return Ok(match (&expected, effect) {
                (_, true) | (Some(Ty::Opt(_)), _) => "return {};\n".into(),
                _ => "return;\n".into(),
            });
        };
        if effect {
            let x = self.coerced(e, &opt(func(vec![], Ty::Void)))?;
            return Ok(format!("return rng::coalesce<rng::Cleanup>({x}, [] {{ return rng::Cleanup(); }});\n"));
        }
        if expected == Some(Ty::Void) {
            return Ok(format!("{{\n{};\nreturn;\n}}\n", self.expr(e, None)?.code));
        }
        let x = self.expr(e, expected.as_ref())?;
        if let Some(t) = expected {
            return Ok(format!("return {};\n", self.coerce(x, &t, e.span())?));
        }
        let found = self.cx.rets.last().unwrap().found.clone();
        let unified = match found {
            None => x.ty.clone(),
            Some(f) => match unify(&f, &x.ty) {
                Some(t) => t,
                None => {
                    let (a, b) = (self.show(&f), self.show(&x.ty));
                    return err(e.span(), format!("this function returns both {a} and {b}; add a return type"));
                }
            },
        };
        self.cx.rets.last_mut().unwrap().found = Some(unified);
        Ok(format!("return {};\n", if x.ty == Ty::Null { "{}".into() } else { x.code }))
    }

    /// Becomes an if-chain inside `do { } while (false)`, so `break` keeps its meaning.
    fn switch(&mut self, s: &'a SwitchStatement<'a>) -> R<String> {
        let subject = self.expr(&s.discriminant, None)?;
        let tmp = self.fresh("t");
        let mut o = format!("do {{\nconst {} {tmp} = {};\n", self.cpp(&subject.ty), subject.code);
        let in_switch = std::mem::replace(&mut self.cx.in_switch, true);
        let mut tests: Vec<String> = vec![];
        let mut default = false;
        for (i, c) in s.cases.iter().enumerate() {
            match &c.test {
                Some(t) => {
                    let v = self.expr(t, Some(&subject.ty))?;
                    tests.push(self.equals(val(tmp.clone(), subject.ty.clone()), v, c.span)?);
                }
                None if i + 1 < s.cases.len() => return err(c.span, "`default` must be the last case"),
                None => default = true,
            }
            if c.consequent.is_empty() && i + 1 < s.cases.len() {
                continue;
            }
            fn ends(s: Option<&Statement>) -> bool {
                match s {
                    Some(Statement::BlockStatement(b)) => ends(b.body.last()),
                    Some(Statement::BreakStatement(_) | Statement::ReturnStatement(_) | Statement::ThrowStatement(_)) => true,
                    Some(Statement::IfStatement(i)) => i.alternate.as_ref().is_some_and(|e| ends(Some(e)) && ends(Some(&i.consequent))),
                    _ => false,
                }
            }
            if i + 1 < s.cases.len() && !ends(c.consequent.last()) {
                return err(c.span, "end this case with `break` or `return`; falling through is not supported");
            }
            self.cx.scopes.push(HashMap::new());
            let body = self.statements(&c.consequent);
            self.cx.scopes.pop();
            let body = body?;
            if default {
                o += &format!("{{\n{body}}}\n");
            } else {
                o += &format!("if ({}) {{\n{body}break;\n}}\n", tests.join(" || "));
            }
            tests.clear();
        }
        self.cx.in_switch = in_switch;
        Ok(o + "} while (false);\n")
    }
}

/// The common type of two values, as TypeScript's union would be used here.
pub fn unify(a: &Ty, b: &Ty) -> Option<Ty> {
    use Ty::*;
    Some(match (a, b) {
        _ if a == b => a.clone(),
        (Node, _) | (_, Node) => Node,
        (Style, Null) | (Null, Style) => Style,
        (Null, t) | (t, Null) => opt(t.clone()),
        (Opt(x), y) | (y, Opt(x)) => opt(unify(x, y.strip())?),
        (AnimVal, AnimNode) | (AnimNode, AnimVal) => AnimNode,
        _ => return None,
    })
}

fn mentions(e: &Expression, name: &str) -> bool {
    struct V<'n>(&'n str, bool);
    impl<'b> Visit<'b> for V<'_> {
        fn visit_identifier_reference(&mut self, i: &IdentifierReference<'b>) {
            self.1 |= i.name == self.0;
        }
    }
    let mut v = V(name, false);
    v.visit_expression(e);
    v.1
}
