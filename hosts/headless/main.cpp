// Runs a compiled app without a window, driven by a script of commands. Time is
// simulated (60 frames per second), so runs are deterministic.
//
//   app --assets DIR [--size 390x844] [--scale 2] [--insets T,R,B,L] COMMAND...
//
//   wait:MS                 run frames for MS
//   tap:X,Y  tapText:STR  tapId:ID  hold:X,Y,MS
//   drag:X0,Y0,X1,Y1,MS     finger drag, released at full speed
//   size:WxH                rotate or resize the window
//   shot:FILE.png           write the current frame
//   dump                    print the render tree
//   expect:STR  absent:STR  fail unless a <Text> with exactly this text is (not) mounted
//   stats                   print render, quad and draw-call counts
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <iterator>

#define STB_IMAGE_WRITE_IMPLEMENTATION
#include "offscreen.h"
#include "rng/engine.h"
#include "stb_image_write.h"

using namespace rng;

namespace {

[[noreturn]] void fail(const std::string& message) {
  std::fprintf(stderr, "error: %s\n", message.c_str());
  std::exit(1);
}

struct Session {
  Engine engine;
  std::unique_ptr<Offscreen> gpu;
  float width, height, scale;
  EdgeInsets insets;
  double now = 0;

  void step() {
    now += 1000.0 / 60;
    if (engine.frame(now) && gpu) gpu->draw(engine.displayList());
  }
  void resize(float w, float h) {
    width = w;
    height = h;
    if (gpu) gpu->resize(int(w * scale), int(h * scale));
    engine.resize(w, h, scale, insets);
    step();
  }
  void wait(double ms) { for (const double end = now + ms; now < end;) step(); }
  void send(Touch::Phase phase, float x, float y) { engine.touch({phase, 1, x, y, now}); }
  void tap(float x, float y, double hold = 50) {
    send(Touch::Phase::Down, x, y);
    wait(hold);
    send(Touch::Phase::Up, x, y);
    step();
  }
  void tap(const std::optional<Rect>& r, const std::string& what) {
    if (!r) fail("cannot tap " + what + ": not found\n" + engine.dump());
    tap(r->x + r->w / 2, r->y + r->h / 2);
  }
  void drag(float x0, float y0, float x1, float y1, double ms) {
    send(Touch::Phase::Down, x0, y0);
    const double start = now;
    while (now - start < ms) {
      step();
      const float t = float(std::min((now - start) / ms, 1.0));
      send(Touch::Phase::Move, x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
    }
    send(Touch::Phase::Up, x1, y1);
    step();
  }
};

std::vector<float> numbers(const std::string& s, size_t expected, const std::string& command) {
  std::vector<float> v;
  const char* p = s.c_str();
  for (char* end; *p; p = *end ? end + 1 : end) {
    v.push_back(std::strtof(p, &end));
    if (end == p) break;
  }
  if (v.size() != expected) fail("bad arguments: " + command);
  return v;
}

}  // namespace

int main(int argc, char** argv) {
  std::string assets = ".";
  float w = 390, h = 844, scale = 2;
  EdgeInsets insets;
  bool useGpu = true;
  int i = 1;
  for (; i < argc && !std::strncmp(argv[i], "--", 2); i++) {
    const std::string flag = argv[i];
    if (flag == "--no-gpu") { useGpu = false; continue; }
    if (++i >= argc) fail("missing value for " + flag);
    if (flag == "--assets") assets = argv[i];
    else if (flag == "--scale") scale = std::strtof(argv[i], nullptr);
    else if (flag == "--size") { const auto v = numbers(argv[i], 2, flag); w = v[0]; h = v[1]; }
    else if (flag == "--insets") { const auto v = numbers(argv[i], 4, flag); insets = {v[0], v[1], v[2], v[3]}; }
    else fail("unknown option " + flag);
  }

  Host host;
  host.loadAsset = [assets](const std::string& name) {
    std::ifstream f(assets + "/" + name, std::ios::binary);
    return std::vector<uint8_t>(std::istreambuf_iterator<char>(f), {});
  };
  Session s{Engine(std::move(host), appRoot), useGpu ? makeOffscreen() : nullptr, w, h, scale, insets};
  s.resize(w, h);
  s.step();

  for (; i < argc; i++) {
    const std::string command = argv[i];
    const size_t colon = command.find(':');
    const std::string op = command.substr(0, colon), arg = colon == std::string::npos ? "" : command.substr(colon + 1);
    if (op == "wait") s.wait(numbers(arg, 1, command)[0]);
    else if (op == "tap") { const auto v = numbers(arg, 2, command); s.tap(v[0], v[1]); }
    else if (op == "hold") { const auto v = numbers(arg, 3, command); s.tap(v[0], v[1], v[2]); }
    else if (op == "tapText") s.tap(s.engine.findText(arg), "\"" + arg + "\"");
    else if (op == "tapId") s.tap(s.engine.findTestID(arg), "#" + arg);
    else if (op == "drag") { const auto v = numbers(arg, 5, command); s.drag(v[0], v[1], v[2], v[3], v[4]); }
    else if (op == "size") { const auto v = numbers(arg, 2, command); s.resize(v[0], v[1]); }
    else if (op == "dump") std::fputs(s.engine.dump().c_str(), stdout);
    else if (op == "stats") std::printf("renders=%llu quads=%zu draws=%zu\n", static_cast<unsigned long long>(s.engine.componentRenders()), s.engine.displayList().quads.size(), s.engine.displayList().batches.size());
    else if (op == "expect" || op == "absent") {
      if (s.engine.findText(arg).has_value() != (op == "expect")) fail(command + "\n" + s.engine.dump());
    } else if (op == "shot") {
      if (!s.gpu) fail("shot needs a GPU");
      int pw, ph;
      const std::vector<uint8_t> px = s.gpu->read(pw, ph);
      if (!stbi_write_png(arg.c_str(), pw, ph, 4, px.data(), pw * 4)) fail("cannot write " + arg);
    } else fail("unknown command " + command);
  }
}
