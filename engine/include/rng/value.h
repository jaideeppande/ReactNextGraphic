// Runtime value types that compiled TSX is lowered onto.
//
// Semantics follow JavaScript where a TSX author can observe them: strings are
// immutable, arrays and objects have reference identity, numbers are doubles.
#pragma once

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <functional>
#include <memory>
#include <optional>
#include <string>
#include <string_view>
#include <tuple>
#include <type_traits>
#include <utility>
#include <vector>

namespace rng {

[[noreturn]] void panic(const std::string& message);
void log(const std::string& message);

// ---------------------------------------------------------------- String

template <class T>
class Array;

// Immutable UTF-8 string. Indices and lengths are UTF-16 code units, as in JS.
class String {
 public:
  String() = default;
  String(const char* s) : String(std::string(s)) {}
  String(std::string s)
      : p_(s.empty() ? nullptr : std::make_shared<const std::string>(std::move(s))) {}

  const std::string& utf8() const;
  bool empty() const { return !p_; }

  double length() const;
  String toUpperCase() const;
  String toLowerCase() const;
  String trim() const;
  bool includes(const String& s) const { return utf8().find(s.utf8()) != std::string::npos; }
  bool startsWith(const String& s) const { return utf8().rfind(s.utf8(), 0) == 0; }
  bool endsWith(const String& s) const;
  double indexOf(const String& s) const;
  String slice(double from, double to = INFINITY) const;
  std::optional<String> at(double index) const;  // s[i]
  String charAt(double index) const;
  String repeat(double n) const;
  String padStart(double width, const String& fill = " ") const;
  String padEnd(double width, const String& fill = " ") const;
  String replace(const String& from, const String& to) const;
  String replaceAll(const String& from, const String& to) const;
  Array<String> split(const String& separator) const;

  friend bool operator==(const String& a, const String& b) {
    return a.p_ == b.p_ || a.utf8() == b.utf8();
  }
  friend bool operator<(const String& a, const String& b) { return a.utf8() < b.utf8(); }
  friend bool operator>(const String& a, const String& b) { return b < a; }
  friend bool operator<=(const String& a, const String& b) { return !(b < a); }
  friend bool operator>=(const String& a, const String& b) { return !(a < b); }

 private:
  std::shared_ptr<const std::string> p_;
};

// JS Number::toString (shortest round-trip form).
std::string numberToString(double v);

inline void appendTo(std::string& out, const String& v) { out += v.utf8(); }
inline void appendTo(std::string& out, const char* v) { out += v; }
inline void appendTo(std::string& out, double v) { out += numberToString(v); }
inline void appendTo(std::string& out, bool v) { out += v ? "true" : "false"; }
template <class T>
void appendTo(std::string& out, const std::optional<T>& v) {
  if (v) appendTo(out, *v);
  else out += "undefined";
}

// String concatenation: template literals, `+`, String(x).
template <class... A>
String str(const A&... parts) {
  std::string out;
  (appendTo(out, parts), ...);
  return String(std::move(out));
}

String toFixed(double v, double digits);
double parseNumber(const String& s);              // Number(s)
double parseFloatPrefix(const String& s);         // parseFloat(s)
double parseIntPrefix(const String& s);           // parseInt(s, 10)

// ---------------------------------------------------------------- objects

// Every object type becomes a plain struct held by reference.
template <class T>
using Ref = std::shared_ptr<T>;

template <class T, class Init>
Ref<T> make(Init&& init) {
  auto r = std::make_shared<T>();
  init(*r);
  return r;
}

template <class T>
const T& unwrap(const std::optional<T>& v) {
  if (!v) panic("read of a null or undefined value");
  return *v;
}

// ---------------------------------------------------------------- functions

template <class Sig>
class Fn;

// Function value with identity equality, so it can sit in a dependency list.
template <class R, class... A>
class Fn<R(A...)> {
 public:
  Fn() = default;
  template <class F, class = std::enable_if_t<!std::is_same_v<std::decay_t<F>, Fn>>>
  Fn(F f) : f_(std::make_shared<const std::function<R(A...)>>(std::move(f))) {}

  R operator()(A... a) const {
    if (!f_) panic("call of an undefined function");
    return (*f_)(std::forward<A>(a)...);
  }
  explicit operator bool() const { return static_cast<bool>(f_); }
  friend bool operator==(const Fn& a, const Fn& b) { return a.f_ == b.f_; }

 private:
  std::shared_ptr<const std::function<R(A...)>> f_;
};

// `let` captured by a closure: all closures share one cell, as in JS.
template <class T>
class Box {
 public:
  explicit Box(T v) : p_(std::make_shared<T>(std::move(v))) {}
  T& get() const { return *p_; }

 private:
  std::shared_ptr<T> p_;
};

// ---------------------------------------------------------------- truthiness

inline bool truthy(bool v) { return v; }
inline bool truthy(double v) { return v != 0 && !std::isnan(v); }
inline bool truthy(const String& v) { return !v.empty(); }
template <class T>
bool truthy(const Ref<T>& v) { return static_cast<bool>(v); }
template <class S>
bool truthy(const Fn<S>& v) { return static_cast<bool>(v); }
template <class T>
bool truthy(const Array<T>&) { return true; }
template <class T>
bool truthy(const std::optional<T>& v) { return v && truthy(*v); }

// a?.b — runs `f` on the value if there is one. Optional results are not nested.
template <class T>
struct IsOptional : std::false_type {};
template <class T>
struct IsOptional<std::optional<T>> : std::true_type {};

template <class T, class F>
auto chain(const std::optional<T>& v, F f) {
  using R = std::decay_t<decltype(f(*v))>;
  if constexpr (std::is_void_v<R>) {
    if (v) f(*v);
  } else if constexpr (IsOptional<R>::value) {
    return v ? f(*v) : R();
  } else {
    return v ? std::optional<R>(f(*v)) : std::nullopt;
  }
}

// a ?? b and a || b, with `b` evaluated only when needed.
template <class R, class T, class F>
R coalesce(const std::optional<T>& v, F f) { return v ? R(*v) : R(f()); }
template <class R, class T, class F>
R orElse(const T& v, F f) {
  if (!truthy(v)) return R(f());
  if constexpr (IsOptional<T>::value && !IsOptional<R>::value) return R(*v);
  else return R(v);
}

// ---------------------------------------------------------------- Array

template <class T>
class Array {
 public:
  using Vec = std::vector<T>;

  Array() : p_(std::make_shared<Vec>()) {}
  Array(std::initializer_list<T> v) : p_(std::make_shared<Vec>(v)) {}
  explicit Array(Vec v) : p_(std::make_shared<Vec>(std::move(v))) {}

  Vec& vec() const { return *p_; }
  double length() const { return static_cast<double>(p_->size()); }

  std::optional<T> at(double i) const {
    if (!(i >= 0) || i >= length() || i != std::floor(i)) return std::nullopt;
    return static_cast<T>((*p_)[static_cast<size_t>(i)]);
  }
  void set(double i, T v) const {
    if (!(i >= 0) || i > length() || i != std::floor(i)) panic("array index out of range");
    if (i == length()) p_->push_back(std::move(v));
    else (*p_)[static_cast<size_t>(i)] = std::move(v);
  }

  // Callbacks may mutate the array, so iteration re-reads the size each step.
  template <class U, class F>
  Array<U> map(F f) const {
    Array<U> out;
    out.vec().reserve(p_->size());
    for (size_t i = 0; i < p_->size(); i++) out.vec().push_back(f(get(i), double(i)));
    return out;
  }
  template <class F>
  Array filter(F f) const {
    Array out;
    for (size_t i = 0; i < p_->size(); i++) {
      T v = get(i);
      if (f(v, double(i))) out.vec().push_back(std::move(v));
    }
    return out;
  }
  template <class F>
  void forEach(F f) const {
    for (size_t i = 0; i < p_->size(); i++) f(get(i), double(i));
  }
  template <class F>
  double findIndex(F f) const {
    for (size_t i = 0; i < p_->size(); i++)
      if (f(get(i), double(i))) return double(i);
    return -1;
  }
  template <class F>
  std::optional<T> find(F f) const { return at(findIndex(f)); }
  template <class F>
  bool some(F f) const { return findIndex(f) >= 0; }
  template <class F>
  bool every(F f) const {
    for (size_t i = 0; i < p_->size(); i++)
      if (!f(get(i), double(i))) return false;
    return true;
  }
  template <class U, class F>
  U reduce(F f, U acc) const {
    for (size_t i = 0; i < p_->size(); i++) acc = f(acc, get(i), double(i));
    return acc;
  }

  double indexOf(const T& v) const {
    for (size_t i = 0; i < p_->size(); i++)
      if (get(i) == v) return double(i);
    return -1;
  }
  bool includes(const T& v) const { return indexOf(v) >= 0; }

  double push(T v) const { p_->push_back(std::move(v)); return length(); }
  std::optional<T> pop() const {
    if (p_->empty()) return std::nullopt;
    T v = std::move(p_->back());
    p_->pop_back();
    return v;
  }
  Array concat(const Array& o) const {
    Array out(*p_);
    out.append(o);
    return out;
  }
  void append(const Array& o) const {
    const Vec copy = *o.p_;
    p_->insert(p_->end(), copy.begin(), copy.end());
  }
  Array slice(double from = 0, double to = INFINITY) const {
    const double n = length();
    auto clamp = [n](double v) { return std::trunc(v < 0 ? std::max(0.0, n + v) : std::min(v, n)); };
    const double a = clamp(from), b = clamp(to);
    if (a >= b) return Array();
    return Array(Vec(p_->begin() + ptrdiff_t(a), p_->begin() + ptrdiff_t(b)));
  }
  Array reverse() const { std::reverse(p_->begin(), p_->end()); return *this; }
  template <class F>
  Array sort(F cmp) const {
    // Merge sort: unlike std::sort it stays in bounds for an inconsistent comparator.
    std::stable_sort(p_->begin(), p_->end(),
                     [&](const T& a, const T& b) { return cmp(a, b) < 0; });
    return *this;
  }
  String join(const String& separator = ",") const {
    std::string out;
    for (size_t i = 0; i < p_->size(); i++) {
      if (i) out += separator.utf8();
      appendTo(out, get(i));
    }
    return String(std::move(out));
  }

  friend bool operator==(const Array& a, const Array& b) { return a.p_ == b.p_; }

 private:
  T get(size_t i) const { return static_cast<T>((*p_)[i]); }
  std::shared_ptr<Vec> p_;
};

// list.at(-1)
template <class T>
std::optional<T> atFromEnd(const Array<T>& list, double i) {
  i = std::trunc(i);
  return list.at(i < 0 ? list.length() + i : i);
}

// Array.from({length: n}, (_, i) => ...)
template <class U, class F>
Array<U> range(double n, F f) {
  Array<U> out;
  for (double i = 0; i < n; i++) out.push(f(i));
  return out;
}

// ---------------------------------------------------------------- Math

namespace math {
double random();
inline double round(double v) { return std::floor(v + 0.5); }
inline double sign(double v) { return v > 0 ? 1 : v < 0 ? -1 : v; }
template <class... R>
double max(double a, R... r) { ((a = (double(r) > a || std::isnan(double(r))) ? double(r) : a), ...); return a; }
template <class... R>
double min(double a, R... r) { ((a = (double(r) < a || std::isnan(double(r))) ? double(r) : a), ...); return a; }
}  // namespace math

double dateNow();

// Bitwise operators work on 32-bit integers, as in JavaScript.
int32_t toInt32(double v);
inline double bitOr(double a, double b) { return toInt32(a) | toInt32(b); }
inline double bitAnd(double a, double b) { return toInt32(a) & toInt32(b); }
inline double bitXor(double a, double b) { return toInt32(a) ^ toInt32(b); }
inline double shiftLeft(double a, double b) { return int32_t(uint32_t(toInt32(a)) << (toInt32(b) & 31)); }
inline double shiftRight(double a, double b) { return toInt32(a) >> (toInt32(b) & 31); }
inline double shiftRightZero(double a, double b) { return uint32_t(toInt32(a)) >> (toInt32(b) & 31); }

}  // namespace rng
