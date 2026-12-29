#pragma once

#include <memory>

#include "rng/display_list.h"

namespace rng {

class Renderer {
 public:
  virtual ~Renderer() = default;
  // Draws into the current target, clearing it first.
  virtual void draw(const DisplayList& list) = 0;
};

// Needs a current OpenGL ES 3.0 context, for its whole lifetime.
std::unique_ptr<Renderer> makeGlRenderer();

}  // namespace rng
