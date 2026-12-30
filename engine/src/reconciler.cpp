// Turns element trees into a persistent instance tree, with React's rules: same type
// in the same slot (or same key) keeps its state, anything else remounts.
#include <algorithm>

#include "internal.h"

namespace rng {

// ---------------------------------------------------------------- elements

Node fragment(std::vector<Node> children, std::optional<String> key) {
  auto e = std::make_shared<Element>();
  e->key = std::move(key);
  e->children = std::move(children);
  return Node(std::move(e));
}

Node text(String s) {
  return host(HostKind::RawText, {}, [&](Element& e) { e.text = std::move(s); });
}

Node child(const Array<Node>& list) { return fragment(list.vec()); }

// ---------------------------------------------------------------- hooks

detail::Hook* detail::nextHook(const std::function<std::unique_ptr<Hook>()>& create) {
  Instance* i = Engine::Impl::current().rendering;
  if (!i) panic("hooks can only be called while a component renders");
  if (i->hookCursor == i->hooks.size()) {
    if (i->rendered) panic("rendered more hooks than during the previous render");
    i->hooks.push_back(create());
  }
  return i->hooks[i->hookCursor++].get();
}

Instance* detail::currentInstance() { return Engine::Impl::current().rendering; }
void detail::invalidate(Instance* i) { Engine::Impl::current().invalidate(i); }
void detail::scheduleEffect(EffectHook& h, std::function<Cleanup()> effect) {
  auto& e = Engine::Impl::current();
  if (!h.pending) e.effects.push_back({e.rendering, &h});  // else rendered twice in one frame: the last one wins
  h.pending = std::move(effect);
}

void Engine::Impl::runEffects() {
  // React's order: children before parents, and all cleanups before any effect.
  std::unordered_map<const Instance*, size_t> order;
  const std::function<void(const Instance&)> visit = [&](const Instance& i) {
    for (const auto& c : i.children) visit(*c);
    order.emplace(&i, order.size());
  };
  visit(*tree);
  auto queue = std::exchange(effects, {});
  std::stable_sort(queue.begin(), queue.end(),
                   [&](const QueuedEffect& a, const QueuedEffect& b) { return order[a.owner] < order[b.owner]; });
  // Neither step can unmount anything: state changes only mark components dirty.
  for (const QueuedEffect& q : queue) q.hook->unmount();
  for (const QueuedEffect& q : queue) q.hook->cleanup = std::exchange(q.hook->pending, {})();
}

// ---------------------------------------------------------------- reconciliation

void Engine::Impl::invalidate(Instance* i) {
  if (i->dirty) return;
  i->dirty = true;
  dirty.push_back(i);
  schedule();
}

void Engine::Impl::mountRoot() {
  struct Empty {};
  static Node (*rootFn)();
  rootFn = root;
  const Node app = component<Empty>([](const Ref<Empty>&) { return rootFn(); }, std::make_shared<Empty>());
  tree = std::make_unique<Instance>();
  tree->node = std::make_unique<RenderNode>(*this, HostKind::View);
  const Node el = rng::host(HostKind::View, {app}, [](Element&) {});
  update(*tree, el);
}

void Engine::Impl::flushRenders() {
  for (int count = 0; !dirty.empty(); count++) {
    if (count == 10000) panic("too many re-renders: a component keeps setting state");
    // Parents first: re-rendering one may re-render or unmount its dirty children.
    const auto it = std::min_element(dirty.begin(), dirty.end(),
                                     [](Instance* a, Instance* b) { return a->depth < b->depth; });
    Instance* i = *it;
    dirty.erase(it);
    if (!i->dirty || !renderComponent(*i)) continue;
    Instance* h = i->parent;
    while (!h->node) h = h->parent;
    commitHostChildren(*h);
  }
}

bool Engine::Impl::renderComponent(Instance& i) {
  i.dirty = false;
  i.hookCursor = 0;
  Instance* const previous = std::exchange(rendering, &i);
  renders++;
  const Node output = i.element->invoke(*i.element.get());
  rendering = previous;
  if (i.rendered && i.hookCursor != i.hooks.size())
    panic("rendered fewer hooks than during the previous render");
  i.rendered = true;
  return reconcileChildren(i, {output});
}

bool Engine::Impl::update(Instance& i, const Node& next) {
  if (i.element == next) return false;  // same element: nothing below can have changed
  i.element = next;
  switch (next->kind) {
    case Element::Kind::Component:
      return renderComponent(i);
    case Element::Kind::Fragment:
      return reconcileChildren(i, next->children);
    case Element::Kind::Host:
      i.node->setElement(next);
      if (reconcileChildren(i, next->children)) commitHostChildren(i);
      return false;
  }
  return false;
}

static bool sameType(const Element& a, const Element& b) {
  return a.kind == b.kind &&
         (a.kind != Element::Kind::Host || a.host == b.host) &&
         (a.kind != Element::Kind::Component || a.component == b.component);
}

bool Engine::Impl::reconcileChildren(Instance& parent, const std::vector<Node>& next) {
  std::vector<std::unique_ptr<Instance>> old = std::move(parent.children);
  parent.children.clear();

  std::unordered_map<std::string, size_t> byKey;
  std::unordered_map<size_t, size_t> bySlot;
  for (size_t i = 0; i < old.size(); i++) {
    if (old[i]->element->key) byKey.emplace(old[i]->element->key->utf8(), i);
    else bySlot.emplace(old[i]->slot, i);
  }

  bool changed = false;
  size_t lastOld = 0;
  std::vector<std::unique_ptr<Instance>> result;
  std::set<std::string> seen;
  for (size_t slot = 0; slot < next.size(); slot++) {
    const Node& n = next[slot];
    if (!n) continue;
    std::unique_ptr<Instance> inst;
    size_t from = 0;
    if (n->key) {
      if (!seen.insert(n->key->utf8()).second)
        log("two children have the same key \"" + n->key->utf8() + "\"");
      if (auto it = byKey.find(n->key->utf8()); it != byKey.end() && old[it->second]) from = it->second + 1;
    } else if (auto it = bySlot.find(slot); it != bySlot.end()) {
      from = it->second + 1;
    }
    if (from && sameType(*old[from - 1]->element.get(), *n.get())) {
      inst = std::move(old[from - 1]);
      if (from < lastOld) changed = true;  // moved before an earlier sibling
      lastOld = from;
      inst->slot = slot;
      if (update(*inst, n)) changed = true;
    } else {
      changed = true;
      inst = std::make_unique<Instance>();
      inst->parent = &parent;
      inst->depth = parent.depth + 1;
      inst->slot = slot;
      if (n->kind == Element::Kind::Host) inst->node = std::make_unique<RenderNode>(*this, n->host);
      update(*inst, n);
    }
    result.push_back(std::move(inst));
  }
  for (auto& o : old) {
    if (!o) continue;
    changed = true;
    unmount(*o);
    o.reset();
  }
  parent.children = std::move(result);
  return changed;
}

void Engine::Impl::unmount(Instance& i) {
  std::erase_if(effects, [&](const QueuedEffect& e) { return e.owner == &i; });
  std::erase(dirty, &i);
  for (auto& h : i.hooks) h->unmount();
  for (auto& c : i.children) unmount(*c);
}

static void collectHosts(Instance& i, std::vector<RenderNode*>& out) {
  for (auto& c : i.children) {
    if (c->node) out.push_back(c->node.get());
    else collectHosts(*c, out);
  }
}

void Engine::Impl::commitHostChildren(Instance& h) {
  std::vector<RenderNode*> nodes;
  collectHosts(h, nodes);
  h.node->setChildren(std::move(nodes));
}

}  // namespace rng
