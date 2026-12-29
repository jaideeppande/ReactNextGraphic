#include "rng/engine.h"

#include "internal.h"
#include "stb_image.h"

namespace rng {

static Engine::Impl* gCurrent = nullptr;

Engine::Impl& Engine::Impl::current() {
  if (!gCurrent) panic("no engine is running");
  return *gCurrent;
}

Engine::Impl::Impl(Host h, Node (*r)()) : host(std::move(h)), root(r), yogaConfig(YGConfigNew()), fonts(host) {
  if (gCurrent) panic("only one engine can run per process");
  gCurrent = this;
}

Engine::Impl::~Impl() {
  if (tree) unmount(*tree);
  tree.reset();
  YGConfigFree(yogaConfig);
  gCurrent = nullptr;
}

const ImageData* Engine::Impl::image(const std::string& name) {
  auto& slot = images[name];
  if (slot) return slot.get();
  slot = std::make_unique<ImageData>();
  const std::vector<uint8_t> file = host.loadAsset(name);
  int channels;
  stbi_uc* px = file.empty() ? nullptr : stbi_load_from_memory(file.data(), int(file.size()), &slot->width, &slot->height, &channels, 4);
  if (!px) {
    log("cannot load image \"" + name + "\"");
    slot->width = slot->height = 0;
    return slot.get();
  }
  slot->rgba.assign(px, px + size_t(slot->width) * size_t(slot->height) * 4);
  stbi_image_free(px);
  for (size_t i = 0; i < slot->rgba.size(); i += 4)
    for (size_t c = 0; c < 3; c++) slot->rgba[i + c] = uint8_t((slot->rgba[i + c] * slot->rgba[i + 3] + 127) / 255);
  return slot.get();
}

void Engine::Impl::schedule() {
  if (host.requestFrame) host.requestFrame();
}

void Engine::Impl::forget(RenderNode* n) {
  animatedNodes.erase(n);
  flinging.erase(n);
  if (pointer.press == n) pointer.press = nullptr;
  if (pointer.scrolling == n) pointer.scrolling = nullptr;
  std::erase(pointer.scrollers, n);
}

static void readLayout(RenderNode& n, YGNodeRef y) {
  n.frame = {YGNodeLayoutGetLeft(y), YGNodeLayoutGetTop(y), YGNodeLayoutGetWidth(y), YGNodeLayoutGetHeight(y)};
  for (RenderNode* c : n.children)
    if (c->yoga && YGNodeGetOwner(c->yoga) == y) readLayout(*c, c->yoga);
  if (n.kind == HostKind::Scroll && n.element) {
    const bool h = n.props().horizontal;
    n.scroll.max = std::max(0.f, h ? n.content->frame.w - n.frame.w : n.content->frame.h - n.frame.h);
    n.scroll.offset = std::min(n.scroll.offset, n.scroll.max);
  }
}

void Engine::Impl::layout() {
  YGNodeRef y = tree->node->yoga;
  YGNodeStyleSetWidth(y, width);
  YGNodeStyleSetHeight(y, height);
  YGNodeCalculateLayout(y, width, height, YGDirectionLTR);
  readLayout(*tree->node, y);
  layoutDirty = false;
  paintDirty = true;
}

void Engine::Impl::runTimers() {
  std::vector<double> due;
  for (const Timer& t : timers) if (t.due <= now) due.push_back(t.id);
  for (const double id : due) {
    const auto it = std::find_if(timers.begin(), timers.end(), [&](const Timer& t) { return t.id == id; });
    if (it == timers.end()) continue;  // cleared by an earlier timer
    const Fn<void()> fn = it->fn;
    if (it->interval < 0) timers.erase(it);
    else it->due = std::max(it->due + it->interval, now);
    fn();
  }
}

void Engine::Impl::tickAnimations() {
  if (animations.empty()) return;
  // Ticking may start or stop animations; new ones begin on the next frame's list.
  const auto active = std::exchange(animations, {});
  for (const auto& a : active)
    if (a->tick(now)) animations.push_back(a);
  std::vector<std::shared_ptr<AnimationImpl>> unique;  // restarted ones are listed twice
  for (auto& a : animations)
    if (std::find(unique.begin(), unique.end(), a) == unique.end()) unique.push_back(a);
  animations = std::move(unique);
  for (RenderNode* n : animatedNodes) n->resolveAnimated();
}

// ---------------------------------------------------------------- public API

Engine::Engine(Host host, Node (*root)()) : impl_(std::make_unique<Impl>(std::move(host), root)) {}
Engine::~Engine() = default;

void Engine::resize(float width, float height, float scale, EdgeInsets insets) {
  Impl& e = *impl_;
  e.width = width;
  e.height = height;
  e.scale = scale;
  e.insets = insets;
  YGConfigSetPointScaleFactor(e.yogaConfig, scale);
  if (e.tree) {
    // Dimensions and insets can be read anywhere, so start from the root.
    std::function<void(Instance&)> visit = [&](Instance& i) {
      if (i.element->kind == Element::Kind::Component) e.invalidate(&i);
      if (i.node && i.node->element && i.node->props().safeArea) {
        const Style s = std::exchange(i.node->style, nullptr);
        i.node->setStyle(style({{P::flexGrow, sv::num(0)}}));  // force re-resolution
        i.node->setStyle(s);
      }
      for (auto& c : i.children) visit(*c);
    };
    visit(*e.tree);
  }
  e.layoutDirty = true;
  e.schedule();
}

void Engine::touch(const Touch& t) {
  if (impl_->tree) impl_->touch(t);
}

bool Engine::frame(double now) {
  Impl& e = *impl_;
  e.now = now;
  if (e.width <= 0 || e.height <= 0) return false;
  if (!e.tree) e.mountRoot();
  e.runTimers();
  e.tickInput();
  e.tickAnimations();
  for (int pass = 0;; pass++) {
    e.flushRenders();
    if (e.layoutDirty) e.layout();
    if (e.effects.empty() && e.dirty.empty()) break;
    if (pass == 50) panic("too many re-renders: an effect sets state on every render");
    while (!e.effects.empty()) {
      const auto run = std::move(e.effects.front().run);
      e.effects.erase(e.effects.begin());
      run();
    }
  }
  if (!e.paintDirty) return false;
  e.paint();
  e.paintDirty = false;
  return true;
}

bool Engine::needsFrame() const {
  const Impl& e = *impl_;
  return !e.tree || e.layoutDirty || e.paintDirty || !e.dirty.empty() || !e.animations.empty() ||
         !e.timers.empty() || !e.flinging.empty() || e.pointer.press;
}

const DisplayList& Engine::displayList() const { return impl_->display; }
uint64_t Engine::componentRenders() const { return impl_->renders; }

// ---------------------------------------------------------------- introspection

static std::string textOf(const RenderNode& n) {
  if (n.kind == HostKind::RawText) return n.rawText;
  std::string s;
  for (const RenderNode* c : n.children) s += textOf(*c);
  return s;
}

std::string Engine::dump() const {
  std::string out;
  std::function<void(const RenderNode&, int)> visit = [&](const RenderNode& n, int depth) {
    static const char* const names[] = {"View", "Text", "RawText", "Pressable", "ScrollView", "Image"};
    char line[96];
    std::snprintf(line, sizeof line, "%*s%s %g,%g %gx%g", depth * 2, "", names[int(n.kind)], double(n.frame.x), double(n.frame.y), double(n.frame.w), double(n.frame.h));
    out += line;
    if (n.element && n.props().testID) out += " #" + n.props().testID->utf8();
    if (n.kind == HostKind::Text) out += " \"" + textOf(n) + "\"";
    out += "\n";
    if (n.kind != HostKind::Text) for (const RenderNode* c : n.children) visit(*c, depth + 1);
  };
  if (impl_->tree) visit(*impl_->tree->node, 0);
  return out;
}

static std::optional<Rect> find(const RenderNode& n, const Affine& parent, const std::function<bool(const RenderNode&)>& match) {
  const Affine m = parent * nodeTransform(n);
  if (match(n)) {
    Rect r{INFINITY, INFINITY, 0, 0};
    float x1 = -INFINITY, y1 = -INFINITY;
    for (int i = 0; i < 4; i++) {
      float x, y;
      m.apply(i & 1 ? n.frame.w : 0, i & 2 ? n.frame.h : 0, x, y);
      r.x = std::min(r.x, x); r.y = std::min(r.y, y);
      x1 = std::max(x1, x); y1 = std::max(y1, y);
    }
    r.w = x1 - r.x;
    r.h = y1 - r.y;
    return r;
  }
  if (n.kind == HostKind::Text) return std::nullopt;
  for (const RenderNode* c : n.children)
    if (auto r = find(*c, m, match)) return r;
  return std::nullopt;
}

std::optional<Rect> Engine::findText(const std::string& text) const {
  if (!impl_->tree) return std::nullopt;
  return find(*impl_->tree->node, {}, [&](const RenderNode& n) { return n.kind == HostKind::Text && textOf(n) == text; });
}

std::optional<Rect> Engine::findTestID(const std::string& id) const {
  if (!impl_->tree) return std::nullopt;
  return find(*impl_->tree->node, {}, [&](const RenderNode& n) { return n.element && n.props().testID && n.props().testID->utf8() == id; });
}

// ---------------------------------------------------------------- runtime services

Ref<WindowDimensions> useWindowDimensions() {
  const auto& e = Engine::Impl::current();
  return std::make_shared<WindowDimensions>(WindowDimensions{e.width, e.height, e.scale, 1});
}
Ref<EdgeInsets> useSafeAreaInsets() { return std::make_shared<EdgeInsets>(Engine::Impl::current().insets); }
String platformOS() { return Engine::Impl::current().host.platform; }

double setTimeout(Fn<void()> f, double ms) {
  auto& e = Engine::Impl::current();
  e.timers.push_back({e.nextTimer, e.now + std::max(ms, 0.0), -1, std::move(f)});
  e.schedule();
  return e.nextTimer++;
}
double setInterval(Fn<void()> f, double ms) {
  auto& e = Engine::Impl::current();
  ms = std::max(ms, 1.0);
  e.timers.push_back({e.nextTimer, e.now + ms, ms, std::move(f)});
  e.schedule();
  return e.nextTimer++;
}
void clearTimer(std::optional<double> id) {
  if (id) std::erase_if(Engine::Impl::current().timers, [&](const Timer& t) { return t.id == *id; });
}

}  // namespace rng
