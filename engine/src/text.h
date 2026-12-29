#pragma once

#include <array>
#include <unordered_map>

#include "rng/engine.h"
#include "stb_truetype.h"

namespace rng {

struct TextStyle {
  float size = 14;
  float lineHeight = 0;  // 0: from the font
  float letterSpacing = 0;
  int weight = 400;
  bool italic = false;
  uint8_t decoration = 0;  // bit 0 underline, bit 1 line-through
  uint8_t transform = 0;   // index in textTransform
  uint32_t color = 0x000000FF;
  bool operator==(const TextStyle&) const = default;
};

struct TextRun {
  std::string text;
  TextStyle style;
  bool operator==(const TextRun&) const = default;
};

struct PlacedGlyph {
  int font, glyph;
  float size, x, baseline;
  uint32_t color;
};
struct PlacedLine {  // underline or strike-through
  float x, y, w, h;
  uint32_t color;
};
struct TextLayout {
  std::vector<PlacedGlyph> glyphs;
  std::vector<PlacedLine> decorations;
  float width = 0, height = 0;
  int lines = 0;
  bool truncated = false;
};

enum class TextAlign : uint8_t { Left, Center, Right };

class Fonts {
 public:
  explicit Fonts(const Host& host);

  TextLayout layout(const std::vector<TextRun>& runs, float maxWidth, int maxLines,
                    TextAlign align);

  const stbtt_fontinfo& info(int font) const { return faces_[size_t(font)].info; }

 private:
  struct Face {
    int weight;
    bool italic;
    std::vector<uint8_t> data;
    stbtt_fontinfo info;
    float ascent, descent, gap, unit;  // em
    std::unordered_map<uint32_t, std::pair<int, float>> glyphs;  // codepoint -> glyph, advance
    std::unordered_map<uint32_t, float> kerning;                 // glyph pair -> em
  };
  int pick(int weight, bool italic) const;
  std::pair<int, float> glyph(Face& f, uint32_t cp);
  float kern(Face& f, int a, int b);

  std::vector<Face> faces_;
};

class GlyphAtlas {
 public:
  static constexpr int kSize = 2048;
  struct Entry {
    float u0, v0, u1, v1;
    int x, y, w, h;  // offset from the pen position and size, in pixels
  };
  GlyphAtlas() : pixels_(size_t(kSize) * kSize) {}

  // `phase` is the horizontal subpixel position in quarters of a pixel. Null when the
  // atlas is full; the caller then clears it and repaints.
  const Entry* get(const Fonts& fonts, int font, int glyph, float pixelSize, int phase);
  void clear();
  AtlasView view();  // resets the dirty range

 private:
  std::vector<uint8_t> pixels_;
  std::unordered_map<uint64_t, Entry> entries_;
  int shelfX_ = 1, shelfY_ = 1, shelfH_ = 0;
  int dirtyTop_ = 0, dirtyBottom_ = kSize;
  uint64_t version_ = 1;
};

}  // namespace rng
