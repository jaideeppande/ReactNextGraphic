#include "rng/style.h"

#include <cstring>

namespace rng {

namespace {

struct EnumInfo {
  P prop;
  const char* values;
};
constexpr EnumInfo kEnums[] = {
#define RNG_PROP(name, kind, affects)
#define RNG_ENUM(name, affects, values) {P::name, values},
#include "rng/style_props.def"
#undef RNG_PROP
#undef RNG_ENUM
};

struct NamedColor {
  std::string_view name;
  uint32_t rgba;
};
constexpr NamedColor kColors[] = {
#define RNG_COLOR(name, rgba) {#name, rgba},
#include "rng/colors.def"
#undef RNG_COLOR
};

int hexDigit(char c) {
  if (c >= '0' && c <= '9') return c - '0';
  c = char(c | 32);
  return c >= 'a' && c <= 'f' ? c - 'a' + 10 : -1;
}

}  // namespace

std::optional<uint32_t> parseColor(std::string_view s) {
  if (!s.empty() && s[0] == '#') {
    s.remove_prefix(1);
    uint32_t v = 0;
    for (const char c : s) {
      const int d = hexDigit(c);
      if (d < 0) return std::nullopt;
      v = v << 4 | uint32_t(d);
    }
    switch (s.size()) {
      case 3: v = v << 4 | 0xF; [[fallthrough]];
      case 4: {
        const uint32_t r = v >> 12 & 15, g = v >> 8 & 15, b = v >> 4 & 15, a = v & 15;
        return (r * 17) << 24 | (g * 17) << 16 | (b * 17) << 8 | a * 17;
      }
      case 6: return v << 8 | 0xFF;
      case 8: return v;
      default: return std::nullopt;
    }
  }
  if (s.substr(0, 3) == "rgb") {
    const size_t open = s.find('('), close = s.find(')');
    if (open == s.npos || close != s.size() - 1) return std::nullopt;
    std::string args(s.substr(open + 1, close - open - 1));
    for (char& c : args)
      if (c == ',' || c == '/') c = ' ';
    double v[4] = {0, 0, 0, 1};
    int n = 0;
    const char* p = args.c_str();
    for (char* end; n < 4; n++, p = end) {
      v[n] = std::strtod(p, &end);
      if (end == p) break;
      if (*end == '%') { v[n] *= n == 3 ? 0.01 : 2.55; end++; }
    }
    while (*p == ' ') p++;
    if (n < 3 || *p) return std::nullopt;
    auto byte = [](double x) { return uint32_t(std::clamp(std::round(x), 0.0, 255.0)); };
    return byte(v[0]) << 24 | byte(v[1]) << 16 | byte(v[2]) << 8 | byte(v[3] * 255);
  }
  for (const auto& c : kColors)
    if (c.name == s) return c.rgba;
  return std::nullopt;
}

StyleValue sv::color(const String& s) {
  const auto c = parseColor(s.utf8());
  if (!c) {
    log("invalid color \"" + s.utf8() + "\"");
    return {};
  }
  return rgba(*c);
}

StyleValue sv::length(const String& s) {
  if (s == "auto") return autoLen();
  const std::string& t = s.utf8();
  if (t.size() > 1 && t.back() == '%') {
    const double v = parseNumber(t.substr(0, t.size() - 1));
    if (!std::isnan(v)) return percent(v);
  }
  log("invalid length \"" + t + "\"");
  return {};
}

StyleValue sv::option(P prop, const String& s) {
  for (const auto& e : kEnums) {
    if (e.prop != prop) continue;
    uint32_t i = 0;
    for (const char* p = e.values;; i++) {
      const char* end = std::strchr(p, '|');
      if (std::string_view(p, end ? size_t(end - p) : std::strlen(p)) == s.utf8()) return option(i);
      if (!end) break;
      p = end + 1;
    }
  }
  log("invalid style value \"" + s.utf8() + "\"");
  return {};
}

Style style(StyleData decls) {
  std::erase_if(decls, [](const StyleDecl& d) { return d.value.kind == StyleValue::Kind::Unset; });
  return std::make_shared<const StyleData>(std::move(decls));
}

Style mergeStyles(std::initializer_list<Style> parts) {
  const Style* only = nullptr;
  size_t n = 0;
  for (const Style& s : parts)
    if (s) { only = &s; n++; }
  if (n == 0) return {};
  if (n == 1) return *only;  // keeps identity, so an unchanged style is a pointer compare
  StyleData out;
  for (const Style& s : parts)
    if (s) out.insert(out.end(), s->begin(), s->end());
  return std::make_shared<const StyleData>(std::move(out));
}

}  // namespace rng
