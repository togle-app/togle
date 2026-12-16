// The rule that keeps a letter readable on its background, for both phones: the iPhone's layer (terminal_core.cpp) and
// Android's (ghostty_jni.cpp). The computer's terminal keeps the same rule (xterm's minimumContrastRatio).
#ifndef TOGLE_TERMINAL_READABLE_H
#define TOGLE_TERMINAL_READABLE_H

#include <cmath>
#include <cstdint>

namespace togle {

/** How bright a colour looks, from 0 to 1, as WCAG counts it. Colours are ARGB. */
inline double luminance(uint32_t color) {
  const auto channel = [](uint32_t value) {
    const double c = static_cast<double>(value & 0xFF) / 255.0;
    return c <= 0.04045 ? c / 12.92 : std::pow((c + 0.055) / 1.055, 2.4);
  };
  return 0.2126 * channel(color >> 16) + 0.7152 * channel(color >> 8) + 0.0722 * channel(color);
}

inline double contrast(uint32_t a, uint32_t b) {
  const double x = luminance(a), y = luminance(b);
  return (x > y ? x + 0.05 : y + 0.05) / (x > y ? y + 0.05 : x + 0.05);
}

/**
 * The letter's colour, moved toward black or white, whichever stands out more from the background, until it has `ratio`
 * against it. A colour that has it already, and every colour while `ratio` is 1 or less, stays as it is.
 */
inline uint32_t readable(uint32_t foreground, uint32_t background, double ratio) {
  if (ratio <= 1 || contrast(foreground, background) >= ratio) return foreground;
  const uint32_t end = contrast(0xFF000000u, background) >= contrast(0xFFFFFFFFu, background) ? 0xFF000000u : 0xFFFFFFFFu;
  const auto mix = [&](double amount) {
    uint32_t mixed = 0xFF000000u;
    for (int shift = 0; shift <= 16; shift += 8) {
      const double from = (foreground >> shift) & 0xFF, to = (end >> shift) & 0xFF;
      mixed |= static_cast<uint32_t>(std::lround(from + (to - from) * amount)) << shift;
    }
    return mixed;
  };
  if (contrast(end, background) < ratio) return end;
  // The least change that is enough: the mix is found to within a 256th.
  double low = 0, high = 1;
  for (int step = 0; step < 8; step++) {
    const double middle = (low + high) / 2;
    if (contrast(mix(middle), background) >= ratio) high = middle;
    else low = middle;
  }
  return mix(high);
}

}  // namespace togle

#endif
