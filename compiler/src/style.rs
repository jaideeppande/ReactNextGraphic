//! Style objects. Property names, enum values and colors are checked here against the
//! engine's own tables, so a typo is a compile error instead of a missing style.

use std::sync::LazyLock;

use oxc_ast::ast::*;
use oxc_span::{GetSpan, Span};
use oxc_syntax::operator::UnaryOperator;

use crate::expr::{number, strip_parens};
use crate::lower::*;
use crate::ty::*;

enum Kind {
    Length,
    Number,
    Color,
    Enum(Vec<&'static str>),
}

static PROPS: LazyLock<Vec<(&'static str, Kind)>> = LazyLock::new(|| {
    let def = include_str!("../../engine/include/rng/style_props.def");
    def.lines()
        .filter_map(|l| {
            if let Some(r) = l.strip_prefix("RNG_PROP(") {
                let mut f = r.split(", ");
                let name = f.next()?;
                let kind = match f.next()? {
                    "Length" => Kind::Length,
                    "Color" => Kind::Color,
                    _ => Kind::Number,
                };
                return Some((name, kind));
            }
            let r = l.strip_prefix("RNG_ENUM(")?;
            Some((r.split(',').next()?, Kind::Enum(r.split('"').nth(1)?.split('|').collect())))
        })
        .collect()
});

static COLORS: LazyLock<Vec<(&'static str, u32)>> = LazyLock::new(|| {
    include_str!("../../engine/include/rng/colors.def")
        .lines()
        .filter_map(|l| {
            let (name, hex) = l.strip_prefix("RNG_COLOR(")?.trim_end_matches(')').split_once(", 0x")?;
            Some((name, u32::from_str_radix(hex, 16).ok()?))
        })
        .collect()
});

/// CSS color to 0xRRGGBBAA. Mirrors `rng::parseColor`.
fn color(s: &str) -> Option<u32> {
    if let Some(h) = s.strip_prefix('#') {
        if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let v = u32::from_str_radix(h, 16).ok()?;
        let wide = |v: u32| (0..4).fold(0, |o, i| o << 8 | (v >> (12 - 4 * i) & 15) * 17);
        return match h.len() {
            3 => Some(wide(v << 4 | 15)),
            4 => Some(wide(v)),
            6 => Some(v << 8 | 255),
            8 => Some(v),
            _ => None,
        };
    }
    if s.starts_with("rgb") {
        let args = s.split_once('(')?.1.strip_suffix(')')?.replace([',', '/'], " ");
        let mut v = [0.0, 0.0, 0.0, 1.0];
        let parts: Vec<&str> = args.split_whitespace().collect();
        if parts.len() < 3 || parts.len() > 4 {
            return None;
        }
        for (i, p) in parts.iter().enumerate() {
            v[i] = match p.strip_suffix('%') {
                Some(p) => p.parse::<f64>().ok()? * if i == 3 { 0.01 } else { 2.55 },
                None => p.parse().ok()?,
            };
        }
        let byte = |x: f64| x.round().clamp(0.0, 255.0) as u32;
        return Some(byte(v[0]) << 24 | byte(v[1]) << 16 | byte(v[2]) << 8 | byte(v[3] * 255.0));
    }
    COLORS.iter().find(|(n, _)| *n == s).map(|(_, c)| *c)
}

/// '45deg' or '0.5rad' to degrees.
pub fn angle(s: &str) -> Option<f64> {
    if let Some(d) = s.strip_suffix("deg") {
        return d.trim().parse().ok();
    }
    s.strip_suffix("rad")?.trim().parse::<f64>().ok().map(f64::to_degrees)
}

fn closest(name: &str) -> Option<&'static str> {
    let distance = |a: &str, b: &str| {
        let b: Vec<char> = b.chars().collect();
        let mut row: Vec<usize> = (0..=b.len()).collect();
        for (i, x) in a.chars().enumerate() {
            let mut diagonal = row[0];
            row[0] = i + 1;
            for (j, y) in b.iter().enumerate() {
                let cost = diagonal + usize::from(x != *y);
                diagonal = row[j + 1];
                row[j + 1] = cost.min(row[j] + 1).min(diagonal + 1);
            }
        }
        row[b.len()]
    };
    PROPS.iter().map(|(n, _)| (distance(name, n), *n)).min().filter(|(d, _)| *d <= 3).map(|(_, n)| n)
}

/// C++ for a `rng::StyleValue`, and whether it is a compile-time constant.
type Value = (String, bool);
type Decls = Vec<(&'static str, Value)>;

impl<'a> Compiler<'a> {
    pub fn style_object(&mut self, o: &'a ObjectExpression<'a>) -> R<Val> {
        let mut parts: Vec<String> = vec![];
        let mut decls: Decls = vec![];
        for p in &o.properties {
            match p {
                ObjectPropertyKind::ObjectProperty(p) => self.declaration(&key_name(&p.key)?, &p.value, p.span, &mut decls)?,
                ObjectPropertyKind::SpreadProperty(s) => {
                    if !decls.is_empty() {
                        let d = std::mem::take(&mut decls);
                        parts.push(self.style_code(d));
                    }
                    parts.push(self.coerced(&s.argument, &Ty::Style)?);
                }
                ObjectPropertyKind::MethodProperty(m) => return err(m.span, "not a style property"),
            }
        }
        if !decls.is_empty() || parts.is_empty() {
            parts.push(self.style_code(decls));
        }
        Ok(val(if parts.len() == 1 { parts.remove(0) } else { format!("rng::mergeStyles({{{}}})", parts.join(", ")) }, Ty::Style))
    }

    pub fn style_list(&mut self, a: &'a ArrayExpression<'a>) -> R<Val> {
        let mut parts = vec![];
        for e in &a.elements {
            let Some(e) = e.as_expression() else { return err(e.span(), "spread is not supported in a style list") };
            parts.push(self.coerced(e, &Ty::Style)?);
        }
        Ok(val(format!("rng::mergeStyles({{{}}})", parts.join(", ")), Ty::Style))
    }

    pub fn absolute_fill(&mut self) -> String {
        let mut d: Decls = vec![("position", ("rng::sv::option(1)".into(), true))];
        d.extend(["top", "right", "bottom", "left"].map(|p| (p, ("rng::sv::num(0.0)".to_string(), true))));
        self.style_code(d)
    }

    /// Constant styles are built once and shared, so re-rendering compares a pointer.
    fn style_code(&mut self, decls: Decls) -> String {
        let constant = decls.iter().all(|d| d.1.1);
        let list: Vec<_> = decls.into_iter().map(|(p, (v, _))| format!("{{rng::P::{p}, {v}}}")).collect();
        let code = format!("rng::style({{{}}})", list.join(", "));
        if !constant {
            return code;
        }
        if let Some(i) = self.statics.iter().position(|s| s.ends_with(&format!(" = {code};\n"))) {
            return format!("app::st{i}");
        }
        let i = self.statics.len();
        self.statics.push(format!("static const rng::Style st{i} = {code};\n"));
        format!("app::st{i}")
    }

    pub fn style_sheet(&mut self, c: &'a CallExpression<'a>) -> R<Ty> {
        let Some(Expression::ObjectExpression(o)) = c.arguments.first().and_then(|a| a.as_expression()) else {
            return err(c.span, "StyleSheet.create needs an object literal");
        };
        let mut sheet = vec![];
        for p in &o.properties {
            let ObjectPropertyKind::ObjectProperty(p) = p else { return err(p.span(), "spread is not supported in StyleSheet.create") };
            let name = key_name(&p.key)?;
            let mut code = self.coerced(&p.value, &Ty::Style)?;
            if !code.starts_with("app::st") {
                // Depends on module constants, which are initialized on first use.
                let i = self.statics.len();
                self.statics.push(format!("static const rng::Style& st{i}() {{\n  static const rng::Style value = {code};\n  return value;\n}}\n"));
                code = format!("app::st{i}()");
            }
            sheet.push((name, code));
        }
        self.sheets.push(sheet);
        Ok(Ty::Sheet(self.sheets.len() - 1))
    }

    fn declaration(&mut self, name: &str, e: &'a Expression<'a>, span: Span, out: &mut Decls) -> R<()> {
        match name {
            "transform" => return self.transform(e, out),
            "shadowOffset" => {
                let Expression::ObjectExpression(o) = strip_parens(e) else { return err(e.span(), "write shadowOffset as an object literal") };
                for p in &o.properties {
                    let ObjectPropertyKind::ObjectProperty(p) = p else { return err(p.span(), "spread is not supported here") };
                    let target = match key_name(&p.key)?.as_str() {
                        "width" => "shadowOffsetX",
                        "height" => "shadowOffsetY",
                        n => return err(p.span, format!("'{n}' does not exist in shadowOffset")),
                    };
                    self.declaration(target, &p.value, p.span, out)?;
                }
                return Ok(());
            }
            "elevation" => return err(span, "elevation is Android-only; use shadowColor, shadowOffset, shadowOpacity and shadowRadius, which work on both platforms"),
            "fontFamily" => return err(span, "custom fonts are not supported yet; text uses the bundled Inter family"),
            "translateX" | "translateY" | "scale" | "scaleX" | "scaleY" | "rotate" => {
                return err(span, format!("put {name} inside `transform`"));
            }
            _ => {}
        }
        match PROPS.iter().find(|(n, _)| *n == name) {
            Some((n, kind)) => {
                let v = self.style_value(n, kind, e)?;
                out.push((n, v));
                Ok(())
            }
            None => {
                let hint = closest(name).map_or(String::new(), |n| format!("; did you mean '{n}'?"));
                err(span, format!("unknown or unsupported style property '{name}'{hint}"))
            }
        }
    }

    /// The engine applies translate, then rotate, then scale. Other orders would need a
    /// general matrix, so they are rejected rather than drawn wrongly.
    fn transform(&mut self, e: &'a Expression<'a>, out: &mut Decls) -> R<()> {
        let Expression::ArrayExpression(a) = strip_parens(e) else {
            return err(e.span(), "write transform as an array literal, with any conditions inside the entries");
        };
        let mut last = (0, String::new());
        for x in &a.elements {
            let Some(Expression::ObjectExpression(o)) = x.as_expression() else { return err(x.span(), "expected an object such as { scale: 2 }") };
            for p in &o.properties {
                let ObjectPropertyKind::ObjectProperty(p) = p else { return err(p.span(), "spread is not supported here") };
                let name = key_name(&p.key)?;
                let name = if name == "rotateZ" { "rotate".to_string() } else { name };
                let rank = match name.as_str() {
                    "translateX" | "translateY" => 1,
                    "rotate" => 2,
                    "scale" | "scaleX" | "scaleY" => 3,
                    _ => return err(p.span, format!("the transform '{name}' is not supported")),
                };
                if rank < last.0 {
                    return err(p.span, format!("'{name}' after '{}' is not supported; order transforms as translate, rotate, scale", last.1));
                }
                if out.iter().any(|(n, _)| *n == name) {
                    return err(p.span, format!("'{name}' appears twice in this transform"));
                }
                last = (rank, name.clone());
                let (n, kind) = PROPS.iter().find(|(n, _)| *n == name).unwrap();
                let v = self.style_value(n, kind, &p.value)?;
                out.push((n, v));
            }
        }
        Ok(())
    }

    fn style_value(&mut self, prop: &str, kind: &Kind, e: &'a Expression<'a>) -> R<Value> {
        let constant = |c: String| Ok((c, true));
        match e {
            Expression::ParenthesizedExpression(p) => return self.style_value(prop, kind, &p.expression),
            Expression::TSAsExpression(a) => return self.style_value(prop, kind, &a.expression),
            Expression::ConditionalExpression(c) => {
                let test = self.cond(&c.test)?;
                let (a, b) = (self.style_value(prop, kind, &c.consequent)?.0, self.style_value(prop, kind, &c.alternate)?.0);
                return Ok((format!("({test} ? {a} : {b})"), false));
            }
            Expression::Identifier(i) if i.name == "undefined" => return constant("rng::StyleValue{}".into()),
            Expression::NumericLiteral(n) => match kind {
                Kind::Length | Kind::Number if prop != "rotate" => return constant(format!("rng::sv::num({})", number(n.value))),
                Kind::Enum(values) if prop == "fontWeight" => {
                    if let Some(i) = values.iter().position(|v| *v == n.value.to_string()) {
                        return constant(format!("rng::sv::option({i})"));
                    }
                }
                _ => {}
            },
            Expression::UnaryExpression(u) if u.operator == UnaryOperator::UnaryNegation => {
                if let (Expression::NumericLiteral(n), Kind::Length | Kind::Number) = (&u.argument, kind) {
                    return constant(format!("rng::sv::num({})", number(-n.value)));
                }
            }
            Expression::StringLiteral(s) => {
                let text = s.value.as_str().unwrap_or("");
                match kind {
                    Kind::Color => match color(text) {
                        Some(c) => return constant(format!("rng::sv::rgba(0x{c:08x}u)")),
                        None => return err(s.span, format!("'{text}' is not a color")),
                    },
                    Kind::Enum(values) => match values.iter().position(|v| *v == text) {
                        Some(i) => return constant(format!("rng::sv::option({i})")),
                        None => return err(s.span, format!("'{text}' is not valid for {prop}; expected {}", values.join(", "))),
                    },
                    Kind::Length if text == "auto" => return constant("rng::sv::autoLen()".into()),
                    Kind::Length => match text.strip_suffix('%').and_then(|n| n.parse::<f64>().ok()) {
                        Some(p) => return constant(format!("rng::sv::percent({})", number(p))),
                        None => return err(s.span, format!("'{text}' is not a length; use a number, 'N%' or 'auto'")),
                    },
                    Kind::Number if prop == "rotate" => match angle(text) {
                        Some(d) => return constant(format!("rng::sv::num({})", number(d))),
                        None => return err(s.span, format!("'{text}' is not an angle, such as '45deg'")),
                    },
                    Kind::Number => return err(s.span, format!("{prop} needs a number")),
                }
            }
            // rotate: `${degrees}deg`
            Expression::TemplateLiteral(t) if prop == "rotate" => {
                let text = |i: usize| t.quasis[i].value.cooked.and_then(|c| c.as_str()).unwrap_or("");
                if t.expressions.len() == 1 && text(0).is_empty() && text(1) == "deg" {
                    return Ok((format!("rng::sv::num({})", self.coerced(&t.expressions[0], &Ty::Num)?), false));
                }
                return err(t.span, "write a computed angle as `${degrees}deg`");
            }
            _ => {}
        }
        let v = self.expr(e, None)?;
        let base = v.ty.strip().clone();
        let build = match (&base, kind) {
            (Ty::Null, _) => return constant("rng::StyleValue{}".into()),
            (Ty::Num, Kind::Length | Kind::Number) if prop != "rotate" => "rng::sv::num(@)".to_string(),
            (Ty::Str, Kind::Color) => "rng::sv::color(@)".into(),
            (Ty::Str, Kind::Length) => "rng::sv::length(@)".into(),
            (Ty::Str, Kind::Enum(_)) => format!("rng::sv::option(rng::P::{prop}, @)"),
            (Ty::AnimVal | Ty::AnimNode, Kind::Length | Kind::Number) => "rng::sv::anim(@)".into(),
            _ => {
                let want = match kind {
                    Kind::Color => "a color string",
                    Kind::Enum(_) => "a string",
                    Kind::Length => "a number or a percentage string",
                    Kind::Number if prop == "rotate" => "an angle such as '45deg'",
                    Kind::Number => "a number",
                };
                return err(e.span(), format!("{prop} needs {want}, not {}", self.show(&v.ty)));
            }
        };
        Ok((
            match v.ty {
                Ty::Opt(_) => format!("rng::sv::maybe({}, [&](const auto& v) {{ return {}; }})", v.code, build.replace('@', "v")),
                _ => build.replace('@', &v.code),
            },
            false,
        ))
    }
}
