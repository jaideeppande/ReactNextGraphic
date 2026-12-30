#include "rng/value.h"

#include <chrono>
#include <cstdio>
#include <cstdlib>
#include <random>

#ifdef __ANDROID__
#include <android/log.h>
#endif

namespace rng {

void log(const std::string& message) {
#ifdef __ANDROID__
  __android_log_print(ANDROID_LOG_INFO, "rng", "%s", message.c_str());
#else
  std::fprintf(stderr, "[rng] %s\n", message.c_str());
#endif
}

void panic(const std::string& message) {
  log("fatal: " + message);
  std::abort();
}

namespace {

// Byte offset of UTF-16 index `units`, clamped to the end of the string.
size_t byteOffset(const std::string& s, double units) {
  size_t i = 0;
  double u = 0;
  while (i < s.size() && u < units) {
    const unsigned char c = static_cast<unsigned char>(s[i]);
    const size_t n = c < 0x80 ? 1 : c < 0xE0 ? 2 : c < 0xF0 ? 3 : 4;
    u += n == 4 ? 2 : 1;
    i += n;
  }
  return std::min(i, s.size());
}

double utf16Length(std::string_view s) {
  double n = 0;
  for (const char ch : s) {
    const unsigned char c = static_cast<unsigned char>(ch);
    if ((c & 0xC0) != 0x80) n += c >= 0xF0 ? 2 : 1;
  }
  return n;
}

bool isSpace(char c) { return c == ' ' || (c >= '\t' && c <= '\r'); }

}  // namespace

const std::string& String::utf8() const {
  static const std::string kEmpty;
  return p_ ? *p_ : kEmpty;
}

double String::length() const { return utf16Length(utf8()); }

String String::toUpperCase() const {
  std::string s = utf8();
  for (char& c : s)
    if (c >= 'a' && c <= 'z') c = char(c - 32);
  return s;
}

String String::toLowerCase() const {
  std::string s = utf8();
  for (char& c : s)
    if (c >= 'A' && c <= 'Z') c = char(c + 32);
  return s;
}

String String::trim() const {
  const std::string& s = utf8();
  size_t a = 0, b = s.size();
  while (a < b && isSpace(s[a])) a++;
  while (b > a && isSpace(s[b - 1])) b--;
  return s.substr(a, b - a);
}

bool String::endsWith(const String& o) const {
  const std::string &s = utf8(), &e = o.utf8();
  return s.size() >= e.size() && s.compare(s.size() - e.size(), e.size(), e) == 0;
}

double String::indexOf(const String& o) const {
  const size_t at = utf8().find(o.utf8());
  return at == std::string::npos ? -1 : utf16Length(std::string_view(utf8()).substr(0, at));
}

String String::slice(double from, double to) const {
  const double n = length();
  auto clamp = [n](double v) { return v < 0 ? std::max(0.0, n + v) : std::min(v, n); };
  const double a = clamp(from), b = clamp(to);
  if (a >= b) return String();
  const size_t i = byteOffset(utf8(), a);
  return utf8().substr(i, byteOffset(utf8(), b) - i);
}

std::optional<String> String::at(double i) const {
  if (!(i >= 0) || i >= length()) return std::nullopt;
  return slice(i, i + 1);
}

String String::charAt(double i) const { return at(i).value_or(String()); }

String String::repeat(double n) const {
  std::string out;
  for (double i = 0; i < n; i++) out += utf8();
  return out;
}

static std::string padding(double missing, const String& fill) {
  if (missing <= 0 || fill.empty()) return {};
  return fill.repeat(std::ceil(missing / fill.length())).slice(0, missing).utf8();
}

String String::padStart(double w, const String& f) const { return padding(w - length(), f) + utf8(); }
String String::padEnd(double w, const String& f) const { return utf8() + padding(w - length(), f); }

String String::replace(const String& from, const String& to) const {
  std::string s = utf8();
  const size_t at = s.find(from.utf8());
  if (at != std::string::npos) s.replace(at, from.utf8().size(), to.utf8());
  return s;
}

String String::replaceAll(const String& from, const String& to) const {
  if (from.empty()) return *this;
  std::string s = utf8();
  for (size_t at = 0; (at = s.find(from.utf8(), at)) != std::string::npos; at += to.utf8().size())
    s.replace(at, from.utf8().size(), to.utf8());
  return s;
}

Array<String> String::split(const String& sep) const {
  Array<String> out;
  const std::string& s = utf8();
  if (sep.empty()) {
    for (size_t i = 0; i < s.size();) {
      const size_t next = byteOffset(s.substr(i, 4), 1);
      out.push(s.substr(i, next));
      i += next;
    }
    return out;
  }
  size_t start = 0;
  for (size_t at; (at = s.find(sep.utf8(), start)) != std::string::npos; start = at + sep.utf8().size())
    out.push(s.substr(start, at - start));
  out.push(s.substr(start));
  return out;
}

std::string numberToString(double v) {
  if (std::isnan(v)) return "NaN";
  if (std::isinf(v)) return v < 0 ? "-Infinity" : "Infinity";
  if (v == 0) return "0";
  char buf[40];
  if (std::fabs(v) < 1e15 && v == std::trunc(v)) {
    std::snprintf(buf, sizeof buf, "%.0f", v);
    return buf;
  }
  // Shortest digits that round-trip, then laid out by the ECMAScript rules.
  int precision = 0;
  do std::snprintf(buf, sizeof buf, "%.*e", precision, v);
  while (std::strtod(buf, nullptr) != v && ++precision < 17);
  std::string digits;
  const char* p = buf;
  std::string out;
  if (*p == '-') { out = "-"; p++; }
  for (; *p && *p != 'e'; p++)
    if (*p != '.' && *p != ',') digits += *p;
  const int exp = std::atoi(p + 1), k = int(digits.size()), n = exp + 1;
  if (k <= n && n <= 21) return out + digits + std::string(size_t(n - k), '0');
  if (0 < n && n <= 21) return out + digits.substr(0, size_t(n)) + "." + digits.substr(size_t(n));
  if (-6 < n && n <= 0) return out + "0." + std::string(size_t(-n), '0') + digits;
  out += digits[0];
  if (k > 1) out += "." + digits.substr(1);
  return out + (exp < 0 ? "e-" : "e+") + std::to_string(std::abs(exp));
}

String toFixed(double v, double digits) {
  if (!std::isfinite(v)) return numberToString(v);
  const int d = int(std::clamp(digits, 0.0, 100.0));
  char buf[440];
  // JavaScript rounds exact ties away from zero, printf to even. Only a multiple of
  // 2^-(d+1) can be a tie, and those print exactly with d+1 digits.
  const double scaled = std::ldexp(v, d + 1);
  if (scaled == std::trunc(scaled)) {
    const int n = std::snprintf(buf, sizeof buf, "%.*f", d + 1, v);
    if (buf[n - 1] == '5') v = std::nextafter(v, v < 0 ? -INFINITY : INFINITY);
  }
  std::snprintf(buf, sizeof buf, "%.*f", d, v);
  return buf;
}

double parseNumber(const String& s) {
  const std::string t = s.trim().utf8();
  if (t.empty()) return 0;
  char* end;
  const double v = std::strtod(t.c_str(), &end);
  return *end ? NAN : v;
}

double parseFloatPrefix(const String& s) {
  const std::string t = s.trim().utf8();
  char* end;
  const double v = std::strtod(t.c_str(), &end);
  return end == t.c_str() ? NAN : v;
}

double parseIntPrefix(const String& s) {
  const std::string t = s.trim().utf8();
  size_t i = !t.empty() && (t[0] == '-' || t[0] == '+') ? 1 : 0;
  const size_t start = i;
  double v = 0;
  for (; i < t.size() && t[i] >= '0' && t[i] <= '9'; i++) v = v * 10 + (t[i] - '0');
  if (i == start) return NAN;
  return t[0] == '-' ? -v : v;
}

double math::random() {
  static std::mt19937_64 rng{std::random_device{}()};
  return std::uniform_real_distribution<double>(0, 1)(rng);
}

double dateNow() {
  using namespace std::chrono;
  return double(duration_cast<milliseconds>(system_clock::now().time_since_epoch()).count());
}

int32_t toInt32(double v) {
  if (!std::isfinite(v)) return 0;
  const double wrapped = std::fmod(std::trunc(v), 4294967296.0);  // in (-2^32, 2^32)
  return int32_t(uint32_t(int64_t(wrapped)));
}

}  // namespace rng
