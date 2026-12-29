// What the engine hands to a GPU backend: one flat array of quads in paint order.
#pragma once

#include <cstdint>
#include <vector>

namespace rng {

enum class QuadMode : uint8_t { Box = 0, Glyph = 1, Image = 2, Shadow = 3 };

// One instance. Every UI primitive is a quad shaded by a single shader, so a whole
// screen is normally one draw call. Layout is shared with gpu/shader.h.
struct Quad {
  float rect[4];      // x, y, w, h in local space
  float matrix[4];    // a, b, c, d: device = (a*x + c*y, b*x + d*y) + translate
  float translate[2];
  float mode;         // QuadMode
  float sigma;        // Shadow: blur in local units
  float radii[4];     // top-left, top-right, bottom-right, bottom-left
  float border[4];    // top, right, bottom, left
  float uv[4];        // u0, v0, u1, v1
  float clip[4];      // device-space x0, y0, x1, y1
  float roundClip[4]; // device-space x0, y0, x1, y1 of the innermost rounded clip
  float roundClipRadii[4];
  uint8_t fill[4];    // straight-alpha RGBA
  uint8_t stroke[4];
};
static_assert(sizeof(Quad) == 152);

struct Batch {
  uint32_t first = 0, count = 0;
  int image = -1;  // index into DisplayList::images, -1 when no quad in it is an image
};

struct ImageData {
  int width = 0, height = 0;
  std::vector<uint8_t> rgba;  // premultiplied
};

// Single-channel glyph coverage texture.
struct AtlasView {
  int size = 0;
  const uint8_t* pixels = nullptr;
  uint64_t version = 0;            // bumped on every change
  int dirtyTop = 0, dirtyBottom = 0;  // rows changed since the previous display list
};

struct DisplayList {
  std::vector<Quad> quads;
  std::vector<Batch> batches;
  std::vector<const ImageData*> images;  // stable for the engine's lifetime
  AtlasView atlas;
  float width = 0, height = 0;  // device pixels
};

}  // namespace rng
