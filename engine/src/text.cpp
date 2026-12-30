// Font loading, line breaking and the glyph atlas.
#include "text.h"

namespace rng {

namespace {

uint32_t nextCodepoint(const std::string& s, size_t& i) {
  const auto c = static_cast<unsigned char>(s[i++]);
  if (c < 0x80) return c;
  int extra = c >= 0xF0 ? 3 : c >= 0xE0 ? 2 : 1;
  uint32_t cp = c & (0x3Fu >> extra);
  for (; extra > 0 && i < s.size() && (static_cast<unsigned char>(s[i]) & 0xC0) == 0x80; extra--)
    cp = cp << 6 | (static_cast<unsigned char>(s[i++]) & 0x3F);
  return extra ? 0xFFFD : cp;
}

// Scripts written without spaces may break between any two characters.
bool breaksAnywhere(uint32_t c) {
  return (c >= 0x2E80 && c <= 0x9FFF) || (c >= 0xF900 && c <= 0xFAFF) || (c >= 0x20000 && c <= 0x3FFFF);
}

struct Item {
  uint32_t cp;
  int font, glyph;
  float advance;  // includes letter spacing and kerning against the next glyph
  const TextStyle* style;
};

}  // namespace

Fonts::Fonts(const Host& host) {
  const struct { const char* file; int weight; bool italic; } files[] = {
      {"fonts/Inter-Regular.otf", 400, false}, {"fonts/Inter-Medium.otf", 500, false},
      {"fonts/Inter-SemiBold.otf", 600, false}, {"fonts/Inter-Bold.otf", 700, false},
      {"fonts/Inter-Italic.otf", 400, true}};
  faces_.reserve(std::size(files));
  for (const auto& f : files) {
    Face face{f.weight, f.italic, host.loadAsset(f.file), {}, 0, 0, 0, 0, {}, {}};
    if (face.data.empty()) continue;
    if (!stbtt_InitFont(&face.info, face.data.data(), 0)) panic(std::string("bad font file ") + f.file);
    int asc, desc, gap;
    stbtt_GetFontVMetrics(&face.info, &asc, &desc, &gap);
    face.unit = stbtt_ScaleForMappingEmToPixels(&face.info, 1);
    face.ascent = float(asc) * face.unit;
    face.descent = float(-desc) * face.unit;
    face.gap = float(gap) * face.unit;
    faces_.push_back(std::move(face));
  }
  if (faces_.empty()) panic("no fonts found: bundle fonts/Inter-Regular.otf as an asset");
}

int Fonts::pick(int weight, bool italic) const {
  int best = 0, bestScore = INT32_MAX;
  for (size_t i = 0; i < faces_.size(); i++) {
    const int score = std::abs(faces_[i].weight - weight) + (faces_[i].italic == italic ? 0 : 10000);
    if (score < bestScore) { best = int(i); bestScore = score; }
  }
  return best;
}

std::pair<int, float> Fonts::glyph(Face& f, uint32_t cp) {
  auto [it, inserted] = f.glyphs.try_emplace(cp);
  if (inserted) {
    int advance, bearing;
    const int g = stbtt_FindGlyphIndex(&f.info, int(cp));
    stbtt_GetGlyphHMetrics(&f.info, g, &advance, &bearing);
    it->second = {g, float(advance) * f.unit};
  }
  return it->second;
}

float Fonts::kern(Face& f, int a, int b) {
  auto [it, inserted] = f.kerning.try_emplace(uint32_t(a) << 16 | uint32_t(b));
  if (inserted) it->second = float(stbtt_GetGlyphKernAdvance(&f.info, a, b)) * f.unit;
  return it->second;
}

TextLayout Fonts::layout(const std::vector<TextRun>& runs, float maxWidth, int maxLines,
                         TextAlign align) {
  std::vector<Item> items;
  for (const TextRun& r : runs) {
    const int font = pick(r.style.weight, r.style.italic);
    Face& face = faces_[size_t(font)];
    uint32_t prev = ' ';
    for (size_t i = 0; i < r.text.size();) {
      uint32_t cp = nextCodepoint(r.text, i);
      const bool wordStart = prev == ' ' || prev == '\n';
      prev = cp;
      const bool lower = cp >= 'a' && cp <= 'z', upper = cp >= 'A' && cp <= 'Z';
      if (lower && (r.style.transform == 1 || (r.style.transform == 3 && wordStart))) cp -= 32;
      if (upper && r.style.transform == 2) cp += 32;
      const auto [g, advance] = glyph(face, cp);
      if (!items.empty() && items.back().style == &r.style && items.back().cp != '\n')
        items.back().advance += kern(face, items.back().glyph, g) * r.style.size;
      items.push_back({cp, font, g, cp == '\n' ? 0 : advance * r.style.size + r.style.letterSpacing, &r.style});
    }
  }

  struct Line { size_t begin, end; float width; };  // width excludes trailing spaces
  std::vector<Line> lines;
  const float limit = maxWidth + 0.01f;
  auto widthOf = [&](size_t a, size_t b) {
    while (b > a && items[b - 1].cp == ' ') b--;
    float w = 0;
    for (size_t i = a; i < b; i++) w += items[i].advance;
    return w;
  };
  size_t begin = 0, breakAt = 0;  // breakAt: where the current line may end
  float x = 0;
  for (size_t i = 0; i < items.size(); i++) {
    const Item& it = items[i];
    if (it.cp == '\n') {
      lines.push_back({begin, i, widthOf(begin, i)});
      begin = breakAt = i + 1;
      x = 0;
      continue;
    }
    if (breaksAnywhere(it.cp) && i > begin) breakAt = i;
    if (x + it.advance > limit && it.cp != ' ' && i > begin) {
      const size_t end = breakAt > begin ? breakAt : i;  // a word wider than the line splits
      lines.push_back({begin, end, widthOf(begin, end)});
      begin = breakAt = end;
      x = 0;
      for (size_t k = begin; k < i; k++) x += items[k].advance;
    }
    x += it.advance;
    if (it.cp == ' ' || it.cp == '-' || breaksAnywhere(it.cp)) breakAt = i + 1;
  }
  if (begin < items.size() || (!items.empty() && items.back().cp == '\n'))
    lines.push_back({begin, items.size(), widthOf(begin, items.size())});

  TextLayout out;
  if (maxLines > 0 && lines.size() > size_t(maxLines)) {
    out.truncated = true;
    lines.resize(size_t(maxLines));
    Line& last = lines.back();
    const TextStyle* s = items[std::max(last.begin, last.end ? last.end - 1 : 0)].style;
    const int font = pick(s->weight, s->italic);
    const auto [g, advance] = glyph(faces_[size_t(font)], 0x2026);
    const Item dots{0x2026, font, g, advance * s->size, s};
    size_t end = last.begin;  // refill the line past its word break, then make room for the dots
    while (end < items.size() && items[end].cp != '\n' && widthOf(last.begin, end) <= limit) end++;
    while (end > last.begin && (items[end - 1].cp == ' ' || widthOf(last.begin, end) + dots.advance > limit)) end--;
    items.erase(items.begin() + ptrdiff_t(end), items.end());
    items.push_back(dots);
    last = {last.begin, end + 1, widthOf(last.begin, end + 1)};
  }

  float y = 0;
  for (const Line& l : lines) out.width = std::max(out.width, l.width);
  const float boxWidth = std::isfinite(maxWidth) ? maxWidth : out.width;
  for (const Line& l : lines) {
    float ascent = 0, descent = 0;
    auto grow = [&](const TextStyle& s, int font) {
      const Face& f = faces_[size_t(font)];
      float a = f.ascent * s.size, d = (f.descent + f.gap) * s.size;
      if (s.lineHeight > 0) {
        const float extra = (s.lineHeight - a - d) / 2;
        a += extra;
        d += extra;
      }
      ascent = std::max(ascent, a);
      descent = std::max(descent, d);
    };
    for (size_t i = l.begin; i < l.end; i++) grow(*items[i].style, items[i].font);
    if (l.begin == l.end) {  // blank line: sized by the newline that ends it
      const Item& it = items[std::min(l.begin, items.size() - 1)];
      grow(*it.style, it.font);
    }
    float px = align == TextAlign::Left ? 0 : (boxWidth - l.width) * (align == TextAlign::Center ? 0.5f : 1.f);
    const float baseline = y + ascent;
    size_t end = l.end;
    while (end > l.begin && items[end - 1].cp == ' ') end--;
    for (size_t i = l.begin; i < end; i++) {
      const Item& it = items[i];
      const TextStyle& s = *it.style;
      if (it.cp != ' ') out.glyphs.push_back({it.font, it.glyph, s.size, px, baseline, s.color});
      const float thick = std::max(1.f, s.size / 16);
      if (s.decoration & 1) out.decorations.push_back({px, baseline + s.size * 0.12f, it.advance, thick, s.color});
      if (s.decoration & 2) out.decorations.push_back({px, baseline - s.size * 0.27f, it.advance, thick, s.color});
      px += it.advance;
    }
    y += ascent + descent;
  }
  out.height = y;
  out.lines = int(lines.size());
  return out;
}

// ---------------------------------------------------------------- atlas

const GlyphAtlas::Entry* GlyphAtlas::get(const Fonts& fonts, int font, int glyph, float px, int phase) {
  const uint64_t key = uint64_t(font) << 48 | uint64_t(glyph) << 32 | uint64_t(px * 16) << 2 | uint64_t(phase);
  if (auto it = entries_.find(key); it != entries_.end()) return &it->second;

  const stbtt_fontinfo& info = fonts.info(font);
  const float s = stbtt_ScaleForMappingEmToPixels(&info, px);
  int x0, y0, x1, y1;
  stbtt_GetGlyphBitmapBoxSubpixel(&info, glyph, s, s, float(phase) / 4, 0, &x0, &y0, &x1, &y1);
  const int w = x1 - x0, h = y1 - y0;
  Entry e{0, 0, 0, 0, x0, y0, w, h};
  if (w > 0 && h > 0) {
    if (w + 2 > kSize || h + 2 > kSize) return &entries_.emplace(key, Entry{}).first->second;
    if (shelfX_ + w + 1 > kSize) { shelfY_ += shelfH_ + 1; shelfX_ = 1; shelfH_ = 0; }
    if (shelfY_ + h + 1 > kSize) return nullptr;
    stbtt_MakeGlyphBitmapSubpixel(&info, &pixels_[size_t(shelfY_) * kSize + size_t(shelfX_)], w, h, kSize, s, s, float(phase) / 4, 0, glyph);
    e.u0 = float(shelfX_) / kSize;
    e.v0 = float(shelfY_) / kSize;
    e.u1 = float(shelfX_ + w) / kSize;
    e.v1 = float(shelfY_ + h) / kSize;
    if (dirtyTop_ == dirtyBottom_) { dirtyTop_ = shelfY_; dirtyBottom_ = shelfY_ + h; }
    dirtyTop_ = std::min(dirtyTop_, shelfY_);
    dirtyBottom_ = std::max(dirtyBottom_, shelfY_ + h);
    version_++;
    shelfX_ += w + 1;
    shelfH_ = std::max(shelfH_, h);
  }
  return &entries_.emplace(key, e).first->second;
}

void GlyphAtlas::clear() {
  entries_.clear();
  std::fill(pixels_.begin(), pixels_.end(), uint8_t(0));
  shelfX_ = shelfY_ = 1;
  shelfH_ = 0;
  dirtyTop_ = 0;
  dirtyBottom_ = kSize;
  version_++;
}

AtlasView GlyphAtlas::view() {
  const AtlasView v{kSize, pixels_.data(), version_, dirtyTop_, dirtyBottom_};
  dirtyTop_ = dirtyBottom_ = 0;
  return v;
}

}  // namespace rng
