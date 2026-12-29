// Walks the render tree and emits the display list.
#include <cstring>

#include "internal.h"

namespace rng {

std::optional<Affine> Affine::inverse() const {
  const float det = a * d - b * c;
  if (std::fabs(det) < 1e-9f) return std::nullopt;
  const Affine i{d / det, -b / det, -c / det, a / det, 0, 0};
  return Affine{i.a, i.b, i.c, i.d, -(i.a * tx + i.c * ty), -(i.b * tx + i.d * ty)};
}

Affine nodeTransform(const RenderNode& n) {
  Affine m{1, 0, 0, 1, n.frame.x, n.frame.y};
  if (n.parent && n.parent->kind == HostKind::Scroll) {
    (n.parent->props().horizontal ? m.tx : m.ty) -= n.parent->scroll.offset;
  }
  const Visual& v = n.visual;
  if (!v.hasTransform()) return m;
  const float cx = n.frame.w / 2, cy = n.frame.h / 2;
  const float r = v.rotate * float(M_PI) / 180, c = std::cos(r), s = std::sin(r);
  const Affine local{c * v.sx, s * v.sx, -s * v.sy, c * v.sy, cx + v.tx, cy + v.ty};
  return m * local * Affine{1, 0, 0, 1, -cx, -cy};
}

std::vector<RenderNode*> paintOrder(const RenderNode& n) {
  std::vector<RenderNode*> order = n.children;
  std::stable_sort(order.begin(), order.end(), [](const RenderNode* a, const RenderNode* b) {
    return a->visual.zIndex < b->visual.zIndex;
  });
  return order;
}

namespace {

struct Clip {
  float x0, y0, x1, y1;
  float round[4], radii[4];
  bool empty() const { return x0 >= x1 || y0 >= y1; }
};

struct Painter {
  Engine::Impl& e;
  DisplayList& out;
  bool atlasFull = false;

  Quad& quad(QuadMode mode, const Affine& m, const Clip& clip, float x, float y, float w, float h) {
    if (out.batches.empty()) out.batches.push_back({0, 0, -1});
    out.batches.back().count++;
    Quad& q = out.quads.emplace_back();
    q = {};
    const float rect[] = {x, y, w, h}, mat[] = {m.a, m.b, m.c, m.d};
    std::memcpy(q.rect, rect, sizeof rect);
    std::memcpy(q.matrix, mat, sizeof mat);
    q.translate[0] = m.tx;
    q.translate[1] = m.ty;
    q.mode = float(mode);
    q.clip[0] = clip.x0; q.clip[1] = clip.y0; q.clip[2] = clip.x1; q.clip[3] = clip.y1;
    std::memcpy(q.roundClip, clip.round, sizeof clip.round);
    std::memcpy(q.roundClipRadii, clip.radii, sizeof clip.radii);
    return q;
  }

  static void setColor(uint8_t (&dst)[4], uint32_t rgba, float opacity) {
    dst[0] = uint8_t(rgba >> 24);
    dst[1] = uint8_t(rgba >> 16);
    dst[2] = uint8_t(rgba >> 8);
    dst[3] = uint8_t(std::lround(float(rgba & 0xFF) * std::clamp(opacity, 0.f, 1.f)));
  }

  static void bounds(const Affine& m, float w, float h, float (&b)[4]) {
    b[0] = b[1] = INFINITY;
    b[2] = b[3] = -INFINITY;
    for (int i = 0; i < 4; i++) {
      float x, y;
      m.apply(i & 1 ? w : 0, i & 2 ? h : 0, x, y);
      b[0] = std::min(b[0], x); b[1] = std::min(b[1], y);
      b[2] = std::max(b[2], x); b[3] = std::max(b[3], y);
    }
  }

  void node(RenderNode& n, const Affine& parent, float opacity, Clip clip) {
    const Visual& v = n.visual;
    opacity *= v.opacity;
    if (opacity <= 0 || !n.yoga || YGNodeStyleGetDisplay(n.yoga) == YGDisplayNone) return;
    const Affine m = parent * nodeTransform(n);
    float b[4];
    bounds(m, n.frame.w, n.frame.h, b);
    const bool visible = b[0] < clip.x1 && b[2] > clip.x0 && b[1] < clip.y1 && b[3] > clip.y0;
    if (!visible && v.clip) return;

    float radii[4];
    cornerRadii(n, radii);
    if (v.shadowOpacity > 0 && (v.background & 0xFF)) shadow(n, m, clip, radii, opacity);
    if (visible) {
      box(n, m, clip, radii, opacity);
      if (n.kind == HostKind::Text) text(n, m, clip, opacity);
      if (n.kind == HostKind::Image && n.image) image(n, m, clip, radii, opacity);
    }
    if (n.kind == HostKind::Text) return;

    if (v.clip) {
      const bool rounded = radii[0] || radii[1] || radii[2] || radii[3];
      // Clips are axis-aligned in device space: under rotation the bounding box is used,
      // and of several nested rounded clips only the innermost keeps its corners.
      clip.x0 = std::max(clip.x0, b[0]); clip.y0 = std::max(clip.y0, b[1]);
      clip.x1 = std::min(clip.x1, b[2]); clip.y1 = std::min(clip.y1, b[3]);
      if (clip.empty()) return;
      if (rounded && m.b == 0 && m.c == 0 && m.a > 0 && m.d > 0) {
        std::memcpy(clip.round, b, sizeof b);
        for (int i = 0; i < 4; i++) clip.radii[i] = radii[i] * std::min(m.a, m.d);
      }
    }
    if (std::any_of(n.children.begin(), n.children.end(), [](RenderNode* c) { return c->visual.zIndex != 0; })) {
      for (RenderNode* c : paintOrder(n)) node(*c, m, opacity, clip);
    } else {
      for (RenderNode* c : n.children) node(*c, m, opacity, clip);
    }
  }

  // CSS rule: radii shrink together when two of them do not fit on a side.
  static void cornerRadii(const RenderNode& n, float (&r)[4]) {
    std::memcpy(r, n.visual.radii, sizeof r);
    const float w = n.frame.w, h = n.frame.h;
    float f = 1;
    auto fit = [&](float side, float a, float b) { if (a + b > side && a + b > 0) f = std::min(f, side / (a + b)); };
    fit(w, r[0], r[1]); fit(w, r[3], r[2]); fit(h, r[0], r[3]); fit(h, r[1], r[2]);
    for (float& x : r) x *= f;
  }

  void shadow(RenderNode& n, const Affine& m, const Clip& clip, const float (&radii)[4], float opacity) {
    const Visual& v = n.visual;
    Quad& q = quad(QuadMode::Shadow, m, clip, v.shadowX, v.shadowY, n.frame.w, n.frame.h);
    q.sigma = std::max(v.shadowRadius, 0.01f);
    std::memcpy(q.radii, radii, sizeof radii);
    setColor(q.fill, v.shadowColor, opacity * v.shadowOpacity * float(v.background & 0xFF) / 255);
  }

  void box(RenderNode& n, const Affine& m, const Clip& clip, const float (&radii)[4], float opacity) {
    const Visual& v = n.visual;
    const float border[4] = {YGNodeLayoutGetBorder(n.yoga, YGEdgeTop), YGNodeLayoutGetBorder(n.yoga, YGEdgeRight),
                             YGNodeLayoutGetBorder(n.yoga, YGEdgeBottom), YGNodeLayoutGetBorder(n.yoga, YGEdgeLeft)};
    const bool bordered = (border[0] || border[1] || border[2] || border[3]) && (v.borderColor & 0xFF);
    if (!(v.background & 0xFF) && !bordered) return;
    Quad& q = quad(QuadMode::Box, m, clip, 0, 0, n.frame.w, n.frame.h);
    std::memcpy(q.radii, radii, sizeof radii);
    setColor(q.fill, v.background, opacity);
    if (bordered) {
      std::memcpy(q.border, border, sizeof border);
      setColor(q.stroke, v.borderColor, opacity);
    }
  }

  void image(RenderNode& n, const Affine& m, const Clip& clip, const float (&radii)[4], float opacity) {
    const float w = n.frame.w, h = n.frame.h;
    const float iw = float(n.image->width), ih = float(n.image->height);
    if (w <= 0 || h <= 0 || iw <= 0 || ih <= 0) return;
    int index = 0;
    while (size_t(index) < out.images.size() && out.images[size_t(index)] != n.image) index++;
    if (size_t(index) == out.images.size()) out.images.push_back(n.image);
    if (!out.batches.empty() && out.batches.back().image == -1) out.batches.back().image = index;
    if (out.batches.empty() || out.batches.back().image != index)
      out.batches.push_back({uint32_t(out.quads.size()), 0, index});

    float x = 0, y = 0, dw = w, dh = h, u = 0, t = 0;  // drawn rect; uv cropped by u, t per side
    const float cover = std::max(w / iw, h / ih), contain = std::min(w / iw, h / ih);
    switch (n.props().resizeMode) {
      case ResizeMode::Stretch: break;
      case ResizeMode::Cover:
        u = (1 - w / (iw * cover)) / 2;
        t = (1 - h / (ih * cover)) / 2;
        break;
      case ResizeMode::Contain:
      case ResizeMode::Center: {
        const float s = n.props().resizeMode == ResizeMode::Center ? std::min(1.f, contain) : contain;
        dw = iw * s; dh = ih * s;
        x = (w - dw) / 2; y = (h - dh) / 2;
        break;
      }
    }
    Quad& q = quad(QuadMode::Image, m, clip, x, y, dw, dh);
    const float uv[] = {u, t, 1 - u, 1 - t};
    std::memcpy(q.uv, uv, sizeof uv);
    std::memcpy(q.radii, radii, sizeof radii);
    setColor(q.fill, 0xFFFFFFFF, opacity);
  }

  void text(RenderNode& n, const Affine& m, const Clip& clip, float opacity) {
    const float left = YGNodeLayoutGetPadding(n.yoga, YGEdgeLeft) + YGNodeLayoutGetBorder(n.yoga, YGEdgeLeft);
    const float right = YGNodeLayoutGetPadding(n.yoga, YGEdgeRight) + YGNodeLayoutGetBorder(n.yoga, YGEdgeRight);
    const float top = YGNodeLayoutGetPadding(n.yoga, YGEdgeTop) + YGNodeLayoutGetBorder(n.yoga, YGEdgeTop);
    const TextLayout& t = n.layoutText(n.frame.w - left - right);
    // Upright text is snapped to the pixel grid (quarter pixels horizontally). Rotated or
    // scaled text is drawn from the same bitmaps through the full matrix.
    const bool upright = m.b == 0 && m.c == 0 && std::fabs(m.a - e.scale) < 1e-3f && std::fabs(m.d - e.scale) < 1e-3f;
    for (const PlacedGlyph& g : t.glyphs) {
      float dx, dy;
      m.apply(left + g.x, top + g.baseline, dx, dy);
      const float quarter = upright ? std::floor(dx * 4 + 0.5f) : 0;
      const int phase = int(quarter - std::floor(quarter / 4) * 4);
      const GlyphAtlas::Entry* a = e.atlas.get(e.fonts, g.font, g.glyph, g.size * e.scale, phase);
      if (!a) { atlasFull = true; return; }
      if (a->w <= 0) continue;
      const float gx = float(a->x), gy = float(a->y), gw = float(a->w), gh = float(a->h);
      Quad& q = upright
          ? quad(QuadMode::Glyph, {}, clip, std::floor(quarter / 4) + gx, std::floor(dy + 0.5f) + gy, gw, gh)
          : quad(QuadMode::Glyph, m, clip, left + g.x + gx / e.scale, top + g.baseline + gy / e.scale, gw / e.scale, gh / e.scale);
      const float uv[] = {a->u0, a->v0, a->u1, a->v1};
      std::memcpy(q.uv, uv, sizeof uv);
      setColor(q.fill, g.color, opacity);
    }
    for (const PlacedLine& l : t.decorations)
      setColor(quad(QuadMode::Box, m, clip, left + l.x, top + l.y, l.w, l.h).fill, l.color, opacity);
  }
};

}  // namespace

void Engine::Impl::paint() {
  for (int attempt = 0; attempt < 2; attempt++) {
    display.quads.clear();
    display.batches.clear();
    display.images.clear();
    display.width = width * scale;
    display.height = height * scale;
    const Clip clip{0, 0, display.width, display.height, {-1e6f, -1e6f, 1e6f, 1e6f}, {}};
    Painter p{*this, display};
    p.node(*tree->node, {scale, 0, 0, scale, 0, 0}, 1, clip);
    if (!p.atlasFull) break;
    atlas.clear();  // evict everything, then keep only what this frame needs
  }
  display.atlas = atlas.view();
}

}  // namespace rng
