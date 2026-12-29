// The engine as a platform host sees it. Single-threaded: call everything from the
// thread that owns the GPU context.
#pragma once

#include <memory>
#include <string>

#include "rng/display_list.h"
#include "rng/element.h"
#include "rng/hooks.h"

namespace rng {

struct Host {
  // Reads a bundled asset ("fonts/Inter-Regular.otf"); empty when it does not exist.
  std::function<std::vector<uint8_t>(const std::string& name)> loadAsset;
  // Called when the engine has work, so the host can schedule a frame.
  std::function<void()> requestFrame;
  const char* platform = "headless";
};

struct Touch {
  enum class Phase { Down, Move, Up, Cancel };
  Phase phase;
  int id;      // stable for the life of one finger
  float x, y;  // dp
  double time; // ms, same clock as Engine::frame
};

struct Rect {
  float x = 0, y = 0, w = 0, h = 0;
};

class Engine {
 public:
  Engine(Host host, Node (*root)());
  ~Engine();

  void resize(float width, float height, float scale, EdgeInsets insets);  // dp
  void touch(const Touch& t);

  // Runs timers, animations, renders, layout and effects up to `now` (ms), then
  // rebuilds the display list if anything visible changed. Returns whether it did.
  bool frame(double now);
  bool needsFrame() const;
  const DisplayList& displayList() const;

  // Introspection for tests and tooling.
  std::string dump() const;
  std::optional<Rect> findText(const std::string& text) const;  // on-screen bounds, dp
  std::optional<Rect> findTestID(const std::string& id) const;
  uint64_t componentRenders() const;  // component function calls so far

  struct Impl;

 private:
  std::unique_ptr<Impl> impl_;
};

String platformOS();

// Defined by the compiled app.
Node appRoot();

}  // namespace rng
