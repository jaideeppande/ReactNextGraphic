// Animated values. They live entirely in the engine: a running animation updates
// the nodes bound to it each frame without re-rendering any component.
#pragma once

#include "rng/value.h"

namespace rng {

class AnimationImpl;

struct AnimSource {
  virtual ~AnimSource() = default;
  virtual double value() const = 0;
};

// Something readable by a style property: a value or an interpolation of one.
class AnimatedNode {
 public:
  AnimatedNode() = default;
  explicit AnimatedNode(std::shared_ptr<const AnimSource> s) : source_(std::move(s)) {}
  double value() const { return source_ ? source_->value() : 0; }
  // Piecewise linear; `clamp` limits the output to the range instead of extrapolating.
  AnimatedNode interpolate(const Array<double>& in, const Array<double>& out,
                           bool clamp = false) const;
  explicit operator bool() const { return static_cast<bool>(source_); }
  friend bool operator==(const AnimatedNode& a, const AnimatedNode& b) {
    return a.source_ == b.source_;
  }

 protected:
  std::shared_ptr<const AnimSource> source_;
};

class AnimatedValue : public AnimatedNode {
 public:
  AnimatedValue() : AnimatedValue(0) {}
  explicit AnimatedValue(double initial);
  void setValue(double v) const;  // also stops an animation driving this value

  struct Cell : AnimSource {
    double v = 0;
    std::weak_ptr<AnimationImpl> driver;
    double value() const override { return v; }
  };
  const std::shared_ptr<Cell>& cell() const { return cell_; }

 private:
  std::shared_ptr<Cell> cell_;
};

struct EndResult {
  bool finished = true;
};

class AnimationImpl : public std::enable_shared_from_this<AnimationImpl> {
 public:
  using Done = std::function<void(bool finished)>;
  virtual ~AnimationImpl() = default;
  virtual void start(Done done) = 0;
  virtual void stop() = 0;
  // Advances to `now` (ms). Returns false once finished. Only leaf animations tick.
  virtual bool tick(double) { return false; }
};

class Animation {
 public:
  Animation() = default;
  explicit Animation(std::shared_ptr<AnimationImpl> p) : p_(std::move(p)) {}
  void start(Fn<void(Ref<EndResult>)> done = {}) const;
  void stop() const { if (p_) p_->stop(); }
  const std::shared_ptr<AnimationImpl>& impl() const { return p_; }
  friend bool operator==(const Animation& a, const Animation& b) { return a.p_ == b.p_; }

 private:
  std::shared_ptr<AnimationImpl> p_;
};

using EasingFn = Fn<double(double)>;

struct TimingConfig {
  double toValue = 0, duration = 500, delay = 0;
  EasingFn easing;  // default: ease in-out
};
struct SpringConfig {
  double toValue = 0, stiffness = 230.2, damping = 22, mass = 1, velocity = 0;
  std::optional<double> tension, friction;  // alternative to stiffness and damping
};

namespace animated {
Animation timing(const AnimatedValue& v, TimingConfig c);
Animation spring(const AnimatedValue& v, SpringConfig c);
Animation delay(double ms);
Animation sequence(const Array<Animation>& steps);
Animation parallel(const Array<Animation>& steps);
Animation loop(const Animation& a, double iterations = -1);
}  // namespace animated

namespace easing {
double linear(double t);
double ease(double t);
double quad(double t);
double cubic(double t);
EasingFn in(EasingFn f);
EasingFn out(EasingFn f);
EasingFn inOut(EasingFn f);
}  // namespace easing

}  // namespace rng
