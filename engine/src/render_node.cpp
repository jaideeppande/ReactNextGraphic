// Host nodes: style resolution, the Yoga bridge and text content.
#include "internal.h"

namespace rng {

namespace {

enum class Affects : uint8_t { Layout, Paint, Text };
constexpr Affects kAffects[] = {
#define RNG_PROP(name, kind, affects) Affects::affects,
#define RNG_ENUM(name, affects, values) Affects::affects,
#include "rng/style_props.def"
#undef RNG_PROP
#undef RNG_ENUM
};
Affects affects(P p) { return kAffects[size_t(p)]; }

constexpr YGFlexDirection kFlexDirection[] = {YGFlexDirectionColumn, YGFlexDirectionColumnReverse,
                                              YGFlexDirectionRow, YGFlexDirectionRowReverse};
constexpr YGJustify kJustify[] = {YGJustifyFlexStart, YGJustifyCenter, YGJustifyFlexEnd,
                                  YGJustifySpaceBetween, YGJustifySpaceAround, YGJustifySpaceEvenly};
constexpr YGAlign kAlign[] = {YGAlignStretch, YGAlignFlexStart, YGAlignCenter, YGAlignFlexEnd,
                              YGAlignBaseline};
constexpr YGAlign kAlignContent[] = {YGAlignFlexStart, YGAlignCenter, YGAlignFlexEnd,
                                     YGAlignStretch, YGAlignSpaceBetween, YGAlignSpaceAround,
                                     YGAlignSpaceEvenly};
constexpr YGWrap kWrap[] = {YGWrapNoWrap, YGWrapWrap, YGWrapWrapReverse};
constexpr YGPositionType kPosition[] = {YGPositionTypeRelative, YGPositionTypeAbsolute,
                                        YGPositionTypeStatic};

using Kind = StyleValue::Kind;

float numeric(const StyleValue& v) {
  return v.kind == Kind::Animated ? float(v.animated.value()) : v.number;
}

template <class Px, class Pct, class Auto>
void length(const StyleValue& v, Px px, Pct pct, Auto automatic) {
  if (v.kind == Kind::Percent) pct(v.number);
  else if (v.kind == Kind::Auto) automatic();
  else px(numeric(v));
}

void applyLayout(YGNodeRef n, P prop, const StyleValue& v) {
  auto none = [] {};
  auto edge = [&](auto px, auto pct, auto automatic, YGEdge e) {
    length(v, [&](float f) { px(n, e, f); }, [&](float f) { pct(n, e, f); }, [&] { automatic(n, e); });
  };
  auto noAuto = [](YGNodeRef, YGEdge) {};
  auto margin = [&](YGEdge e) { edge(YGNodeStyleSetMargin, YGNodeStyleSetMarginPercent, YGNodeStyleSetMarginAuto, e); };
  auto padding = [&](YGEdge e) { edge(YGNodeStyleSetPadding, YGNodeStyleSetPaddingPercent, noAuto, e); };
  auto inset = [&](YGEdge e) { edge(YGNodeStyleSetPosition, YGNodeStyleSetPositionPercent, YGNodeStyleSetPositionAuto, e); };
  auto border = [&](YGEdge e) { YGNodeStyleSetBorder(n, e, numeric(v)); };
  auto gap = [&](YGGutter g) {
    length(v, [&](float f) { YGNodeStyleSetGap(n, g, f); }, [&](float f) { YGNodeStyleSetGapPercent(n, g, f); }, none);
  };
#define SIZE(Name)                                                      \
  length(v, [&](float f) { YGNodeStyleSet##Name(n, f); },               \
         [&](float f) { YGNodeStyleSet##Name##Percent(n, f); }, none)
  switch (prop) {
    case P::width: length(v, [&](float f) { YGNodeStyleSetWidth(n, f); }, [&](float f) { YGNodeStyleSetWidthPercent(n, f); }, [&] { YGNodeStyleSetWidthAuto(n); }); break;
    case P::height: length(v, [&](float f) { YGNodeStyleSetHeight(n, f); }, [&](float f) { YGNodeStyleSetHeightPercent(n, f); }, [&] { YGNodeStyleSetHeightAuto(n); }); break;
    case P::minWidth: SIZE(MinWidth); break;
    case P::minHeight: SIZE(MinHeight); break;
    case P::maxWidth: SIZE(MaxWidth); break;
    case P::maxHeight: SIZE(MaxHeight); break;
    case P::flex: YGNodeStyleSetFlex(n, numeric(v)); break;
    case P::flexGrow: YGNodeStyleSetFlexGrow(n, numeric(v)); break;
    case P::flexShrink: YGNodeStyleSetFlexShrink(n, numeric(v)); break;
    case P::flexBasis: length(v, [&](float f) { YGNodeStyleSetFlexBasis(n, f); }, [&](float f) { YGNodeStyleSetFlexBasisPercent(n, f); }, [&] { YGNodeStyleSetFlexBasisAuto(n); }); break;
    case P::aspectRatio: YGNodeStyleSetAspectRatio(n, numeric(v)); break;
    case P::margin: margin(YGEdgeAll); break;
    case P::marginHorizontal: margin(YGEdgeHorizontal); break;
    case P::marginVertical: margin(YGEdgeVertical); break;
    case P::marginTop: margin(YGEdgeTop); break;
    case P::marginRight: margin(YGEdgeRight); break;
    case P::marginBottom: margin(YGEdgeBottom); break;
    case P::marginLeft: margin(YGEdgeLeft); break;
    case P::padding: padding(YGEdgeAll); break;
    case P::paddingHorizontal: padding(YGEdgeHorizontal); break;
    case P::paddingVertical: padding(YGEdgeVertical); break;
    case P::paddingTop: padding(YGEdgeTop); break;
    case P::paddingRight: padding(YGEdgeRight); break;
    case P::paddingBottom: padding(YGEdgeBottom); break;
    case P::paddingLeft: padding(YGEdgeLeft); break;
    case P::top: inset(YGEdgeTop); break;
    case P::right: inset(YGEdgeRight); break;
    case P::bottom: inset(YGEdgeBottom); break;
    case P::left: inset(YGEdgeLeft); break;
    case P::gap: gap(YGGutterAll); break;
    case P::rowGap: gap(YGGutterRow); break;
    case P::columnGap: gap(YGGutterColumn); break;
    case P::borderWidth: border(YGEdgeAll); break;
    case P::borderTopWidth: border(YGEdgeTop); break;
    case P::borderRightWidth: border(YGEdgeRight); break;
    case P::borderBottomWidth: border(YGEdgeBottom); break;
    case P::borderLeftWidth: border(YGEdgeLeft); break;
    case P::flexDirection: YGNodeStyleSetFlexDirection(n, kFlexDirection[v.bits]); break;
    case P::justifyContent: YGNodeStyleSetJustifyContent(n, kJustify[v.bits]); break;
    case P::alignItems: YGNodeStyleSetAlignItems(n, kAlign[v.bits]); break;
    case P::alignSelf: YGNodeStyleSetAlignSelf(n, v.bits ? kAlign[v.bits - 1] : YGAlignAuto); break;
    case P::alignContent: YGNodeStyleSetAlignContent(n, kAlignContent[v.bits]); break;
    case P::flexWrap: YGNodeStyleSetFlexWrap(n, kWrap[v.bits]); break;
    case P::position: YGNodeStyleSetPositionType(n, kPosition[v.bits]); break;
    case P::overflow: YGNodeStyleSetOverflow(n, v.bits ? YGOverflowHidden : YGOverflowVisible); break;
    case P::display: YGNodeStyleSetDisplay(n, v.bits ? YGDisplayNone : YGDisplayFlex); break;
    default: break;
  }
#undef SIZE
}

YGSize measureText(YGNodeConstRef yn, float width, YGMeasureMode wm, float height, YGMeasureMode hm) {
  auto* n = static_cast<RenderNode*>(YGNodeGetContext(yn));
  const TextLayout& t = n->layoutText(wm == YGMeasureModeUndefined ? INFINITY : width);
  return {wm == YGMeasureModeExactly ? width : std::min(t.width, wm == YGMeasureModeAtMost ? width : INFINITY),
          hm == YGMeasureModeExactly ? height : t.height};
}

YGSize measureImage(YGNodeConstRef yn, float width, YGMeasureMode wm, float height, YGMeasureMode hm) {
  const auto* n = static_cast<RenderNode*>(YGNodeGetContext(yn));
  auto fit = [](float natural, float limit, YGMeasureMode m) {
    return m == YGMeasureModeExactly ? limit : m == YGMeasureModeAtMost ? std::min(natural, limit) : natural;
  };
  return {fit(n->image ? float(n->image->width) : 0, width, wm),
          fit(n->image ? float(n->image->height) : 0, height, hm)};
}

}  // namespace

void TextOverrides::applyTo(TextStyle& s) const {
  if (size) s.size = *size;
  if (lineHeight) s.lineHeight = *lineHeight;
  if (letterSpacing) s.letterSpacing = *letterSpacing;
  if (weight) s.weight = *weight;
  if (italic) s.italic = *italic;
  if (decoration) s.decoration = *decoration;
  if (transform) s.transform = *transform;
  if (color) s.color = *color;
}

RenderNode::RenderNode(Engine::Impl& e, HostKind k) : engine(e), kind(k) {
  if (kind == HostKind::RawText) return;
  yoga = YGNodeNewWithConfig(engine.yogaConfig);
  YGNodeSetContext(yoga, this);
  if (kind == HostKind::Text) {
    YGNodeSetNodeType(yoga, YGNodeTypeText);
    YGNodeSetMeasureFunc(yoga, measureText);
  } else if (kind == HostKind::Image) {
    YGNodeSetMeasureFunc(yoga, measureImage);
  } else if (kind == HostKind::Scroll) {
    content = std::make_unique<RenderNode>(engine, HostKind::View);
    content->parent = this;
    children = {content.get()};
    YGNodeInsertChild(yoga, content->yoga, 0);
    visual.clip = true;
  }
}

RenderNode::~RenderNode() {
  engine.forget(this);
  content.reset();
  for (RenderNode* c : children) c->parent = nullptr;
  if (parent) std::erase(parent->children, this);
  if (yoga) YGNodeFree(yoga);  // detaches from its Yoga parent and children
}

void RenderNode::setElement(const Node& e) {
  const bool first = !element;
  const Node old = std::exchange(element, e);
  const HostProps& p = props();

  if (kind == HostKind::RawText) {
    if (rawText != e->text.utf8()) {
      rawText = e->text.utf8();
      markTextDirty();
    }
    return;
  }
  if (kind == HostKind::Text && !first && old->props.numberOfLines != p.numberOfLines) markTextDirty();
  if (kind == HostKind::Image && (first || !(old->props.source == p.source))) {
    image = engine.image(p.source.utf8());
    YGNodeMarkDirty(yoga);
    engine.layoutDirty = true;
  }
  if (kind == HostKind::Scroll) {
    if (first || !(old->props.contentStyle == p.contentStyle) || old->props.horizontal != p.horizontal) {
      StyleData d;
      if (p.horizontal) d.push_back({P::flexDirection, sv::option(2)});
      if (p.contentStyle) d.insert(d.end(), p.contentStyle->begin(), p.contentStyle->end());
      content->setStyle(std::make_shared<const StyleData>(std::move(d)));
    }
  }
  if (p.disabled && pressed) engine.setPressed(this, false);
  if (first && !style) applyLayoutStyle();
  setStyle(p.pressStyle ? p.pressStyle(pressed) : p.style);
  engine.paintDirty = true;
}

void RenderNode::refreshPressStyle() {
  if (props().pressStyle) setStyle(props().pressStyle(pressed));
}

void RenderNode::setStyle(const Style& next) {
  if (style == next) return;
  if (style && next && *style == *next) {
    style = next;
    return;
  }
  auto differs = [&](Affects a) {
    auto pick = [a](const Style& s) {
      StyleData d;
      if (s) std::copy_if(s->begin(), s->end(), std::back_inserter(d), [a](const StyleDecl& x) { return affects(x.prop) == a; });
      return d;
    };
    return pick(style) != pick(next);
  };
  const bool layout = differs(Affects::Layout), text = differs(Affects::Text);
  style = next;

  animated = style && std::any_of(style->begin(), style->end(), [](const StyleDecl& d) { return d.value.kind == Kind::Animated; });
  if (animated) engine.animatedNodes.insert(this);
  else engine.animatedNodes.erase(this);

  if (layout) applyLayoutStyle();
  applyPaintStyle();
  if (text) markTextDirty();
  engine.paintDirty = true;
}

void RenderNode::applyLayoutStyle() {
  static const YGNodeRef defaults = YGNodeNew();
  YGNodeCopyStyle(yoga, defaults);
  if (kind == HostKind::Scroll) {
    YGNodeStyleSetOverflow(yoga, YGOverflowScroll);
    YGNodeStyleSetFlexGrow(yoga, 1);
    YGNodeStyleSetFlexShrink(yoga, 1);
    if (element && props().horizontal) YGNodeStyleSetFlexDirection(yoga, YGFlexDirectionRow);
  }
  if (style)
    for (const StyleDecl& d : *style) applyLayout(yoga, d.prop, d.value);
  if (element && props().safeArea) {
    // Insets add to the author's padding instead of replacing it.
    const struct { YGEdge edge; double inset; } sides[] = {{YGEdgeTop, engine.insets.top}, {YGEdgeRight, engine.insets.right}, {YGEdgeBottom, engine.insets.bottom}, {YGEdgeLeft, engine.insets.left}};
    for (const auto& s : sides) {
      YGValue v = YGNodeStyleGetPadding(yoga, s.edge);
      if (v.unit == YGUnitUndefined) v = YGNodeStyleGetPadding(yoga, s.edge == YGEdgeTop || s.edge == YGEdgeBottom ? YGEdgeVertical : YGEdgeHorizontal);
      if (v.unit == YGUnitUndefined) v = YGNodeStyleGetPadding(yoga, YGEdgeAll);
      YGNodeStyleSetPadding(yoga, s.edge, float(s.inset) + (v.unit == YGUnitPoint ? v.value : 0));
    }
  }
  engine.layoutDirty = true;
}

void RenderNode::applyPaintStyle() {
  Visual v;
  TextOverrides t;
  v.clip = kind == HostKind::Scroll;
  std::optional<float> radius, corners[4];
  if (style) {
    for (const StyleDecl& d : *style) {
      const float n = numeric(d.value);
      const uint32_t bits = d.value.bits;
      switch (d.prop) {
        case P::overflow: v.clip = kind == HostKind::Scroll || bits; break;
        case P::backgroundColor: v.background = bits; break;
        case P::borderColor: v.borderColor = bits; break;
        case P::borderRadius: radius = n; break;
        case P::borderTopLeftRadius: corners[0] = n; break;
        case P::borderTopRightRadius: corners[1] = n; break;
        case P::borderBottomRightRadius: corners[2] = n; break;
        case P::borderBottomLeftRadius: corners[3] = n; break;
        case P::opacity: v.opacity = std::clamp(n, 0.f, 1.f); break;
        case P::zIndex: v.zIndex = n; break;
        case P::shadowColor: v.shadowColor = bits; break;
        case P::shadowOpacity: v.shadowOpacity = n; break;
        case P::shadowRadius: v.shadowRadius = n; break;
        case P::shadowOffsetX: v.shadowX = n; break;
        case P::shadowOffsetY: v.shadowY = n; break;
        case P::translateX: v.tx = n; break;
        case P::translateY: v.ty = n; break;
        case P::scale: v.sx = v.sy = n; break;
        case P::scaleX: v.sx = n; break;
        case P::scaleY: v.sy = n; break;
        case P::rotate: v.rotate = n; break;
        case P::color: t.color = bits; break;
        case P::fontSize: t.size = n; break;
        case P::lineHeight: t.lineHeight = n; break;
        case P::letterSpacing: t.letterSpacing = n; break;
        case P::fontWeight: t.weight = bits < 9 ? int(bits + 1) * 100 : bits == 9 ? 400 : 700; break;
        case P::fontStyle: t.italic = bits == 1; break;
        case P::textAlign: t.align = bits == 2 ? TextAlign::Center : bits == 3 ? TextAlign::Right : TextAlign::Left; break;
        case P::textDecorationLine: t.decoration = uint8_t(bits); break;
        case P::textTransform: t.transform = uint8_t(bits); break;
        default: break;
      }
    }
  }
  for (int i = 0; i < 4; i++) v.radii[i] = corners[i].value_or(radius.value_or(0));
  visual = v;
  textStyle = t;
}

// Called for nodes bound to animated values while an animation runs.
void RenderNode::resolveAnimated() {
  bool text = false;
  for (const StyleDecl& d : *style) {
    if (d.value.kind != Kind::Animated) continue;
    if (affects(d.prop) == Affects::Layout) {
      applyLayout(yoga, d.prop, d.value);
      if (YGNodeIsDirty(yoga)) engine.layoutDirty = true;
    } else if (affects(d.prop) == Affects::Text) {
      text = true;
    }
  }
  applyPaintStyle();
  if (text) markTextDirty();
  engine.paintDirty = true;
}

void RenderNode::setChildren(std::vector<RenderNode*> next) {
  if (kind == HostKind::Scroll) return content->setChildren(std::move(next));
  for (RenderNode* c : children)
    if (c->parent == this) c->parent = nullptr;
  children = std::move(next);
  for (RenderNode* c : children) c->parent = this;
  if (kind == HostKind::Text) {
    markTextDirty();
  } else if (yoga) {
    std::vector<YGNodeRef> refs;
    for (RenderNode* c : children) {
      if (!c->yoga) panic("text strings must be rendered inside a <Text>: \"" + c->rawText + "\"");
      refs.push_back(c->yoga);
    }
    YGNodeSetChildren(yoga, refs.data(), refs.size());
  }
  engine.layoutDirty = true;
}

RenderNode* RenderNode::textRoot() {
  RenderNode* n = this;
  while (n->parent && n->parent->kind == HostKind::Text) n = n->parent;
  return n;
}

void RenderNode::markTextDirty() {
  RenderNode* r = textRoot();
  if (r->kind != HostKind::Text) return;  // raw text that is not attached yet
  r->runsDirty = true;
  r->textLayoutWidth = -1;
  YGNodeMarkDirty(r->yoga);
  engine.layoutDirty = true;
}

static void collectRuns(const RenderNode& n, TextStyle inherited, std::vector<TextRun>& out) {
  if (n.kind == HostKind::RawText) {
    if (!out.empty() && out.back().style == inherited) out.back().text += n.rawText;
    else out.push_back({n.rawText, inherited});
    return;
  }
  if (n.kind != HostKind::Text) panic("only text can be nested inside <Text>");
  n.textStyle.applyTo(inherited);
  for (const RenderNode* c : n.children) collectRuns(*c, inherited, out);
}

const TextLayout& RenderNode::layoutText(float maxWidth) {
  if (runsDirty) {
    runs.clear();
    collectRuns(*this, {}, runs);
    runsDirty = false;
  }
  if (textLayoutWidth != maxWidth) {
    // Alignment needs the final width, so paint asks again with it.
    textLayout = engine.fonts.layout(runs, maxWidth, int(props().numberOfLines), textStyle.align);
    textLayoutWidth = maxWidth;
  }
  return textLayout;
}

}  // namespace rng
