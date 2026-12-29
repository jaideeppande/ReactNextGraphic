#pragma once

#include <cstdint>
#include <memory>
#include <vector>

#include "rng/display_list.h"

// An offscreen render target driven by the same GPU backend a device uses.
struct Offscreen {
  virtual ~Offscreen() = default;
  virtual void resize(int width, int height) = 0;
  virtual void draw(const rng::DisplayList& list) = 0;
  virtual std::vector<uint8_t> read(int& width, int& height) = 0;  // RGBA, top row first
};

std::unique_ptr<Offscreen> makeOffscreen();
