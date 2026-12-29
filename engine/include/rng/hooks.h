#pragma once

#include "rng/animated.h"
#include "rng/element.h"

namespace rng {

struct Instance;

namespace detail {

struct Hook {
  virtual ~Hook() = default;
  virtual void unmount() {}
};

// Returns the current component's next hook slot, creating it on first render.
Hook* nextHook(const std::function<std::unique_ptr<Hook>()>& create);
Instance* currentInstance();
void invalidate(Instance* instance);
void queueEffect(Instance* instance, std::function<void()> run);

template <class H, class Make>
H& hook(Make make) {
  Hook* h = nextHook([&]() -> std::unique_ptr<Hook> { return make(); });
  H* typed = dynamic_cast<H*>(h);
  if (!typed) panic("hooks were called in a different order than in the previous render");
  return *typed;
}

template <class T>
struct StateCell {
  T value;
  Instance* owner;  // null once unmounted
};

template <class T>
struct StateHook : Hook {
  std::shared_ptr<StateCell<T>> cell;
  void unmount() override { cell->owner = nullptr; }
};

template <class T, class Deps>
struct MemoHook : Hook {
  std::optional<T> value;
  std::optional<Deps> deps;
};

template <class T>
struct RefHook : Hook {
  std::shared_ptr<T> ref;
};

}  // namespace detail

template <class T>
class Setter {
 public:
  Setter() = default;
  explicit Setter(std::weak_ptr<detail::StateCell<T>> c) : cell_(std::move(c)) {}

  void operator()(T next) const {
    auto c = cell_.lock();
    if (!c || !c->owner || c->value == next) return;
    c->value = std::move(next);
    detail::invalidate(c->owner);
  }
  // setX(prev => next)
  template <class F>
  void update(F f) const {
    if (auto c = cell_.lock(); c && c->owner) (*this)(f(T(c->value)));
  }
  friend bool operator==(const Setter& a, const Setter& b) {
    return !a.cell_.owner_before(b.cell_) && !b.cell_.owner_before(a.cell_);
  }

 private:
  std::weak_ptr<detail::StateCell<T>> cell_;
};

template <class T, class Init>
std::tuple<T, Setter<T>> useState(Init init) {
  auto& h = detail::hook<detail::StateHook<T>>([&] {
    auto s = std::make_unique<detail::StateHook<T>>();
    s->cell = std::make_shared<detail::StateCell<T>>(
        detail::StateCell<T>{init(), detail::currentInstance()});
    return s;
  });
  return {h.cell->value, Setter<T>(h.cell)};
}

template <class T, class Compute, class... D>
T useMemo(Compute compute, const std::tuple<D...>& deps) {
  using H = detail::MemoHook<T, std::tuple<D...>>;
  auto& h = detail::hook<H>([] { return std::make_unique<H>(); });
  if (!h.deps || !(*h.deps == deps)) {
    h.value = compute();
    h.deps = deps;
  }
  return *h.value;
}

// The reducer always sees the latest state; `dispatch` keeps its identity.
template <class S, class A, class Reducer, class Init>
std::tuple<S, Fn<void(A)>> useReducer(Reducer reducer, Init init) {
  const auto [state, set] = useState<S>(init);
  const Setter<S> setter = set;
  Fn<void(A)> dispatch = useMemo<Fn<void(A)>>(
      [&] { return Fn<void(A)>([=](A a) { setter.update([&](const S& s) { return reducer(s, a); }); }); },
      std::tuple<>());
  return {state, dispatch};
}

template <class T>
struct RefObject {
  T current{};
};

template <class T, class Init>
Ref<RefObject<T>> useRef(Init init) {
  using H = detail::RefHook<RefObject<T>>;
  return detail::hook<H>([&] {
           auto r = std::make_unique<H>();
           r->ref = std::make_shared<RefObject<T>>(RefObject<T>{init()});
           return r;
         })
      .ref;
}

using Cleanup = Fn<void()>;

namespace detail {
struct EffectHook : Hook {
  Cleanup cleanup;
  void unmount() override {
    if (cleanup) std::exchange(cleanup, {})();
  }
};
template <class Deps>
struct EffectHookWithDeps : EffectHook {
  std::optional<Deps> deps;
};
inline void scheduleEffect(EffectHook& h, std::function<Cleanup()> effect) {
  queueEffect(currentInstance(), [&h, effect = std::move(effect)] {
    h.unmount();
    h.cleanup = effect();
  });
}
}  // namespace detail

// Effects run after the frame's tree has been committed and laid out.
template <class... D>
void useEffect(std::function<Cleanup()> effect, const std::tuple<D...>& deps) {
  using H = detail::EffectHookWithDeps<std::tuple<D...>>;
  auto& h = detail::hook<H>([] { return std::make_unique<H>(); });
  if (h.deps && *h.deps == deps) return;
  h.deps = deps;
  detail::scheduleEffect(h, std::move(effect));
}
inline void useEffect(std::function<Cleanup()> effect) {  // no dependency list: every render
  detail::scheduleEffect(detail::hook<detail::EffectHook>(
                             [] { return std::make_unique<detail::EffectHook>(); }),
                         std::move(effect));
}

AnimatedValue useAnimatedValue(double initial);

struct WindowDimensions {
  double width = 0, height = 0, scale = 1, fontScale = 1;
};
Ref<WindowDimensions> useWindowDimensions();

struct EdgeInsets {
  double top = 0, right = 0, bottom = 0, left = 0;
};
Ref<EdgeInsets> useSafeAreaInsets();

// Timers run on the engine clock, before rendering.
double setTimeout(Fn<void()> f, double ms = 0);
double setInterval(Fn<void()> f, double ms);
void clearTimer(std::optional<double> id);

}  // namespace rng
