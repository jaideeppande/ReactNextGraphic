// iOS host: one view with a Metal layer. UIKit supplies the window, touches and the
// display link; everything on screen is drawn by the engine.
#import <QuartzCore/CAMetalLayer.h>
#import <UIKit/UIKit.h>

#include <map>
#include <memory>

#include "gpu/metal_renderer.h"
#include "rng/engine.h"

using rng::Engine;
using rng::Touch;

@interface RNGView : UIView
@end

@implementation RNGView {
  std::unique_ptr<Engine> _engine;
  std::unique_ptr<rng::MetalRenderer> _renderer;
  CADisplayLink* _link;
  std::map<void*, int> _touches;  // UITouch -> pointer id
  int _nextTouch;
  BOOL _redraw;
}

+ (Class)layerClass {
  return CAMetalLayer.class;
}

- (instancetype)initWithFrame:(CGRect)frame {
  self = [super initWithFrame:frame];
  self.multipleTouchEnabled = YES;
  auto* layer = static_cast<CAMetalLayer*>(self.layer);
  layer.device = MTLCreateSystemDefaultDevice();
  layer.pixelFormat = MTLPixelFormatBGRA8Unorm;
  _renderer = std::make_unique<rng::MetalRenderer>(layer.device, layer.pixelFormat);

  __weak RNGView* weakSelf = self;
  rng::Host host;
  host.platform = "ios";
  host.requestFrame = [weakSelf] { [weakSelf wake]; };
  host.loadAsset = [](const std::string& name) {
    NSString* path = [NSBundle.mainBundle.resourcePath stringByAppendingPathComponent:[@"assets/" stringByAppendingString:@(name.c_str())]];
    NSData* data = [NSData dataWithContentsOfFile:path];
    const auto* bytes = static_cast<const uint8_t*>(data.bytes);
    return std::vector<uint8_t>(bytes, bytes + data.length);
  };
  _engine = std::make_unique<Engine>(std::move(host), rng::appRoot);

  _link = [CADisplayLink displayLinkWithTarget:self selector:@selector(tick:)];
  [_link addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
  return self;
}

- (void)wake {
  _link.paused = NO;
}

- (void)layoutSubviews {
  [super layoutSubviews];
  const CGFloat scale = self.window.screen.scale ?: UIScreen.mainScreen.scale;
  const CGSize size = self.bounds.size;
  auto* layer = static_cast<CAMetalLayer*>(self.layer);
  layer.contentsScale = scale;
  layer.drawableSize = CGSizeMake(round(size.width * scale), round(size.height * scale));
  const UIEdgeInsets i = self.safeAreaInsets;
  _engine->resize(float(size.width), float(size.height), float(scale), {i.top, i.right, i.bottom, i.left});
  _redraw = YES;
  [self wake];
}

- (void)safeAreaInsetsDidChange {
  [super safeAreaInsetsDidChange];
  [self setNeedsLayout];
}

- (void)tick:(CADisplayLink*)link {
  // UITouch.timestamp uses the same clock (seconds since boot).
  const BOOL changed = _engine->frame(CACurrentMediaTime() * 1000);
  if (changed || _redraw) {
    if (id<CAMetalDrawable> drawable = [static_cast<CAMetalLayer*>(self.layer) nextDrawable]) {
      _renderer->draw(_engine->displayList(), drawable.texture, drawable);
      _redraw = NO;
    }
  }
  link.paused = !_redraw && !_engine->needsFrame();
}

- (void)send:(NSSet<UITouch*>*)touches phase:(Touch::Phase)phase {
  for (UITouch* t in touches) {
    void* key = (__bridge void*)t;
    if (phase == Touch::Phase::Down) _touches[key] = _nextTouch++;
    const auto it = _touches.find(key);
    if (it == _touches.end()) continue;
    const CGPoint p = [t locationInView:self];
    _engine->touch({phase, it->second, float(p.x), float(p.y), t.timestamp * 1000});
    if (phase == Touch::Phase::Up || phase == Touch::Phase::Cancel) _touches.erase(it);
  }
}

- (void)touchesBegan:(NSSet<UITouch*>*)touches withEvent:(UIEvent*)event {
  [self send:touches phase:Touch::Phase::Down];
}
- (void)touchesMoved:(NSSet<UITouch*>*)touches withEvent:(UIEvent*)event {
  [self send:touches phase:Touch::Phase::Move];
}
- (void)touchesEnded:(NSSet<UITouch*>*)touches withEvent:(UIEvent*)event {
  [self send:touches phase:Touch::Phase::Up];
}
- (void)touchesCancelled:(NSSet<UITouch*>*)touches withEvent:(UIEvent*)event {
  [self send:touches phase:Touch::Phase::Cancel];
}
@end

@interface RNGAppDelegate : UIResponder <UIApplicationDelegate>
@property(nonatomic, strong) UIWindow* window;
@end

@implementation RNGAppDelegate
- (BOOL)application:(UIApplication*)application didFinishLaunchingWithOptions:(NSDictionary*)options {
  self.window = [[UIWindow alloc] initWithFrame:UIScreen.mainScreen.bounds];
  UIViewController* controller = [UIViewController new];
  controller.view = [[RNGView alloc] initWithFrame:self.window.bounds];
  self.window.rootViewController = controller;
  [self.window makeKeyAndVisible];
  return YES;
}
@end

int main(int argc, char* argv[]) {
  @autoreleasepool {
    return UIApplicationMain(argc, argv, nil, NSStringFromClass(RNGAppDelegate.class));
  }
}
