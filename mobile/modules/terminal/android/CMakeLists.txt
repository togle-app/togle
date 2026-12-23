cmake_minimum_required(VERSION 3.22.1)
project(togleterminal CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

# The engine for this processor. build.gradle fetches it and passes its folder as ENGINE.
add_library(ghostty-vt STATIC IMPORTED)
if(ANDROID_ABI STREQUAL "x86_64" AND DEV_X86_ENGINE)
  set_target_properties(ghostty-vt PROPERTIES IMPORTED_LOCATION "${DEV_X86_ENGINE}")
else()
  set_target_properties(ghostty-vt PROPERTIES IMPORTED_LOCATION "${ENGINE}/${ANDROID_ABI}/libghostty-vt.a")
endif()

add_library(togleterminal SHARED src/main/cpp/ghostty_jni.cpp)

# core/ holds what both phones share, such as the rule that keeps letters readable.
target_include_directories(togleterminal PRIVATE
  ${ENGINE}/include
  ${CMAKE_CURRENT_SOURCE_DIR}/../core)
# Static linking: keep GHOSTTY_API a no-op (see ghostty/vt/types.h).
target_compile_definitions(togleterminal PRIVATE GHOSTTY_STATIC)
target_compile_options(togleterminal PRIVATE -Wall -fvisibility=hidden)
# Android 15+ devices require 16 KB page alignment.
target_link_options(togleterminal PRIVATE -Wl,-z,max-page-size=16384)

if(ANDROID_ABI STREQUAL "x86_64" AND NOT DEV_X86_ENGINE)
  # Zig emits general-dynamic TLS on x86_64, which needs __tls_get_addr;
  # bionic only exports it from API 29. Let it stay undefined at link time
  # (overrides AGP's --no-undefined): x86_64 is an emulator-only ABI and
  # API 29+ emulators resolve it from libc.so at load.
  target_link_options(togleterminal PRIVATE -Wl,-z,undefs)
endif()

target_link_libraries(togleterminal ghostty-vt log)
