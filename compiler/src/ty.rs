//! The type system: the subset of TypeScript that has a direct native representation.

use std::rc::Rc;

#[derive(Clone, PartialEq, Debug)]
pub enum Ty {
    Num,
    Str,
    Bool,
    Void,
    /// The type of `null` and `undefined`.
    Null,
    Node,
    Style,
    /// `require('./image.png')`
    Asset,
    AnimVal,
    AnimNode,
    Anim,
    Array(Rc<Ty>),
    /// `T | null | undefined`
    Opt(Rc<Ty>),
    Setter(Rc<Ty>),
    RefObj(Rc<Ty>),
    Tuple(Rc<Vec<Ty>>),
    Fn(Rc<FnTy>),
    /// Index into `Compiler::objects`.
    Obj(usize),
    /// Index into `Compiler::sheets`.
    Sheet(usize),
}

#[derive(Clone, PartialEq, Debug)]
pub struct FnTy {
    pub params: Vec<Ty>,
    pub ret: Ty,
}

pub fn func(params: Vec<Ty>, ret: Ty) -> Ty {
    Ty::Fn(Rc::new(FnTy { params, ret }))
}
pub fn array(t: Ty) -> Ty {
    Ty::Array(Rc::new(t))
}
pub fn opt(t: Ty) -> Ty {
    match t {
        Ty::Opt(_) | Ty::Null => t,
        t => Ty::Opt(Rc::new(t)),
    }
}

impl Ty {
    /// `T` for `T | undefined`, otherwise the type itself.
    pub fn strip(&self) -> &Ty {
        if let Ty::Opt(t) = self { t } else { self }
    }
}

#[derive(Clone)]
pub struct Field {
    pub name: String,
    pub ty: Ty,
    /// May be left out of an object literal.
    pub optional: bool,
}

pub struct ObjectTy {
    /// As written by the author, for messages.
    pub label: String,
    pub cpp: String,
    pub fields: Vec<Field>,
    /// Provided by the runtime: field names are not mangled, omitted fields have defaults.
    pub builtin: bool,
}

impl ObjectTy {
    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.name == name)
    }
    pub fn member(&self, name: &str) -> String {
        if self.builtin { name.to_string() } else { format!("{name}_") }
    }
}

/// A lowered expression.
#[derive(Clone)]
pub struct Val {
    pub code: String,
    pub ty: Ty,
}

pub fn val(code: impl Into<String>, ty: Ty) -> Val {
    Val { code: code.into(), ty }
}
