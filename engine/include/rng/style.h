#pragma once

#include "rng/animated.h"
#include "rng/value.h"

namespace rng {

enum class P : uint8_t {
#define RNG_PROP(name, kind, affects) name,
#define RNG_ENUM(name, affects, values) name,
#include "rng/style_props.def"
#undef RNG_PROP
#undef RNG_ENUM
};

struct StyleValue {
  enum class Kind : uint8_t { Unset, Number, Percent, Auto, Color, Enum, Animated };
  Kind kind = Kind::Unset;
  uint32_t bits = 0;  // color (0xRRGGBBAA) or enum index
  float number = 0;
  AnimatedNode animated;

  bool operator==(const StyleValue&) const = default;
};

struct StyleDecl {
  P prop;
  StyleValue value;
  bool operator==(const StyleDecl&) const = default;
};

// An ordered list of declarations; later ones win. Cheap to copy, may be null.
using StyleData = std::vector<StyleDecl>;
using Style = std::shared_ptr<const StyleData>;

// Constructors used by generated code. Literals are parsed by the compiler; the
// string overloads exist for values only known at run time.
namespace sv {
inline StyleValue num(double v) { return {StyleValue::Kind::Number, 0, float(v), {}}; }
inline StyleValue percent(double v) { return {StyleValue::Kind::Percent, 0, float(v), {}}; }
inline StyleValue autoLen() { return {StyleValue::Kind::Auto, 0, 0, {}}; }
inline StyleValue rgba(uint32_t c) { return {StyleValue::Kind::Color, c, 0, {}}; }
inline StyleValue option(uint32_t i) { return {StyleValue::Kind::Enum, i, 0, {}}; }
inline StyleValue anim(AnimatedNode n) { return {StyleValue::Kind::Animated, 0, 0, std::move(n)}; }
StyleValue color(const String& s);
StyleValue length(const String& s);
StyleValue option(P prop, const String& s);
template <class T, class F>
StyleValue maybe(const std::optional<T>& v, F f) { return v ? f(*v) : StyleValue{}; }
}  // namespace sv

std::optional<uint32_t> parseColor(std::string_view s);

Style style(StyleData decls);
Style mergeStyles(std::initializer_list<Style> parts);  // style={[a, b]}

}  // namespace rng
