#pragma once

#include <yoga/Yoga.h>

#include <map>
#include <set>
#include <unordered_map>

#include "rng/engine.h"
#include "text.h"

namespace rng {

struct RenderNode;

// ---------------------------------------------------------------- component tree

// A mounted element. Owns hooks (components) or a render node (hosts).
struct Instance {
  Node element;
  Instance* parent = nullptr;
  int depth = 0;
  size_t slot = 0;  // position among siblings, the identity of unkeyed children
  std::vector<std::unique_ptr<Instance>> children;
  std::vector<std::unique_ptr<detail::Hook>> hooks;
  size_t hookCursor = 0;
  bool rendered = false, dirty = false;
  std::unique_ptr<RenderNode> node;
};

// ---------------------------------------------------------------- render tree

// Paint-only style, resolved from declarations. Animated entries are re-resolved
// every frame an animation runs.
struct Visual {
  uint32_t background = 0, borderColor = 0x000000FF, shadowColor = 0x000000FF;
  float radii[4] = {};
  float opacity = 1, zIndex = 0;
  float shadowOpacity = 0, shadowRadius = 0, shadowX = 0, shadowY = 0;
  float tx = 0, ty = 0, sx = 1, sy = 1, rotate = 0;  // degrees
  bool clip = false;
  bool hasTransform() const { return tx || ty || sx != 1 || sy != 1 || rotate; }
};

struct TextOverrides {
  std::optional<float> size, lineHeight, letterSpacing;
  std::optional<int> weight;
  std::optional<bool> italic;
  std::optional<uint8_t> decoration, transform;
  std::optional<uint32_t> color;
  TextAlign align = TextAlign::Left;
  void applyTo(TextStyle& s) const;
};

struct ScrollState {
  float offset = 0, velocity = 0;  // dp, dp/ms
  float max = 0;
  bool dragging = false;
};

struct RenderNode {
  RenderNode(Engine::Impl& engine, HostKind kind);
  ~RenderNode();
  RenderNode(const RenderNode&) = delete;

  Engine::Impl& engine;
  HostKind kind;
  YGNodeRef yoga = nullptr;  // null for raw text and for <Text> nested in <Text>
  RenderNode* parent = nullptr;
  std::vector<RenderNode*> children;
  std::unique_ptr<RenderNode> content;  // Scroll: container that holds the children

  Node element;  // keeps props alive
  Style style;
  Visual visual;
  bool animated = false;
  Rect frame;

  // Text
  TextOverrides textStyle;
  std::string rawText;
  std::vector<TextRun> runs;
  bool runsDirty = true;
  TextLayout textLayout;
  float textLayoutWidth = -1;

  ScrollState scroll;
  bool pressed = false;
  const ImageData* image = nullptr;

  const HostProps& props() const { return element->props; }
  void setElement(const Node& e);
  void setStyle(const Style& s);
  void refreshPressStyle();
  void resolveAnimated();
  void setChildren(std::vector<RenderNode*> next);
  RenderNode* textRoot();
  void markTextDirty();
  const TextLayout& layoutText(float maxWidth);

 private:
  void applyLayoutStyle();
  void applyPaintStyle();
};

// ---------------------------------------------------------------- engine

struct Timer {
  double id, due, interval;  // interval < 0: one-shot
  Fn<void()> fn;
};

struct Affine {
  float a = 1, b = 0, c = 0, d = 1, tx = 0, ty = 0;
  Affine operator*(const Affine& o) const {
    return {a * o.a + c * o.b, b * o.a + d * o.b, a * o.c + c * o.d, b * o.c + d * o.d,
            a * o.tx + c * o.ty + tx, b * o.tx + d * o.ty + ty};
  }
  void apply(float x, float y, float& ox, float& oy) const {
    ox = a * x + c * y + tx;
    oy = b * x + d * y + ty;
  }
  std::optional<Affine> inverse() const;
};
// Node-local space to its parent's space (parent scroll offset included).
Affine nodeTransform(const RenderNode& n);
std::vector<RenderNode*> paintOrder(const RenderNode& n);

struct Engine::Impl {
  Impl(Host host, Node (*root)());
  ~Impl();
  static Impl& current();

  Host host;
  Node (*root)();
  double now = 0;
  float width = 0, height = 0, scale = 1;
  EdgeInsets insets;
  YGConfigRef yogaConfig;
  Fonts fonts;
  GlyphAtlas atlas;
  DisplayList display;
  std::map<std::string, std::unique_ptr<ImageData>> images;
  const ImageData* image(const std::string& name);

  // Reconciler (reconciler.cpp)
  std::unique_ptr<Instance> tree;
  Instance* rendering = nullptr;
  std::vector<Instance*> dirty;
  struct QueuedEffect { Instance* owner; detail::EffectHook* hook; };
  std::vector<QueuedEffect> effects;
  uint64_t renders = 0;
  void invalidate(Instance* i);
  void mountRoot();
  void runEffects();
  void flushRenders();
  bool update(Instance& i, const Node& next);  // true: host children changed
  bool renderComponent(Instance& i);
  bool reconcileChildren(Instance& i, const std::vector<Node>& next);
  void unmount(Instance& i);
  void commitHostChildren(Instance& host);

  // Frame (engine.cpp)
  bool layoutDirty = true, paintDirty = true;
  void schedule();
  void layout();
  void paint();
  void forget(RenderNode* n);

  // Timers and animations
  std::vector<Timer> timers;
  double nextTimer = 1;
  std::vector<std::shared_ptr<AnimationImpl>> animations;
  std::set<RenderNode*> animatedNodes;
  void runTimers();
  void tickAnimations();

  // Input (input.cpp)
  struct Pointer {
    int id = -1;
    float startX = 0, startY = 0;
    double startTime = 0;
    RenderNode* press = nullptr;
    bool inside = false, longPressed = false;
    std::vector<RenderNode*> scrollers;  // innermost first
    RenderNode* scrolling = nullptr;
    float grabOffset = 0, grabPos = 0;
    struct Sample { double t; float pos; };
    std::vector<Sample> samples;
  } pointer;
  std::set<RenderNode*> flinging;
  double lastFling = 0;
  void touch(const Touch& t);
  void setPressed(RenderNode* n, bool pressed);
  void tickInput();
  void setScroll(RenderNode* n, float offset);
};

}  // namespace rng
