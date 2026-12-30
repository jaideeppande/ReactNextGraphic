//! JSX elements: built-in components become host nodes, everything else a component call.

use oxc_ast::ast::*;
use oxc_span::{GetSpan, Span};

use crate::expr::Part;
use crate::lower::*;
use crate::ty::*;

enum Attr<'a> {
    Expr(&'a Expression<'a>),
    Value(Val),
}

/// JSX whitespace rules: lines are trimmed and joined with single spaces.
fn clean_text(s: &str) -> String {
    let lines: Vec<&str> = s.split('\n').collect();
    let n = lines.len();
    let mut out: Vec<&str> = vec![];
    for (i, l) in lines.iter().enumerate() {
        let mut l = l.trim_end_matches('\r');
        if i > 0 {
            l = l.trim_start_matches([' ', '\t']);
        }
        if i + 1 < n {
            l = l.trim_end_matches([' ', '\t']);
        }
        if !l.is_empty() {
            out.push(l);
        }
    }
    entities(&out.join(" "))
}

fn entities(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out += &rest[..i];
        rest = &rest[i..];
        let decoded = rest.find(';').and_then(|end| {
            let name = &rest[1..end];
            let c = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => '\u{a0}',
                "copy" => '©',
                "hellip" => '…',
                "mdash" => '—',
                "ndash" => '–',
                "times" => '×',
                "middot" => '·',
                "bull" => '•',
                _ => {
                    let n = name.strip_prefix('#')?;
                    let code = match n.strip_prefix(['x', 'X']) {
                        Some(h) => u32::from_str_radix(h, 16).ok()?,
                        None => n.parse().ok()?,
                    };
                    char::from_u32(code)?
                }
            };
            Some((c, end + 1))
        });
        match decoded {
            Some((c, len)) => {
                out.push(c);
                rest = &rest[len..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

fn element_path(n: &JSXElementName) -> R<String> {
    match n {
        JSXElementName::IdentifierReference(i) => Ok(i.name.to_string()),
        JSXElementName::Identifier(i) => err(i.span, format!("<{}> is an HTML element; use <View>, <Text> and friends", i.name)),
        JSXElementName::MemberExpression(m) => match &m.object {
            JSXMemberExpressionObject::IdentifierReference(o) => Ok(format!("{}.{}", o.name, m.property.name)),
            _ => err(m.span, "this element name is not supported"),
        },
        other => err(other.span(), "this element name is not supported"),
    }
}

impl<'a> Compiler<'a> {
    pub fn jsx_element(&mut self, j: &'a JSXElement<'a>) -> R<Val> {
        let name = &j.opening_element.name;
        let path = element_path(name)?;
        let (root, tail) = path.split_once('.').map_or((path.as_str(), None), |(a, b)| (a, Some(b)));
        if self.lookup(root).is_some() {
            return err(name.span(), "a component must be a module-level function, not a local value");
        }
        let builtin = match (self.global(root), tail) {
            (Some(Global::Func(f)), None) => return self.component(f, j),
            (Some(Global::Builtin(b)), None) => b,
            (Some(Global::Builtin(b)), Some(t)) if b == "React" => t.to_string(),
            (Some(Global::Builtin(b)), Some(t)) if b == "Animated" => t.to_string(),
            (Some(_), _) => return err(name.span(), format!("'{path}' is not a component")),
            (None, _) => return err(name.span(), format!("'{path}' is not defined; is an import missing?")),
        };
        self.host(&builtin, j)
    }

    fn attributes(&mut self, j: &'a JSXElement<'a>) -> R<Vec<(Option<String>, Attr<'a>, Span)>> {
        let mut out = vec![];
        for a in &j.opening_element.attributes {
            match a {
                JSXAttributeItem::SpreadAttribute(s) => out.push((None, Attr::Expr(&s.argument), s.span)),
                JSXAttributeItem::Attribute(a) => {
                    let JSXAttributeName::Identifier(n) = &a.name else { return err(a.span, "namespaced attributes are not supported") };
                    let v = match &a.value {
                        None => Attr::Value(val("true", Ty::Bool)),
                        Some(JSXAttributeValue::StringLiteral(s)) => {
                            Attr::Value(val(self.lit(&entities(s.value.as_str().unwrap_or(""))), Ty::Str))
                        }
                        Some(JSXAttributeValue::ExpressionContainer(c)) => match c.expression.as_expression() {
                            Some(e) => Attr::Expr(e),
                            None => return err(c.span, "this attribute has no value"),
                        },
                        Some(JSXAttributeValue::Element(e)) => Attr::Value(self.jsx_element(e)?),
                        Some(JSXAttributeValue::Fragment(f)) => {
                            Attr::Value(val(format!("rng::fragment({})", self.jsx_children(&f.children, false)?), Ty::Node))
                        }
                    };
                    out.push((Some(n.name.to_string()), v, a.span));
                }
            }
        }
        Ok(out)
    }

    fn key(&mut self, a: &Attr<'a>, span: Span) -> R<String> {
        let v = match a {
            Attr::Expr(e) => self.expr(e, None)?,
            Attr::Value(v) => v.clone(),
        };
        match v.ty.strip() {
            Ty::Str if v.ty == Ty::Str => Ok(v.code),
            Ty::Str | Ty::Num => Ok(format!("rng::str({})", v.code)),
            t => err(span, format!("a key must be a string or a number, not {}", self.show(t))),
        }
    }

    // ------------------------------------------------------------ components

    fn component(&mut self, f: usize, j: &'a JSXElement<'a>) -> R<Val> {
        let sig = self.func_sig(f)?;
        let (Some(Ty::Obj(props)), Ty::Node) = (sig.params.first(), &sig.ret) else {
            return err(j.opening_element.name.span(), "this function is not a component: its name must be capitalized and it must return JSX");
        };
        let props = *props;
        let mut key = String::new();
        let mut parts = vec![];
        for (name, value, span) in self.attributes(j)? {
            match (name, value) {
                (None, Attr::Expr(e)) => parts.push(Part::Spread(e)),
                (Some(n), v) if n == "key" => key = format!(", {}", self.key(&v, span)?),
                (Some(n), Attr::Expr(e)) => parts.push(Part::Expr(n, e)),
                (Some(n), Attr::Value(v)) => parts.push(Part::Value(n, v, span)),
                (None, Attr::Value(_)) => unreachable!(),
            }
        }
        let children: Vec<_> = j.children.iter().filter(|c| !is_blank(c)).collect();
        if !children.is_empty() {
            let field = self.objects[props].field("children").map(|f| f.ty.clone());
            let name = "children".to_string();
            match (field, &children[..]) {
                (None, _) => return err(children[0].span(), "this component does not take children; add `children: React.ReactNode` to its props"),
                (Some(t), [JSXChild::ExpressionContainer(c)]) if t != Ty::Node => match c.expression.as_expression() {
                    Some(e) => parts.push(Part::Expr(name, e)),
                    None => unreachable!(),
                },
                (Some(t), [JSXChild::Text(x)]) if t.strip() == &Ty::Str => {
                    let v = val(self.lit(&clean_text(&x.value)), Ty::Str);
                    parts.push(Part::Value(name, v, x.span));
                }
                (Some(_), _) => {
                    let list = self.jsx_children(&j.children, true)?;
                    parts.push(Part::Value(name, val(format!("rng::fragment({list})"), Ty::Node), j.span));
                }
            }
        }
        let object = self.build_object(props, parts, j.opening_element.span)?;
        Ok(val(format!("rng::component<{}>({}, {}{key})", self.objects[props].cpp, self.func_name(f), object.code), Ty::Node))
    }

    /// `text`: whether bare strings may appear (inside <Text>, or passed to a component).
    pub fn jsx_children(&mut self, children: &'a [JSXChild<'a>], text: bool) -> R<String> {
        let mut out = vec![];
        for c in children {
            if is_blank(c) {
                continue;
            }
            out.push(match c {
                JSXChild::Text(t) => {
                    if !text {
                        return err(t.span, "text must be inside a <Text>");
                    }
                    format!("rng::text({})", self.lit(&clean_text(&t.value)))
                }
                JSXChild::Element(e) => self.jsx_element(e)?.code,
                JSXChild::Fragment(f) => format!("rng::fragment({})", self.jsx_children(&f.children, text)?),
                JSXChild::ExpressionContainer(c) => {
                    let Some(e) = c.expression.as_expression() else { continue };
                    let v = self.expr(e, Some(&Ty::Node))?;
                    if !text && matches!(v.ty.strip(), Ty::Str | Ty::Num) {
                        return err(e.span(), format!("a {} must be inside a <Text>", self.show(v.ty.strip())));
                    }
                    self.coerce(v, &Ty::Node, e.span())?
                }
                JSXChild::Spread(s) => return err(s.span, "spread children are not supported"),
            });
        }
        Ok(format!("std::vector<rng::Node>{{{}}}", out.join(", ")))
    }

    // ------------------------------------------------------------ built-in components

    /// An attribute whose value may be undefined, which leaves the default in place.
    fn attribute(&mut self, a: Attr<'a>, t: &Ty, span: Span) -> R<String> {
        let v = match a {
            Attr::Expr(e) => self.expr(e, Some(t))?,
            Attr::Value(v) => v,
        };
        let c = self.cpp(t);
        match &v.ty {
            Ty::Null => Ok(format!("{c}()")),
            Ty::Opt(inner) if **inner == *t => Ok(format!("rng::coalesce<{c}>({}, [] {{ return {c}(); }})", v.code)),
            _ => self.coerce(v, t, span),
        }
    }

    fn host(&mut self, name: &str, j: &'a JSXElement<'a>) -> R<Val> {
        let kind = match name {
            "Fragment" => {
                let mut key = String::new();
                for (n, v, span) in self.attributes(j)? {
                    if n.as_deref() != Some("key") {
                        return err(span, "a fragment only takes a key");
                    }
                    key = format!(", {}", self.key(&v, span)?);
                }
                return Ok(val(format!("rng::fragment({}{key})", self.jsx_children(&j.children, true)?), Ty::Node));
            }
            "View" | "SafeAreaView" => "View",
            "Text" => "Text",
            "Pressable" | "TouchableOpacity" => "Pressable",
            "ScrollView" => "Scroll",
            "Image" => "Image",
            "TextInput" => return err(j.opening_element.name.span(), "<TextInput> is not supported yet"),
            "FlatList" | "SectionList" => {
                return err(j.opening_element.name.span(), format!("<{name}> is not supported yet; use a <ScrollView> and map over the data"));
            }
            _ => return err(j.opening_element.name.span(), format!("<{name}> is not supported")),
        };
        let handler = func(vec![], Ty::Void);
        let mut style = None;
        let mut fade = 0.2f64.to_string();
        let mut o = String::new();
        if name == "SafeAreaView" {
            o += "e.props.safeArea = true; ";
        }
        for (attr, v, span) in self.attributes(j)? {
            let Some(attr) = attr else {
                return err(span, format!("spreading props onto <{name}> is not supported; pass them by name"));
            };
            match (attr.as_str(), kind) {
                ("key", _) => o += &format!("e.key = {}; ", self.key(&v, span)?),
                ("testID", _) => o += &format!("e.props.testID = {}; ", self.attribute(v, &opt(Ty::Str), span)?),
                ("style", "Pressable") if matches!(&v, Attr::Expr(e) if crate::expr::inline_function(e)?.is_some()) => {
                    let Attr::Expr(e) = v else { unreachable!() };
                    let s = crate::expr::inline_function(e)?.unwrap();
                    let (f, _) = self.closure(s, Some(&[Ty::Obj(PRESS_STATE)]), Some(Ty::Style), Closure::Value)?;
                    o += &format!(
                        "e.props.pressStyle = rng::Fn<rng::Style(bool)>([f = {f}](bool pressed) {{ return f(std::make_shared<rng::PressState>(rng::PressState{{pressed}})); }}); "
                    );
                }
                ("style", _) => style = Some(self.attribute(v, &Ty::Style, span)?),
                ("activeOpacity", _) if name == "TouchableOpacity" => fade = self.attribute(v, &Ty::Num, span)?,
                ("onPress" | "onPressIn" | "onPressOut" | "onLongPress", "Pressable") => {
                    o += &format!("e.props.{attr} = {}; ", self.attribute(v, &handler, span)?);
                }
                ("disabled", "Pressable") => o += &format!("e.props.disabled = {}; ", self.attribute(v, &Ty::Bool, span)?),
                ("numberOfLines", "Text") => o += &format!("e.props.numberOfLines = {}; ", self.attribute(v, &Ty::Num, span)?),
                ("horizontal", "Scroll") => o += &format!("e.props.horizontal = {}; ", self.attribute(v, &Ty::Bool, span)?),
                ("contentContainerStyle", "Scroll") => {
                    o += &format!("e.props.contentStyle = {}; ", self.attribute(v, &Ty::Style, span)?);
                }
                ("showsVerticalScrollIndicator" | "showsHorizontalScrollIndicator", "Scroll") => {} // none are drawn
                ("source", "Image") => o += &format!("e.props.source = {}; ", self.attribute(v, &Ty::Asset, span)?),
                ("resizeMode", "Image") => {
                    let mode = match &v {
                        Attr::Value(_) => match &j.opening_element.attributes.iter().find_map(|a| match a {
                            JSXAttributeItem::Attribute(a) if a.span == span => a.value.as_ref(),
                            _ => None,
                        }) {
                            Some(JSXAttributeValue::StringLiteral(s)) => s.value.as_str(),
                            _ => None,
                        },
                        Attr::Expr(Expression::StringLiteral(s)) => s.value.as_str(),
                        _ => None,
                    };
                    let mode = match mode {
                        Some("cover") => "Cover",
                        Some("contain") => "Contain",
                        Some("stretch") => "Stretch",
                        Some("center") => "Center",
                        _ => return err(span, "resizeMode must be the literal 'cover', 'contain', 'stretch' or 'center'"),
                    };
                    o += &format!("e.props.resizeMode = rng::ResizeMode::{mode}; ");
                }
                (a, _) if a.starts_with("accessib") || a.starts_with("aria") || a == "role" => {
                    self.warn(span, "accessibility is not implemented yet; this attribute has no effect");
                }
                ("children", _) => return err(span, "pass children between the tags"),
                (a, _) => return err(span, format!("'{a}' is not supported on <{name}>")),
            }
        }
        if name == "TouchableOpacity" {
            let s = style.take().unwrap_or("rng::Style()".into());
            o += &format!(
                "e.props.pressStyle = rng::Fn<rng::Style(bool)>([s = rng::Style({s}), dim = rng::style({{{{rng::P::opacity, rng::sv::num({fade})}}}})](bool pressed) {{ return pressed ? rng::mergeStyles({{s, dim}}) : s; }}); "
            );
        }
        if let Some(s) = style {
            o += &format!("e.props.style = {s}; ");
        }
        if kind == "Image" && j.children.iter().any(|c| !is_blank(c)) {
            return err(j.span, "<Image> cannot have children");
        }
        let children = self.jsx_children(&j.children, kind == "Text")?;
        Ok(val(format!("rng::host(rng::HostKind::{kind}, {children}, [&](rng::Element& e) {{ {o}}})"), Ty::Node))
    }
}

fn is_blank(c: &JSXChild) -> bool {
    match c {
        JSXChild::Text(t) => clean_text(&t.value).is_empty(),
        JSXChild::ExpressionContainer(c) => c.expression.as_expression().is_none(),
        _ => false,
    }
}
