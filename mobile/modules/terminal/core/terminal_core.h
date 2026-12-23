/**
 * Ghostty's terminal engine as the phone's view needs it: one terminal, the rows to draw, the bytes a key sends.
 *
 * Plain C, so that Swift can call it. Everything runs on one thread. The engine is libghostty-vt 1.1.0.
 */
#ifndef TOGLE_TERMINAL_CORE_H
#define TOGLE_TERMINAL_CORE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct TogleTerminal TogleTerminal;

/** NULL when there is no memory for one. */
TogleTerminal *togle_terminal_new(uint16_t cols, uint16_t rows);
void togle_terminal_free(TogleTerminal *terminal);

/** What a program printed. Its questions to the terminal are answered where it runs, so no answer comes out here. */
void togle_terminal_write(TogleTerminal *terminal, const uint8_t *data, size_t length);
void togle_terminal_resize(
    TogleTerminal *terminal, uint16_t cols, uint16_t rows, uint32_t cell_width, uint32_t cell_height);

/** Colours in Ghostty's own syntax, such as "#0f1217". NULL takes the engine's default. */
void togle_terminal_set_colors(
    TogleTerminal *terminal, const char *foreground, const char *background, const char *cursor,
    const char *selection);
/** The first `count` of the 256 colours a program can name, in the same syntax. None goes back to the engine's own. */
void togle_terminal_set_palette(TogleTerminal *terminal, const char *const *colors, size_t count);
/** The least contrast each letter keeps with its background, as WCAG counts it. 1 leaves every colour as it is drawn. */
void togle_terminal_set_contrast(TogleTerminal *terminal, double ratio);

// ── Drawing ──

enum {
  TOGLE_CELL_BOLD = 1 << 0,
  TOGLE_CELL_ITALIC = 1 << 1,
  TOGLE_CELL_FAINT = 1 << 2,
  TOGLE_CELL_UNDERLINE = 1 << 3,
  TOGLE_CELL_STRIKETHROUGH = 1 << 4,
  /** The character takes this cell and the next one. */
  TOGLE_CELL_WIDE = 1 << 5,
  /** The second cell of a wide character. It has no text of its own. */
  TOGLE_CELL_TAIL = 1 << 6,
};

/** One cell, ready to draw: reversed and selected cells already have their colours. Colours are ARGB. */
typedef struct {
  uint32_t foreground;
  uint32_t background;
  /** Its characters in the row's text, as UTF-16. None means there is nothing to draw. */
  uint16_t text_start;
  uint16_t text_length;
  uint16_t flags;
} TogleTerminalCell;

typedef struct {
  int32_t index;
  /** The first and last selected cell, or -1. */
  int32_t selection_start;
  int32_t selection_end;
  /** Whether there is anything to see in it. */
  bool used;
  int32_t count;
  const TogleTerminalCell *cells;
  const uint16_t *text;
} TogleTerminalRow;

enum {
  TOGLE_CURSOR_BAR = 0,
  TOGLE_CURSOR_BLOCK = 1,
  TOGLE_CURSOR_UNDERLINE = 2,
  TOGLE_CURSOR_OUTLINE = 3,
};

typedef struct {
  uint32_t background;
  uint32_t cursor_color;
  /** The cursor's cell in what shows, or -1 while it is hidden or scrolled away. */
  int32_t cursor_col;
  int32_t cursor_row;
  int32_t cursor_style;
  bool cursor_visible;
  bool cursor_blinks;
  /** All rows follow, and what was drawn before is void. */
  bool everything;
} TogleTerminalFrame;

typedef void (*TogleTerminalRowFn)(void *context, const TogleTerminalRow *row);

/** Reads what changed since the last call: the frame, then each changed row. The row's memory is the call's. */
bool togle_terminal_read(
    TogleTerminal *terminal, TogleTerminalFrame *frame, TogleTerminalRowFn on_row, void *context);

/** Whether the program asked for a moment without drawing, to change several things at once. */
bool togle_terminal_holds(const TogleTerminal *terminal);

// ── Scrolling ──

typedef struct {
  /** Rows in the history and on the screen together. */
  uint64_t total;
  /** The first one that shows, and how many show. */
  uint64_t first;
  uint64_t count;
} TogleTerminalScroll;

TogleTerminalScroll togle_terminal_scroll(const TogleTerminal *terminal);
void togle_terminal_scroll_to(TogleTerminal *terminal, uint64_t first);
void togle_terminal_scroll_to_end(TogleTerminal *terminal);
bool togle_terminal_wants_wheel(const TogleTerminal *terminal);
size_t togle_terminal_wheel(TogleTerminal *terminal, bool up, uint16_t col, uint16_t row, uint8_t *out, size_t capacity);

// ── Selecting. Cells count from the top left of what shows. ──

bool togle_terminal_select_word(TogleTerminal *terminal, uint16_t col, uint16_t row);
bool togle_terminal_select_all(TogleTerminal *terminal);
bool togle_terminal_select(
    TogleTerminal *terminal, uint16_t from_col, uint16_t from_row, uint16_t to_col, uint16_t to_row);
void togle_terminal_clear_selection(TogleTerminal *terminal);

// ── Text out of the terminal. Each gives the length needed and writes when it fits. ──

/** The selected text as UTF-8, with wrapped lines joined. */
size_t togle_terminal_selected_text(TogleTerminal *terminal, uint8_t *out, size_t capacity);

enum {
  TOGLE_HELD_SHIFT = 1 << 0,
  TOGLE_HELD_CTRL = 1 << 1,
  TOGLE_HELD_ALT = 1 << 2,
};

/**
 * The bytes a key sends, under the modes the program has set. `key` is a name (escape, tab, enter, backspace, delete,
 * up, down, left, right, home, end, pageUp, pageDown) or one character, for a chord such as Ctrl+C.
 */
size_t togle_terminal_key(
    TogleTerminal *terminal, const char *key, uint32_t held, uint8_t *out, size_t capacity);

/**
 * False for text that may run when it is pasted: several lines. A program that takes a paste as one piece, as coding
 * agents and most shells do, runs none of it.
 */
bool togle_terminal_paste_is_safe(const TogleTerminal *terminal, const char *text, size_t length);
size_t togle_terminal_paste(
    TogleTerminal *terminal, const char *text, size_t length, uint8_t *out, size_t capacity);

#ifdef __cplusplus
}
#endif

#endif
