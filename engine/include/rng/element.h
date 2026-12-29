// Element tree: the immutable description of UI that components return.
#pragma once

#include "rng/style.h"
#include "rng/value.h"

namespace rng {

struct Element;

// What a component returns and what `children` holds: an element or nothing.
class Node {
 public:
  Node() = default;
  Node(std::nullopt_t) {}
  Node(std::shared_ptr<const Element> e) : e_(std::move(e)) {}
  const Element* get() const { return e_.get(); }
  const Element* operator->() const { return e_.get(); }
  explicit operator bool() const { return static_cast<bool>(e_); }
  friend bool operator==(const Node& a, const Node& b) { return a.e_ == b.e_; }

 private:
  std::shared_ptr<const Element> e_;
};
inline bool truthy(const Node& n) { return static_cast<bool>(n); }

enum class HostKind : uint8_t { View, Text, RawText, Pressable, Scroll, Image };
enum class ResizeMode : uint8_t { Cover, Contain, Stretch, Center };

struct PressState {
  bool pressed = false;
};

struct HostProps {
  Style style;
  std::optional<String> testID;
  // Pressable
  Fn<Style(bool)> pressStyle;  // style={({pressed}) => ...}; re-evaluated natively
  Fn<void()> onPress, onPressIn, onPressOut, onLongPress;
  bool disabled = false;
  // Scroll
  Style contentStyle;
  bool horizontal = false;
  // Text
  double numberOfLines = 0;
  // Image
  String source;
  ResizeMode resizeMode = ResizeMode::Cover;
  // SafeAreaView
  bool safeArea = false;
};

struct Element {
  enum class Kind : uint8_t { Host, Component, Fragment };
  Kind kind = Kind::Fragment;
  std::optional<String> key;
  std::vector<Node> children;  // null entries keep their slot, as in React

  HostKind host = HostKind::View;
  HostProps props;
  String text;  // RawText

  using AnyFn = void (*)();
  AnyFn component = nullptr;  // identity of the component type
  std::shared_ptr<const void> componentProps;
  Node (*invoke)(const Element&) = nullptr;
};

template <class Init>
Node host(HostKind kind, std::vector<Node> children, Init&& init) {
  auto e = std::make_shared<Element>();
  e->kind = Element::Kind::Host;
  e->host = kind;
  e->children = std::move(children);
  init(*e);
  return Node(std::move(e));
}

template <class Props>
Node component(Node (*fn)(const Ref<Props>&), Ref<Props> props, std::optional<String> key = {}) {
  auto e = std::make_shared<Element>();
  e->kind = Element::Kind::Component;
  e->key = std::move(key);
  e->component = reinterpret_cast<Element::AnyFn>(fn);
  e->componentProps = std::move(props);
  e->invoke = [](const Element& self) {
    return reinterpret_cast<Node (*)(const Ref<Props>&)>(self.component)(
        std::const_pointer_cast<Props>(std::static_pointer_cast<const Props>(self.componentProps)));
  };
  return Node(std::move(e));
}

Node fragment(std::vector<Node> children, std::optional<String> key = {});

// JSX children. Null, undefined and booleans render nothing.
Node text(String s);
inline Node child(Node n) { return n; }
inline Node child(const String& s) { return s.empty() ? Node() : text(s); }
inline Node child(double v) { return text(numberToString(v)); }
inline Node child(bool) { return {}; }
Node child(const Array<Node>& list);
template <class T>
Node child(const std::optional<T>& v) { return v ? child(*v) : Node(); }

}  // namespace rng
