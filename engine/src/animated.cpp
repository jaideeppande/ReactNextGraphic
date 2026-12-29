#include "rng/animated.h"

#include "internal.h"

namespace rng {

AnimatedValue::AnimatedValue(double initial) : cell_(std::make_shared<Cell>()) {
  cell_->v = initial;
  source_ = cell_;
}

void AnimatedValue::setValue(double v) const {
  if (auto d = cell_->driver.lock()) d->stop();
  cell_->v = v;
  Engine::Impl& e = Engine::Impl::current();
  for (RenderNode* n : e.animatedNodes) n->resolveAnimated();
  e.schedule();
}

AnimatedNode AnimatedNode::interpolate(const Array<double>& in, const Array<double>& out, bool clamp) const {
  if (in.vec().size() < 2 || in.vec().size() != out.vec().size())
    panic("interpolate: inputRange and outputRange need the same length, at least 2");
  struct Interpolation : AnimSource {
    AnimatedNode source;
    std::vector<double> in, out;
    bool clamp;
    double value() const override {
      const double x = source.value();
      if (clamp && x <= in.front()) return out.front();
      if (clamp && x >= in.back()) return out.back();
      size_t i = 1;
      while (i + 1 < in.size() && x > in[i]) i++;
      const double span = in[i] - in[i - 1];
      return span == 0 ? out[i] : out[i - 1] + (out[i] - out[i - 1]) * (x - in[i - 1]) / span;
    }
  };
  auto s = std::make_shared<Interpolation>();
  s->source = *this;
  s->in = in.vec();
  s->out = out.vec();
  s->clamp = clamp;
  return AnimatedNode(std::move(s));
}

void Animation::start(Fn<void(Ref<EndResult>)> done) const {
  if (!p_) return;
  p_->start([done](bool finished) {
    if (done) done(std::make_shared<EndResult>(EndResult{finished}));
  });
}

namespace {

// Drives one value; runs on the engine's frame clock.
class Leaf : public AnimationImpl {
 public:
  explicit Leaf(std::shared_ptr<AnimatedValue::Cell> cell) : cell_(std::move(cell)) {}

  void start(Done done) override {
    stop();
    if (cell_) {
      if (auto d = cell_->driver.lock()) d->stop();
      cell_->driver = weak_from_this();
    }
    done_ = std::move(done);
    started_ = -1;
    running_ = true;
    Engine::Impl& e = Engine::Impl::current();
    e.animations.push_back(shared_from_this());
    e.schedule();
  }
  void stop() override { finish(false); }
  const std::shared_ptr<AnimatedValue::Cell>& cell() const { return cell_; }
  bool tick(double now) override {
    if (!running_) return false;
    if (started_ < 0) {
      started_ = now;
      begin();
    }
    const bool more = step(now - started_);
    if (!more) finish(true);
    return more;
  }

 protected:
  virtual void begin() = 0;
  virtual bool step(double elapsed) = 0;
  std::shared_ptr<AnimatedValue::Cell> cell_;  // null for a plain delay

 private:
  void finish(bool finished) {
    if (!running_) return;
    running_ = false;
    if (cell_) cell_->driver.reset();
    if (auto d = std::exchange(done_, nullptr)) d(finished);
  }
  Done done_;
  double started_ = -1;
  bool running_ = false;
};

struct Timing : Leaf {
  Timing(std::shared_ptr<AnimatedValue::Cell> c, TimingConfig cfg) : Leaf(std::move(c)), config(std::move(cfg)) {}
  TimingConfig config;
  double from = 0;
  void begin() override { if (cell_) from = cell_->v; }
  bool step(double t) override {
    t -= config.delay;
    if (t < 0) return true;
    const double p = config.duration > 0 ? std::min(t / config.duration, 1.0) : 1;
    if (cell_) {
      const double e = config.easing ? config.easing(p) : easing::inOut(EasingFn(easing::ease))(p);
      cell_->v = p >= 1 ? config.toValue : from + (config.toValue - from) * e;
    }
    return p < 1;
  }
};

// Closed-form damped harmonic oscillator, so the result does not depend on frame rate.
struct Spring : Leaf {
  Spring(std::shared_ptr<AnimatedValue::Cell> c, SpringConfig cfg) : Leaf(std::move(c)), config(cfg) {}
  SpringConfig config;
  double from = 0;
  void begin() override { from = cell_->v; }
  bool step(double ms) override {
    const double t = ms / 1000, x0 = config.toValue - from;
    const double w0 = std::sqrt(config.stiffness / config.mass);
    const double zeta = config.damping / (2 * std::sqrt(config.stiffness * config.mass));
    const double v0 = -config.velocity;
    double x, v;  // displacement from the target, velocity
    if (zeta < 1) {
      const double w1 = w0 * std::sqrt(1 - zeta * zeta), env = std::exp(-zeta * w0 * t);
      const double k = (v0 + zeta * w0 * x0) / w1, s = std::sin(w1 * t), c = std::cos(w1 * t);
      x = env * (k * s + x0 * c);
      v = env * (w1 * (k * c - x0 * s) - zeta * w0 * (k * s + x0 * c));
    } else {
      const double env = std::exp(-w0 * t);
      x = env * (x0 + (v0 + w0 * x0) * t);
      v = env * (v0 - w0 * (v0 + w0 * x0) * t);
    }
    const bool settled = std::fabs(x) < 0.001 * std::max(1.0, std::fabs(x0)) && std::fabs(v) < 0.001 * std::max(1.0, std::fabs(x0));
    cell_->v = settled || t > 30 ? config.toValue : config.toValue - x;
    return !(settled || t > 30);
  }
};

struct Sequence : AnimationImpl {
  std::vector<Animation> steps;
  size_t index = 0;
  Done done;
  bool running = false;
  void start(Done d) override {
    stop();
    done = std::move(d);
    running = true;
    index = 0;
    next();
  }
  void next() {
    if (index == steps.size()) return finish(true);
    steps[index].impl()->start([self = std::static_pointer_cast<Sequence>(shared_from_this())](bool ok) {
      if (!self->running) return;
      if (!ok) return self->finish(false);
      self->index++;
      self->next();
    });
  }
  void finish(bool ok) {
    running = false;
    if (auto d = std::exchange(done, nullptr)) d(ok);
  }
  void stop() override {
    if (!running) return;
    running = false;
    if (index < steps.size()) steps[index].stop();
    finish(false);
  }
};

struct Parallel : AnimationImpl {
  std::vector<Animation> steps;
  size_t remaining = 0;
  bool ok = true;
  Done done;
  void start(Done d) override {
    stop();
    done = std::move(d);
    ok = true;
    remaining = steps.size();
    if (!remaining) return finish();
    for (const Animation& a : steps)
      a.impl()->start([self = std::static_pointer_cast<Parallel>(shared_from_this())](bool finished) {
        self->ok = self->ok && finished;
        if (self->remaining && --self->remaining == 0) self->finish();
      });
  }
  void finish() { if (auto d = std::exchange(done, nullptr)) d(ok); }
  void stop() override { if (remaining) for (const Animation& a : steps) a.stop(); }
};

// Each iteration restarts from the values the animation began with, as in React Native.
struct Loop : AnimationImpl {
  Animation body;
  double iterations = -1, count = 0;
  Done done;
  bool running = false;
  std::vector<std::pair<std::shared_ptr<AnimatedValue::Cell>, double>> initial;

  static void cells(const std::shared_ptr<AnimationImpl>& a, Loop& out);

  void start(Done d) override {
    stop();
    done = std::move(d);
    running = true;
    count = 0;
    initial.clear();
    cells(body.impl(), *this);
    iterate();
  }
  void iterate() {
    if (iterations >= 0 && count >= iterations) return finish(true);
    if (count++ > 0) for (auto& [cell, v] : initial) cell->v = v;
    body.impl()->start([self = std::static_pointer_cast<Loop>(shared_from_this())](bool ok) {
      if (!self->running) return;
      if (ok) self->iterate();
      else self->finish(false);
    });
  }
  void finish(bool ok) {
    running = false;
    if (auto d = std::exchange(done, nullptr)) d(ok);
  }
  void stop() override {
    if (!running) return;
    running = false;
    body.stop();
    finish(false);
  }
};

void Loop::cells(const std::shared_ptr<AnimationImpl>& a, Loop& out) {
  auto add = [&](const std::shared_ptr<AnimatedValue::Cell>& c) {
    if (!c) return;
    for (auto& [known, v] : out.initial) if (known == c) return;
    out.initial.emplace_back(c, c->v);
  };
  if (auto t = std::dynamic_pointer_cast<Leaf>(a)) add(t->cell());
  if (auto s = std::dynamic_pointer_cast<Sequence>(a)) for (auto& x : s->steps) cells(x.impl(), out);
  if (auto p = std::dynamic_pointer_cast<Parallel>(a)) for (auto& x : p->steps) cells(x.impl(), out);
}

}  // namespace

Animation animated::timing(const AnimatedValue& v, TimingConfig c) {
  return Animation(std::make_shared<Timing>(v.cell(), std::move(c)));
}
Animation animated::spring(const AnimatedValue& v, SpringConfig c) {
  if (c.tension || c.friction) {  // React Native's (Origami) conversion
    c.stiffness = (c.tension.value_or(40) - 30) * 3.62 + 194;
    c.damping = (c.friction.value_or(7) - 8) * 3 + 25;
  }
  if (c.stiffness <= 0 || c.mass <= 0 || c.damping <= 0) panic("spring: stiffness, damping and mass must be positive");
  return Animation(std::make_shared<Spring>(v.cell(), c));
}
Animation animated::delay(double ms) {
  TimingConfig c;
  c.duration = ms;
  return Animation(std::make_shared<Timing>(nullptr, std::move(c)));
}
Animation animated::sequence(const Array<Animation>& steps) {
  auto s = std::make_shared<Sequence>();
  s->steps = steps.vec();
  return Animation(std::move(s));
}
Animation animated::parallel(const Array<Animation>& steps) {
  auto s = std::make_shared<Parallel>();
  s->steps = steps.vec();
  return Animation(std::move(s));
}
Animation animated::loop(const Animation& a, double iterations) {
  auto l = std::make_shared<Loop>();
  l->body = a;
  l->iterations = iterations;
  return Animation(std::move(l));
}

double easing::linear(double t) { return t; }
double easing::quad(double t) { return t * t; }
double easing::cubic(double t) { return t * t * t; }
// Cubic bezier (0.42, 0, 1, 1), the curve React Native calls `ease`.
double easing::ease(double x) {
  double lo = 0, hi = 1;
  for (int i = 0; i < 30; i++) {
    const double t = (lo + hi) / 2, u = 1 - t;
    (3 * u * u * t * 0.42 + 3 * u * t * t + t * t * t < x ? lo : hi) = t;
  }
  const double t = (lo + hi) / 2;
  return x <= 0 ? 0 : x >= 1 ? 1 : 3 * (1 - t) * t * t + t * t * t;
}
EasingFn easing::in(EasingFn f) { return f; }
EasingFn easing::out(EasingFn f) { return EasingFn([f](double t) { return 1 - f(1 - t); }); }
EasingFn easing::inOut(EasingFn f) {
  return EasingFn([f](double t) { return t < 0.5 ? f(t * 2) / 2 : 1 - f((1 - t) * 2) / 2; });
}

AnimatedValue useAnimatedValue(double initial) {
  struct H : detail::Hook {
    AnimatedValue value;
    void unmount() override { if (auto d = value.cell()->driver.lock()) d->stop(); }
  };
  return detail::hook<H>([&] {
           auto h = std::make_unique<H>();
           h->value = AnimatedValue(initial);
           return h;
         })
      .value;
}

}  // namespace rng
