#pragma once

#include <ghostty/vt.h>

// Full-screen programs such as Codex have their own scroll position. Only a program
// actually tracking the mouse on the alternate screen gets wheel events. In particular,
// never turn a swipe into arrow keys or a page key at a shell prompt.
inline bool terminal_wants_wheel(GhosttyTerminal terminal) {
  GhosttyTerminalScreen screen{};
  bool tracking = false;
  return ghostty_terminal_get(terminal, GHOSTTY_TERMINAL_DATA_ACTIVE_SCREEN, &screen) == GHOSTTY_SUCCESS &&
         screen == GHOSTTY_TERMINAL_SCREEN_ALTERNATE &&
         ghostty_terminal_get(terminal, GHOSTTY_TERMINAL_DATA_MOUSE_TRACKING, &tracking) == GHOSTTY_SUCCESS && tracking;
}

// Let the same engine that parsed the screen (including compressed snapshots and
// split mode changes) choose the mouse protocol. Coordinates here are zero-based cells.
class TerminalWheel {
  GhosttyMouseEncoder encoder = nullptr;
  GhosttyMouseEvent event = nullptr;
  GhosttyMouseEncoderSize size{};

 public:
  TerminalWheel() {
    ghostty_mouse_encoder_new(nullptr, &encoder);
    ghostty_mouse_event_new(nullptr, &event);
  }
  ~TerminalWheel() {
    ghostty_mouse_event_free(event);
    ghostty_mouse_encoder_free(encoder);
  }
  TerminalWheel(const TerminalWheel &) = delete;
  TerminalWheel &operator=(const TerminalWheel &) = delete;

  void resize(uint32_t cols, uint32_t rows, uint32_t width, uint32_t height) {
    size.size = sizeof(size);
    size.cell_width = width;
    size.cell_height = height;
    size.screen_width = cols * width;
    size.screen_height = rows * height;
  }

  size_t encode(GhosttyTerminal terminal, bool up, uint16_t col, uint16_t row, uint8_t *out, size_t capacity) {
    if (!encoder || !event || !size.cell_width || !size.cell_height || !terminal_wants_wheel(terminal)) return 0;
    ghostty_mouse_event_set_action(event, GHOSTTY_MOUSE_ACTION_PRESS);
    ghostty_mouse_event_set_button(event, up ? GHOSTTY_MOUSE_BUTTON_FOUR : GHOSTTY_MOUSE_BUTTON_FIVE);
    ghostty_mouse_event_set_position(event, {(col + 0.5f) * size.cell_width, (row + 0.5f) * size.cell_height});
    size_t written = 0;
#if GHOSTTY_VT_VERSION_MAJOR >= 1
    if (ghostty_mouse_encoder_set_from_terminal(encoder, terminal) != GHOSTTY_SUCCESS ||
        ghostty_mouse_encoder_set(encoder, GHOSTTY_MOUSE_ENCODER_OPT_SIZE, &size) != GHOSTTY_SUCCESS ||
        ghostty_mouse_encoder_encode(encoder, event, out, capacity, &written) != GHOSTTY_SUCCESS) return 0;
#else
    // Android currently links the earlier libghostty-vt API.
    ghostty_mouse_encoder_setopt_from_terminal(encoder, terminal);
    ghostty_mouse_encoder_setopt(encoder, GHOSTTY_MOUSE_ENCODER_OPT_SIZE, &size);
    if (ghostty_mouse_encoder_encode(encoder, event, reinterpret_cast<char *>(out), capacity, &written) != GHOSTTY_SUCCESS)
      return 0;
#endif
    return written;
  }
};
