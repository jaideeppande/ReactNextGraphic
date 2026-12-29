// Metal backend (iOS, and headless testing on macOS). Objective-C++ only.
#pragma once

#import <Metal/Metal.h>
#import <QuartzCore/CAMetalLayer.h>

#include <unordered_map>

#include "rng/display_list.h"

namespace rng {

class MetalRenderer {
 public:
  MetalRenderer(id<MTLDevice> device, MTLPixelFormat format);

  // Encodes and commits one frame. With a drawable, presents it; without one, waits
  // until the GPU is done so the texture can be read.
  void draw(const DisplayList& list, id<MTLTexture> target, id<MTLDrawable> drawable);

 private:
  id<MTLTexture> image(const ImageData& data, id<MTLCommandBuffer> commands);
  void uploadAtlas(const AtlasView& atlas, id<MTLCommandBuffer> commands);

  static constexpr int kFramesInFlight = 3;

  id<MTLDevice> device_;
  id<MTLCommandQueue> queue_;
  id<MTLRenderPipelineState> pipeline_;
  id<MTLSamplerState> sampler_;
  id<MTLBuffer> instances_[kFramesInFlight];
  dispatch_semaphore_t inFlight_;
  int frame_ = 0;
  id<MTLTexture> atlas_, blank_;
  uint64_t atlasVersion_ = 0;
  std::unordered_map<const ImageData*, id<MTLTexture>> images_;
};

}  // namespace rng
