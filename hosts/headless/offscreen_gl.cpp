#include <EGL/egl.h>
#include <EGL/eglext.h>
#include <GLES3/gl3.h>

#include <algorithm>

#include "gpu/renderer.h"
#include "offscreen.h"
#include "rng/value.h"

namespace {

struct GlOffscreen : Offscreen {
  std::unique_ptr<rng::Renderer> renderer;
  GLuint fbo = 0, color = 0;
  int w = 0, h = 0;

  GlOffscreen() {
    const auto platformDisplay = reinterpret_cast<PFNEGLGETPLATFORMDISPLAYEXTPROC>(eglGetProcAddress("eglGetPlatformDisplayEXT"));
    EGLDisplay d = platformDisplay ? platformDisplay(EGL_PLATFORM_SURFACELESS_MESA, nullptr, nullptr) : eglGetDisplay(EGL_DEFAULT_DISPLAY);
    if (!eglInitialize(d, nullptr, nullptr)) rng::panic("cannot initialize EGL");
    eglBindAPI(EGL_OPENGL_ES_API);
    const EGLint config[] = {EGL_SURFACE_TYPE, EGL_PBUFFER_BIT, EGL_RENDERABLE_TYPE, EGL_OPENGL_ES3_BIT, EGL_NONE};
    const EGLint context[] = {EGL_CONTEXT_CLIENT_VERSION, 3, EGL_NONE};
    EGLConfig c;
    EGLint n = 0;
    eglChooseConfig(d, config, &c, 1, &n);
    const EGLContext ctx = n ? eglCreateContext(d, c, EGL_NO_CONTEXT, context) : EGL_NO_CONTEXT;
    if (ctx == EGL_NO_CONTEXT || !eglMakeCurrent(d, EGL_NO_SURFACE, EGL_NO_SURFACE, ctx)) rng::panic("cannot create an OpenGL ES 3 context");
    glGenFramebuffers(1, &fbo);
    glGenRenderbuffers(1, &color);
    renderer = rng::makeGlRenderer();
  }
  void resize(int width, int height) override {
    w = width;
    h = height;
    glBindRenderbuffer(GL_RENDERBUFFER, color);
    glRenderbufferStorage(GL_RENDERBUFFER, GL_RGBA8, w, h);
    glBindFramebuffer(GL_FRAMEBUFFER, fbo);
    glFramebufferRenderbuffer(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_RENDERBUFFER, color);
    if (glCheckFramebufferStatus(GL_FRAMEBUFFER) != GL_FRAMEBUFFER_COMPLETE) rng::panic("incomplete framebuffer");
  }
  void draw(const rng::DisplayList& list) override {
    renderer->draw(list);
    if (const GLenum e = glGetError()) rng::panic("GL error " + std::to_string(e));
  }
  std::vector<uint8_t> read(int& width, int& height) override {
    width = w;
    height = h;
    const size_t row = size_t(w) * 4;
    std::vector<uint8_t> px(row * size_t(h));
    glReadPixels(0, 0, w, h, GL_RGBA, GL_UNSIGNED_BYTE, px.data());
    for (size_t a = 0, b = size_t(h) - 1; a < b; a++, b--) std::swap_ranges(&px[a * row], &px[a * row] + row, &px[b * row]);
    return px;
  }
};

}  // namespace

std::unique_ptr<Offscreen> makeOffscreen() { return std::make_unique<GlOffscreen>(); }
