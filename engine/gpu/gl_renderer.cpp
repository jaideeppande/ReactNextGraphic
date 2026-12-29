// OpenGL ES 3.0 backend (Android, and headless testing).
#include <GLES3/gl3.h>

#include <cstddef>
#include <string>
#include <unordered_map>

#include "renderer.h"
#include "rng/value.h"
#include "shader.h"

namespace rng {

namespace {

const char* const kVertex = R"(
layout(location=0) in vec4 a_rect;
layout(location=1) in vec4 a_matrix;
layout(location=2) in vec4 a_misc;  // translate, mode, sigma
layout(location=3) in vec4 a_radii;
layout(location=4) in vec4 a_border;
layout(location=5) in vec4 a_uv;
layout(location=6) in vec4 a_clip;
layout(location=7) in vec4 a_round;
layout(location=8) in vec4 a_round_radii;
layout(location=9) in vec4 a_fill;
layout(location=10) in vec4 a_stroke;
uniform vec2 u_viewport;
out vec4 v_pos;  // local (from the rect center), device
out vec2 v_uv;
flat out vec4 v_box;  // half size, pixel, sigma
flat out float v_mode;
flat out vec4 v_radii, v_border, v_fill, v_stroke, v_clip, v_round, v_round_radii;
void main() {
  vec2 corner = vec2(float(gl_VertexID & 1), float(gl_VertexID >> 1));
  float mode = a_misc.z, sigma = a_misc.w;
  float pixel = 1.0 / sqrt(max(abs(a_matrix.x * a_matrix.w - a_matrix.y * a_matrix.z), 1e-8));
  float grow = outset(mode, sigma, pixel);
  vec2 local = a_rect.xy - grow + corner * (a_rect.zw + 2.0 * grow);
  vec2 device = a_matrix.xy * local.x + a_matrix.zw * local.y + a_misc.xy;
  gl_Position = vec4(device.x / u_viewport.x * 2.0 - 1.0, 1.0 - device.y / u_viewport.y * 2.0, 0.0, 1.0);
  v_pos = vec4(local - a_rect.xy - a_rect.zw * 0.5, device);
  v_uv = mix(a_uv.xy, a_uv.zw, corner);
  v_box = vec4(a_rect.zw * 0.5, pixel, sigma);
  v_mode = mode;
  v_radii = a_radii; v_border = a_border; v_fill = a_fill; v_stroke = a_stroke;
  v_clip = a_clip; v_round = a_round; v_round_radii = a_round_radii;
}
)";

const char* const kFragment = R"(
in vec4 v_pos;
in vec2 v_uv;
flat in vec4 v_box;
flat in float v_mode;
flat in vec4 v_radii, v_border, v_fill, v_stroke, v_clip, v_round, v_round_radii;
uniform sampler2D u_atlas, u_image;
out vec4 o_color;
void main() {
  float glyph = texture(u_atlas, v_uv).r;
  vec4 image = texture(u_image, v_uv);
  o_color = shade(v_mode, v_pos.xy, v_box.xy, v_pos.zw, v_box.z, v_box.w, v_radii, v_border,
                  v_fill, v_stroke, v_clip, v_round, v_round_radii, glyph, image);
}
)";

GLuint compile(GLenum type, const std::string& source) {
  const GLuint s = glCreateShader(type);
  const char* src = source.c_str();
  glShaderSource(s, 1, &src, nullptr);
  glCompileShader(s);
  GLint ok = 0;
  glGetShaderiv(s, GL_COMPILE_STATUS, &ok);
  if (!ok) {
    char info[2048];
    glGetShaderInfoLog(s, sizeof info, nullptr, info);
    panic(std::string("shader compilation failed: ") + info);
  }
  return s;
}

GLuint texture(GLint filterMin) {
  GLuint t;
  glGenTextures(1, &t);
  glBindTexture(GL_TEXTURE_2D, t);
  glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, filterMin);
  glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
  glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
  glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
  return t;
}

class GlRenderer : public Renderer {
 public:
  GlRenderer() {
    const std::string head = "#version 300 es\nprecision highp float;\nprecision highp int;\n";
    program_ = glCreateProgram();
    const GLuint vs = compile(GL_VERTEX_SHADER, head + kShaderOutset + kVertex);
    const GLuint fs = compile(GL_FRAGMENT_SHADER, head + kShaderCommon + kFragment);
    glAttachShader(program_, vs);
    glAttachShader(program_, fs);
    glLinkProgram(program_);
    glDeleteShader(vs);
    glDeleteShader(fs);
    GLint ok = 0;
    glGetProgramiv(program_, GL_LINK_STATUS, &ok);
    if (!ok) {
      char info[2048];
      glGetProgramInfoLog(program_, sizeof info, nullptr, info);
      panic(std::string("shader link failed: ") + info);
    }
    viewport_ = glGetUniformLocation(program_, "u_viewport");
    glUseProgram(program_);
    glUniform1i(glGetUniformLocation(program_, "u_atlas"), 0);
    glUniform1i(glGetUniformLocation(program_, "u_image"), 1);

    glGenVertexArrays(1, &vao_);
    glGenBuffers(1, &vbo_);
    atlas_ = texture(GL_LINEAR);
    blank_ = texture(GL_LINEAR);
    const uint8_t zero[4] = {};
    glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA8, 1, 1, 0, GL_RGBA, GL_UNSIGNED_BYTE, zero);
  }

  ~GlRenderer() override {
    for (const auto& [_, t] : images_) glDeleteTextures(1, &t);
    glDeleteTextures(1, &atlas_);
    glDeleteTextures(1, &blank_);
    glDeleteBuffers(1, &vbo_);
    glDeleteVertexArrays(1, &vao_);
    glDeleteProgram(program_);
  }

  void draw(const DisplayList& list) override {
    glViewport(0, 0, GLsizei(list.width), GLsizei(list.height));
    glClearColor(1, 1, 1, 1);
    glClear(GL_COLOR_BUFFER_BIT);
    if (list.quads.empty()) return;

    glActiveTexture(GL_TEXTURE0);
    glBindTexture(GL_TEXTURE_2D, atlas_);
    uploadAtlas(list.atlas);

    glUseProgram(program_);
    glUniform2f(viewport_, list.width, list.height);
    glDisable(GL_DEPTH_TEST);
    glDisable(GL_CULL_FACE);
    glEnable(GL_BLEND);
    glBlendFunc(GL_ONE, GL_ONE_MINUS_SRC_ALPHA);

    glBindVertexArray(vao_);
    glBindBuffer(GL_ARRAY_BUFFER, vbo_);
    glBufferData(GL_ARRAY_BUFFER, GLsizeiptr(list.quads.size() * sizeof(Quad)), list.quads.data(), GL_STREAM_DRAW);
    glActiveTexture(GL_TEXTURE1);
    for (const Batch& b : list.batches) {
      glBindTexture(GL_TEXTURE_2D, b.image < 0 ? blank_ : image(*list.images[size_t(b.image)]));
      bindInstances(b.first * sizeof(Quad));
      glDrawArraysInstanced(GL_TRIANGLE_STRIP, 0, 4, GLsizei(b.count));
    }
    glBindVertexArray(0);
  }

 private:
  void bindInstances(size_t base) {
    const size_t floats[] = {offsetof(Quad, rect), offsetof(Quad, matrix), offsetof(Quad, translate), offsetof(Quad, radii), offsetof(Quad, border),
                             offsetof(Quad, uv), offsetof(Quad, clip), offsetof(Quad, roundClip), offsetof(Quad, roundClipRadii)};
    GLuint i = 0;
    auto attribute = [&](GLenum type, GLboolean normalized, size_t offset) {
      glEnableVertexAttribArray(i);
      glVertexAttribPointer(i, 4, type, normalized, sizeof(Quad), reinterpret_cast<const void*>(base + offset));
      glVertexAttribDivisor(i++, 1);
    };
    for (const size_t o : floats) attribute(GL_FLOAT, GL_FALSE, o);
    attribute(GL_UNSIGNED_BYTE, GL_TRUE, offsetof(Quad, fill));
    attribute(GL_UNSIGNED_BYTE, GL_TRUE, offsetof(Quad, stroke));
  }

  void uploadAtlas(const AtlasView& a) {
    if (a.version == atlasVersion_) return;
    glPixelStorei(GL_UNPACK_ALIGNMENT, 1);
    if (!atlasVersion_) {  // first use, or a new context: upload everything
      glTexImage2D(GL_TEXTURE_2D, 0, GL_R8, a.size, a.size, 0, GL_RED, GL_UNSIGNED_BYTE, a.pixels);
    } else {
      glTexSubImage2D(GL_TEXTURE_2D, 0, 0, a.dirtyTop, a.size, a.dirtyBottom - a.dirtyTop, GL_RED, GL_UNSIGNED_BYTE, a.pixels + size_t(a.dirtyTop) * size_t(a.size));
    }
    atlasVersion_ = a.version;
  }

  GLuint image(const ImageData& d) {
    auto [it, inserted] = images_.try_emplace(&d);
    if (inserted) {
      it->second = texture(GL_LINEAR_MIPMAP_LINEAR);
      glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA8, d.width, d.height, 0, GL_RGBA, GL_UNSIGNED_BYTE, d.rgba.data());
      glGenerateMipmap(GL_TEXTURE_2D);
    }
    return it->second;
  }

  GLuint program_ = 0, vao_ = 0, vbo_ = 0, atlas_ = 0, blank_ = 0;
  GLint viewport_ = -1;
  uint64_t atlasVersion_ = 0;
  std::unordered_map<const ImageData*, GLuint> images_;
};

}  // namespace

std::unique_ptr<Renderer> makeGlRenderer() { return std::make_unique<GlRenderer>(); }

}  // namespace rng
