#include "gpu/metal_renderer.h"
#include "offscreen.h"
#include "rng/value.h"

namespace {

struct MetalOffscreen : Offscreen {
  id<MTLDevice> device = MTLCreateSystemDefaultDevice();
  std::unique_ptr<rng::MetalRenderer> renderer;
  id<MTLTexture> target;

  MetalOffscreen() {
    if (!device) rng::panic("no Metal device");
    renderer = std::make_unique<rng::MetalRenderer>(device, MTLPixelFormatRGBA8Unorm);
  }
  void resize(int width, int height) override {
    MTLTextureDescriptor* d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm width:NSUInteger(width) height:NSUInteger(height) mipmapped:NO];
    d.usage = MTLTextureUsageRenderTarget;
    d.storageMode = MTLStorageModeShared;
    target = [device newTextureWithDescriptor:d];
  }
  void draw(const rng::DisplayList& list) override {
    @autoreleasepool { renderer->draw(list, target, nil); }
  }
  std::vector<uint8_t> read(int& width, int& height) override {
    width = int(target.width);
    height = int(target.height);
    std::vector<uint8_t> px(size_t(width) * size_t(height) * 4);
    [target getBytes:px.data() bytesPerRow:NSUInteger(width) * 4 fromRegion:MTLRegionMake2D(0, 0, target.width, target.height) mipmapLevel:0];
    return px;
  }
};

}  // namespace

std::unique_ptr<Offscreen> makeOffscreen() { return std::make_unique<MetalOffscreen>(); }
