#import "metal_renderer.h"

#include <string>

#include "rng/value.h"
#include "shader.h"

namespace rng {

namespace {

const char* const kPrelude = R"(
#include <metal_stdlib>
using namespace metal;
#define vec2 float2
#define vec4 float4
)";

const char* const kMain = R"(
struct Quad {
  packed_float4 rect, matrix;
  packed_float2 translate;
  float mode, sigma;
  packed_float4 radii, border, uv, clip, round_clip, round_radii;
  packed_uchar4 fill, stroke;
};

struct Varyings {
  float4 position [[position]];
  float2 local, device_pos, uv;
  float2 half_size [[flat]];
  float pixel [[flat]];
  float sigma [[flat]];
  float mode [[flat]];
  float4 radii [[flat]];
  float4 border [[flat]];
  float4 fill [[flat]];
  float4 stroke [[flat]];
  float4 clip [[flat]];
  float4 round_clip [[flat]];
  float4 round_radii [[flat]];
};

vertex Varyings quad_vertex(uint vertex_id [[vertex_id]], uint instance_id [[instance_id]],
                            const device Quad* quads [[buffer(0)]], constant float2& viewport [[buffer(1)]]) {
  const device Quad& q = quads[instance_id];
  float2 corner = float2(vertex_id & 1, vertex_id >> 1);
  float4 rect = q.rect, m = q.matrix, uv = q.uv;
  float pixel = 1.0 / sqrt(max(abs(m.x * m.w - m.y * m.z), 1e-8));
  float grow = outset(q.mode, q.sigma, pixel);
  float2 local = rect.xy - grow + corner * (rect.zw + 2.0 * grow);
  float2 pos = m.xy * local.x + m.zw * local.y + float2(q.translate);
  Varyings v;
  v.position = float4(pos.x / viewport.x * 2.0 - 1.0, 1.0 - pos.y / viewport.y * 2.0, 0.0, 1.0);
  v.local = local - rect.xy - rect.zw * 0.5;
  v.device_pos = pos;
  v.uv = mix(uv.xy, uv.zw, corner);
  v.half_size = rect.zw * 0.5;
  v.pixel = pixel;
  v.sigma = q.sigma;
  v.mode = q.mode;
  v.radii = q.radii;
  v.border = q.border;
  v.fill = float4(uchar4(q.fill)) / 255.0;
  v.stroke = float4(uchar4(q.stroke)) / 255.0;
  v.clip = q.clip;
  v.round_clip = q.round_clip;
  v.round_radii = q.round_radii;
  return v;
}

fragment float4 quad_fragment(Varyings v [[stage_in]], texture2d<float> atlas [[texture(0)]],
                              texture2d<float> image [[texture(1)]], sampler s [[sampler(0)]]) {
  return shade(v.mode, v.local, v.half_size, v.device_pos, v.pixel, v.sigma, v.radii, v.border, v.fill, v.stroke,
               v.clip, v.round_clip, v.round_radii, atlas.sample(s, v.uv).r, image.sample(s, v.uv));
}
)";

id<MTLTexture> makeTexture(id<MTLDevice> device, MTLPixelFormat format, int w, int h, bool mipmaps) {
  MTLTextureDescriptor* d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:format width:NSUInteger(w) height:NSUInteger(h) mipmapped:mipmaps];
  d.usage = MTLTextureUsageShaderRead;
  return [device newTextureWithDescriptor:d];
}

}  // namespace

MetalRenderer::MetalRenderer(id<MTLDevice> device, MTLPixelFormat format)
    : device_(device), queue_([device newCommandQueue]), inFlight_(dispatch_semaphore_create(kFramesInFlight)) {
  NSError* error = nil;
  const std::string source = std::string(kPrelude) + kShaderCommon + kShaderOutset + kMain;
  id<MTLLibrary> library = [device newLibraryWithSource:@(source.c_str()) options:nil error:&error];
  if (!library) panic(std::string("shader compilation failed: ") + error.localizedDescription.UTF8String);

  MTLRenderPipelineDescriptor* p = [MTLRenderPipelineDescriptor new];
  p.vertexFunction = [library newFunctionWithName:@"quad_vertex"];
  p.fragmentFunction = [library newFunctionWithName:@"quad_fragment"];
  MTLRenderPipelineColorAttachmentDescriptor* c = p.colorAttachments[0];
  c.pixelFormat = format;
  c.blendingEnabled = YES;
  c.sourceRGBBlendFactor = c.sourceAlphaBlendFactor = MTLBlendFactorOne;
  c.destinationRGBBlendFactor = c.destinationAlphaBlendFactor = MTLBlendFactorOneMinusSourceAlpha;
  pipeline_ = [device newRenderPipelineStateWithDescriptor:p error:&error];
  if (!pipeline_) panic(std::string("pipeline creation failed: ") + error.localizedDescription.UTF8String);

  MTLSamplerDescriptor* s = [MTLSamplerDescriptor new];
  s.minFilter = s.magFilter = MTLSamplerMinMagFilterLinear;
  s.mipFilter = MTLSamplerMipFilterLinear;
  sampler_ = [device newSamplerStateWithDescriptor:s];
  blank_ = makeTexture(device, MTLPixelFormatRGBA8Unorm, 1, 1, false);
  const uint32_t zero = 0;
  [blank_ replaceRegion:MTLRegionMake2D(0, 0, 1, 1) mipmapLevel:0 withBytes:&zero bytesPerRow:4];
}

void MetalRenderer::uploadAtlas(const AtlasView& a, id<MTLCommandBuffer> commands) {
  if (a.version == atlasVersion_) return;
  if (!atlas_) {
    atlas_ = makeTexture(device_, MTLPixelFormatR8Unorm, a.size, a.size, false);
    [atlas_ replaceRegion:MTLRegionMake2D(0, 0, NSUInteger(a.size), NSUInteger(a.size)) mipmapLevel:0 withBytes:a.pixels bytesPerRow:NSUInteger(a.size)];
  } else if (a.dirtyBottom > a.dirtyTop) {
    // Copied on the GPU timeline: earlier frames may still be reading the texture.
    const NSUInteger row = NSUInteger(a.size), rows = NSUInteger(a.dirtyBottom - a.dirtyTop);
    id<MTLBuffer> staging = [device_ newBufferWithBytes:a.pixels + size_t(a.dirtyTop) * row length:row * rows options:MTLResourceStorageModeShared];
    id<MTLBlitCommandEncoder> blit = [commands blitCommandEncoder];
    [blit copyFromBuffer:staging sourceOffset:0 sourceBytesPerRow:row sourceBytesPerImage:row * rows sourceSize:MTLSizeMake(row, rows, 1) toTexture:atlas_ destinationSlice:0 destinationLevel:0 destinationOrigin:MTLOriginMake(0, NSUInteger(a.dirtyTop), 0)];
    [blit endEncoding];
  }
  atlasVersion_ = a.version;
}

id<MTLTexture> MetalRenderer::image(const ImageData& d, id<MTLCommandBuffer> commands) {
  if (const auto it = images_.find(&d); it != images_.end()) return it->second;
  id<MTLTexture> t = makeTexture(device_, MTLPixelFormatRGBA8Unorm, d.width, d.height, true);
  [t replaceRegion:MTLRegionMake2D(0, 0, NSUInteger(d.width), NSUInteger(d.height)) mipmapLevel:0 withBytes:d.rgba.data() bytesPerRow:NSUInteger(d.width) * 4];
  if (t.mipmapLevelCount > 1) {
    id<MTLBlitCommandEncoder> blit = [commands blitCommandEncoder];
    [blit generateMipmapsForTexture:t];
    [blit endEncoding];
  }
  images_[&d] = t;
  return t;
}

void MetalRenderer::draw(const DisplayList& list, id<MTLTexture> target, id<MTLDrawable> drawable) {
  dispatch_semaphore_wait(inFlight_, DISPATCH_TIME_FOREVER);
  id<MTLCommandBuffer> commands = [queue_ commandBuffer];
  uploadAtlas(list.atlas, commands);
  for (const ImageData* i : list.images) image(*i, commands);

  const NSUInteger bytes = list.quads.size() * sizeof(Quad);
  id<MTLBuffer> __strong& buffer = instances_[frame_];
  frame_ = (frame_ + 1) % kFramesInFlight;
  if (buffer.length < bytes) buffer = [device_ newBufferWithLength:bytes * 2 options:MTLResourceStorageModeShared];
  if (bytes) memcpy(buffer.contents, list.quads.data(), bytes);

  MTLRenderPassDescriptor* pass = [MTLRenderPassDescriptor renderPassDescriptor];
  pass.colorAttachments[0].texture = target;
  pass.colorAttachments[0].loadAction = MTLLoadActionClear;
  pass.colorAttachments[0].clearColor = MTLClearColorMake(1, 1, 1, 1);
  pass.colorAttachments[0].storeAction = MTLStoreActionStore;
  id<MTLRenderCommandEncoder> e = [commands renderCommandEncoderWithDescriptor:pass];
  [e setRenderPipelineState:pipeline_];
  const float viewport[2] = {list.width, list.height};
  [e setVertexBytes:viewport length:sizeof viewport atIndex:1];
  [e setFragmentTexture:atlas_ atIndex:0];
  [e setFragmentSamplerState:sampler_ atIndex:0];
  for (const Batch& b : list.batches) {
    [e setVertexBuffer:buffer offset:b.first * sizeof(Quad) atIndex:0];
    [e setFragmentTexture:b.image < 0 ? blank_ : images_[list.images[size_t(b.image)]] atIndex:1];
    [e drawPrimitives:MTLPrimitiveTypeTriangleStrip vertexStart:0 vertexCount:4 instanceCount:b.count];
  }
  [e endEncoding];

  dispatch_semaphore_t done = inFlight_;
  [commands addCompletedHandler:^(id<MTLCommandBuffer>) { dispatch_semaphore_signal(done); }];
  if (drawable) [commands presentDrawable:drawable];
  [commands commit];
  if (!drawable) [commands waitUntilCompleted];
}

}  // namespace rng
