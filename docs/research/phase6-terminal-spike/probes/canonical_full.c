#include <ghostty/vt.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct { uint8_t *data; size_t len; } Buffer;
static void require(GhosttyResult result, const char *what) {
  if (result != GHOSTTY_SUCCESS) { fprintf(stderr, "FAIL %s: %d\n", what, (int)result); exit(2); }
}
static void write_str(GhosttyTerminal terminal, const char *text) {
  ghostty_terminal_vt_write(terminal, (const uint8_t *)text, strlen(text));
}
static Buffer format_screen(GhosttyTerminal terminal, GhosttyTerminalScreen screen, int terminal_extras) {
  GhosttyFormatter formatter = NULL;
  require(ghostty_formatter_terminal_screen_new(NULL, &formatter, terminal, screen), "formatter_screen_new");
  GhosttyFormatterFormat format = GHOSTTY_FORMATTER_FORMAT_VT;
  bool trim = false;
  GhosttyFormatterExtras extras = GHOSTTY_FORMATTER_EXTRAS_ALL;
  const GhosttyFormatterExtras terminal_mask =
    GHOSTTY_FORMATTER_EXTRA_PALETTE | GHOSTTY_FORMATTER_EXTRA_MODES |
    GHOSTTY_FORMATTER_EXTRA_SCROLLING_REGION | GHOSTTY_FORMATTER_EXTRA_TABSTOPS |
    GHOSTTY_FORMATTER_EXTRA_PWD | GHOSTTY_FORMATTER_EXTRA_KEYBOARD;
  if (terminal_extras) extras &= ~(GHOSTTY_FORMATTER_EXTRA_MODES |
    GHOSTTY_FORMATTER_EXTRA_SCROLLING_REGION | GHOSTTY_FORMATTER_EXTRA_PWD |
    GHOSTTY_FORMATTER_EXTRA_KEYBOARD);
  else extras &= ~terminal_mask;
  require(ghostty_formatter_set(formatter, GHOSTTY_FORMATTER_OPT_EMIT, &format), "set_format");
  require(ghostty_formatter_set(formatter, GHOSTTY_FORMATTER_OPT_TRIM, &trim), "set_trim");
  require(ghostty_formatter_set(formatter, GHOSTTY_FORMATTER_OPT_EXTRAS, &extras), "set_extras");
  Buffer result = {0};
  require(ghostty_formatter_format_alloc(formatter, NULL, &result.data, &result.len), "format_alloc");
  ghostty_formatter_free(formatter);
  return result;
}
static void append(Buffer *target, const Buffer *part) {
  uint8_t *next = realloc(target->data, target->len + part->len);
  if (!next && part->len) exit(2);
  target->data = next;
  memcpy(target->data + target->len, part->data, part->len);
  target->len += part->len;
}
static void append_str(Buffer *target, const char *text) {
  Buffer part = {(uint8_t *)text, strlen(text)};
  append(target, &part);
}
static void save(const char *path, const Buffer *buffer) {
  FILE *file = fopen(path, "wb");
  if (!file || fwrite(buffer->data, 1, buffer->len, file) != buffer->len) exit(2);
  fclose(file);
}
static int equal_buffer(const Buffer *a, const Buffer *b) {
  return a->len == b->len && (a->len == 0 || memcmp(a->data, b->data, a->len) == 0);
}
static void dimensions(GhosttyTerminal terminal, uint16_t *cols, uint16_t *rows) {
  require(ghostty_terminal_get(terminal, GHOSTTY_TERMINAL_DATA_COLS, cols), "get_cols");
  require(ghostty_terminal_get(terminal, GHOSTTY_TERMINAL_DATA_ROWS, rows), "get_rows");
}
static void cursor(GhosttyTerminal terminal, uint16_t *x, uint16_t *y) {
  require(ghostty_terminal_get(terminal, GHOSTTY_TERMINAL_DATA_CURSOR_X, x), "get_cursor_x");
  require(ghostty_terminal_get(terminal, GHOSTTY_TERMINAL_DATA_CURSOR_Y, y), "get_cursor_y");
}
static GhosttyTerminalScreen active_screen(GhosttyTerminal terminal) {
  GhosttyTerminalScreen screen = GHOSTTY_TERMINAL_SCREEN_PRIMARY;
  require(ghostty_terminal_get(terminal, GHOSTTY_TERMINAL_DATA_ACTIVE_SCREEN, &screen), "get_active_screen");
  return screen;
}

static int run_case(int active_alt, const char *stem) {
  GhosttyTerminal source = NULL;
  require(ghostty_terminal_new(NULL, &source, 80, 6), "source_new");
  size_t continuation = 4096;
  require(ghostty_terminal_set(source, GHOSTTY_TERMINAL_OPT_CONTINUATION_MAX_BYTES, &continuation), "continuation");
  write_str(source, "\x1b[31mPRIMARY-MARKER\x1b[0m\r\n\x1b[2;3H");
  write_str(source, "\x1b[?47h");
  write_str(source, "\x1b[1mALTERNATE-MARKER\x1b[0m\x1b[4;5H");
  if (!active_alt) write_str(source, "\x1b[?47l\x1b[2;3H");

  uint16_t before_cols, before_rows, before_x, before_y;
  dimensions(source, &before_cols, &before_rows);
  cursor(source, &before_x, &before_y);
  GhosttyTerminalScreen before_active = active_screen(source);

  Buffer primary = format_screen(source, GHOSTTY_TERMINAL_SCREEN_PRIMARY, 1);
  Buffer alternate = format_screen(source, GHOSTTY_TERMINAL_SCREEN_ALTERNATE, 0);
  uint16_t after_cols, after_rows, after_x, after_y;
  dimensions(source, &after_cols, &after_rows);
  cursor(source, &after_x, &after_y);
  int read_only = before_cols == after_cols && before_rows == after_rows &&
    before_x == after_x && before_y == after_y && before_active == active_screen(source);
  printf("%s read-only-screen-format=%s active=%d cursor=%u,%u\n", stem, read_only ? "OK" : "FAIL", before_active, before_x, before_y);
  if (!read_only) return 1;

  Buffer canonical = {0};
  append(&canonical, &primary);
  append_str(&canonical, "\x1b[?47h");
  append(&canonical, &alternate);
  if (!active_alt) {
    append_str(&canonical, "\x1b[?47l");
    append(&canonical, &primary);
  }
  char path[256];
  snprintf(path, sizeof(path), "%s.bin", stem);
  save(path, &canonical);
  snprintf(path, sizeof(path), "%s-primary.vt", stem);
  save(path, &primary);
  snprintf(path, sizeof(path), "%s-alternate.vt", stem);
  save(path, &alternate);

  GhosttyTerminal restored = NULL;
  require(ghostty_terminal_new(NULL, &restored, 80, 6), "restored_new");
  require(ghostty_terminal_set(restored, GHOSTTY_TERMINAL_OPT_CONTINUATION_MAX_BYTES, &continuation), "restored_continuation");
  ghostty_terminal_vt_write(restored, canonical.data, canonical.len);

  Buffer restored_primary = format_screen(restored, GHOSTTY_TERMINAL_SCREEN_PRIMARY, 1);
  Buffer restored_alternate = format_screen(restored, GHOSTTY_TERMINAL_SCREEN_ALTERNATE, 0);
  int primary_ok = equal_buffer(&primary, &restored_primary);
  int alternate_ok = equal_buffer(&alternate, &restored_alternate);
  int active_ok = active_screen(restored) == (active_alt ? GHOSTTY_TERMINAL_SCREEN_ALTERNATE : GHOSTTY_TERMINAL_SCREEN_PRIMARY);
  printf("%s primary-exact=%s alternate-exact=%s active=%s canonical=%zu\n", stem,
    primary_ok ? "OK" : "FAIL", alternate_ok ? "OK" : "FAIL", active_ok ? "OK" : "FAIL", canonical.len);

  ghostty_terminal_free(restored);
  ghostty_terminal_free(source);
  free(primary.data); free(alternate.data); free(canonical.data);
  free(restored_primary.data); free(restored_alternate.data);
  return primary_ok && alternate_ok && active_ok ? 0 : 1;
}

int main(void) {
  int a = run_case(1, "full-alt-active");
  int b = run_case(0, "full-primary-active");
  if (a == 0 && b == 0) { puts("PASS full both-screen independent-cursor model round-trip"); return 0; }
  puts("FAIL full both-screen independent-cursor model round-trip");
  return 1;
}
