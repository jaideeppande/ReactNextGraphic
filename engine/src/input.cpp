// Touch handling: hit testing, presses, scrolling and flings. Runs without involving
// component code until a handler has to be called.
#include "internal.h"

namespace rng {

namespace {

constexpr float kSlop = 8;             // dp a finger may drift before a press becomes a drag
constexpr float kPressRetention = 20;  // dp around a pressable that still count as inside
constexpr double kLongPress = 500;     // ms
constexpr double kFriction = 0.998;    // fling velocity kept per ms

// Path from the root to the topmost node under the point.
bool hit(RenderNode& n, float x, float y, std::vector<RenderNode*>& path) {
  if (!n.yoga || YGNodeStyleGetDisplay(n.yoga) == YGDisplayNone) return false;
  const auto inv = nodeTransform(n).inverse();
  if (!inv) return false;
  float lx, ly;
  inv->apply(x, y, lx, ly);
  const bool inside = lx >= 0 && ly >= 0 && lx < n.frame.w && ly < n.frame.h;
  if (n.visual.clip && !inside) return false;
  path.push_back(&n);
  if (n.kind != HostKind::Text) {
    const auto order = paintOrder(n);
    for (auto it = order.rbegin(); it != order.rend(); ++it)
      if (hit(**it, lx, ly, path)) return true;
  }
  if (inside) return true;
  path.pop_back();
  return false;
}

bool isInside(const RenderNode& n, float x, float y, float margin) {
  std::vector<const RenderNode*> chain;
  for (const RenderNode* p = &n; p; p = p->parent) chain.push_back(p);
  for (auto it = chain.rbegin(); it != chain.rend(); ++it) {
    const auto inv = nodeTransform(**it).inverse();
    if (!inv) return false;
    float lx, ly;
    inv->apply(x, y, lx, ly);
    x = lx;
    y = ly;
  }
  return x >= -margin && y >= -margin && x < n.frame.w + margin && y < n.frame.h + margin;
}

void call(const Fn<void()>& handler) {
  const Fn<void()> keep = handler;  // the handler may unmount the node that owns it
  if (keep) keep();
}

}  // namespace

void Engine::Impl::setPressed(RenderNode* n, bool pressed) {
  if (n->pressed == pressed) return;
  n->pressed = pressed;
  n->refreshPressStyle();
  schedule();
  call(pressed ? n->props().onPressIn : n->props().onPressOut);
}

void Engine::Impl::setScroll(RenderNode* n, float offset) {
  offset = std::clamp(offset, 0.f, n->scroll.max);
  if (offset == n->scroll.offset) return;
  n->scroll.offset = offset;
  paintDirty = true;
}

void Engine::Impl::touch(const Touch& t) {
  Pointer& p = pointer;
  schedule();
  if (t.phase == Touch::Phase::Down) {
    if (p.id != -1) return;  // one finger at a time
    p = {};
    p.id = t.id;
    p.startX = t.x;
    p.startY = t.y;
    p.startTime = t.time;
    std::vector<RenderNode*> path;
    hit(*tree->node, t.x, t.y, path);
    bool caught = false;
    for (auto it = path.rbegin(); it != path.rend(); ++it) {
      RenderNode* n = *it;
      if (n->kind == HostKind::Scroll) {
        p.scrollers.push_back(n);
        if (flinging.erase(n)) caught = true;
      } else if (n->kind == HostKind::Pressable && !p.press && p.scrollers.empty() && !n->props().disabled) {
        p.press = n;
      }
    }
    if (caught) p.press = nullptr;  // touching a moving list only stops it
    if (p.press) {
      p.inside = true;
      setPressed(p.press, true);
    }
    return;
  }
  if (t.id != p.id) return;

  // The release counts as movement too: on a busy device it may be the only sample after Down.
  if (t.phase != Touch::Phase::Cancel) {
    if (!p.scrolling) {
      const float dx = std::fabs(t.x - p.startX), dy = std::fabs(t.y - p.startY);
      for (RenderNode* s : p.scrollers) {
        const bool horizontal = s->props().horizontal;
        if (s->scroll.max <= 0 || (horizontal ? dx : dy) < kSlop || (horizontal ? dx < dy : dy < dx)) continue;
        p.scrolling = s;
        p.grabOffset = s->scroll.offset;
        // Scrolling starts at the slop boundary, however far this first sample is past it.
        const float start = horizontal ? p.startX : p.startY;
        p.grabPos = start + std::copysign(kSlop, (horizontal ? t.x : t.y) - start);
        p.samples.push_back({p.startTime, start});
        if (p.press) {
          RenderNode* n = std::exchange(p.press, nullptr);
          setPressed(n, false);
        }
        break;
      }
    }
    if (p.scrolling) {
      const float pos = p.scrolling->props().horizontal ? t.x : t.y;
      p.samples.push_back({t.time, pos});
      setScroll(p.scrolling, p.grabOffset - (pos - p.grabPos));
    } else if (p.press) {
      const bool inside = isInside(*p.press, t.x, t.y, kPressRetention);
      if (inside != p.inside) {
        p.inside = inside;
        setPressed(p.press, inside);
      }
    }
    if (t.phase == Touch::Phase::Move) return;
  }

  // Up or Cancel. Clear the pointer first: handlers may tear down the tree.
  Pointer done = std::exchange(p, {});
  if (done.scrolling && t.phase == Touch::Phase::Up) {
    std::erase_if(done.samples, [&](const Pointer::Sample& s) { return t.time - s.t > 100; });
    if (done.samples.size() >= 2) {
      const auto &a = done.samples.front(), &b = done.samples.back();
      const float v = b.t > a.t ? -(b.pos - a.pos) / float(b.t - a.t) : 0;
      if (std::fabs(v) > 0.05f) {
        done.scrolling->scroll.velocity = v;
        flinging.insert(done.scrolling);
        lastFling = now;
      }
    }
  }
  if (done.press) {
    p.press = done.press;  // forget() clears it if onPressOut unmounts the node
    setPressed(done.press, false);
    RenderNode* target = std::exchange(p.press, nullptr);
    if (target && done.inside && !done.longPressed && t.phase == Touch::Phase::Up) call(target->props().onPress);
  }
}

void Engine::Impl::tickInput() {
  if (pointer.press && pointer.inside && !pointer.longPressed && pointer.press->props().onLongPress &&
      now - pointer.startTime >= kLongPress) {
    pointer.longPressed = true;  // the release no longer counts as a press
    call(pointer.press->props().onLongPress);
  }
  const float dt = float(now - lastFling);
  lastFling = now;
  if (dt <= 0) return;
  for (auto it = flinging.begin(); it != flinging.end();) {
    ScrollState& s = (*it)->scroll;
    // Exact integral of the decaying velocity over dt.
    const float decay = float(std::pow(kFriction, dt));
    const float before = s.offset;
    setScroll(*it, s.offset + s.velocity * (decay - 1) / float(std::log(kFriction)));
    s.velocity *= decay;
    if (std::fabs(s.velocity) < 0.02f || s.offset == before) it = flinging.erase(it);
    else ++it;
  }
}

}  // namespace rng
