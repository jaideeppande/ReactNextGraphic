# ReactNextGraphic

React Native apps without JavaScript. You write TSX as usual; a compiler turns it into
native code at build time, and an engine written in C++ runs it and draws every pixel on
the GPU. The app contains no JS engine, no bytecode, no bridge and no platform views.

```tsx
export default function App() {
  const [count, setCount] = useState(0);
  return (
    <Pressable onPress={() => setCount(count + 1)} style={styles.button}>
      <Text>Count {count}</Text>
    </Pressable>
  );
}
```

```
 App.tsx ──rngc──▶ app.cpp ──clang──┐
                                    ├──▶ one native binary
 engine (C++, Yoga, text, input) ───┘

 on each frame:  state ▶ components ▶ layout ▶ display list ▶ one shader ▶ GLES 3 / Metal
```

## Try it

You need Rust, CMake and Clang. On Linux also `libgles-dev libegl-dev` and Mesa.

```sh
./rng check   examples/tasks/App.tsx              # type-check
./rng run     examples/tasks/App.tsx tapText:"Add task" wait:500 shot:out.png
./rng android examples/tasks/App.tsx --install    # needs ANDROID_HOME with an NDK
./rng ios     examples/tasks/App.tsx              # simulator .app; --device for an Xcode project
./rng test                                        # add --sanitize for ASan and UBSan
```

`run` works without a window or a phone: it takes a script of taps, drags, waits and
screenshots ([all commands](hosts/headless/main.cpp)). Time is simulated, so runs repeat exactly.

Run `npm install && npm run types` as well. Apps are ordinary TypeScript and are checked
against React Native's own type definitions; npm is used for nothing else.

## How it differs from React Native

| | React Native | Here |
|---|---|---|
| App code | JavaScript on Hermes | compiled to machine code |
| State and hooks | React in JS | same rules, in C++ (`engine/src/reconciler.cpp`) |
| Layout | Yoga | the same Yoga |
| Drawing | `UIView` / `android.view` | one instanced shader, usually one draw call per screen |
| Text | platform text | glyph atlas, bundled Inter font |
| Touch, scrolling, animations | cross threads or need the native driver | always in the engine; scrolling and animating run no component code |

Because the engine draws everything, a screen looks the same on both platforms. The cost is
that nothing the platform gives its own views comes for free: see the limits below.

## What works

- **Components:** `View`, `Text` (nested styles, `numberOfLines`), `Image` (bundled PNG/JPEG),
  `Pressable`, `ScrollView`, `SafeAreaView`, `Animated.View` and friends, your own function
  components, fragments, keys, `children`.
- **Hooks:** `useState`, `useReducer`, `useEffect`, `useLayoutEffect`, `useMemo`, `useCallback`,
  `useRef`, `useAnimatedValue`, `useWindowDimensions`, `useSafeAreaInsets`, and custom hooks.
- **Animated:** `timing`, `spring`, `sequence`, `parallel`, `loop`, `delay`, `interpolate`, `Easing`.
- **Style:** all of flexbox, borders, corners, shadows, opacity, transforms, z-index, clipping. The
  complete list is [`style_props.def`](engine/include/rng/style_props.def), which the compiler and
  the engine both read.
- **TypeScript:** functions, closures, objects, arrays, string unions, discriminated unions,
  destructuring, spread, optional chaining, imports between your files.

Anything else is a compile error that says what to do instead:

```
App.tsx:6:11: error: <FlatList> is not supported yet; use a <ScrollView> and map over the data
```

## Limits

**Missing, and most apps need them:** `TextInput` and the keyboard, `FlatList`, accessibility
(the props are accepted with a warning and ignored, so screen readers see an empty view),
networking and all async code, `Context`, navigation, and calling platform APIs.

**By design:** npm packages cannot be used, because they contain JavaScript. A value has one native
type, so `string | number` is not allowed. No classes, enums, generics, `try`/`catch` or regular
expressions.

**Rough edges:**
- Text supports Latin, Greek and Cyrillic in Inter only: no emoji, no right-to-left or complex
  scripts, no custom fonts.
- `opacity` applies to each element rather than to the group, so overlapping children show through.
- Clipping follows rotated views only by their bounding box, and only the innermost rounded clip
  keeps its corners.
- One finger at a time; no scroll bars or overscroll bounce.
- An `onPress` handler gets no event object. `transform` must be ordered translate, rotate, scale.
- A running `setInterval` keeps the frame loop awake. Without timers or animations an idle app
  uses no CPU.
- Reading a value that is `undefined` where TypeScript would have complained ends the app with a
  message; `npm run types` finds these.
- No hot reload: a change means a rebuild.

## Layout of the repository

| | |
|---|---|
| `compiler/` | `rngc`, in Rust: parses with oxc, checks types, emits C++ |
| `engine/include/rng`, `engine/src` | values, hooks, reconciler, layout, text, input, painting |
| `engine/gpu` | the shader and its GLES 3 and Metal backends |
| `hosts/` | the thin shells for Android, iOS and headless runs |
| `tests/` | behavior scripts, reference images, compile-error tests |
| `third_party/` | Yoga (MIT), stb (public domain), Inter (OFL) |
