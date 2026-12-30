// The one shader the engine uses. kShaderCommon is written in the common subset of
// GLSL and MSL (each backend maps vec2/vec4 to its own types) so Android and iOS run
// the same shading code.
#pragma once

namespace rng {

inline constexpr const char* kShaderCommon = R"(
float rounded_box(vec2 p, vec2 half_size, vec4 r) {
  float radius = p.x > 0.0 ? (p.y > 0.0 ? r.z : r.y) : (p.y > 0.0 ? r.w : r.x);
  vec2 q = abs(p) - half_size + vec2(radius, radius);
  return min(max(q.x, q.y), 0.0) + length(max(q, vec2(0.0, 0.0))) - radius;
}

vec2 erf_approx(vec2 x) {
  vec2 s = sign(x), a = abs(x);
  vec2 d = vec2(1.0, 1.0) + (vec2(0.278393, 0.278393) + (vec2(0.230389, 0.230389) + 0.078108 * (a * a)) * a) * a;
  d = d * d;
  return s - s / (d * d);
}

// Rounded box blurred by a gaussian: exact in x, sampled in y (after Evan Wallace).
float shadow_coverage(vec2 p, vec2 half_size, float radius, float sigma) {
  float low = p.y - half_size.y, high = p.y + half_size.y;
  float start = clamp(-3.0 * sigma, low, high), end = clamp(3.0 * sigma, low, high);
  float stride = (end - start) / 8.0;
  float y = start + stride * 0.5, total = 0.0;
  for (int i = 0; i < 8; i++) {
    float edge = half_size.y - radius - abs(p.y - y);
    float d = min(edge, 0.0);
    float curved = half_size.x - radius + sqrt(max(0.0, radius * radius - d * d));
    vec2 span = 0.5 + 0.5 * erf_approx((p.x + vec2(-curved, curved)) * (0.70710678 / sigma));
    total += (span.y - span.x) * exp(-(y * y) / (2.0 * sigma * sigma)) / (2.50662827 * sigma) * stride;
    y += stride;
  }
  return total;
}

float coverage(float distance, float pixel) { return clamp(0.5 - distance / pixel, 0.0, 1.0); }

// Everything is in local units except `device_pos` and clips (device pixels). `pixel` is the
// size of a device pixel in local units. Returns premultiplied color.
vec4 shade(float mode, vec2 local, vec2 half_size, vec2 device_pos, float pixel, float sigma,
           vec4 radii, vec4 border, vec4 fill, vec4 stroke, vec4 clip_rect, vec4 round_clip,
           vec4 round_radii, float glyph, vec4 image) {
  vec4 color;
  if (mode < 0.5) {
    float outer = coverage(rounded_box(local, half_size, radii), pixel);
    vec4 base = vec4(fill.rgb * fill.a, fill.a);
    if (stroke.a > 0.0) {
      vec2 inner_half = half_size - vec2(border.y + border.w, border.x + border.z) * 0.5;
      vec2 inner_pos = local - vec2(border.w - border.y, border.x - border.z) * 0.5;
      vec4 widths = vec4(max(border.x, border.w), max(border.x, border.y), max(border.z, border.y), max(border.z, border.w));
      float inner = coverage(rounded_box(inner_pos, inner_half, max(radii - widths, vec4(0.0, 0.0, 0.0, 0.0))), pixel);
      vec4 line = vec4(stroke.rgb * stroke.a, stroke.a) + base * (1.0 - stroke.a);
      base = mix(line, base, inner);
    }
    color = base * outer;
  } else if (mode < 1.5) {
    color = vec4(fill.rgb * fill.a, fill.a) * glyph;
  } else if (mode < 2.5) {
    color = image * (fill.a * coverage(rounded_box(local, half_size, radii), pixel));
  } else {
    float radius = max(max(radii.x, radii.y), max(radii.z, radii.w));
    color = vec4(fill.rgb * fill.a, fill.a) * shadow_coverage(local, half_size, radius, sigma);
  }
  vec2 clip_half = (clip_rect.zw - clip_rect.xy) * 0.5;
  color *= coverage(rounded_box(device_pos - clip_rect.xy - clip_half, clip_half, vec4(0.0, 0.0, 0.0, 0.0)), 1.0);
  vec2 round_half = (round_clip.zw - round_clip.xy) * 0.5;
  return color * coverage(rounded_box(device_pos - round_clip.xy - round_half, round_half, round_radii), 1.0);
}
)";

// How far a quad's geometry extends past its rect, in local units: room for
// antialiasing, or for the blur of a shadow.
inline constexpr const char* kShaderOutset = R"(
float outset(float mode, float sigma, float pixel) {
  return mode < 0.5 ? pixel : mode > 2.5 ? 3.0 * sigma + pixel : 0.0;
}
)";

}  // namespace rng
