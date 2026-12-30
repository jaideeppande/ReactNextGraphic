cmake_minimum_required(VERSION 3.22)
project(ReactNextGraphic C CXX)

# Usually driven by the ./rng script. By hand:
#   cmake -B build -DRNG_APP=examples/tasks/App.tsx -DRNGC=compiler/target/release/rngc
set(RNG_APP "" CACHE FILEPATH "Entry .tsx file of the app")
set(RNGC "${CMAKE_CURRENT_SOURCE_DIR}/compiler/target/release/rngc" CACHE FILEPATH "TSX compiler")
set(RNG_APP_ID "com.example.rng" CACHE STRING "Bundle identifier (iOS)")
set(RNG_APP_NAME "RNG" CACHE STRING "Display name (iOS)")
option(RNG_TESTS "Build the test apps (see tests/run.sh)" OFF)
option(RNG_SANITIZE "Build with address and undefined behavior sanitizers" OFF)

# JavaScript evaluates operands and arguments left to right. C++ leaves the order open;
# Clang, the compiler of both target platforms, keeps it.
if(NOT CMAKE_CXX_COMPILER_ID MATCHES "Clang")
  message(FATAL_ERROR "compiled apps rely on Clang's evaluation order; configure with -DCMAKE_CXX_COMPILER=clang++")
endif()

if(NOT CMAKE_BUILD_TYPE AND NOT CMAKE_CONFIGURATION_TYPES)
  set(CMAKE_BUILD_TYPE Release)
endif()
set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)
add_compile_definitions(_USE_MATH_DEFINES)
if(RNG_SANITIZE)
  add_compile_options(-fsanitize=address,undefined -fno-sanitize-recover=all -fno-omit-frame-pointer)
  add_link_options(-fsanitize=address,undefined)
endif()

# ---------------------------------------------------------------- engine

file(GLOB_RECURSE YOGA_SOURCES CONFIGURE_DEPENDS third_party/yoga/yoga/*.cpp)
add_library(yoga STATIC ${YOGA_SOURCES})
target_include_directories(yoga SYSTEM PUBLIC third_party/yoga)

file(GLOB ENGINE_SOURCES CONFIGURE_DEPENDS engine/src/*.cpp)
add_library(rng STATIC ${ENGINE_SOURCES})
target_include_directories(rng PUBLIC engine/include engine)
target_include_directories(rng SYSTEM PUBLIC third_party/stb)
target_compile_options(rng PRIVATE -Wall -Wextra)
target_link_libraries(rng PUBLIC yoga)

if(APPLE)
  enable_language(OBJCXX)
  set(CMAKE_OBJCXX_STANDARD 20)
  target_sources(rng PRIVATE engine/gpu/metal_renderer.mm)
  set_source_files_properties(engine/gpu/metal_renderer.mm PROPERTIES COMPILE_OPTIONS -fobjc-arc)
  target_link_libraries(rng PUBLIC "-framework Metal" "-framework QuartzCore" "-framework Foundation")
else()
  target_sources(rng PRIVATE engine/gpu/gl_renderer.cpp)
endif()
if(ANDROID)
  target_link_libraries(rng PUBLIC log GLESv3 EGL android)
elseif(NOT APPLE)
  target_link_libraries(rng PUBLIC EGL GLESv2)
endif()

# ---------------------------------------------------------------- app

# Compiles an entry .tsx to C++ and collects its assets in <binary dir>/<name>-assets.
function(rng_compile_app name entry)
  set(gen ${CMAKE_CURRENT_BINARY_DIR}/${name}.gen)
  file(MAKE_DIRECTORY ${gen})
  add_custom_command(
    OUTPUT ${gen}/app.cpp ${gen}/assets.txt
    COMMAND ${RNGC} ${entry} -o ${gen}/app.cpp --assets ${gen}/assets.txt --depfile ${gen}/app.d
    COMMAND ${CMAKE_COMMAND} -DLIST=${gen}/assets.txt -DFONTS=${PROJECT_SOURCE_DIR}/third_party/inter
            -DOUT=${CMAKE_CURRENT_BINARY_DIR}/${name}-assets -P ${PROJECT_SOURCE_DIR}/cmake/Assets.cmake
    DEPENDS ${RNGC} ${entry}
    DEPFILE ${gen}/app.d
    COMMENT "Compiling ${entry} to native code"
    VERBATIM)
  add_library(${name}_code OBJECT ${gen}/app.cpp)
  target_link_libraries(${name}_code PUBLIC rng)
  # `x == nullptr`-style checks on constants are normal in generated code.
  target_compile_options(${name}_code PRIVATE -w)
endfunction()

# A command-line program that runs an app offscreen.
function(rng_headless_app target name)
  if(APPLE)
    set(offscreen ${PROJECT_SOURCE_DIR}/hosts/headless/offscreen_metal.mm)
    set_source_files_properties(${offscreen} PROPERTIES COMPILE_OPTIONS -fobjc-arc)
  else()
    set(offscreen ${PROJECT_SOURCE_DIR}/hosts/headless/offscreen_gl.cpp)
  endif()
  if(NOT TARGET headless)
    add_library(headless OBJECT ${PROJECT_SOURCE_DIR}/hosts/headless/main.cpp ${offscreen})
    target_compile_options(headless PRIVATE -Wall -Wextra)
    target_link_libraries(headless PUBLIC rng)
  endif()
  add_executable(${target} $<TARGET_OBJECTS:headless>)
  target_link_libraries(${target} PRIVATE ${name}_code)
endfunction()

if(RNG_TESTS)
  file(GLOB TEST_APPS CONFIGURE_DEPENDS tests/behavior/*.tsx tests/golden/*.tsx)
  foreach(entry ${TEST_APPS})
    get_filename_component(name ${entry} NAME_WE)
    rng_compile_app(${name} ${entry})
    rng_headless_app(${name} ${name})
  endforeach()
  add_executable(imgdiff tests/imgdiff.cpp)
  target_include_directories(imgdiff SYSTEM PRIVATE third_party/stb)
endif()

if(NOT RNG_APP)
  return()
endif()
get_filename_component(RNG_APP "${RNG_APP}" ABSOLUTE)
rng_compile_app(app ${RNG_APP})

if(ANDROID)
  add_library(rngapp SHARED hosts/android/main.cpp ${ANDROID_NDK}/sources/android/native_app_glue/android_native_app_glue.c)
  target_include_directories(rngapp PRIVATE ${ANDROID_NDK}/sources/android/native_app_glue)
  target_link_libraries(rngapp PRIVATE app_code)
  target_link_options(rngapp PRIVATE -u ANativeActivity_onCreate -Wl,-z,max-page-size=16384)
elseif(CMAKE_SYSTEM_NAME STREQUAL "iOS")
  add_executable(rngapp MACOSX_BUNDLE hosts/ios/main.mm)
  target_compile_options(rngapp PRIVATE -fobjc-arc)
  target_link_libraries(rngapp PRIVATE app_code "-framework UIKit")
  set_target_properties(rngapp PROPERTIES
    MACOSX_BUNDLE_INFO_PLIST ${PROJECT_SOURCE_DIR}/hosts/ios/Info.plist.in
    XCODE_ATTRIBUTE_PRODUCT_BUNDLE_IDENTIFIER ${RNG_APP_ID}
    XCODE_ATTRIBUTE_TARGETED_DEVICE_FAMILY "1,2")
  add_custom_command(TARGET rngapp POST_BUILD
    COMMAND ${CMAKE_COMMAND} -E copy_directory ${CMAKE_CURRENT_BINARY_DIR}/app-assets $<TARGET_BUNDLE_DIR:rngapp>/assets)
else()
  rng_headless_app(rngapp app)
endif()
