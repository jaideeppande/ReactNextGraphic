//! Expressions, operators and the built-in JavaScript, React and Animated APIs.

use std::rc::Rc;

use oxc_ast::ast::*;
use oxc_span::{GetSpan, Span};

use crate::lower::*;
use crate::ty::*;

/// A property of an object being built, from an object literal or JSX attributes.
pub enum Part<'a> {
    Spread(&'a Expression<'a>),
    Expr(String, &'a Expression<'a>),
    Value(String, Val, Span),
}

pub fn number(v: f64) -> String {
    format!("{v:?}")
}

fn args_exact<'a>(c: &'a CallExpression<'a>, min: usize, max: usize) -> R<Vec<&'a Expression<'a>>> {
    let mut out = vec![];
    for a in &c.arguments {
        match a.as_expression() {
            Some(e) => out.push(e),
            None => return err(a.span(), "spread arguments are not supported"),
        }
    }
    if out.len() < min || out.len() > max {
        let want = if min == max { format!("{min}") } else { format!("{min} to {max}") };
        return err(c.span, format!("expected {want} argument(s), found {}", out.len()));
    }
    Ok(out)
}

pub fn strip_parens<'a>(e: &'a Expression<'a>) -> &'a Expression<'a> {
    match e {
        Expression::ParenthesizedExpression(p) => strip_parens(&p.expression),
        e => e,
    }
}

/// Whether evaluation of `e` can stop early at a `?.`.
fn has_optional_link(e: &Expression) -> bool {
    match e {
        Expression::StaticMemberExpression(m) => m.optional || has_optional_link(&m.object),
        Expression::ComputedMemberExpression(m) => m.optional || has_optional_link(&m.object),
        Expression::CallExpression(c) => c.optional || has_optional_link(&c.callee),
        _ => false,
    }
}

impl<'a> Compiler<'a> {
    // ------------------------------------------------------------ coercion

    /// Lowers `e` and converts it to `t`.
    pub fn coerced(&mut self, e: &'a Expression<'a>, t: &Ty) -> R<String> {
        let v = self.expr(e, Some(t))?;
        self.coerce(v, t, e.span())
    }

    pub fn coerce(&mut self, v: Val, to: &Ty, span: Span) -> R<String> {
        if v.ty == *to {
            return Ok(v.code);
        }
        Ok(match (&v.ty, to) {
            (Ty::Null, Ty::Opt(_)) => "std::nullopt".into(),
            (Ty::Null, Ty::Node | Ty::Style) => format!("{}()", self.cpp(to)),
            (Ty::Opt(_), Ty::Opt(_)) => return self.mismatch(&v.ty, to, span),
            (_, Ty::Opt(t)) => {
                let t = (**t).clone();
                format!("{}({})", self.cpp(to), self.coerce(v, &t, span)?)
            }
            (_, Ty::Node) if self.renderable(&v.ty) => format!("rng::child({})", v.code),
            // TypeScript has already narrowed the value here, or the read is an error.
            (Ty::Opt(t), _) => {
                let inner = val(format!("rng::unwrap({})", v.code), (**t).clone());
                self.coerce(inner, to, span)?
            }
            (Ty::AnimVal, Ty::AnimNode) => format!("rng::AnimatedNode({})", v.code),
            (Ty::Setter(t), Ty::Fn(f)) if f.params == [(**t).clone()] && f.ret == Ty::Void => format!("{}({})", self.cpp(to), v.code),
            (Ty::Fn(from), Ty::Fn(f)) if f.params.starts_with(&from.params) && (f.ret == from.ret || f.ret == Ty::Void) => {
                let ps: Vec<_> = f.params.iter().enumerate().map(|(i, t)| format!("const {}& x{i}", self.cpp(t))).collect();
                let xs: Vec<_> = (0..from.params.len()).map(|i| format!("x{i}")).collect();
                let ret = if f.ret == Ty::Void { "" } else { "return " };
                format!("{}([f = {}]({}) {{ {ret}f({}); }})", self.cpp(to), v.code, ps.join(", "), xs.join(", "))
            }
            _ => return self.mismatch(&v.ty, to, span),
        })
    }

    fn mismatch<T>(&self, from: &Ty, to: &Ty, span: Span) -> R<T> {
        let hint = match (from, to) {
            (Ty::Obj(a), Ty::Obj(_)) if self.objects[*a].label.starts_with('{') => "; annotate the value with the type it should have",
            _ => "",
        };
        err(span, format!("type {} cannot be used as {}{hint}", self.show(from), self.show(to)))
    }

    fn renderable(&self, t: &Ty) -> bool {
        match t {
            Ty::Num | Ty::Str | Ty::Bool | Ty::Node | Ty::Null => true,
            Ty::Opt(t) => self.renderable(t),
            Ty::Array(t) => **t == Ty::Node,
            _ => false,
        }
    }

    fn num(&mut self, e: &'a Expression<'a>) -> R<String> {
        self.coerced(e, &Ty::Num)
    }

    /// Lowers a condition to a C++ `bool`.
    pub fn cond(&mut self, e: &'a Expression<'a>) -> R<String> {
        match e {
            Expression::ParenthesizedExpression(p) => self.cond(&p.expression),
            Expression::UnaryExpression(u) if u.operator == UnaryOperator::LogicalNot => Ok(format!("!({})", self.cond(&u.argument)?)),
            Expression::LogicalExpression(l) if l.operator != LogicalOperator::Coalesce => {
                let op = if l.operator == LogicalOperator::And { "&&" } else { "||" };
                Ok(format!("({} {op} {})", self.cond(&l.left)?, self.cond(&l.right)?))
            }
            _ => {
                let v = self.expr(e, None)?;
                self.truthy(v, e.span())
            }
        }
    }

    fn truthy(&mut self, v: Val, span: Span) -> R<String> {
        match v.ty {
            Ty::Bool => Ok(v.code),
            Ty::Null => Ok("false".into()),
            Ty::Void | Ty::Setter(_) | Ty::Tuple(_) | Ty::Sheet(_) | Ty::AnimVal | Ty::AnimNode | Ty::Anim => {
                err(span, format!("{} cannot be used as a condition", self.show(&v.ty)))
            }
            _ => Ok(format!("rng::truthy({})", v.code)),
        }
    }

    // ------------------------------------------------------------ expressions

    /// Lowers an expression. `expected` guides literals and callbacks; the result can
    /// still have another type, which the caller converts with `coerce`.
    pub fn expr(&mut self, e: &'a Expression<'a>, expected: Option<&Ty>) -> R<Val> {
        let hint = expected.map(|t| t.strip().clone());
        let hint = hint.as_ref();
        match e {
            Expression::ParenthesizedExpression(p) => {
                let v = self.expr(&p.expression, expected)?;
                Ok(val(format!("({})", v.code), v.ty))
            }
            Expression::NumericLiteral(n) => Ok(val(number(n.value), Ty::Num)),
            Expression::BooleanLiteral(b) => Ok(val(b.value.to_string(), Ty::Bool)),
            Expression::NullLiteral(_) => Ok(val("std::nullopt", Ty::Null)),
            Expression::StringLiteral(s) => match s.value.as_str() {
                Some(t) => Ok(val(self.lit(t), Ty::Str)),
                None => err(s.span, "this string is not valid Unicode"),
            },
            Expression::TemplateLiteral(t) => self.template(t),
            Expression::Identifier(i) => self.identifier(i),
            Expression::ArrayExpression(a) if hint == Some(&Ty::Style) => self.style_list(a),
            Expression::ArrayExpression(a) => self.array_literal(a, hint),
            Expression::ObjectExpression(o) if hint == Some(&Ty::Style) => self.style_object(o),
            Expression::ObjectExpression(o) => self.object_literal(o, hint),
            Expression::ArrowFunctionExpression(a) => self.function_value(arrow_syntax(a)?, hint),
            Expression::FunctionExpression(f) => self.function_value(fn_syntax(f)?, hint),
            Expression::JSXElement(j) => self.jsx_element(j),
            Expression::JSXFragment(f) => {
                let children = self.jsx_children(&f.children, false)?;
                Ok(val(format!("rng::fragment({children})"), Ty::Node))
            }
            Expression::CallExpression(c) => self.call(c, expected, false),
            Expression::StaticMemberExpression(m) => self.static_member(m, false),
            Expression::ComputedMemberExpression(m) => self.computed_member(m, false),
            Expression::ChainExpression(c) => match &c.expression {
                ChainElement::CallExpression(c) => self.call(c, expected, true),
                ChainElement::StaticMemberExpression(m) => self.static_member(m, true),
                ChainElement::ComputedMemberExpression(m) => self.computed_member(m, true),
                other => err(other.span(), "this optional chain is not supported"),
            },
            Expression::ConditionalExpression(c) => {
                let test = self.cond(&c.test)?;
                let (a, b) = (self.expr(&c.consequent, expected)?, self.expr(&c.alternate, expected)?);
                let Some(t) = unify(&a.ty, &b.ty) else {
                    let (x, y) = (self.show(&a.ty), self.show(&b.ty));
                    return err(c.span, format!("the branches have different types, {x} and {y}"));
                };
                if t == Ty::Void {
                    return Ok(val(format!("({test} ? void({}) : void({}))", a.code, b.code), t));
                }
                if t == Ty::Null {
                    return Ok(val("std::nullopt", t));
                }
                let (a, b) = (self.coerce(a, &t, c.consequent.span())?, self.coerce(b, &t, c.alternate.span())?);
                Ok(val(format!("({test} ? {a} : {b})"), t))
            }
            Expression::LogicalExpression(l) => self.logical(l, expected),
            Expression::BinaryExpression(b) => self.binary(b),
            Expression::UnaryExpression(u) => match u.operator {
                UnaryOperator::LogicalNot => Ok(val(self.cond(e)?, Ty::Bool)),
                UnaryOperator::UnaryNegation => Ok(val(format!("(-{})", self.num(&u.argument)?), Ty::Num)),
                UnaryOperator::UnaryPlus => {
                    let v = self.expr(&u.argument, None)?;
                    self.to_number(v, u.span)
                }
                _ => err(u.span, format!("the operator `{}` is not supported", u.operator.as_str())),
            },
            Expression::UpdateExpression(u) => {
                let target = self.target(&u.argument)?;
                let Target::Place(p) = target else { return err(u.span, "this cannot be incremented") };
                if p.ty != Ty::Num {
                    return err(u.span, format!("{} cannot be incremented", self.show(&p.ty)));
                }
                let op = if u.operator == UpdateOperator::Increment { "++" } else { "--" };
                Ok(val(if u.prefix { format!("({op}{})", p.code) } else { format!("({}{op})", p.code) }, Ty::Num))
            }
            Expression::AssignmentExpression(a) => self.assignment(a),
            Expression::TSAsExpression(a) => self.type_assertion(&a.expression, &a.type_annotation),
            Expression::TSSatisfiesExpression(s) => {
                let t = self.ty(&s.type_annotation)?;
                self.expr(&s.expression, Some(&t))
            }
            Expression::TSNonNullExpression(n) => {
                let v = self.expr(&n.expression, expected)?;
                Ok(match &v.ty {
                    Ty::Opt(t) => val(format!("rng::unwrap({})", v.code), (**t).clone()),
                    _ => v,
                })
            }
            Expression::NewExpression(n) => {
                if self.path(&n.callee).as_deref() == Some("Animated.Value") {
                    let x = match n.arguments.first().and_then(|a| a.as_expression()) {
                        Some(e) => self.num(e)?,
                        None => "0.0".into(),
                    };
                    return Ok(val(format!("rng::AnimatedValue({x})"), Ty::AnimVal));
                }
                err(n.span, "`new` is only supported for Animated.Value")
            }
            Expression::AwaitExpression(a) => err(a.span, "async code is not supported"),
            Expression::RegExpLiteral(r) => err(r.span, "regular expressions are not supported"),
            other => err(other.span(), "this expression is not supported"),
        }
    }

    fn type_assertion(&mut self, e: &'a Expression<'a>, t: &'a TSType<'a>) -> R<Val> {
        if let TSType::TSTypeReference(r) = t {
            if matches!(&r.type_name, TSTypeName::IdentifierReference(i) if i.name == "const") {
                let Expression::ArrayExpression(a) = strip_parens(e) else { return self.expr(e, None) };
                let mut items = vec![];
                for x in &a.elements {
                    let Some(x) = x.as_expression() else { return err(x.span(), "spread is not supported in a tuple") };
                    items.push(self.expr(x, None)?);
                }
                return Ok(self.tuple(items));
            }
        }
        let t = self.ty(t)?;
        let v = self.expr(e, Some(&t))?;
        Ok(val(self.coerce(v, &t, e.span())?, t))
    }

    fn tuple(&mut self, items: Vec<Val>) -> Val {
        let t = Ty::Tuple(Rc::new(items.iter().map(|v| v.ty.clone()).collect()));
        let code = items.into_iter().map(|v| v.code).collect::<Vec<_>>().join(", ");
        val(format!("{}({code})", self.cpp(&t)), t)
    }

    fn template(&mut self, t: &'a TemplateLiteral<'a>) -> R<Val> {
        let text = |i: usize| t.quasis[i].value.cooked.and_then(|c| c.as_str()).unwrap_or("");
        if t.expressions.is_empty() {
            return Ok(val(self.lit(text(0)), Ty::Str));
        }
        let mut parts = vec![];
        for (i, _) in t.quasis.iter().enumerate() {
            if !text(i).is_empty() {
                parts.push(quote(text(i)));
            }
            if let Some(e) = t.expressions.get(i) {
                let v = self.expr(e, None)?;
                parts.push(self.stringify(v, e.span())?);
            }
        }
        Ok(val(format!("rng::str({})", parts.join(", ")), Ty::Str))
    }

    /// Checks that a value has a string form; `rng::str` does the conversion.
    fn stringify(&self, v: Val, span: Span) -> R<String> {
        match v.ty.strip() {
            Ty::Num | Ty::Str | Ty::Bool => Ok(v.code),
            t => err(span, format!("{} cannot be converted to a string", self.show(t))),
        }
    }

    fn identifier(&mut self, i: &IdentifierReference<'a>) -> R<Val> {
        let name = i.name.as_str();
        if let Some(l) = self.lookup(name) {
            return Ok(val(l.code.clone(), l.ty.clone()));
        }
        match self.global(name) {
            Some(Global::Func(f)) => {
                let sig = self.func_sig(f)?;
                let t = Ty::Fn(sig);
                Ok(val(format!("{}({})", self.cpp(&t), self.func_name(f)), t))
            }
            Some(Global::Var(v)) => {
                let t = self.var_ty(v)?;
                Ok(val(self.var_name(v), t))
            }
            Some(Global::Asset(a)) => Ok(val(self.lit(&a), Ty::Asset)),
            Some(Global::Builtin(b)) => err(i.span, format!("'{b}' cannot be used as a value here")),
            Some(Global::Import { .. }) => err(i.span, format!("'{name}' was not found in the imported file")),
            None => match name {
                "undefined" => Ok(val("std::nullopt", Ty::Null)),
                "NaN" => Ok(val("double(NAN)", Ty::Num)),
                "Infinity" => Ok(val("double(INFINITY)", Ty::Num)),
                _ => err(i.span, format!("'{name}' is not defined, or is used before its declaration")),
            },
        }
    }

    fn function_value(&mut self, s: FnSyntax<'a>, hint: Option<&Ty>) -> R<Val> {
        let (params, ret) = match hint {
            Some(Ty::Fn(f)) => (Some(f.params.clone()), Some(f.ret.clone())),
            _ => (None, None),
        };
        let (code, t) = self.closure(s, params.as_deref(), ret, Closure::Value)?;
        let t = Ty::Fn(Rc::new(t));
        Ok(val(format!("{}({code})", self.cpp(&t)), t))
    }

    fn array_literal(&mut self, a: &'a ArrayExpression<'a>, hint: Option<&Ty>) -> R<Val> {
        if let Some(Ty::Tuple(ts)) = hint {
            if ts.len() != a.elements.len() {
                return err(a.span, format!("this tuple needs {} elements", ts.len()));
            }
            let mut items = vec![];
            for (x, t) in a.elements.iter().zip(ts.iter()) {
                let Some(x) = x.as_expression() else { return err(x.span(), "spread is not supported in a tuple") };
                items.push(val(self.coerced(x, t)?, t.clone()));
            }
            return Ok(self.tuple(items));
        }
        let mut elem = match hint {
            Some(Ty::Array(t)) => Some((**t).clone()),
            _ => None,
        };
        let fixed = elem.is_some();
        let mut items = vec![];
        for x in &a.elements {
            let (v, spread) = match x {
                ArrayExpressionElement::SpreadElement(s) => {
                    let whole = elem.clone().map(array);
                    let v = self.expr(&s.argument, whole.as_ref())?;
                    let Ty::Array(t) = v.ty.strip().clone() else {
                        return err(s.span, format!("cannot spread {} into an array", self.show(&v.ty)));
                    };
                    (val(self.coerce(v, &Ty::Array(t.clone()), s.span)?, (*t).clone()), true)
                }
                ArrayExpressionElement::Elision(e) => return err(e.span, "array holes are not supported"),
                x => (self.expr(x.to_expression(), elem.as_ref())?, false),
            };
            if !fixed {
                elem = match &elem {
                    None => Some(v.ty.clone()),
                    Some(t) => match unify(t, &v.ty) {
                        Some(t) => Some(t),
                        None => {
                            let (p, q) = (self.show(t), self.show(&v.ty));
                            return err(x.span(), format!("array elements have different types, {p} and {q}"));
                        }
                    },
                };
            }
            items.push((v, spread, x.span()));
        }
        let Some(t) = elem else { return err(a.span, "cannot infer the element type of an empty array; add a type annotation") };
        if t == Ty::Null || t == Ty::Void {
            return err(a.span, "cannot infer the element type of this array; add a type annotation");
        }
        let whole = array(t.clone());
        let cpp = self.cpp(&whole);
        let mut codes = vec![];
        let any_spread = items.iter().any(|i| i.1);
        for (v, spread, span) in items {
            if spread {
                if v.ty != t {
                    return self.mismatch(&array(v.ty), &whole, span);
                }
                codes.push(format!("o.append({});", v.code));
            } else {
                let c = self.coerce(v, &t, span)?;
                codes.push(if any_spread { format!("o.push({c});") } else { c });
            }
        }
        Ok(val(
            if any_spread { format!("[&] {{ {cpp} o; {} return o; }}()", codes.join(" ")) } else { format!("{cpp}{{{}}}", codes.join(", ")) },
            whole,
        ))
    }

    // ------------------------------------------------------------ objects

    pub fn object_literal(&mut self, o: &'a ObjectExpression<'a>, hint: Option<&Ty>) -> R<Val> {
        let mut parts = vec![];
        for p in &o.properties {
            parts.push(match p {
                ObjectPropertyKind::ObjectProperty(p) => Part::Expr(key_name(&p.key)?, &p.value),
                ObjectPropertyKind::SpreadProperty(s) => Part::Spread(&s.argument),
                ObjectPropertyKind::MethodProperty(m) => return err(m.span, "write methods as arrow functions"),
            });
        }
        match hint {
            Some(Ty::Obj(id)) => self.build_object(*id, parts, o.span),
            Some(t) if !matches!(t, Ty::Node | Ty::Void) => err(o.span, format!("an object cannot be used as {}", self.show(t))),
            _ => {
                let mut fields: Vec<Field> = vec![];
                let mut values = vec![];
                for p in parts {
                    match p {
                        Part::Expr(name, e) => {
                            let v = self.expr(e, None)?;
                            let v = self.concrete(v, None, e.span())?;
                            fields.retain(|f| f.name != name);
                            fields.push(Field { name: name.clone(), ty: v.ty.clone(), optional: false });
                            values.push(Part::Value(name, v, e.span()));
                        }
                        Part::Spread(e) => {
                            let v = self.expr(e, None)?;
                            let Ty::Obj(id) = v.ty.strip() else { return err(e.span(), format!("cannot spread {}", self.show(&v.ty))) };
                            for f in &self.objects[*id].fields {
                                fields.retain(|g| g.name != f.name);
                                fields.push(f.clone());
                            }
                            values.push(Part::Spread(e));
                        }
                        Part::Value(..) => unreachable!(),
                    }
                }
                let Ty::Obj(id) = self.anonymous(fields) else { unreachable!() };
                self.build_object(id, values, o.span)
            }
        }
    }

    pub fn build_object(&mut self, id: usize, parts: Vec<Part<'a>>, span: Span) -> R<Val> {
        let cpp = self.objects[id].cpp.clone();
        let label = self.objects[id].label.clone();
        let mut set: Vec<String> = vec![];
        let mut code = String::new();
        for p in parts {
            let (name, value, at) = match p {
                Part::Spread(e) => {
                    let v = self.expr(e, Some(&Ty::Obj(id)))?;
                    let Ty::Obj(from) = v.ty.strip().clone() else {
                        return err(e.span(), format!("cannot spread {}", self.show(&v.ty)));
                    };
                    let src = self.coerce(v, &Ty::Obj(from), e.span())?;
                    if from == id {
                        code += &format!("o = *{src}; ");
                        set.extend(self.objects[id].fields.iter().map(|f| f.name.clone()));
                        continue;
                    }
                    let tmp = self.fresh("s");
                    code += &format!("const auto {tmp} = {src}; ");
                    for f in self.objects[from].fields.clone() {
                        let Some(target) = self.objects[id].field(&f.name).cloned() else { continue };
                        let v = val(format!("{tmp}->{}", self.objects[from].member(&f.name)), f.ty.clone());
                        let c = self.coerce(v, &target.ty, e.span())?;
                        code += &format!("o.{} = {c}; ", self.objects[id].member(&f.name));
                        set.push(f.name);
                    }
                    continue;
                }
                Part::Expr(name, e) => {
                    let Some(f) = self.objects[id].field(&name).cloned() else {
                        if name == "useNativeDriver" && self.objects[id].builtin {
                            continue; // animations always run natively
                        }
                        return err(e.span(), format!("'{name}' does not exist in type {label}"));
                    };
                    let v = self.expr(e, Some(&f.ty))?;
                    (name, v, e.span())
                }
                Part::Value(name, v, at) => (name, v, at),
            };
            let Some(f) = self.objects[id].field(&name).cloned() else {
                return err(at, format!("'{name}' does not exist in type {label}"));
            };
            let c = self.coerce(value, &f.ty, at).map_err(|d| Diag { message: format!("'{name}': {}", d.message), ..d })?;
            code += &format!("o.{} = {c}; ", self.objects[id].member(&name));
            set.push(name);
        }
        let missing: Vec<String> = self.objects[id]
            .fields
            .iter()
            .filter(|f| !f.optional && f.ty != Ty::Node && !set.contains(&f.name))
            .map(|f| format!("'{}'", f.name))
            .collect();
        if !missing.is_empty() {
            return err(span, format!("missing {} required by {label}", missing.join(", ")));
        }
        Ok(val(format!("rng::make<{cpp}>([&]({cpp}& o) {{ {code}}})"), Ty::Obj(id)))
    }

    // ------------------------------------------------------------ operators

    fn logical(&mut self, l: &'a LogicalExpression<'a>, expected: Option<&Ty>) -> R<Val> {
        let a = self.expr(&l.left, expected)?;
        let b = self.expr(&l.right, expected)?;
        if a.ty == Ty::Bool && b.ty == Ty::Bool && l.operator != LogicalOperator::Coalesce {
            let op = if l.operator == LogicalOperator::And { "&&" } else { "||" };
            return Ok(val(format!("({} {op} {})", a.code, b.code), Ty::Bool));
        }
        match l.operator {
            LogicalOperator::And => {
                if a.ty.strip() == &Ty::Num && b.ty == Ty::Node {
                    return err(l.left.span(), "this renders the number 0 when it is zero; compare it instead, for example `n > 0 && ...`");
                }
                // The left side only survives when it is falsy, where it renders as nothing.
                let test = self.truthy(a, l.left.span())?;
                Ok(match &b.ty {
                    Ty::Bool => val(format!("({test} && {})", b.code), Ty::Bool),
                    Ty::Void => val(format!("({test} ? void({}) : void())", b.code), Ty::Void),
                    Ty::Null => val("std::nullopt", Ty::Null),
                    t @ (Ty::Node | Ty::Style) => val(format!("({test} ? {} : {}())", b.code, self.cpp(t)), t.clone()),
                    t => {
                        let o = opt(t.clone());
                        let c = self.cpp(&o);
                        val(format!("({test} ? {c}({}) : {c}())", b.code), o)
                    }
                })
            }
            LogicalOperator::Or | LogicalOperator::Coalesce => {
                let coalesce = l.operator == LogicalOperator::Coalesce;
                if a.ty == Ty::Null {
                    return Ok(b);
                }
                if coalesce && !matches!(a.ty, Ty::Opt(_)) {
                    return Ok(a); // can never be null
                }
                let left = a.ty.strip().clone();
                let Some(t) = unify(&left, &b.ty) else {
                    let (x, y) = (self.show(&left), self.show(&b.ty));
                    return err(l.span, format!("the two sides have different types, {x} and {y}"));
                };
                if !coalesce {
                    self.truthy(val("", left), l.left.span())?; // only checks the type
                }
                let c = self.cpp(&t);
                let b = self.coerce(b, &t, l.right.span())?;
                let f = if coalesce { "coalesce" } else { "orElse" };
                Ok(val(format!("rng::{f}<{c}>({}, [&] {{ return {b}; }})", a.code), t))
            }
        }
    }

    pub fn equals(&mut self, a: Val, b: Val, span: Span) -> R<String> {
        let null = |v: &Val| match v.ty {
            Ty::Opt(_) => format!("!({}).has_value()", v.code),
            Ty::Node | Ty::Style => format!("!{}", v.code),
            Ty::Null => "true".into(),
            _ => "false".into(),
        };
        if b.ty == Ty::Null {
            return Ok(format!("({})", null(&a)));
        }
        if a.ty == Ty::Null {
            return Ok(format!("({})", null(&b)));
        }
        if a.ty.strip() != b.ty.strip() {
            let (x, y) = (self.show(&a.ty), self.show(&b.ty));
            return err(span, format!("{x} and {y} are never equal"));
        }
        if matches!(a.ty.strip(), Ty::Style | Ty::Anim | Ty::Tuple(_) | Ty::Sheet(_) | Ty::Void) {
            return err(span, format!("{} cannot be compared", self.show(&a.ty)));
        }
        Ok(format!("({} == {})", a.code, b.code))
    }

    fn binary(&mut self, b: &'a BinaryExpression<'a>) -> R<Val> {
        use BinaryOperator::*;
        match b.operator {
            StrictEquality | Equality | StrictInequality | Inequality => {
                let (x, y) = (self.expr(&b.left, None)?, self.expr(&b.right, None)?);
                let eq = self.equals(x, y, b.span)?;
                let negate = matches!(b.operator, StrictInequality | Inequality);
                Ok(val(if negate { format!("(!{eq})") } else { eq }, Ty::Bool))
            }
            Addition => {
                let (x, y) = (self.expr(&b.left, None)?, self.expr(&b.right, None)?);
                self.add(x, y, b)
            }
            LessThan | LessEqualThan | GreaterThan | GreaterEqualThan => {
                let (x, y) = (self.expr(&b.left, None)?, self.expr(&b.right, None)?);
                let t = if x.ty.strip() == &Ty::Str && y.ty.strip() == &Ty::Str { Ty::Str } else { Ty::Num };
                let (x, y) = (self.coerce(x, &t, b.left.span())?, self.coerce(y, &t, b.right.span())?);
                Ok(val(format!("({x} {} {y})", b.operator.as_str()), Ty::Bool))
            }
            Subtraction | Multiplication | Division => {
                Ok(val(format!("({} {} {})", self.num(&b.left)?, b.operator.as_str(), self.num(&b.right)?), Ty::Num))
            }
            Remainder => Ok(val(format!("std::fmod({}, {})", self.num(&b.left)?, self.num(&b.right)?), Ty::Num)),
            Exponential => Ok(val(format!("std::pow({}, {})", self.num(&b.left)?, self.num(&b.right)?), Ty::Num)),
            BitwiseOR | BitwiseAnd | BitwiseXOR | ShiftLeft | ShiftRight | ShiftRightZeroFill => {
                let f = match b.operator {
                    BitwiseOR => "bitOr",
                    BitwiseAnd => "bitAnd",
                    BitwiseXOR => "bitXor",
                    ShiftLeft => "shiftLeft",
                    ShiftRight => "shiftRight",
                    _ => "shiftRightZero",
                };
                Ok(val(format!("rng::{f}({}, {})", self.num(&b.left)?, self.num(&b.right)?), Ty::Num))
            }
            In | Instanceof => err(b.span, format!("the operator `{}` is not supported", b.operator.as_str())),
        }
    }

    fn add(&mut self, x: Val, y: Val, b: &'a BinaryExpression<'a>) -> R<Val> {
        if x.ty.strip() == &Ty::Str || y.ty.strip() == &Ty::Str {
            let (x, y) = (self.stringify(x, b.left.span())?, self.stringify(y, b.right.span())?);
            return Ok(val(format!("rng::str({x}, {y})"), Ty::Str));
        }
        let (x, y) = (self.coerce(x, &Ty::Num, b.left.span())?, self.coerce(y, &Ty::Num, b.right.span())?);
        Ok(val(format!("({x} + {y})"), Ty::Num))
    }

    fn target(&mut self, t: &'a SimpleAssignmentTarget<'a>) -> R<Target> {
        match t {
            SimpleAssignmentTarget::AssignmentTargetIdentifier(i) => {
                let name = i.name.as_str();
                if let Some(l) = self.lookup(name) {
                    if !l.mutable {
                        return err(i.span, format!("'{name}' is a constant"));
                    }
                    return Ok(Target::Place(val(l.code.clone(), l.ty.clone())));
                }
                match self.global(name) {
                    Some(Global::Var(v)) if self.var_mutable(v) => Ok(Target::Place(val(self.var_name(v), self.var_ty(v)?))),
                    Some(_) => err(i.span, format!("'{name}' is a constant")),
                    None => err(i.span, format!("'{name}' is not defined")),
                }
            }
            SimpleAssignmentTarget::StaticMemberExpression(m) => {
                let o = self.expr(&m.object, None)?;
                if !matches!(o.ty.strip(), Ty::Obj(_) | Ty::RefObj(_)) {
                    return err(m.span, format!("cannot assign to a property of {}", self.show(&o.ty)));
                }
                Ok(Target::Place(self.member(o, &m.property.name, m.property.span)?))
            }
            SimpleAssignmentTarget::ComputedMemberExpression(m) => {
                let o = self.expr(&m.object, None)?;
                let Ty::Array(t) = o.ty.strip().clone() else {
                    return err(m.span, format!("cannot assign to an element of {}", self.show(&o.ty)));
                };
                let list = self.coerce(o, &Ty::Array(t.clone()), m.object.span())?;
                Ok(Target::Element { list, index: self.num(&m.expression)?, ty: (*t).clone() })
            }
            other => err(other.span(), "this cannot be assigned to"),
        }
    }

    fn assignment(&mut self, a: &'a AssignmentExpression<'a>) -> R<Val> {
        let Some(simple) = a.left.as_simple_assignment_target() else {
            return err(a.left.span(), "destructuring assignment is not supported");
        };
        let target = self.target(simple)?;
        let op = a.operator.as_str().trim_end_matches('=');
        let (current, ty) = match &target {
            Target::Place(p) => (p.clone(), p.ty.clone()),
            Target::Element { list, index, ty } => (val(format!("{list}.at({index})"), opt(ty.clone())), ty.clone()),
        };
        let value = if op.is_empty() {
            self.coerced(&a.right, &ty)?
        } else {
            let r = self.expr(&a.right, None)?;
            match op {
                "+" if ty.strip() == &Ty::Str => format!("rng::str({}, {})", current.code, self.stringify(r, a.right.span())?),
                "+" | "-" | "*" | "/" => {
                    let l = self.coerce(current, &Ty::Num, a.left.span())?;
                    format!("({l} {op} {})", self.coerce(r, &Ty::Num, a.right.span())?)
                }
                _ => return err(a.span, format!("the operator `{}` is not supported", a.operator.as_str())),
            }
        };
        Ok(match target {
            Target::Place(p) => val(format!("({} = {value})", p.code), ty),
            Target::Element { list, index, .. } => val(format!("{list}.set({index}, {value})"), Ty::Void),
        })
    }

    // ------------------------------------------------------------ members

    /// Lowers `object` and applies `f` to it, short-circuiting for `?.`.
    fn access(
        &mut self,
        object: &'a Expression<'a>,
        optional: bool,
        in_chain: bool,
        f: impl FnOnce(&mut Self, Val) -> R<Val>,
    ) -> R<Val> {
        let v = match object {
            Expression::StaticMemberExpression(m) if in_chain => self.static_member(m, true)?,
            Expression::ComputedMemberExpression(m) if in_chain => self.computed_member(m, true)?,
            Expression::CallExpression(c) if in_chain => self.call(c, None, true)?,
            e => self.expr(e, None)?,
        };
        match &v.ty {
            Ty::Opt(t) if optional || (in_chain && has_optional_link(object)) => {
                let tmp = self.fresh("v");
                let inner = f(self, val(tmp.clone(), (**t).clone()))?;
                let t = if inner.ty == Ty::Void { Ty::Void } else { opt(inner.ty) };
                Ok(val(format!("rng::chain({}, [&](const auto& {tmp}) {{ return {}; }})", v.code, inner.code), t))
            }
            _ => f(self, v),
        }
    }

    fn unwrapped(&self, v: Val) -> Val {
        match &v.ty {
            Ty::Opt(t) => val(format!("rng::unwrap({})", v.code), (**t).clone()),
            _ => v,
        }
    }

    pub fn member(&mut self, v: Val, name: &str, span: Span) -> R<Val> {
        let v = self.unwrapped(v);
        match (&v.ty, name) {
            (Ty::Str | Ty::Array(_), "length") => Ok(val(format!("{}.length()", v.code), Ty::Num)),
            (Ty::RefObj(t), "current") => Ok(val(format!("{}->current", v.code), (**t).clone())),
            (Ty::Sheet(s), _) => match self.sheets[*s].iter().find(|(n, _)| n == name) {
                Some((_, code)) => Ok(val(code.clone(), Ty::Style)),
                None => err(span, format!("this StyleSheet has no style named '{name}'")),
            },
            (Ty::Obj(o), _) => match self.objects[*o].field(name) {
                Some(f) => Ok(val(format!("{}->{}", v.code, self.objects[*o].member(name)), f.ty.clone())),
                None => err(span, format!("'{name}' does not exist in type {}", self.objects[*o].label)),
            },
            (t, _) => err(span, format!("'{name}' does not exist on {}, or is not supported", self.show(t))),
        }
    }

    /// The canonical name of a built-in: `Math.max`, `useState` (also for
    /// `React.useState`), `Animated.timing`. None for anything the author defined.
    pub fn path(&self, e: &Expression<'a>) -> Option<String> {
        match e {
            Expression::Identifier(i) => {
                let name = i.name.as_str();
                if self.lookup(name).is_some() {
                    return None;
                }
                match self.global(name) {
                    Some(Global::Builtin(b)) => Some(b),
                    Some(_) => None,
                    None => Some(name.to_string()),
                }
            }
            Expression::StaticMemberExpression(m) => {
                let Expression::Identifier(_) = &m.object else { return None };
                let base = self.path(&m.object)?;
                Some(if base == "React" { m.property.name.to_string() } else { format!("{base}.{}", m.property.name) })
            }
            _ => None,
        }
    }

    fn static_member(&mut self, m: &'a StaticMemberExpression<'a>, in_chain: bool) -> R<Val> {
        if let Expression::Identifier(i) = &m.object {
            if self.lookup(&i.name).is_none() && !matches!(self.global(&i.name), Some(Global::Func(_) | Global::Var(_) | Global::Asset(_))) {
                let path = format!("{}.{}", self.path(&m.object).unwrap_or_default(), m.property.name);
                return match path.as_str() {
                    "Math.PI" => Ok(val("M_PI", Ty::Num)),
                    "Math.E" => Ok(val("M_E", Ty::Num)),
                    "Math.SQRT2" => Ok(val("M_SQRT2", Ty::Num)),
                    "Platform.OS" => Ok(val("rng::platformOS()", Ty::Str)),
                    "StyleSheet.absoluteFill" | "StyleSheet.absoluteFillObject" => Ok(val(self.absolute_fill(), Ty::Style)),
                    "Easing.linear" | "Easing.ease" | "Easing.quad" | "Easing.cubic" => {
                        Ok(val(format!("rng::EasingFn(rng::easing::{})", m.property.name), func(vec![Ty::Num], Ty::Num)))
                    }
                    _ => err(m.span, format!("'{path}' is not supported")),
                };
            }
        }
        self.access(&m.object, m.optional, in_chain, |c, v| c.member(v, &m.property.name, m.property.span))
    }

    fn computed_member(&mut self, m: &'a ComputedMemberExpression<'a>, in_chain: bool) -> R<Val> {
        self.access(&m.object, m.optional, in_chain, |c, v| {
            let v = c.unwrapped(v);
            match &v.ty {
                Ty::Tuple(ts) => {
                    let Expression::NumericLiteral(n) = &m.expression else { return err(m.span, "index a tuple with a literal number") };
                    match ts.get(n.value as usize) {
                        Some(t) => Ok(val(format!("std::get<{}>({})", n.value as usize, v.code), t.clone())),
                        None => err(m.span, format!("this tuple only has {} elements", ts.len())),
                    }
                }
                Ty::Array(t) => Ok(val(format!("{}.at({})", v.code, c.num(&m.expression)?), opt((**t).clone()))),
                Ty::Str => Ok(val(format!("{}.at({})", v.code, c.num(&m.expression)?), opt(Ty::Str))),
                t => err(m.span, format!("{} cannot be indexed", c.show(t))),
            }
        })
    }

    // ------------------------------------------------------------ calls

    fn call(&mut self, c: &'a CallExpression<'a>, expected: Option<&Ty>, in_chain: bool) -> R<Val> {
        if let Some(path) = self.path(&c.callee) {
            let name = path.rsplit('.').next().unwrap();
            if name.strip_prefix("use").is_some_and(|r| r.starts_with(|c: char| c.is_ascii_uppercase())) {
                if !self.in_scope() {
                    return err(c.span, "hooks can only be called inside a component");
                }
                if self.conditional() {
                    return err(c.span, format!("{name} must be called at the top level of a component, not in a condition, loop or callback"));
                }
            }
            if let Some(v) = self.builtin_call(&path, c, expected)? {
                return Ok(v);
            }
        }
        if let Expression::StaticMemberExpression(m) = &c.callee {
            return self.access(&m.object, m.optional, in_chain, |s, v| {
                let v = s.unwrapped(v);
                if let Ty::Obj(_) = v.ty {
                    let f = s.member(v, &m.property.name, m.property.span)?;
                    return s.optional_call(f, c, c.optional);
                }
                s.method(v, &m.property.name, c, expected)
            });
        }
        if let Expression::Identifier(i) = &c.callee {
            if self.lookup(&i.name).is_none() {
                if let Some(Global::Func(f)) = self.global(&i.name) {
                    let sig = self.func_sig(f)?;
                    if is_component_name(&i.name) {
                        return err(c.span, format!("render '{}' as <{} /> instead of calling it", i.name, i.name));
                    }
                    let args = self.arguments(&sig.params, c)?;
                    return Ok(val(format!("{}({args})", self.func_name(f)), sig.ret.clone()));
                }
            }
        }
        let f = self.expr(&c.callee, None)?;
        self.optional_call(f, c, c.optional)
    }

    fn optional_call(&mut self, f: Val, c: &'a CallExpression<'a>, optional: bool) -> R<Val> {
        if let (Ty::Opt(t), true) = (&f.ty, optional) {
            let tmp = self.fresh("v");
            let inner = self.call_value(val(tmp.clone(), (**t).clone()), c)?;
            let t = if inner.ty == Ty::Void { Ty::Void } else { opt(inner.ty) };
            return Ok(val(format!("rng::chain({}, [&](const auto& {tmp}) {{ return {}; }})", f.code, inner.code), t));
        }
        let f = self.unwrapped(f);
        self.call_value(f, c)
    }

    fn call_value(&mut self, f: Val, c: &'a CallExpression<'a>) -> R<Val> {
        match &f.ty {
            Ty::Setter(t) => {
                let args = args_exact(c, 1, 1)?;
                if let Some(s) = inline_function(args[0])? {
                    let (code, _) = self.closure(s, Some(&[(**t).clone()]), Some((**t).clone()), Closure::Sync)?;
                    return Ok(val(format!("{}.update({code})", f.code), Ty::Void));
                }
                Ok(val(format!("{}({})", f.code, self.coerced(args[0], t)?), Ty::Void))
            }
            Ty::Fn(s) => {
                let args = self.arguments(&s.params, c)?;
                Ok(val(format!("{}({args})", f.code), s.ret.clone()))
            }
            t => err(c.span, format!("{} cannot be called", self.show(t))),
        }
    }

    fn arguments(&mut self, params: &[Ty], c: &'a CallExpression<'a>) -> R<String> {
        let required = params.iter().rposition(|t| !matches!(t, Ty::Opt(_))).map_or(0, |i| i + 1);
        let args = args_exact(c, required, params.len())?;
        let mut out = vec![];
        for (i, t) in params.iter().enumerate() {
            out.push(match args.get(i) {
                Some(e) => self.coerced(e, t)?,
                None => "std::nullopt".into(),
            });
        }
        Ok(out.join(", "))
    }

    /// A callback that is called synchronously by an array method.
    fn callback(&mut self, e: &'a Expression<'a>, params: &[Ty], ret: Option<Ty>) -> R<(String, Ty)> {
        if let Some(s) = inline_function(e)? {
            let (code, t) = self.closure(s, Some(params), ret, Closure::Sync)?;
            return Ok((code, t.ret));
        }
        let v = self.expr(e, None)?;
        let Ty::Fn(f) = v.ty.clone() else { return err(e.span(), "expected a function") };
        let t = func(params.to_vec(), ret.unwrap_or(f.ret.clone()));
        let Ty::Fn(target) = &t else { unreachable!() };
        Ok((self.coerce(v, &t, e.span())?, target.ret.clone()))
    }

    fn method(&mut self, v: Val, name: &str, c: &'a CallExpression<'a>, expected: Option<&Ty>) -> R<Val> {
        let o = v.code;
        match &v.ty {
            Ty::Array(t) => {
                let (t, own) = ((**t).clone(), v.ty.clone());
                let item = [t.clone(), Ty::Num];
                match name {
                    "map" => {
                        let ret = match expected.map(Ty::strip) {
                            Some(Ty::Array(u)) => Some((**u).clone()),
                            _ => None,
                        };
                        let (f, r) = self.callback(args_exact(c, 1, 1)?[0], &item, ret)?;
                        if r == Ty::Void || r == Ty::Null {
                            return err(c.span, "the callback of map must return a value");
                        }
                        Ok(val(format!("{o}.map<{}>({f})", self.cpp(&r)), array(r)))
                    }
                    "filter" | "some" | "every" | "find" | "findIndex" => {
                        let a = args_exact(c, 1, 1)?[0];
                        let (f, r) = self.callback(a, &item, None)?;
                        let f = if r == Ty::Bool {
                            f
                        } else {
                            let test = self.truthy(val("r", r), a.span())?;
                            format!("[&](const auto& x, const auto& i) {{ const auto r = {f}(x, i); return {test}; }}")
                        };
                        let r = match name {
                            "filter" => own,
                            "find" => opt(t),
                            "findIndex" => Ty::Num,
                            _ => Ty::Bool,
                        };
                        Ok(val(format!("{o}.{name}({f})"), r))
                    }
                    "forEach" => {
                        let (f, _) = self.callback(args_exact(c, 1, 1)?[0], &item, Some(Ty::Void))?;
                        Ok(val(format!("{o}.forEach({f})"), Ty::Void))
                    }
                    "reduce" => {
                        let a = args_exact(c, 2, 2)?;
                        let hint = match &c.type_arguments {
                            Some(p) => Some(self.ty(&p.params[0])?),
                            None => expected.cloned(),
                        };
                        let init = self.expr(a[1], hint.as_ref())?;
                        let init = self.concrete(init, hint.as_ref(), a[1].span())?;
                        let u = init.ty.clone();
                        let (f, _) = self.callback(a[0], &[u.clone(), t, Ty::Num], Some(u.clone()))?;
                        Ok(val(format!("{o}.reduce<{}>({f}, {})", self.cpp(&u), init.code), u))
                    }
                    "sort" => {
                        let a = args_exact(c, 0, 1)?;
                        let f = match a.first() {
                            Some(e) => self.callback(e, &[t.clone(), t], Some(Ty::Num))?.0,
                            None if t == Ty::Str => "[](const auto& a, const auto& b) { return a < b ? -1 : b < a ? 1 : 0; }".into(),
                            None => return err(c.span, "pass a comparison function; the default order compares elements as strings"),
                        };
                        Ok(val(format!("{o}.sort({f})"), own))
                    }
                    "includes" | "indexOf" => {
                        let x = self.coerced(args_exact(c, 1, 1)?[0], &t)?;
                        Ok(val(format!("{o}.{name}({x})"), if name == "includes" { Ty::Bool } else { Ty::Num }))
                    }
                    "push" => {
                        let x = self.coerced(args_exact(c, 1, 1)?[0], &t)?;
                        Ok(val(format!("{o}.push({x})"), Ty::Num))
                    }
                    "pop" => {
                        args_exact(c, 0, 0)?;
                        Ok(val(format!("{o}.pop()"), opt(t)))
                    }
                    "concat" => {
                        let x = self.coerced(args_exact(c, 1, 1)?[0], &own)?;
                        Ok(val(format!("{o}.concat({x})"), own))
                    }
                    "slice" => {
                        let a = self.numbers(c, 0, 2)?;
                        Ok(val(format!("{o}.slice({a})"), own))
                    }
                    "at" => {
                        let i = self.numbers(c, 1, 1)?;
                        Ok(val(format!("rng::atFromEnd({o}, {i})"), opt(t)))
                    }
                    "reverse" => {
                        args_exact(c, 0, 0)?;
                        Ok(val(format!("{o}.reverse()"), own))
                    }
                    "join" => {
                        if !matches!(t, Ty::Str | Ty::Num) {
                            return err(c.span, format!("cannot join {}", self.show(&own)));
                        }
                        let a = self.strings(c, 0, 1)?;
                        Ok(val(format!("{o}.join({a})"), Ty::Str))
                    }
                    _ => err(c.span, format!("the array method '{name}' is not supported")),
                }
            }
            Ty::Str => match name {
                "toUpperCase" | "toLowerCase" | "trim" | "toString" => {
                    args_exact(c, 0, 0)?;
                    Ok(val(if name == "toString" { o } else { format!("{o}.{name}()") }, Ty::Str))
                }
                "includes" | "startsWith" | "endsWith" => Ok(val(format!("{o}.{name}({})", self.strings(c, 1, 1)?), Ty::Bool)),
                "indexOf" => Ok(val(format!("{o}.indexOf({})", self.strings(c, 1, 1)?), Ty::Num)),
                "slice" => Ok(val(format!("{o}.slice({})", self.numbers(c, 1, 2)?), Ty::Str)),
                "charAt" | "repeat" => Ok(val(format!("{o}.{name}({})", self.numbers(c, 1, 1)?), Ty::Str)),
                "replace" | "replaceAll" => Ok(val(format!("{o}.{name}({})", self.strings(c, 2, 2)?), Ty::Str)),
                "split" => Ok(val(format!("{o}.split({})", self.strings(c, 1, 1)?), array(Ty::Str))),
                "padStart" | "padEnd" => {
                    let a = args_exact(c, 1, 2)?;
                    let n = self.num(a[0])?;
                    let fill = match a.get(1) {
                        Some(e) => self.coerced(e, &Ty::Str)?,
                        None => "\" \"".into(),
                    };
                    Ok(val(format!("{o}.{name}({n}, {fill})"), Ty::Str))
                }
                _ => err(c.span, format!("the string method '{name}' is not supported")),
            },
            Ty::Num => match name {
                "toFixed" => {
                    let d = self.numbers(c, 0, 1)?;
                    Ok(val(format!("rng::toFixed({o}, {})", if d.is_empty() { "0.0" } else { &d }), Ty::Str))
                }
                "toString" => {
                    args_exact(c, 0, 0)?;
                    Ok(val(format!("rng::str({o})"), Ty::Str))
                }
                _ => err(c.span, format!("the number method '{name}' is not supported")),
            },
            Ty::Bool if name == "toString" => Ok(val(format!("rng::str({o})"), Ty::Str)),
            Ty::Anim => match name {
                "start" => {
                    let a = args_exact(c, 0, 1)?;
                    let done = match a.first() {
                        Some(e) => self.coerced(e, &func(vec![Ty::Obj(END_RESULT)], Ty::Void))?,
                        None => String::new(),
                    };
                    Ok(val(format!("{o}.start({done})"), Ty::Void))
                }
                "stop" => Ok(val(format!("{o}.stop()"), Ty::Void)),
                _ => err(c.span, format!("the animation method '{name}' is not supported")),
            },
            Ty::AnimVal | Ty::AnimNode => match name {
                "setValue" if v.ty == Ty::AnimVal => Ok(val(format!("{o}.setValue({})", self.numbers(c, 1, 1)?), Ty::Void)),
                "stopAnimation" if v.ty == Ty::AnimVal => Ok(val(format!("{o}.setValue({o}.value())"), Ty::Void)),
                "interpolate" => self.interpolate(&o, args_exact(c, 1, 1)?[0]),
                _ => err(c.span, format!("the method '{name}' is not supported on animated values")),
            },
            t => err(c.span, format!("'{name}' does not exist on {}", self.show(t))),
        }
    }

    fn numbers(&mut self, c: &'a CallExpression<'a>, min: usize, max: usize) -> R<String> {
        self.uniform(c, min, max, &Ty::Num)
    }
    fn strings(&mut self, c: &'a CallExpression<'a>, min: usize, max: usize) -> R<String> {
        self.uniform(c, min, max, &Ty::Str)
    }
    fn uniform(&mut self, c: &'a CallExpression<'a>, min: usize, max: usize, t: &Ty) -> R<String> {
        let mut out = vec![];
        for e in args_exact(c, min, max)? {
            out.push(self.coerced(e, t)?);
        }
        Ok(out.join(", "))
    }

    fn interpolate(&mut self, o: &str, e: &'a Expression<'a>) -> R<Val> {
        let Expression::ObjectExpression(cfg) = e else { return err(e.span(), "pass the interpolation as an object literal") };
        let (mut input, mut output, mut clamp) = (None, None, false);
        for p in &cfg.properties {
            let ObjectPropertyKind::ObjectProperty(p) = p else { return err(p.span(), "spread is not supported here") };
            let name = key_name(&p.key)?;
            match name.as_str() {
                "inputRange" => input = Some(self.coerced(&p.value, &array(Ty::Num))?),
                "outputRange" => {
                    // Angles are allowed and become degrees.
                    if let Expression::ArrayExpression(a) = &p.value {
                        let angles: Option<Vec<f64>> = a
                            .elements
                            .iter()
                            .map(|x| match x.as_expression() {
                                Some(Expression::StringLiteral(s)) => crate::style::angle(s.value.as_str()?),
                                _ => None,
                            })
                            .collect();
                        if let Some(d) = angles.filter(|d| !d.is_empty()) {
                            output = Some(format!("rng::Array<double>{{{}}}", d.into_iter().map(number).collect::<Vec<_>>().join(", ")));
                            continue;
                        }
                    }
                    output = Some(self.coerced(&p.value, &array(Ty::Num))?);
                }
                "extrapolate" => match &p.value {
                    Expression::StringLiteral(s) if s.value == "clamp" => clamp = true,
                    Expression::StringLiteral(s) if s.value == "extend" => {}
                    v => return err(v.span(), "only 'clamp' and 'extend' are supported"),
                },
                _ => return err(p.span, format!("'{name}' is not supported in interpolate")),
            }
        }
        match (input, output) {
            (Some(i), Some(u)) => Ok(val(format!("{o}.interpolate({i}, {u}, {clamp})"), Ty::AnimNode)),
            _ => err(e.span(), "interpolate needs inputRange and outputRange"),
        }
    }

    fn to_number(&mut self, v: Val, span: Span) -> R<Val> {
        let v = self.unwrapped(v);
        match v.ty {
            Ty::Num => Ok(v),
            Ty::Str => Ok(val(format!("rng::parseNumber({})", v.code), Ty::Num)),
            Ty::Bool => Ok(val(format!("({} ? 1.0 : 0.0)", v.code), Ty::Num)),
            _ => err(span, format!("{} cannot be converted to a number", self.show(&v.ty))),
        }
    }

    /// `[a, b]` after a hook callback. None: no list, run on every render.
    fn deps(&mut self, e: Option<&&'a Expression<'a>>) -> R<Option<String>> {
        let Some(e) = e else { return Ok(None) };
        let Expression::ArrayExpression(a) = strip_parens(e) else { return err(e.span(), "write the dependencies as an array literal") };
        let mut out = vec![];
        for x in &a.elements {
            let Some(x) = x.as_expression() else { return err(x.span(), "spread is not supported in a dependency list") };
            let v = self.expr(x, None)?;
            if matches!(v.ty, Ty::Null | Ty::Void | Ty::Anim | Ty::Sheet(_)) {
                return err(x.span(), format!("{} cannot be a dependency", self.show(&v.ty)));
            }
            out.push(v.code);
        }
        Ok(Some(format!("std::make_tuple({})", out.join(", "))))
    }

    fn builtin_call(&mut self, path: &str, c: &'a CallExpression<'a>, expected: Option<&Ty>) -> R<Option<Val>> {
        let generic = match &c.type_arguments {
            Some(p) => match p.params.first() {
                Some(t) if path != "useReducer" => Some(self.ty(t)?),
                _ => None,
            },
            None => None,
        };
        let v = match path {
            "useState" => {
                let a = args_exact(c, 0, 1)?;
                let init = match a.first() {
                    None => match &generic {
                        Some(t) => val("std::nullopt", opt(t.clone())),
                        None => return err(c.span, "useState needs an initial value or a type argument"),
                    },
                    Some(e) => match inline_function(e)? {
                        Some(s) => {
                            let (code, t) = self.closure(s, Some(&[]), generic.clone(), Closure::Sync)?;
                            val(format!("{code}()"), t.ret)
                        }
                        None => {
                            let x = self.expr(e, generic.as_ref())?;
                            self.concrete(x, generic.as_ref(), e.span())?
                        }
                    },
                };
                let t = init.ty;
                val(
                    format!("rng::useState<{0}>([&]() -> {0} {{ return {1}; }})", self.cpp(&t), init.code),
                    Ty::Tuple(Rc::new(vec![t.clone(), Ty::Setter(Rc::new(t))])),
                )
            }
            "useReducer" => {
                let a = args_exact(c, 2, 2)?;
                let f = self.expr(a[0], None)?;
                let Ty::Fn(sig) = f.ty.clone() else { return err(a[0].span(), "expected a reducer function") };
                let [s, action] = &sig.params[..] else { return err(a[0].span(), "a reducer takes a state and an action") };
                if sig.ret != *s {
                    return err(a[0].span(), "a reducer must return the same type as its state; add a return type annotation");
                }
                let init = self.coerced(a[1], s)?;
                val(
                    format!("rng::useReducer<{0}, {1}>({2}, [&]() -> {0} {{ return {init}; }})", self.cpp(s), self.cpp(action), f.code),
                    Ty::Tuple(Rc::new(vec![s.clone(), func(vec![action.clone()], Ty::Void)])),
                )
            }
            "useEffect" | "useLayoutEffect" => {
                let a = args_exact(c, 1, 2)?;
                let Some(s) = inline_function(a[0])? else { return err(a[0].span(), "write the effect as an inline function") };
                let (code, _) = self.closure(s, Some(&[]), None, Closure::Effect)?;
                match self.deps(a.get(1))? {
                    Some(d) => val(format!("rng::useEffect({code}, {d})"), Ty::Void),
                    None => val(format!("rng::useEffect({code})"), Ty::Void),
                }
            }
            "useMemo" => {
                let a = args_exact(c, 2, 2)?;
                let Some(s) = inline_function(a[0])? else { return err(a[0].span(), "write the computation as an inline function") };
                let (code, t) = self.closure(s, Some(&[]), generic, Closure::Sync)?;
                if matches!(t.ret, Ty::Void | Ty::Null) {
                    return err(a[0].span(), "useMemo must return a value");
                }
                let d = self.deps(a.get(1))?.unwrap();
                val(format!("rng::useMemo<{}>({code}, {d})", self.cpp(&t.ret)), t.ret)
            }
            "useCallback" => {
                let a = args_exact(c, 2, 2)?;
                let f = self.expr(a[0], generic.as_ref().or(expected))?;
                let d = self.deps(a.get(1))?.unwrap();
                val(format!("rng::useMemo<{}>([&] {{ return {}; }}, {d})", self.cpp(&f.ty), f.code), f.ty)
            }
            "useRef" => {
                let a = args_exact(c, 0, 1)?;
                let x = match a.first() {
                    Some(e) => self.expr(e, generic.as_ref())?,
                    None => val("std::nullopt", Ty::Null),
                };
                let x = match &generic {
                    // useRef<T>(null) and useRef<T>() hold T | null.
                    Some(t) if x.ty == Ty::Null => val("std::nullopt", opt(t.clone())),
                    g => self.concrete(x, g.as_ref(), c.span)?,
                };
                let t = self.cpp(&x.ty);
                val(format!("rng::useRef<{t}>([&]() -> {t} {{ return {}; }})", x.code), Ty::RefObj(Rc::new(x.ty)))
            }
            "useAnimatedValue" => val(format!("rng::useAnimatedValue({})", self.numbers(c, 1, 1)?), Ty::AnimVal),
            "useWindowDimensions" => val("rng::useWindowDimensions()", Ty::Obj(WINDOW)),
            "useSafeAreaInsets" => val("rng::useSafeAreaInsets()", Ty::Obj(INSETS)),
            "setTimeout" | "setInterval" => {
                let a = args_exact(c, if path == "setTimeout" { 1 } else { 2 }, 2)?;
                let f = self.coerced(a[0], &func(vec![], Ty::Void))?;
                let ms = match a.get(1) {
                    Some(e) => self.num(e)?,
                    None => "0.0".into(),
                };
                val(format!("rng::{path}({f}, {ms})"), Ty::Num)
            }
            "clearTimeout" | "clearInterval" => {
                val(format!("rng::clearTimer({})", self.coerced(args_exact(c, 1, 1)?[0], &opt(Ty::Num))?), Ty::Void)
            }
            "require" => match args_exact(c, 1, 1)?[0] {
                Expression::StringLiteral(s) => self.require(s.value.as_str().unwrap_or(""), s.span)?,
                e => return err(e.span(), "require() needs a literal path"),
            },
            "String" => {
                let e = args_exact(c, 1, 1)?[0];
                let v = self.expr(e, None)?;
                val(format!("rng::str({})", self.stringify(v, e.span())?), Ty::Str)
            }
            "Number" => {
                let v = self.expr(args_exact(c, 1, 1)?[0], None)?;
                self.to_number(v, c.span)?
            }
            "Boolean" => val(self.cond(args_exact(c, 1, 1)?[0])?, Ty::Bool),
            "parseInt" => {
                let a = args_exact(c, 1, 2)?;
                if a.get(1).is_some_and(|r| !matches!(r, Expression::NumericLiteral(n) if n.value == 10.0)) {
                    return err(c.span, "parseInt only supports base 10");
                }
                val(format!("rng::parseIntPrefix({})", self.coerced(a[0], &Ty::Str)?), Ty::Num)
            }
            "parseFloat" => val(format!("rng::parseFloatPrefix({})", self.strings(c, 1, 1)?), Ty::Num),
            "isNaN" | "Number.isNaN" => val(format!("std::isnan({})", self.numbers(c, 1, 1)?), Ty::Bool),
            "Number.isFinite" | "isFinite" => val(format!("std::isfinite({})", self.numbers(c, 1, 1)?), Ty::Bool),
            "Date.now" => val("rng::dateNow()", Ty::Num),
            "console.log" | "console.warn" | "console.error" | "console.info" => {
                let mut parts = vec![];
                for e in args_exact(c, 0, 32)? {
                    let v = self.expr(e, None)?;
                    if !parts.is_empty() {
                        parts.push("\" \"".to_string());
                    }
                    parts.push(self.stringify(v, e.span())?);
                }
                val(format!("rng::log(rng::str({}).utf8())", parts.join(", ")), Ty::Void)
            }
            "Math.max" | "Math.min" => val(format!("rng::math::{}({})", &path[5..], self.numbers(c, 1, 16)?), Ty::Num),
            "Math.round" | "Math.sign" => val(format!("rng::math::{}({})", &path[5..], self.numbers(c, 1, 1)?), Ty::Num),
            "Math.random" => val("rng::math::random()", Ty::Num),
            "Math.abs" => val(format!("std::fabs({})", self.numbers(c, 1, 1)?), Ty::Num),
            "Math.floor" | "Math.ceil" | "Math.trunc" | "Math.sqrt" | "Math.sin" | "Math.cos" | "Math.tan" | "Math.asin"
            | "Math.acos" | "Math.atan" | "Math.exp" | "Math.log" | "Math.log2" | "Math.log10" | "Math.cbrt" => {
                val(format!("std::{}({})", &path[5..], self.numbers(c, 1, 1)?), Ty::Num)
            }
            "Math.pow" | "Math.atan2" | "Math.hypot" => val(format!("std::{}({})", &path[5..], self.numbers(c, 2, 2)?), Ty::Num),
            "Array.from" => {
                let a = args_exact(c, 1, 2)?;
                if let (Expression::ObjectExpression(o), Some(f)) = (a[0], a.get(1)) {
                    if let [ObjectPropertyKind::ObjectProperty(p)] = &o.properties[..] {
                        if key_name(&p.key)? == "length" {
                            let n = self.num(&p.value)?;
                            // The first callback parameter is always undefined.
                            let (f, t) = self.callback(f, &[opt(Ty::Num), Ty::Num], None)?;
                            return Ok(Some(val(
                                format!("rng::range<{}>({n}, [&](double i) {{ return {f}(std::nullopt, i); }})", self.cpp(&t)),
                                array(t),
                            )));
                        }
                    }
                }
                return err(c.span, "Array.from is only supported as Array.from({ length: n }, (_, i) => ...)");
            }
            "Animated.timing" | "Animated.spring" => {
                let a = args_exact(c, 2, 2)?;
                let v = self.coerced(a[0], &Ty::AnimVal)?;
                let t = if path == "Animated.timing" { TIMING } else { SPRING };
                let cfg = self.coerced(a[1], &Ty::Obj(t))?;
                val(format!("rng::animated::{}({v}, *{cfg})", &path[9..]), Ty::Anim)
            }
            "Animated.delay" => val(format!("rng::animated::delay({})", self.numbers(c, 1, 1)?), Ty::Anim),
            "Animated.sequence" | "Animated.parallel" => {
                let a = self.coerced(args_exact(c, 1, 1)?[0], &array(Ty::Anim))?;
                val(format!("rng::animated::{}({a})", &path[9..]), Ty::Anim)
            }
            "Animated.loop" => {
                let a = args_exact(c, 1, 2)?;
                let body = self.coerced(a[0], &Ty::Anim)?;
                let n = match a.get(1) {
                    None => "-1".into(),
                    Some(Expression::ObjectExpression(o)) => match &o.properties[..] {
                        [ObjectPropertyKind::ObjectProperty(p)] if key_name(&p.key)? == "iterations" => self.num(&p.value)?,
                        _ => return err(o.span, "only { iterations } is supported"),
                    },
                    Some(e) => return err(e.span(), "only { iterations } is supported"),
                };
                val(format!("rng::animated::loop({body}, {n})"), Ty::Anim)
            }
            "Easing.in" | "Easing.out" | "Easing.inOut" => {
                let t = func(vec![Ty::Num], Ty::Num);
                let f = self.coerced(args_exact(c, 1, 1)?[0], &t)?;
                val(format!("rng::easing::{}({f})", &path[7..]), t)
            }
            "StyleSheet.create" => return err(c.span, "StyleSheet.create must be assigned to a const at module level"),
            "fetch" => return err(c.span, "networking is not supported yet"),
            _ if path.starts_with("use") && self.imported(&c.callee) => return err(c.span, format!("the hook '{path}' is not supported yet")),
            _ if self.imported(&c.callee) => return err(c.span, format!("'{path}' is not supported")),
            _ if matches!(path.split('.').next(), Some("Math" | "Object" | "JSON" | "Promise" | "Date" | "Number" | "Array" | "console")) => {
                return err(c.span, format!("'{path}' is not supported"));
            }
            _ => return Ok(None),
        };
        Ok(Some(v))
    }

    /// Whether the root of `e` was imported from react or react-native.
    fn imported(&self, e: &Expression) -> bool {
        match e {
            Expression::Identifier(i) => matches!(self.global(&i.name), Some(Global::Builtin(_))),
            Expression::StaticMemberExpression(m) => self.imported(&m.object),
            _ => false,
        }
    }
}

enum Target {
    Place(Val),
    Element { list: String, index: String, ty: Ty },
}

pub fn inline_function<'a>(e: &'a Expression<'a>) -> R<Option<FnSyntax<'a>>> {
    Ok(match strip_parens(e) {
        Expression::ArrowFunctionExpression(a) => Some(arrow_syntax(a)?),
        Expression::FunctionExpression(f) => Some(fn_syntax(f)?),
        _ => None,
    })
}
