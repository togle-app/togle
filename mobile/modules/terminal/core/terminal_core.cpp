#include "terminal_core.h"

#include <cstring>
#include <string>
#include <unordered_map>
#include <vector>

#include <ghostty/vt.h>

#include "readable.h"
#include "terminal_wheel.h"

static_assert(GHOSTTY_VT_VERSION_MAJOR == 1, "This layer is written for libghostty-vt 1.x.");

namespace {

// As many lines as the desktop's terminal keeps.
constexpr size_t kHistoryLines = 5000;
// A letter with a pile of accents is cut here.
constexpr size_t kLongestCharacter = 16;

uint32_t argb(GhosttyColorRgb color) {
  return 0xFF000000u | (uint32_t{color.r} << 16) | (uint32_t{color.g} << 8) | color.b;
}

bool parse_color(const char *text, GhosttyColorRgb *out) {
  return text != nullptr && ghostty_color_parse(text, strlen(text), out) == GHOSTTY_SUCCESS;
}

void append_utf16(uint32_t code, std::vector<uint16_t> &out) {
  if (code < 0x10000) {
    out.push_back(static_cast<uint16_t>(code));
    return;
  }
  code -= 0x10000;
  out.push_back(static_cast<uint16_t>(0xD800 + (code >> 10)));
  out.push_back(static_cast<uint16_t>(0xDC00 + (code & 0x3FF)));
}

struct NamedKey {
  const char *name;
  GhosttyKey key;
};
constexpr NamedKey kNamedKeys[] = {
    {"escape", GHOSTTY_KEY_ESCAPE},       {"tab", GHOSTTY_KEY_TAB},
    {"enter", GHOSTTY_KEY_ENTER},         {"backspace", GHOSTTY_KEY_BACKSPACE},
    {"delete", GHOSTTY_KEY_DELETE},       {"up", GHOSTTY_KEY_ARROW_UP},
    {"down", GHOSTTY_KEY_ARROW_DOWN},     {"left", GHOSTTY_KEY_ARROW_LEFT},
    {"right", GHOSTTY_KEY_ARROW_RIGHT},   {"home", GHOSTTY_KEY_HOME},
    {"end", GHOSTTY_KEY_END},             {"pageUp", GHOSTTY_KEY_PAGE_UP},
    {"pageDown", GHOSTTY_KEY_PAGE_DOWN},
};

/** The key a character sits on, on a US keyboard. */
GhosttyKey key_of(char character) {
  if (character >= 'a' && character <= 'z') return static_cast<GhosttyKey>(GHOSTTY_KEY_A + (character - 'a'));
  if (character >= '0' && character <= '9') return static_cast<GhosttyKey>(GHOSTTY_KEY_DIGIT_0 + (character - '0'));
  switch (character) {
    case ' ': return GHOSTTY_KEY_SPACE;
    case '[': return GHOSTTY_KEY_BRACKET_LEFT;
    case ']': return GHOSTTY_KEY_BRACKET_RIGHT;
    case '-': return GHOSTTY_KEY_MINUS;
    case '=': return GHOSTTY_KEY_EQUAL;
    case '\\': return GHOSTTY_KEY_BACKSLASH;
    case '/': return GHOSTTY_KEY_SLASH;
    case '.': return GHOSTTY_KEY_PERIOD;
    case ',': return GHOSTTY_KEY_COMMA;
    case ';': return GHOSTTY_KEY_SEMICOLON;
    case '\'': return GHOSTTY_KEY_QUOTE;
    case '`': return GHOSTTY_KEY_BACKQUOTE;
    default: return GHOSTTY_KEY_UNIDENTIFIED;
  }
}

}  // namespace

struct TogleTerminal {
  GhosttyTerminal engine = nullptr;
  GhosttyRenderState render = nullptr;
  GhosttyRenderStateRowIterator rows = nullptr;
  GhosttyRenderStateRowCells cells = nullptr;
  GhosttyKeyEncoder encoder = nullptr;
  GhosttyKeyEvent key = nullptr;
  TerminalWheel wheel;
  bool holds = false;
  // A selection, a new size or new colours touch rows that the engine does not report as changed.
  bool everything = true;
  uint32_t selection_color = 0;
  // The least contrast a letter keeps with its background, and the colours already worked out for it.
  double contrast = 1;
  std::unordered_map<uint64_t, uint32_t> readable;
  std::vector<TogleTerminalCell> row_cells;
  std::vector<uint16_t> row_text;
};

namespace {

void on_hold(GhosttyTerminal, void *userdata, bool held) { static_cast<TogleTerminal *>(userdata)->holds = held; }

bool cell_at(const TogleTerminal *terminal, uint16_t col, uint16_t row, GhosttyGridRef *out) {
  GhosttyPoint point{};
  point.tag = GHOSTTY_POINT_TAG_VIEWPORT;
  point.value.coordinate.x = col;
  point.value.coordinate.y = row;
  return ghostty_terminal_grid_ref(terminal->engine, point, out) == GHOSTTY_SUCCESS;
}

/** Whether the program asked for marks around a paste, so that it can tell one from typed keys. */
bool takes_paste_whole(const TogleTerminal *terminal) {
  GhosttyTerminalModeConfig bracketed{GHOSTTY_MODE_BRACKETED_PASTE, false};
  ghostty_terminal_get(terminal->engine, GHOSTTY_TERMINAL_DATA_MODE, &bracketed);
  return bracketed.value;
}

bool take_selection(TogleTerminal *terminal, const GhosttySelection *selection) {
  if (ghostty_terminal_set(terminal->engine, GHOSTTY_TERMINAL_OPT_SELECTION, selection) != GHOSTTY_SUCCESS) return false;
  terminal->everything = true;
  return true;
}

/** Reads the iterator's row into the terminal's own memory. */
bool read_row(TogleTerminal *terminal, const GhosttyRenderStateColors &colors, TogleTerminalRow *row) {
  GhosttyRenderStateRowSelection selection = GHOSTTY_INIT_SIZED(GhosttyRenderStateRowSelection);
  const bool selected = ghostty_render_state_row_get(
                            terminal->rows, GHOSTTY_RENDER_STATE_ROW_DATA_SELECTION, &selection) == GHOSTTY_SUCCESS;
  row->selection_start = selected ? selection.start_x : -1;
  row->selection_end = selected ? selection.end_x : -1;
  row->used = false;
  if (ghostty_render_state_row_get(terminal->rows, GHOSTTY_RENDER_STATE_ROW_DATA_CELLS, &terminal->cells) !=
      GHOSTTY_SUCCESS) {
    return false;
  }

  const uint32_t page = argb(colors.background);
  const uint32_t ink = argb(colors.foreground);
  terminal->row_cells.clear();
  terminal->row_text.clear();
  while (ghostty_render_state_row_cells_next(terminal->cells)) {
    const auto read = [terminal](GhosttyRenderStateRowCellsData data, void *out) {
      return ghostty_render_state_row_cells_get(terminal->cells, data, out) == GHOSTTY_SUCCESS;
    };
    TogleTerminalCell cell{};
    const int32_t col = static_cast<int32_t>(terminal->row_cells.size());

    GhosttyCell raw = 0;
    GhosttyCellWide wide = GHOSTTY_CELL_WIDE_NARROW;
    if (read(GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_RAW, &raw)) ghostty_cell_get(raw, GHOSTTY_CELL_DATA_WIDE, &wide);
    if (wide == GHOSTTY_CELL_WIDE_WIDE) cell.flags |= TOGLE_CELL_WIDE;
    if (wide == GHOSTTY_CELL_WIDE_SPACER_TAIL || wide == GHOSTTY_CELL_WIDE_SPACER_HEAD) cell.flags |= TOGLE_CELL_TAIL;

    GhosttyStyle style{};
    bool styled = false;
    read(GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_HAS_STYLING, &styled);
    if (styled && !read(GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_STYLE, &style)) style = GhosttyStyle{};
    if (style.flags & GHOSTTY_STYLE_FLAG_BOLD) cell.flags |= TOGLE_CELL_BOLD;
    if (style.flags & GHOSTTY_STYLE_FLAG_ITALIC) cell.flags |= TOGLE_CELL_ITALIC;
    if (style.flags & GHOSTTY_STYLE_FLAG_FAINT) cell.flags |= TOGLE_CELL_FAINT;
    if (style.flags & GHOSTTY_STYLE_UNDERLINE_MASK) cell.flags |= TOGLE_CELL_UNDERLINE;
    if (style.flags & GHOSTTY_STYLE_FLAG_STRIKETHROUGH) cell.flags |= TOGLE_CELL_STRIKETHROUGH;

    GhosttyColorRgb color{};
    cell.foreground = read(GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_FG_COLOR, &color) ? argb(color) : ink;
    cell.background = read(GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_BG_COLOR, &color) ? argb(color) : page;
    if (style.flags & GHOSTTY_STYLE_FLAG_INVERSE) std::swap(cell.foreground, cell.background);
    if (selected && col >= row->selection_start && col <= row->selection_end) {
      if (terminal->selection_color != 0) {
        cell.background = terminal->selection_color;
      } else {
        std::swap(cell.foreground, cell.background);
      }
    }
    if (terminal->contrast > 1) {
      const uint64_t pair = (uint64_t{cell.foreground} << 32) | cell.background;
      const auto known = terminal->readable.find(pair);
      if (known != terminal->readable.end()) {
        cell.foreground = known->second;
      } else {
        // A program that paints with many colours of its own does not make the list grow without end.
        if (terminal->readable.size() >= 4096) terminal->readable.clear();
        cell.foreground = terminal->readable[pair] = togle::readable(cell.foreground, cell.background, terminal->contrast);
      }
    }

    cell.text_start = static_cast<uint16_t>(terminal->row_text.size());
    if ((cell.flags & TOGLE_CELL_TAIL) == 0 && (style.flags & GHOSTTY_STYLE_FLAG_INVISIBLE) == 0) {
      // The letter and its accents. A buffer too small for all of them still gets the first ones.
      uint32_t codes[kLongestCharacter];
      GhosttyCodepointBuffer character{codes, kLongestCharacter, 0};
      ghostty_render_state_row_cells_get(
          terminal->cells, GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_GRAPHEMES_BUF, &character);
      const size_t length = character.len < kLongestCharacter ? character.len : kLongestCharacter;
      if (length != 1 || codes[0] != ' ') {
        for (size_t i = 0; i < length; i++) append_utf16(codes[i], terminal->row_text);
      }
      cell.text_length = static_cast<uint16_t>(terminal->row_text.size() - cell.text_start);
    }
    if (cell.text_length > 0 || cell.background != page) row->used = true;
    terminal->row_cells.push_back(cell);
  }
  row->count = static_cast<int32_t>(terminal->row_cells.size());
  row->cells = terminal->row_cells.data();
  row->text = terminal->row_text.data();
  return true;
}

}  // namespace

extern "C" {

TogleTerminal *togle_terminal_new(uint16_t cols, uint16_t rows) {
  auto *terminal = new TogleTerminal();
  if (ghostty_terminal_new(nullptr, &terminal->engine, cols, rows) != GHOSTTY_SUCCESS ||
      ghostty_render_state_new(nullptr, &terminal->render) != GHOSTTY_SUCCESS ||
      ghostty_render_state_row_iterator_new(nullptr, &terminal->rows) != GHOSTTY_SUCCESS ||
      ghostty_render_state_row_cells_new(nullptr, &terminal->cells) != GHOSTTY_SUCCESS ||
      ghostty_key_encoder_new(nullptr, &terminal->encoder) != GHOSTTY_SUCCESS ||
      ghostty_key_event_new(nullptr, &terminal->key) != GHOSTTY_SUCCESS) {
    togle_terminal_free(terminal);
    return nullptr;
  }
  const size_t bytes = SIZE_MAX;
  const bool blinks = true;
  ghostty_terminal_set(terminal->engine, GHOSTTY_TERMINAL_OPT_SCROLLBACK_MAX_LINES, &kHistoryLines);
  ghostty_terminal_set(terminal->engine, GHOSTTY_TERMINAL_OPT_SCROLLBACK_MAX_BYTES, &bytes);
  ghostty_terminal_set(terminal->engine, GHOSTTY_TERMINAL_OPT_DEFAULT_CURSOR_BLINK, &blinks);
  ghostty_terminal_set(terminal->engine, GHOSTTY_TERMINAL_OPT_USERDATA, terminal);
  ghostty_terminal_set(terminal->engine, GHOSTTY_TERMINAL_OPT_RENDER_HOLD, reinterpret_cast<const void *>(&on_hold));
  return terminal;
}

void togle_terminal_free(TogleTerminal *terminal) {
  if (terminal == nullptr) return;
  ghostty_key_event_free(terminal->key);
  ghostty_key_encoder_free(terminal->encoder);
  ghostty_render_state_row_cells_free(terminal->cells);
  ghostty_render_state_row_iterator_free(terminal->rows);
  ghostty_render_state_free(terminal->render);
  ghostty_terminal_free(terminal->engine);
  delete terminal;
}

void togle_terminal_write(TogleTerminal *terminal, const uint8_t *data, size_t length) {
  if (length > 0) ghostty_terminal_vt_write(terminal->engine, data, length);
}

void togle_terminal_resize(
    TogleTerminal *terminal, uint16_t cols, uint16_t rows, uint32_t cell_width, uint32_t cell_height) {
  ghostty_terminal_resize(terminal->engine, cols, rows, cell_width, cell_height);
  terminal->wheel.resize(cols, rows, cell_width, cell_height);
  terminal->everything = true;
}

void togle_terminal_set_colors(
    TogleTerminal *terminal, const char *foreground, const char *background, const char *cursor,
    const char *selection) {
  GhosttyColorRgb color{};
  const auto set = [&](GhosttyTerminalOption option, const char *text) {
    ghostty_terminal_set(terminal->engine, option, parse_color(text, &color) ? &color : nullptr);
  };
  set(GHOSTTY_TERMINAL_OPT_COLOR_FOREGROUND, foreground);
  set(GHOSTTY_TERMINAL_OPT_COLOR_BACKGROUND, background);
  set(GHOSTTY_TERMINAL_OPT_COLOR_CURSOR, cursor);
  terminal->selection_color = parse_color(selection, &color) ? argb(color) : 0;
  terminal->everything = true;
}

void togle_terminal_set_palette(TogleTerminal *terminal, const char *const *colors, size_t count) {
  if (colors == nullptr || count == 0) {
    ghostty_terminal_set(terminal->engine, GHOSTTY_TERMINAL_OPT_COLOR_PALETTE, nullptr);
  } else {
    GhosttyColorRgb table[256];
    ghostty_color_palette_default(table);
    for (size_t i = 0; i < count && i < 256; i++) parse_color(colors[i], &table[i]);
    ghostty_terminal_set(terminal->engine, GHOSTTY_TERMINAL_OPT_COLOR_PALETTE, table);
  }
  terminal->everything = true;
}

void togle_terminal_set_contrast(TogleTerminal *terminal, double ratio) {
  terminal->contrast = ratio;
  terminal->readable.clear();
  terminal->everything = true;
}

bool togle_terminal_read(
    TogleTerminal *terminal, TogleTerminalFrame *frame, TogleTerminalRowFn on_row, void *context) {
  if (ghostty_render_state_update(terminal->render, terminal->engine) != GHOSTTY_SUCCESS) return false;
  GhosttyRenderStateDirty changed = GHOSTTY_RENDER_STATE_DIRTY_FALSE;
  ghostty_render_state_get(terminal->render, GHOSTTY_RENDER_STATE_DATA_DIRTY, &changed);
  GhosttyRenderStateColors colors = GHOSTTY_INIT_SIZED(GhosttyRenderStateColors);
  ghostty_render_state_get(terminal->render, GHOSTTY_RENDER_STATE_DATA_COLORS, &colors);
  GhosttyRenderStateCursor cursor = GHOSTTY_INIT_SIZED(GhosttyRenderStateCursor);
  ghostty_render_state_get(terminal->render, GHOSTTY_RENDER_STATE_DATA_CURSOR, &cursor);

  frame->background = argb(colors.background);
  frame->cursor_color = argb(colors.cursor_has_value ? colors.cursor : colors.foreground);
  frame->cursor_col = cursor.viewport_has_value ? cursor.viewport_x : -1;
  frame->cursor_row = cursor.viewport_has_value ? cursor.viewport_y : -1;
  frame->cursor_style = static_cast<int32_t>(cursor.visual_style);
  frame->cursor_visible = cursor.visible;
  frame->cursor_blinks = cursor.blinking;
  frame->everything = terminal->everything || changed == GHOSTTY_RENDER_STATE_DIRTY_FULL;
  if (!frame->everything && changed == GHOSTTY_RENDER_STATE_DIRTY_FALSE) return true;

  if (ghostty_render_state_get(terminal->render, GHOSTTY_RENDER_STATE_DATA_ROW_ITERATOR, &terminal->rows) !=
      GHOSTTY_SUCCESS) {
    return false;
  }
  TogleTerminalRow row{};
  row.index = -1;
  while (ghostty_render_state_row_iterator_next(terminal->rows)) {
    row.index++;
    bool dirty = frame->everything;
    if (!dirty) ghostty_render_state_row_get(terminal->rows, GHOSTTY_RENDER_STATE_ROW_DATA_DIRTY, &dirty);
    if (dirty && read_row(terminal, colors, &row)) on_row(context, &row);
  }
  ghostty_render_state_clean(terminal->render);
  terminal->everything = false;
  return true;
}

bool togle_terminal_holds(const TogleTerminal *terminal) { return terminal->holds; }

bool togle_terminal_wants_wheel(const TogleTerminal *terminal) {
  return terminal_wants_wheel(terminal->engine);
}

size_t togle_terminal_wheel(TogleTerminal *terminal, bool up, uint16_t col, uint16_t row, uint8_t *out, size_t capacity) {
  return terminal->wheel.encode(terminal->engine, up, col, row, out, capacity);
}

TogleTerminalScroll togle_terminal_scroll(const TogleTerminal *terminal) {
  GhosttyTerminalScrollbar bar{};
  ghostty_terminal_get(terminal->engine, GHOSTTY_TERMINAL_DATA_SCROLLBAR, &bar);
  return {bar.total, bar.offset, bar.len};
}

void togle_terminal_scroll_to(TogleTerminal *terminal, uint64_t first) {
  GhosttyTerminalScrollViewport to{};
  to.tag = GHOSTTY_TERMINAL_SCROLL_VIEWPORT_ROW;
  to.value.row = static_cast<size_t>(first);
  ghostty_terminal_scroll_viewport(terminal->engine, to);
}

void togle_terminal_scroll_to_end(TogleTerminal *terminal) {
  GhosttyTerminalScrollViewport to{};
  to.tag = GHOSTTY_TERMINAL_SCROLL_VIEWPORT_BOTTOM;
  ghostty_terminal_scroll_viewport(terminal->engine, to);
}

bool togle_terminal_select_word(TogleTerminal *terminal, uint16_t col, uint16_t row) {
  GhosttyTerminalSelectWordOptions options = GHOSTTY_INIT_SIZED(GhosttyTerminalSelectWordOptions);
  GhosttySelection selection{};
  return cell_at(terminal, col, row, &options.ref) &&
         ghostty_terminal_select_word(terminal->engine, &options, &selection) == GHOSTTY_SUCCESS &&
         take_selection(terminal, &selection);
}

bool togle_terminal_select_all(TogleTerminal *terminal) {
  GhosttySelection selection{};
  return ghostty_terminal_select_all(terminal->engine, &selection) == GHOSTTY_SUCCESS &&
         take_selection(terminal, &selection);
}

bool togle_terminal_select(
    TogleTerminal *terminal, uint16_t from_col, uint16_t from_row, uint16_t to_col, uint16_t to_row) {
  GhosttySelection selection{};
  return cell_at(terminal, from_col, from_row, &selection.start) && cell_at(terminal, to_col, to_row, &selection.end) &&
         take_selection(terminal, &selection);
}

void togle_terminal_clear_selection(TogleTerminal *terminal) { take_selection(terminal, nullptr); }

size_t togle_terminal_selected_text(TogleTerminal *terminal, uint8_t *out, size_t capacity) {
  GhosttySelection selection{};
  if (ghostty_terminal_get(terminal->engine, GHOSTTY_TERMINAL_DATA_SELECTION, &selection) != GHOSTTY_SUCCESS) return 0;
  GhosttyFormatter formatter = nullptr;
  if (ghostty_formatter_terminal_new(nullptr, &formatter, terminal->engine) != GHOSTTY_SUCCESS) return 0;
  const GhosttyFormatterFormat plain = GHOSTTY_FORMATTER_FORMAT_PLAIN;
  const bool yes = true;
  ghostty_formatter_set(formatter, GHOSTTY_FORMATTER_OPT_EMIT, &plain);
  ghostty_formatter_set(formatter, GHOSTTY_FORMATTER_OPT_UNWRAP, &yes);
  ghostty_formatter_set(formatter, GHOSTTY_FORMATTER_OPT_TRIM, &yes);
  ghostty_formatter_set(formatter, GHOSTTY_FORMATTER_OPT_SELECTION, &selection);
  size_t length = 0;
  ghostty_formatter_format_buf(formatter, out, out == nullptr ? 0 : capacity, &length);
  ghostty_formatter_free(formatter);
  return length;
}

size_t togle_terminal_key(TogleTerminal *terminal, const char *name, uint32_t held, uint8_t *out, size_t capacity) {
  GhosttyKey key = GHOSTTY_KEY_UNIDENTIFIED;
  uint32_t character = 0;
  if (name[0] != '\0' && name[1] == '\0') {
    char lower = name[0] >= 'A' && name[0] <= 'Z' ? static_cast<char>(name[0] - 'A' + 'a') : name[0];
    key = key_of(lower);
    character = static_cast<uint8_t>(lower);
  } else {
    for (const NamedKey &named : kNamedKeys) {
      if (strcmp(named.name, name) == 0) key = named.key;
    }
  }
  if (key == GHOSTTY_KEY_UNIDENTIFIED) return 0;

  GhosttyMods mods = 0;
  if (held & TOGLE_HELD_SHIFT) mods |= GHOSTTY_MODS_SHIFT;
  if (held & TOGLE_HELD_CTRL) mods |= GHOSTTY_MODS_CTRL;
  if (held & TOGLE_HELD_ALT) mods |= GHOSTTY_MODS_ALT;
  // Programs change how keys are sent while they run.
  ghostty_key_encoder_set_from_terminal(terminal->encoder, terminal->engine);
  ghostty_key_event_set_action(terminal->key, GHOSTTY_KEY_ACTION_PRESS);
  ghostty_key_event_set_key(terminal->key, key);
  ghostty_key_event_set_mods(terminal->key, mods);
  ghostty_key_event_set_unshifted_codepoint(terminal->key, character);
  size_t length = 0;
  ghostty_key_encoder_encode(terminal->encoder, terminal->key, out, out == nullptr ? 0 : capacity, &length);
  return length;
}

bool togle_terminal_paste_is_safe(const TogleTerminal *terminal, const char *text, size_t length) {
  return takes_paste_whole(terminal) || ghostty_paste_is_safe(text, length);
}

size_t togle_terminal_paste(
    TogleTerminal *terminal, const char *text, size_t length, uint8_t *out, size_t capacity) {
  // The engine cleans the text in place.
  std::string copy(text, length);
  size_t written = 0;
  ghostty_paste_encode(
      copy.data(), copy.size(), takes_paste_whole(terminal), out, out == nullptr ? 0 : capacity, &written);
  return written;
}

}  // extern "C"
