// Android host: a NativeActivity that gives the engine a window, a clock, touches and
// assets. There is no Java in the app.
#include <EGL/egl.h>
#include <GLES3/gl3.h>
#include <android/configuration.h>
#include <android/input.h>
#include <android_native_app_glue.h>
#include <time.h>

#include <cmath>
#include <memory>

#include "gpu/renderer.h"
#include "rng/engine.h"

using namespace rng;

namespace {

double nowMs() {
  timespec t;
  clock_gettime(CLOCK_MONOTONIC, &t);
  return double(t.tv_sec) * 1e3 + double(t.tv_nsec) / 1e6;
}

struct AndroidApp {
  android_app* app;
  std::unique_ptr<Engine> engine;
  std::unique_ptr<Renderer> renderer;
  EGLDisplay display = EGL_NO_DISPLAY;
  EGLConfig config = nullptr;
  EGLContext context = EGL_NO_CONTEXT;
  EGLSurface surface = EGL_NO_SURFACE;
  int width = 0, height = 0;  // pixels
  ARect content{};
  float density = 0;
  bool redraw = false;  // the surface has no current picture

  explicit AndroidApp(android_app* a) : app(a) {
    Host host;
    host.platform = "android";
    host.loadAsset = [assets = a->activity->assetManager](const std::string& name) {
      std::vector<uint8_t> data;
      if (AAsset* f = AAssetManager_open(assets, name.c_str(), AASSET_MODE_BUFFER)) {
        data.resize(size_t(AAsset_getLength64(f)));
        if (AAsset_read(f, data.data(), data.size()) != int(data.size())) data.clear();
        AAsset_close(f);
      }
      return data;
    };
    engine = std::make_unique<Engine>(std::move(host), appRoot);
  }

  void check(bool ok, const char* what) const {
    if (!ok) panic(std::string(what) + " failed, EGL error " + std::to_string(eglGetError()));
  }

  void createContext() {
    const EGLint attributes[] = {EGL_CONTEXT_CLIENT_VERSION, 3, EGL_NONE};
    context = eglCreateContext(display, config, EGL_NO_CONTEXT, attributes);
    check(context != EGL_NO_CONTEXT, "eglCreateContext");
  }

  void openWindow() {
    if (display == EGL_NO_DISPLAY) {
      display = eglGetDisplay(EGL_DEFAULT_DISPLAY);
      check(eglInitialize(display, nullptr, nullptr), "eglInitialize");
      const EGLint attributes[] = {EGL_SURFACE_TYPE, EGL_WINDOW_BIT, EGL_RENDERABLE_TYPE, EGL_OPENGL_ES3_BIT,
                                   EGL_RED_SIZE, 8, EGL_GREEN_SIZE, 8, EGL_BLUE_SIZE, 8, EGL_NONE};
      EGLint n = 0;
      check(eglChooseConfig(display, attributes, &config, 1, &n) && n > 0, "eglChooseConfig");
      createContext();
    }
    surface = eglCreateWindowSurface(display, config, app->window, nullptr);
    check(surface != EGL_NO_SURFACE, "eglCreateWindowSurface");
    if (!eglMakeCurrent(display, surface, surface, context)) {  // the context was lost
      renderer.release();  // its GL objects went with the context
      eglDestroyContext(display, context);
      createContext();
      check(eglMakeCurrent(display, surface, surface, context), "eglMakeCurrent");
    }
    if (!renderer) renderer = makeGlRenderer();
    redraw = true;
  }

  void closeWindow() {
    if (surface == EGL_NO_SURFACE) return;
    eglMakeCurrent(display, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT);
    eglDestroySurface(display, surface);
    surface = EGL_NO_SURFACE;
  }

  void updateSize() {
    EGLint w = 0, h = 0;
    eglQuerySurface(display, surface, EGL_WIDTH, &w);
    eglQuerySurface(display, surface, EGL_HEIGHT, &h);
    const float d = float(AConfiguration_getDensity(app->config)) / 160;
    const ARect c = app->contentRect;
    if (w <= 0 || h <= 0 || (w == width && h == height && d == density && c.left == content.left && c.top == content.top && c.right == content.right && c.bottom == content.bottom)) return;
    width = w;
    height = h;
    density = d;
    content = c;
    EdgeInsets insets;
    if (c.right > c.left && c.bottom > c.top)
      insets = {double(float(c.top) / d), double(float(w - c.right) / d), double(float(h - c.bottom) / d), double(float(c.left) / d)};
    engine->resize(float(w) / d, float(h) / d, d, insets);
  }

  void frame() {
    updateSize();
    const bool changed = engine->frame(nowMs());
    if (!changed && !redraw) return;
    renderer->draw(engine->displayList());
    redraw = false;
    if (eglSwapBuffers(display, surface)) return;  // blocks until the next vsync
    if (eglGetError() == EGL_CONTEXT_LOST) {
      closeWindow();
      openWindow();
    }
  }

  bool touch(const AInputEvent* e) {
    const int32_t action = AMotionEvent_getAction(e);
    const size_t index = size_t(action & AMOTION_EVENT_ACTION_POINTER_INDEX_MASK) >> AMOTION_EVENT_ACTION_POINTER_INDEX_SHIFT;
    const float d = density > 0 ? density : 1;
    auto send = [&](Touch::Phase phase, size_t i, float x, float y, int64_t ns) {
      engine->touch({phase, AMotionEvent_getPointerId(e, i), x / d, y / d, double(ns) / 1e6});
    };
    auto sendNow = [&](Touch::Phase phase, size_t i) {
      send(phase, i, AMotionEvent_getX(e, i), AMotionEvent_getY(e, i), AMotionEvent_getEventTime(e));
    };
    switch (action & AMOTION_EVENT_ACTION_MASK) {
      case AMOTION_EVENT_ACTION_DOWN:
      case AMOTION_EVENT_ACTION_POINTER_DOWN: sendNow(Touch::Phase::Down, index); return true;
      case AMOTION_EVENT_ACTION_UP:
      case AMOTION_EVENT_ACTION_POINTER_UP: sendNow(Touch::Phase::Up, index); return true;
      case AMOTION_EVENT_ACTION_CANCEL:
        for (size_t i = 0; i < AMotionEvent_getPointerCount(e); i++) sendNow(Touch::Phase::Cancel, i);
        return true;
      case AMOTION_EVENT_ACTION_MOVE:
        for (size_t i = 0; i < AMotionEvent_getPointerCount(e); i++) {
          for (size_t h = 0; h < AMotionEvent_getHistorySize(e); h++)  // batched samples, for velocity
            send(Touch::Phase::Move, i, AMotionEvent_getHistoricalX(e, i, h), AMotionEvent_getHistoricalY(e, i, h), AMotionEvent_getHistoricalEventTime(e, h));
          sendNow(Touch::Phase::Move, i);
        }
        return true;
      default: return false;
    }
  }
};

}  // namespace

void android_main(android_app* app) {
  AndroidApp self(app);
  app->userData = &self;
  app->onAppCmd = [](android_app* a, int32_t command) {
    auto& s = *static_cast<AndroidApp*>(a->userData);
    if (command == APP_CMD_INIT_WINDOW && a->window) s.openWindow();
    if (command == APP_CMD_TERM_WINDOW) s.closeWindow();
    if (command == APP_CMD_WINDOW_REDRAW_NEEDED) s.redraw = true;
  };
  app->onInputEvent = [](android_app* a, AInputEvent* e) -> int32_t {
    return AInputEvent_getType(e) == AINPUT_EVENT_TYPE_MOTION && static_cast<AndroidApp*>(a->userData)->touch(e);
  };

  while (!app->destroyRequested) {
    const bool visible = self.surface != EGL_NO_SURFACE;
    const bool busy = visible && (self.redraw || self.engine->needsFrame());
    // Idle apps sleep until the next event; frames that draw are paced by eglSwapBuffers.
    int timeout = busy ? 0 : -1;
    android_poll_source* source = nullptr;
    while (ALooper_pollOnce(timeout, nullptr, nullptr, reinterpret_cast<void**>(&source)) >= 0) {
      if (source) source->process(app, source);
      if (app->destroyRequested) break;
      timeout = 0;
    }
    if (self.surface == EGL_NO_SURFACE || app->destroyRequested) continue;
    const double start = nowMs();
    self.frame();
    // A frame that drew nothing (waiting on a timer) did not block, so pace it here.
    const double spent = nowMs() - start;
    if (self.engine->needsFrame() && spent < 4) {
      const timespec nap{0, long((8 - spent) * 1e6)};
      nanosleep(&nap, nullptr);
    }
  }
  self.closeWindow();
}
